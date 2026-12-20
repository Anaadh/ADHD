#include "reactive.h"
#include "bar.h"
#include "panel.h"
#include "prompt.h"
#include "control.h"
#include "splash.h"
#include "youtube.h"
#include "browser.h"
#include "notes.h"
#include "music.h"
#include <functional>
#include <wincodec.h>
#include <chrono>
#include <memory>

using Clock=std::chrono::steady_clock;
double now(){return std::chrono::duration<double>(Clock::now().time_since_epoch()).count();}
bool pressed(int k){return (GetKeyState(k)&0x8000)!=0;}

struct App : Reactive {
    HWND hwnd{};
    // One shell per tab. Background tabs keep reading output so nothing stalls.
    std::vector<std::unique_ptr<Session>> tabs;
    std::vector<bool> unread;
    int active=0;
    bool switching=false;
    std::wstring command;
    static constexpr int maxTabs=12;
    int nextId=1;
    Control control;
    struct Toast {std::wstring text;double start=0,until=0;} toast;
    Session& shell(){return *tabs[active];}
    Controls controls;
    Panel panel;
    Splash splash;
    Player player;
    Browser browser;
    Notes notes;
    Music music;
    bool listening=false;     // music threads started (not in tests)
    double beatAt=-10;        // last beat that moved the effects
    RECT miniButtons[5]{};    // previous, play, next, sync, open Spotify
    bool intro=true;
    int hz=60;
    bool streamFrame=false,typingFrame=false,topFrame=false;
    bool refresh=true, rebuild=true, resizePending=true, fx=true, demo=false, smoke=false, benchmark=false;
    int points=18, anchor=-1, end=-1;
    float x=-1,y=-1,scroll=0,travel=0;
    double last=0, sample=0, until=0, fps=0, started=0;
    int frames=0,totalFrames=0;
    double firstFrame=0;
    std::wstring title=L"PowerShell";
    int index(LPARAM l) {
        int col=std::clamp((short(LOWORD(l))-pad-shiftX)/cw,0,grid().X-1);
        int row=std::clamp((short(HIWORD(l))-head-pad)/ch,0,grid().Y-1);
        return row*grid().X+col;
    }
    void copy(){
        if(anchor<0 || lines.empty()) return;
        std::wstring str;
        for(int i=std::min(anchor,end);i<=std::max(anchor,end) && i<int(lines.size());i++){
            if(i>std::min(anchor,end) && i%grid().X==0){
                while(!str.empty() && str.back()==' ') str.pop_back();
                str+=L"\r\n";
            }
            str+=lines[i].empty()?L" ":lines[i];
        }
        if(OpenClipboard(hwnd)){
            size_t len=(str.size()+1)*2;
            if(auto mem=GlobalAlloc(GMEM_MOVEABLE,len)){
                if(auto dst=GlobalLock(mem)){
                    memcpy(dst,str.c_str(),len); GlobalUnlock(mem);
                    EmptyClipboard();
                    if(!SetClipboardData(CF_UNICODETEXT,mem)) GlobalFree(mem);
                }else GlobalFree(mem);
            }
            CloseClipboard();
        }
        anchor=-1; refresh=true;
    }
    // Save footer toggles so the next launch starts the same way.
    void remember(){
        set(Settings::Level,intensity);
        set(Settings::Scene,scene);
        set(Settings::Visual,fx);
        if(sound.available())set(Settings::Audio,sound.enabled);
    }
    void input(std::string_view bytes,Kind kind=Tap){
        press(kind,now(),fx);
        anchor=-1; scroll=0;
        ghostty_terminal_scroll_viewport(shell().term,{GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM});
        shell().send(bytes); refresh=true; rebuild=true;
    }
    std::wstring clipboard(){
        if(!OpenClipboard(hwnd))return {};
        std::wstring data;
        if(auto mem=GetClipboardData(CF_UNICODETEXT)){
            if(auto p=(wchar_t*)GlobalLock(mem)){data=p; GlobalUnlock(mem);}
        }
        CloseClipboard();
        return data;
    }
    // Ctrl+Shift+Y and the footer button: open the corner player with a
    // YouTube link from the clipboard, or close it when it is open.
    void video(){
        if(player.open){player.hide();return;}
        only(0);
        std::wstring link=clipboard();
        if(link.size()>2048 || link.find(L"youtu")==std::wstring::npos)link.clear();
        player.show(hwnd,link,link.find(L"/shorts/")!=std::wstring::npos);
        refresh=resizePending=true;
    }
    // Ctrl+Shift+S: portrait Shorts feed that moves to the next Short by itself.
    // From the video player it switches over; in Shorts it closes.
    void shortsFeed(){
        if(player.open && player.shorts){player.hide();return;}
        only(0);
        std::wstring link=clipboard();
        if(Player::shortId(link).empty())link.clear();
        player.show(hwnd,link,true);
        refresh=resizePending=true;
    }
    // The right side holds one pane at a time: 0 player, 1 browser, 2 notes.
    // Opening one closes the others.
    void only(int keep){
        if(keep!=0 && player.open)player.hide();
        if(keep!=1 && browser.open)browser.hide();
        if(keep!=2 && notes.open)notes.hide();
    }
    void signIn(){
        only(1);
        browser.show(hwnd,L"https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F");
        refresh=resizePending=true;
        double t=now();
        toast={L"Sign in to YouTube in the browser pane. The player and Shorts use the same sign-in.",t,t+6};
    }
    void webBrowser(){
        if(browser.open){browser.hide();SetFocus(hwnd);return;}
        only(1);
        browser.show(hwnd);
        refresh=resizePending=true;
    }
    void notePad(){
        if(notes.open){notes.hide();SetFocus(hwnd);return;}
        only(2);
        notes.show(hwnd);
        refresh=resizePending=true;
    }
    // Height of the label strip drawn above the browser pane.
    float strip()const{return 28*(pad/20.f);}
    void placePlayer(){
        float s=pad/20.f;
        // The grid ends left of the pane, so the shell reflows its text
        // beside it instead of under it.
        if(browser.open||notes.open){
            float w=browser.open?std::clamp(width*.46f,320*s,1100*s):std::clamp(width*.3f,260*s,560*s);
            w=std::min(w,width-300*s);
            float px=width-w-16*s,top=float(head)+12*s+(browser.open?strip():0);
            RECT r{LONG(px),LONG(top),LONG(px+w),LONG(height-foot-12*s)};
            dock=int(w+24*s);
            if(browser.open)browser.place(r);else notes.place(r);
            return;
        }
        auto r=videoRect(videoWidth());
        // Float: the text keeps the full width and the video covers the lines
        // behind it. Wrap: the text keeps clear of the video's whole column.
        bool wrap=player.open && prefs.values[Settings::VideoWrap];
        bool left=wrap && (prefs.values[Settings::PipCorner]%2==0);
        dock=wrap?int(r.right-r.left+24*s):0;
        shiftX=left?dock:0;
        player.place(r,{0,0,LONG(width),LONG(height)});
    }
    // ---- Floating video: corners, size and dragging -----------------------
    // Corner: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    float grip()const{return 22*(pad/20.f);}
    float videoAspect()const{return player.shorts?9.f/16:16.f/9;}
    float videoWidth()const{
        float s=pad/20.f;
        int pct=prefs.values[player.shorts?Settings::ShortsSize:Settings::PipSize];
        float w=std::max(200*s,width*pct/100.f);
        return std::min(w,maxVideoWidth());
    }
    float maxVideoWidth()const{
        float s=pad/20.f,room=float(height-foot-head)-36*s-grip();
        // Keep at least 30 columns of terminal.
        return std::max(160*s,std::min(width-30.f*cw-2*pad-24*s,room*videoAspect()));
    }
    RECT videoRect(float w)const{
        float s=pad/20.f,h=w/videoAspect();
        int c=prefs.values[Settings::PipCorner];
        float vx=c%2?width-w-16*s:16*s;
        float vy=c<2?head+12*s+grip():height-foot-12*s-h;
        return {LONG(vx),LONG(vy),LONG(vx+w),LONG(vy+h)};
    }
    // Grip strip above the video: drag to move, the inner end resizes.
    enum { GripNone, GripMove, GripResize, GripClose, GripWrap };
    int gripHit(int px,int py)const{
        if(!player.framed())return GripNone;
        auto& b=player.corner;
        float s=pad/20.f;
        // A band around the frame resizes it, like the edge of a window.
        float band=9*s;
        bool inBand=px>=b.left-band && px<=b.right+band && py>=b.top-grip()-band && py<=b.bottom+band;
        if(!inBand)return GripNone;
        if(px>=b.left && px<=b.right && py>b.top && py<=b.bottom)return GripNone; // the video itself
        if(py<b.top-grip() || px<b.left || px>b.right || py>b.bottom)return GripResize;
        bool left=prefs.values[Settings::PipCorner]%2==0;
        float inner=left?b.right-26*s:b.left+26*s;     // resize at the side facing the text
        float outer=left?b.left+24*s:b.right-24*s;     // close at the window edge
        if(left?px>=inner:px<=inner)return GripResize;
        if(left?px<=outer:px>=outer)return GripClose;
        float wrapEdge=left?outer+24*s:outer-24*s;
        if(left?px<=wrapEdge:px>=wrapEdge)return GripWrap;
        return GripMove;
    }
    struct Drag {int kind=GripNone;POINT start{};RECT from{};} drag;
    double snapStart=-1;RECT snapFrom{};
    void gripDown(int px,int py){
        drag={gripHit(px,py),{px,py},player.corner};
        if(drag.kind==GripClose){drag.kind=GripNone;player.hide();refresh=resizePending=true;return;}
        if(drag.kind==GripWrap){
            drag.kind=GripNone;
            set(Settings::VideoWrap,!prefs.values[Settings::VideoWrap]);
            double t=now();
            toast={prefs.values[Settings::VideoWrap]?L"Wrap: the text keeps clear of the video's column.":L"Float: the text uses the full width, under the video too.",t,t+3};
            layout();return;
        }
        SetCapture(hwnd);
    }
    void gripMove(int px,int py){
        float s=pad/20.f;
        auto f=drag.from;
        if(drag.kind==GripMove){
            // The video follows the pointer; the text waits for the drop.
            LONG dx=px-drag.start.x,dy=py-drag.start.y;
            player.place({f.left+dx,f.top+dy,f.right+dx,f.bottom+dy},{0,0,LONG(width),LONG(height)});
        }else if(drag.kind==GripResize){
            // The outer corner stays put; the size follows the pointer
            // horizontally or vertically, whichever asks for more.
            int c=prefs.values[Settings::PipCorner];
            float ax=c%2?float(f.right):float(f.left),ay=c<2?float(f.top-grip()):float(f.bottom);
            float w=std::max(std::abs(px-ax),(std::abs(py-ay)-grip())*videoAspect());
            w=std::clamp(w,200*s,maxVideoWidth());
            int key=player.shorts?Settings::ShortsSize:Settings::PipSize;
            int pct=std::clamp(int(std::round(w*100/width)),5,Settings::limits[key]);
            if(pct!=prefs.values[key]){
                set(key,pct,false);
                // Live reflow: relayout only when the column count changes.
                int before=grid().X;
                placePlayer();
                if(grid().X!=before)layout();
            }
        }
        refresh=true;
    }
    void gripUp(int px,int py){
        if(drag.kind==GripMove){
            // Snap to the nearest corner, like picture-in-picture on a phone.
            auto& b=player.corner;
            float cx=(b.left+b.right)*.5f,cy=(b.top+b.bottom)*.5f;
            int c=(cx>width*.5f?1:0)+(cy>(head+height-foot)*.5f?2:0);
            snapFrom=b;snapStart=now();
            set(Settings::PipCorner,c);
            layout();
        }else if(drag.kind==GripResize){
            prefs.save(player.shorts?Settings::ShortsSize:Settings::PipSize);
            layout();
        }
        (void)px;(void)py;
        drag={};
        ReleaseCapture();
        refresh=true;
    }
    void resizeVideo(int step){
        if(!player.open)return;
        int key=player.shorts?Settings::ShortsSize:Settings::PipSize;
        float s=pad/20.f;
        int top=int(maxVideoWidth()*100/width),low=int(200*s*100/width)+1;
        set(key,std::clamp(prefs.values[key]+step,low,std::max(low,top)));
        layout();
    }
    // Eases the video from where it was dropped into its corner.
    void snapStep(double t){
        if(snapStart<0)return;
        float u=std::min(1.f,float(t-snapStart)/.22f),e=1-(1-u)*(1-u)*(1-u);
        auto to=videoRect(videoWidth());
        auto mix=[&](LONG a,LONG b){return LONG(a+(b-a)*e);};
        player.place({mix(snapFrom.left,to.left),mix(snapFrom.top,to.top),mix(snapFrom.right,to.right),mix(snapFrom.bottom,to.bottom)},
                     {0,0,LONG(width),LONG(height)});
        if(u>=1)snapStart=-1;
        refresh=true;
    }
    // Runs the message loop until done() or the time runs out. Browser tools
    // wait here for WebView2 callbacks, which arrive as window messages.
    bool pumpUntil(const std::function<bool()>& done,double seconds){
        double deadline=now()+seconds;
        while(!done()){
            if(now()>deadline)return false;
            MsgWaitForMultipleObjectsEx(0,nullptr,15,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
            MSG m;
            while(PeekMessage(&m,nullptr,0,0,PM_REMOVE)){
                if(m.message==WM_QUIT){PostQuitMessage(int(m.wParam));return false;}
                TranslateMessage(&m);DispatchMessage(&m);
            }
        }
        return true;
    }
    // Opens the browser pane if needed and waits until it can take commands.
    bool ensureBrowser(std::wstring to={}){
        if(!browser.open){only(1);browser.show(hwnd,to);layout();refresh=true;}
        pumpUntil([&]{return browser.ready||!browser.open;},20);
        return browser.ready;
    }
    // Waits for a navigation that an action may have started. With expect,
    // waits longer for it to begin.
    void settle(int before,double seconds=15,bool expect=false){
        pumpUntil([&]{return browser.starts!=before;},expect?10:.5);
        pumpUntil([&]{return !browser.loading;},seconds);
    }
    std::string pageInfo(){
        std::string info=utf8(browser.title)+"\n"+utf8(browser.url);
        if(!browser.lastOk)info+="\nThe page did not load.";
        return info;
    }
    // Runs JavaScript in the page through DevTools. Promises are awaited.
    std::pair<bool,std::string> evaluate(const std::string& js,double seconds=20){
        auto r=browser.devtools(L"Runtime.evaluate",Json::object().set("expression",Json::str(js))
            .set("awaitPromise",Json::boolean(true)).set("returnByValue",Json::boolean(true))
            .set("userGesture",Json::boolean(true)).set("replMode",Json::boolean(true)).dump());
        if(!pumpUntil([&]{return r->done;},seconds))return {false,"The page did not answer in time."};
        if(FAILED(r->hr))return {false,std::format("The DevTools call failed (0x{:08X}).",unsigned(r->hr))};
        Json j;
        if(!Json::parse(r->json,j))return {false,"The DevTools reply is not JSON."};
        if(j.has("exceptionDetails")){
            const Json& e=j["exceptionDetails"];
            return {false,e["exception"]["description"].text(e["text"].text("The script threw an error."))};
        }
        const Json& v=j["result"]["value"];
        if(j["result"]["type"].text()=="undefined")return {true,"undefined"};
        return {true,v.type==Json::String?v.s:v.dump()};
    }
    bool devtools(const wchar_t* method,const Json& params,std::string* out=nullptr){
        auto r=browser.devtools(method,params.dump());
        if(!pumpUntil([&]{return r->done;},20) || FAILED(r->hr))return false;
        if(out)*out=r->json;
        return true;
    }
    bool pressKey(const std::string& key){
        struct K{const char* name;int vk;const char* code;const char* text;};
        static constexpr K table[]{{"Enter",13,"Enter","\r"},{"Tab",9,"Tab",""},{"Escape",27,"Escape",""},
            {"Backspace",8,"Backspace",""},{"Delete",46,"Delete",""},{"ArrowUp",38,"ArrowUp",""},
            {"ArrowDown",40,"ArrowDown",""},{"ArrowLeft",37,"ArrowLeft",""},{"ArrowRight",39,"ArrowRight",""},
            {"PageUp",33,"PageUp",""},{"PageDown",34,"PageDown",""},{"Home",36,"Home",""},{"End",35,"End",""},
            {"Space",32,"Space"," "}};
        for(auto& k:table){
            if(_stricmp(k.name,key.c_str()))continue;
            std::string name=k.vk==32?" ":k.name;
            for(bool down:{true,false}){
                Json e=Json::object().set("type",Json::str(down?"keyDown":"keyUp")).set("key",Json::str(name))
                    .set("code",Json::str(k.code)).set("windowsVirtualKeyCode",Json::num(k.vk));
                if(down && *k.text)e.set("text",Json::str(k.text));
                if(!devtools(L"Input.dispatchKeyEvent",e))return false;
            }
            return true;
        }
        return false;
    }
    void beatSync(){
        set(Settings::BeatSync,!prefs.values[Settings::BeatSync]);
        double t=now();
        toast={prefs.values[Settings::BeatSync]?L"Beat sync on. The effects follow the music.":L"Beat sync off.",t,t+2.5};
    }
    // Mini player buttons in the tab strip. Returns true when one was hit.
    bool miniClick(int px,int py){
        for(int i=0;i<5;i++){
            if(!PtInRect(&miniButtons[i],{px,py}))continue;
            if(i==0)music.send(Music::Previous);
            if(i==1)music.send(Music::Toggle);
            if(i==2)music.send(Music::Next);
            if(i==3)beatSync();
            if(i==4)ShellExecuteW(nullptr,L"open",L"spotify:",nullptr,nullptr,SW_SHOWNORMAL);
            refresh=true;
            return true;
        }
        return false;
    }
    bool miniHit(int px,int py){
        for(auto& r:miniButtons)if(PtInRect(&r,{px,py}))return true;
        return false;
    }
    static std::wstring clockText(double sec){
        int v=int(std::max(0.0,sec));
        return std::format(L"{}:{:02}",v/60,v%60);
    }
    // Room the mini player takes at the right of the tab strip.
    float miniWidth()const{
        float s=pad/20.f,W=std::min(380*s,width*.42f);
        return listening && W>=200*s?W+8*s:0;
    }
    // Mini player at the right of the tab strip, drawn after the tabs.
    void drawMini(double t){
        for(auto& r:miniButtons)r={};
        if(!miniWidth())return;
        auto m=music.snapshot();
        float s=pad/20.f,h=float(head),W=miniWidth()-8*s;
        float x0=width-W-8*s,y0=4*s,y1=h-4*s,cy=(y0+y1)*.5f;
        unsigned accent=accents[scene];
        brush->SetColor(ColorF(0x1a1433u));
        dc->FillRoundedRectangle(RoundedRect(RectF(x0,y0,x0+W,y1),7*s,7*s),brush.Get());
        bool sync=prefs.values[Settings::BeatSync]!=0;
        POINT mouse;GetCursorPos(&mouse);ScreenToClient(hwnd,&mouse);
        auto button=[&](int i,float x,float w,std::wstring_view icon,unsigned color){
            RECT r{LONG(x),LONG(y0),LONG(x+w),LONG(y1)};
            if(PtInRect(&r,mouse)){
                brush->SetColor(ColorF(0x31244fu));
                dc->FillRoundedRectangle(RoundedRect(RectF(x,y0+2*s,x+w,y1-2*s),6*s,6*s),brush.Get());
            }
            // Center the icon in its button so the highlight lines up.
            miniFont->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            text(icon,x,y0,w,y1-y0,color,5);
            miniFont->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            miniButtons[i]=r;
        };
        // Beat light: a dot that flashes on each beat.
        float pulse=sync&&m.playing?beat:0;
        if(pulse>.05f)bloom(x0+13*s,cy,9*s,9*s,pulse*.8f);
        dot(x0+13*s,cy,(2.6f+2.2f*pulse)*s,m.playing?accent:0x5d4f7d,.6f+.4f*pulse);
        if(!m.available){
            text(L"No music playing",x0+26*s,y0,W-120*s,y1-y0,0x8f82ad,5);
            button(4,x0+W-92*s,84*s,L"\uf1bc  Spotify",0x1ed760);
            return;
        }
        float bx=x0+24*s,bw=22*s;
        button(0,bx,bw,L"\uf048",0xd8ccf5);
        button(1,bx+bw,bw,m.playing?L"\uf04c":L"\uf04b",0xffffff);
        button(2,bx+2*bw,bw,L"\uf051",0xd8ccf5);
        button(3,x0+W-28*s,24*s,L"\uf001",sync?accent:0x5d4f7d);
        float tx=bx+3*bw+8*s,tw=x0+W-34*s-tx;
        std::wstring line=m.title.empty()?m.app:m.title;
        if(!m.artist.empty())line+=L"  ·  "+m.artist;
        dc->PushAxisAlignedClip(RectF(tx,y0,tx+tw,y1),D2D1_ANTIALIAS_MODE_ALIASED);
        // Long titles scroll slowly.
        float room=tw,need=line.size()*6.6f*s;
        float shift=need>room?float(std::fmod(t*22*s,need+40*s)):0;
        text(line,tx-shift,y0-3*s,need+tw,y1-y0,0xf2ecff,5);
        if(shift>0)text(line,tx-shift+need+40*s,y0-3*s,need+tw,y1-y0,0xf2ecff,5);
        dc->PopAxisAlignedClip();
        if(m.duration>1){
            double pos=std::min(m.duration,m.position+(m.playing?now()-m.stamp:0));
            float frac=float(pos/m.duration);
            rect(tx,y1-7*s,tw,1.5f*s,0x37254f);
            rect(tx,y1-7*s,tw*frac,1.5f*s,accent);
        }
    }
    // Saves an image on the clipboard as a PNG and returns its path.
    std::wstring clipboardImage(){
        UINT pngFormat=RegisterClipboardFormatW(L"PNG");
        if(!IsClipboardFormatAvailable(pngFormat) && !IsClipboardFormatAvailable(CF_BITMAP) && !IsClipboardFormatAvailable(CF_DIB))return {};
        wchar_t tmp[MAX_PATH]{};
        GetTempPathW(MAX_PATH,tmp);
        auto dir=std::filesystem::path(tmp)/L"ADHD"/L"paste";
        std::error_code ec;
        std::filesystem::create_directories(dir,ec);
        SYSTEMTIME st;GetLocalTime(&st);
        auto file=dir/std::format(L"image-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}.png",st.wYear,st.wMonth,st.wDay,st.wHour,st.wMinute,st.wSecond,st.wMilliseconds);
        if(!OpenClipboard(hwnd))return {};
        bool ok=false;
        // Browsers and the Snipping Tool also offer the PNG bytes directly.
        if(HANDLE mem=GetClipboardData(pngFormat)){
            if(auto p=GlobalLock(mem)){
                std::ofstream(file,std::ios::binary).write((const char*)p,GlobalSize(mem));
                GlobalUnlock(mem);ok=true;
            }
        }else if(auto bmp=(HBITMAP)GetClipboardData(CF_BITMAP)){
            ComPtr<IWICImagingFactory> wic;ComPtr<IWICBitmap> image;ComPtr<IWICStream> stream;
            ComPtr<IWICBitmapEncoder> encoder;ComPtr<IWICBitmapFrameEncode> frame;
            ok=SUCCEEDED(CoCreateInstance(CLSID_WICImagingFactory,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&wic))) &&
               SUCCEEDED(wic->CreateBitmapFromHBITMAP(bmp,nullptr,WICBitmapIgnoreAlpha,&image)) &&
               SUCCEEDED(wic->CreateStream(&stream)) &&
               SUCCEEDED(stream->InitializeFromFilename(file.c_str(),GENERIC_WRITE)) &&
               SUCCEEDED(wic->CreateEncoder(GUID_ContainerFormatPng,nullptr,&encoder)) &&
               SUCCEEDED(encoder->Initialize(stream.Get(),WICBitmapEncoderNoCache)) &&
               SUCCEEDED(encoder->CreateNewFrame(&frame,nullptr)) &&
               SUCCEEDED(frame->Initialize(nullptr)) &&
               SUCCEEDED(frame->WriteSource(image.Get(),nullptr)) &&
               SUCCEEDED(frame->Commit()) && SUCCEEDED(encoder->Commit());
        }
        CloseClipboard();
        return ok?file.wstring():std::wstring{};
    }
    void paste(){
        std::wstring data=clipboard();
        if(data.empty()){
            // An image pastes as the path of a saved PNG. Claude Code and
            // Codex attach an image path; a shell gets a usable file name.
            std::wstring path=clipboardImage();
            if(path.empty())return;
            if(path.find(L' ')!=std::wstring::npos)path=L"\""+path+L"\"";
            double t=now();
            toast={L"Image saved and pasted as a file path.",t,t+2.5};
            input(utf8(path),Paste);
            return;
        }
        std::string out;
        for(char c:utf8(data)){
            if(c=='\n'){if(out.empty() || out.back()!='\r')out+='\r';}
            else if(c=='\r'||c=='\t'||(unsigned char)c>=32)out+=c;
        }
        if(shell().mode(GHOSTTY_MODE_BRACKETED_PASTE))out="\033[200~"+out+"\033[201~";
        else if(out.find('\r')!=std::string::npos &&
          MessageBoxW(hwnd,L"Multiple lines can run commands immediately. Paste them?",L"ADHD",MB_YESNO|MB_DEFBUTTON2)!=IDYES)return;
        input(out,Paste);
    }
    void wheel(int delta){
        GhosttyTerminalScreen screen{};
        ghostty_terminal_get(shell().term,GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN,&screen);
        if(screen==GHOSTTY_TERMINAL_SCREEN_ALTERNATE){
            input(delta<0?"\033[A":"\033[B");return;
        }
        GhosttyTerminalScrollViewport move{GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA};
        move.value.delta=delta;
        ghostty_terminal_scroll_viewport(shell().term,move);
        manualScroll=true;
        anchor=-1; refresh=rebuild=true;
    }
    // Store one setting, apply it live and write it to settings.ini.
    void set(int i,int v,bool save=true){
        prefs.values[i]=std::clamp(v,0,Settings::limits[i]);
        if(i==Settings::Volume)sound.setVolume(prefs.values[i]);
        if(save)prefs.save(i);
        refresh=true;
    }
    void preview(){
        press(Submit,now(),fx);
        refresh=true;
    }
    void resetDefaults(){
        for(int i:{Settings::Shake,Settings::Particles,Settings::Blur,Settings::Volume,Settings::Glow,Settings::ShakeOn})
            set(i,Settings::defaults[i]);
    }
    // Mouse in client pixels. Returns true when the panel used the click.
    bool panelClick(int px,int py){
        int h=panel.hit(float(px),float(py));
        if(h==Panel::Outside){panel.open=false;refresh=true;return true;}
        switch(h){
            case Panel::Close:panel.open=false;break;
            case Panel::Reset:resetDefaults();break;
            case Panel::Preview:preview();break;
            case Panel::ShakeToggle:set(Settings::ShakeOn,!prefs.values[Settings::ShakeOn]);break;
            case Panel::Empty:break;
            default:
                panel.focus=panel.drag=h;
                set(h,panel.value(float(px),h),false);
                SetCapture(hwnd);
        }
        refresh=true;
        return true;
    }
    bool panelKey(WPARAM k){
        int& f=panel.focus;
        switch(k){
            case VK_ESCAPE:panel.open=false;break;
            case VK_UP:f=(f+Panel::Sliders-1)%Panel::Sliders;break;
            case VK_DOWN:f=(f+1)%Panel::Sliders;break;
            case VK_LEFT:case VK_RIGHT:
                set(f,prefs.values[f]+(k==VK_LEFT?-5:5));break;
            case VK_RETURN:preview();break;
            default:return false;
        }
        refresh=true;
        return true;
    }
    void select(int i){
        if(i<0 || i>=int(tabs.size()))return;
        active=i; unread[i]=false;
        // The new tab repaints in full on the next frame without old effects.
        resetFX(); flights.clear();
        anchor=-1; x=-1; scroll=0; bar={}; manualScroll=false;
        switching=refresh=rebuild=true;
    }
    // Returns the new tab's id, or 0 at the tab limit.
    int newTab(const wchar_t* cwd=nullptr,std::wstring name={},bool focus=true){
        if(int(tabs.size())>=maxTabs)return 0;
        auto tab=std::make_unique<Session>();
        tab->id=nextId++;
        tab->name=name.empty()?title:name;
        // Agents in this shell use these to reach the window through ADHD.exe --mcp.
        win(SetEnvironmentVariableW(L"ADHD_TAB",std::to_wstring(tab->id).c_str()));
        tab->start(grid(),command,cwd);
        tabs.push_back(std::move(tab));
        unread.push_back(false);
        if(focus)select(int(tabs.size())-1);
        else refresh=true;
        return tabs.back()->id;
    }
    // Visible text of a tab, trailing blanks removed.
    std::string screenText(int i,int tail){
        std::vector<std::wstring> rows;
        if(i==active){
            int cols=grid().X;
            for(int r=0;r<grid().Y && (r+1)*cols<=int(lines.size());r++){
                std::wstring row;
                for(int c=0;c<cols;c++){auto& cell=lines[r*cols+c];row+=cell.empty()?L" ":cell;}
                rows.push_back(std::move(row));
            }
        }else{
            auto& s=*tabs[i];
            vt(ghostty_render_state_update(s.state,s.term));
            vt(ghostty_render_state_get(s.state,GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,&s.iter));
            while(ghostty_render_state_row_iterator_next(s.iter)){
                vt(ghostty_render_state_row_get(s.iter,GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,&s.cells));
                std::wstring row;
                while(ghostty_render_state_row_cells_next(s.cells)){
                    uint8_t bytes[128];
                    GhosttyBuffer b{bytes,sizeof(bytes),0};
                    if(ghostty_render_state_row_cells_get(s.cells,GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8,&b)==GHOSTTY_SUCCESS && b.len)
                        row+=wide({(const char*)bytes,b.len});
                    else row+=L" ";
                }
                rows.push_back(std::move(row));
            }
        }
        for(auto& r:rows)r.erase(r.find_last_not_of(L' ')+1);
        while(!rows.empty() && rows.back().empty())rows.pop_back();
        size_t from=tail>0 && size_t(tail)<rows.size()?rows.size()-tail:0;
        std::wstring out;
        for(size_t r=from;r<rows.size();r++){if(r>from)out+=L'\n';out+=rows[r];}
        return utf8(out);
    }
    // One request from the control pipe, run on the UI thread.
    std::string handleRequest(const std::string& raw){
        auto answer=[](bool ok,std::string text){
            return Json::object().set("ok",Json::boolean(ok)).set("text",Json::str(std::move(text))).dump();
        };
        Json req;
        if(!Json::parse(raw,req))return answer(false,"Malformed request.");
        std::string tool=req["tool"].text();
        const Json& args=req["args"];
        int caller=std::atoi(req["caller"].text("0").c_str());
        try{
            if(tool=="list_tabs"){
                Json list=Json::array();
                for(int i=0;i<int(tabs.size());i++)
                    list.push(Json::object().set("id",Json::num(tabs[i]->id)).set("index",Json::num(i+1))
                        .set("title",Json::str(utf8(tabs[i]->name))).set("active",Json::boolean(i==active))
                        .set("unread",Json::boolean(unread[i])).set("self",Json::boolean(tabs[i]->id==caller)));
                return answer(true,list.dump());
            }
            if(tool=="new_tab"){
                if(int(tabs.size())>=maxTabs)return answer(false,std::format("The window already has {} tabs.",maxTabs));
                std::wstring cwd=wide(args["cwd"].text());
                if(!cwd.empty()){
                    DWORD attr=GetFileAttributesW(cwd.c_str());
                    if(attr==INVALID_FILE_ATTRIBUTES || !(attr&FILE_ATTRIBUTE_DIRECTORY))return answer(false,"cwd is not a folder.");
                }
                int id=newTab(cwd.empty()?nullptr:cwd.c_str(),wide(args["title"].text()),args["focus"].flag(true));
                std::string run=args["command"].text();
                if(!run.empty())tabs.back()->send(run+"\r");
                return answer(true,Json::object().set("id",Json::num(id)).dump());
            }
            if(tool=="notify"){
                std::wstring text=wide(args["text"].text());
                if(text.empty())return answer(false,"text is empty.");
                double t=now();
                toast={text,t,t+std::clamp(args["seconds"].number(5),1.,30.)};
                sound.play(Sound::Paste,t);
                refresh=true;
                return answer(true,"Shown.");
            }
            if(tool=="youtube"){
                // Corner and size can change alone, without a new video.
                std::string corner=args["corner"].text();
                if(!corner.empty()){
                    const char* corners[]{"top-left","top-right","bottom-left","bottom-right"};
                    int c=-1;
                    for(int k=0;k<4;k++)if(corner==corners[k])c=k;
                    if(c<0)return answer(false,"corner must be top-left, top-right, bottom-left or bottom-right.");
                    set(Settings::PipCorner,c);
                }
                if(args.has("size")){
                    int key=player.shorts||args["shorts"].flag()?Settings::ShortsSize:Settings::PipSize;
                    set(key,std::clamp(int(args["size"].number(34)),10,Settings::limits[key]));
                }
                if((!corner.empty()||args.has("size")) && !args.has("url") && !args.has("shorts") && !args.has("close")){
                    resizePending=true;
                    return answer(true,player.open?"Moved.":"Saved for the next time the player opens.");
                }
                if(args["close"].flag()){
                    if(player.open)player.hide();
                    return answer(true,"Closed.");
                }
                std::wstring link=wide(args["url"].text());
                if(!link.empty() && link.find(L"youtu")==std::wstring::npos && link.size()!=11)
                    return answer(false,"url is not a YouTube link.");
                bool feed=args["shorts"].flag() || !Player::shortId(link).empty();
                only(0);
                player.show(hwnd,link,feed);
                refresh=resizePending=true;
                return answer(true,feed?"Playing Shorts. The feed moves to the next Short by itself.":link.empty()?"Opened. The player asks for a link.":"Playing.");
            }
            if(tool=="music"){
                std::string act=args["action"].text("status");
                if(!listening)return answer(false,"Music is off in test modes.");
                if(act=="sync_on"||act=="sync_off"){
                    set(Settings::BeatSync,act=="sync_on");
                    return answer(true,act=="sync_on"?"Beat sync on.":"Beat sync off.");
                }
                std::pair<const char*,Music::Command> acts[]{{"toggle",Music::Toggle},{"play",Music::Play},{"pause",Music::Pause},
                    {"next",Music::Next},{"skip",Music::Next},{"previous",Music::Previous},{"prev",Music::Previous}};
                bool sent=false;
                for(auto& [name,c]:acts)if(act==name){music.send(c);sent=true;}
                if(!sent && act!="status")return answer(false,"Unknown action "+act+". Use status, toggle, play, pause, next, previous, sync_on or sync_off.");
                // Let the app report the change before answering.
                if(sent)pumpUntil([]{return false;},.9);
                auto m=music.snapshot();
                if(!m.available)return answer(sent?false:true,"No music app is playing. Open Spotify and start a song.");
                double pos=std::min(m.duration,m.position+(m.playing?now()-m.stamp:0));
                std::string out=std::format("{} {}{}{}",m.playing?"Playing":"Paused",utf8(m.title),
                    m.artist.empty()?"":" - "+utf8(m.artist),
                    m.duration>1?utf8(L"  ["+clockText(pos)+L" / "+clockText(m.duration)+L"]"):"");
                out+=prefs.values[Settings::BeatSync]?"\nBeat sync on.":"\nBeat sync off.";
                return answer(true,out);
            }
            if(tool=="notes_show"){
                bool want=!args["close"].flag();
                if(want && args.has("pad")){
                    auto name=Notes::find(wide(args["pad"].text()));
                    if(name.empty())return answer(false,"There is no pad named "+args["pad"].text()+". notes_pads lists them.");
                    Notes::select(name);notes.reload();
                }
                if(want!=notes.open)notePad();
                if(want && args.has("mode"))notes.setMode(args["mode"].text()=="view");
                return answer(true,want?"The notes pad is open.":"The notes pad is closed.");
            }
            if(tool=="youtube_signin"){
                signIn();
                return answer(true,"The browser pane shows the Google sign-in for YouTube. The user signs in there; the player and Shorts then use that account.");
            }
            if(tool=="notes_pads"){
                std::string action=args["action"].text("list");
                std::wstring name=wide(args["name"].text()),problem;
                if(action=="create")problem=Notes::create(name);
                else if(action=="rename")problem=Notes::rename(name.empty()?Notes::current():name,wide(args["to"].text()));
                else if(action=="delete")problem=Notes::remove(name);
                else if(action=="switch"){
                    auto found=Notes::find(name);
                    if(found.empty())problem=L"There is no pad named "+name+L".";
                    else Notes::select(found);
                }
                else if(action!="list")return answer(false,"action is list, create, rename, delete or switch.");
                if(!problem.empty())return answer(false,utf8(problem));
                notes.reload();
                std::string out="Pads (* is open in the notes pane):";
                auto open=Notes::current();
                for(auto& p:Notes::pads())out+="\n"+std::string(p==open?"* ":"  ")+utf8(p);
                return answer(true,out);
            }
            // notes_read and notes_write use the open pad unless pad names another.
            std::wstring padName;
            if(tool=="notes_read"||tool=="notes_write"){
                padName=args.has("pad")?Notes::find(wide(args["pad"].text())):Notes::current();
                if(padName.empty() && tool=="notes_read")return answer(false,"There is no pad named "+args["pad"].text()+". notes_pads lists them.");
                if(padName.empty()){
                    padName=Notes::clean(wide(args["pad"].text()));
                    if(padName.empty())return answer(false,"Give the pad a name made of letters or digits.");
                }
            }
            if(tool=="notes_read")return answer(true,Notes::load(padName));
            if(tool=="notes_write"){
                std::string text=args["text"].text();
                if(args["append"].flag()){
                    std::string old=Notes::load(padName);
                    if(!old.empty() && old.back()!='\n')old+="\n";
                    text=old+text;
                }
                if(!Notes::save(text,padName))return answer(false,"The notes could not be saved.");
                Notes::writeList();
                notes.reload();
                return answer(true,std::format("Saved {} bytes to the pad {} ({}).",text.size(),utf8(padName),utf8(Notes::file(padName).wstring())));
            }
            if(tool.starts_with("browser_")){
                // Agent actions must not take the keyboard from the user.
                struct Keep{HWND had,main;~Keep(){if(had==main && GetFocus()!=main)SetFocus(main);}} keep{GetFocus(),hwnd};
                if(tool=="browser_close"){if(browser.open)browser.hide();return answer(true,"Closed.");}
                std::wstring to=wide(args["url"].text());
                bool fresh=!browser.open;
                if(tool=="browser_navigate" && to.empty())return answer(false,"url is empty.");
                int before=browser.starts;
                if(!ensureBrowser(tool=="browser_open"||tool=="browser_navigate"?to:std::wstring{}))
                    return answer(false,"The browser pane could not start.");
                if(tool=="browser_open"||tool=="browser_navigate"){
                    if(!fresh && !to.empty())browser.view->Navigate(Browser::address(to).c_str());
                    settle(before,30,fresh||!to.empty());
                    return answer(true,pageInfo());
                }
                if(fresh)settle(before,30,true);
                before=browser.starts;
                if(tool=="browser_back"){browser.view->GoBack();settle(before);return answer(true,pageInfo());}
                if(tool=="browser_read"){
                    double limit=std::clamp(args["max_chars"].number(20000),500.,200000.);
                    auto [ok,out]=evaluate(std::format(R"js((()=>{{
const sel={},max={};
const root=sel?document.querySelector(sel):document.body;
if(!root)return 'No element matches '+sel+'.';
const seen=new Set(),items=[];
for(const e of root.querySelectorAll('a[href],button,input,textarea,select,[role=button],[role=link],[role=tab],[contenteditable=true]')){{
  if(items.length>=80)break;
  const r=e.getBoundingClientRect();if(!r.width||!r.height)continue;
  const label=(e.innerText||e.value||e.getAttribute('aria-label')||e.placeholder||e.name||'').trim().replace(/\s+/g,' ').slice(0,80);
  const tag=e.tagName.toLowerCase(),kind=tag==='input'?'input['+(e.type||'text')+']':tag;
  const id=e.id?'#'+CSS.escape(e.id):e.name?tag+'[name="'+e.name+'"]':'';
  const line=kind+(id?' '+id:'')+(label?' "'+label+'"':'');
  if(!seen.has(line)){{seen.add(line);items.push(line);}}
}}
const text=(root.innerText||'').replace(/\n{{3,}}/g,'\n\n');
return document.title+'\n'+location.href+'\n\n'+text.slice(0,max)+(text.length>max?'\n[cut at '+max+' characters]':'')+'\n\nInteractive elements:\n'+items.join('\n');
}})())js",Json::str(args["selector"].text()).dump(),int(limit)));
                    return answer(ok,out);
                }
                if(tool=="browser_click"){
                    std::string sel=args["selector"].text(),txt=args["text"].text();
                    if(sel.empty() && txt.empty())return answer(false,"Give selector or text.");
                    auto [ok,out]=evaluate(std::format(R"js((()=>{{
const sel={},want={}.trim().toLowerCase();
const name=e=>(e.innerText||e.value||e.getAttribute('aria-label')||e.title||'').trim().replace(/\s+/g,' ');
let el=null;
if(sel)el=document.querySelector(sel);
else{{
  const all=[...document.querySelectorAll('a,button,input[type=submit],input[type=button],input[type=checkbox],input[type=radio],[role=button],[role=link],[role=tab],[role=menuitem],[role=option],summary,label')]
    .filter(e=>{{const r=e.getBoundingClientRect();return r.width&&r.height;}});
  el=all.find(e=>name(e).toLowerCase()===want)||all.find(e=>name(e).toLowerCase().includes(want));
}}
if(!el)throw new Error('Nothing to click matches '+(sel||JSON.stringify(want))+'. Call browser_read to see the elements.');
el.scrollIntoView({{block:'center'}});
el.focus&&el.focus();
el.click();
return 'Clicked '+el.tagName.toLowerCase()+' "'+name(el).slice(0,100)+'"';
}})())js",Json::str(sel).dump(),Json::str(txt).dump()));
                    if(!ok)return answer(false,out);
                    settle(before);
                    return answer(true,out+"\n"+pageInfo());
                }
                if(tool=="browser_type"){
                    std::string sel=args["selector"].text();
                    auto [ok,out]=evaluate(std::format(R"js((()=>{{
const sel={};
const el=sel?document.querySelector(sel):document.activeElement;
if(!el||el===document.body)throw new Error(sel?'No element matches '+sel+'.':'Nothing has focus. Pass a selector.');
el.scrollIntoView({{block:'center'}});el.focus();
if({}&&'value' in el&&el.select)el.select();
return el.tagName.toLowerCase();
}})())js",Json::str(sel).dump(),args["clear"].flag(true)?"true":"false"));
                    if(!ok)return answer(false,out);
                    if(!devtools(L"Input.insertText",Json::object().set("text",args["text"])))return answer(false,"Typing failed.");
                    if(args["submit"].flag()){pressKey("Enter");settle(before);}
                    return answer(true,"Typed into "+out+".\n"+pageInfo());
                }
                if(tool=="browser_press"){
                    std::string key=args["key"].text();
                    if(!pressKey(key))return answer(false,"Unknown key "+key+". Use Enter, Tab, Escape, Backspace, Delete, Space, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home or End.");
                    settle(before,5);
                    return answer(true,"Pressed "+key+".\n"+pageInfo());
                }
                if(tool=="browser_eval"){
                    auto [ok,out]=evaluate(args["script"].text());
                    settle(before,5);
                    return answer(ok,out);
                }
                if(tool=="browser_screenshot"){
                    std::string shotJson;
                    if(!devtools(L"Page.captureScreenshot",Json::object().set("format",Json::str("jpeg")).set("quality",Json::num(70)),&shotJson))
                        return answer(false,"The screenshot failed.");
                    Json shot;
                    if(!Json::parse(shotJson,shot) || shot["data"].text().empty())return answer(false,"The screenshot failed.");
                    return Json::object().set("ok",Json::boolean(true)).set("text",Json::str(pageInfo()))
                        .set("image",shot["data"]).set("mime",Json::str("image/jpeg")).dump();
                }
                return answer(false,"Unknown tool "+tool+".");
            }
            int i=-1,id=int(args["id"].number(-1));
            for(int k=0;k<int(tabs.size());k++)if(tabs[k]->id==id)i=k;
            if(tool!="close_tab" && tool!="select_tab" && tool!="rename_tab" && tool!="send_text" && tool!="read_tab")
                return answer(false,"Unknown tool "+tool+".");
            if(i<0)return answer(false,std::format("No tab with id {}. Call list_tabs.",id));
            if(tool=="close_tab"){
                if(id==caller && !args["force"].flag())return answer(false,"That is your own tab. Pass force to close it.");
                if(!closeTab(i))PostQuitMessage(0);
                return answer(true,std::format("Closed tab {}.",id));
            }
            if(tool=="select_tab"){
                if(i!=active)select(i);
                return answer(true,std::format("Tab {} is active.",id));
            }
            if(tool=="rename_tab"){
                std::wstring name=wide(args["title"].text());
                if(name.empty())return answer(false,"title is empty.");
                tabs[i]->name=name;refresh=true;
                return answer(true,"Renamed.");
            }
            if(tool=="send_text"){
                std::string text,in=args["text"].text();
                for(size_t k=0;k<in.size();k++){
                    if(in[k]=='\r' && k+1<in.size() && in[k+1]=='\n')continue;
                    text+=in[k]=='\n'?'\r':in[k];
                }
                bool enter=args["enter"].flag();
                if(enter)text+='\r';
                if(i==active)input(text,enter?Submit:Tap);
                else tabs[i]->send(text);
                return answer(true,std::format("Sent {} bytes to tab {}.",text.size(),id));
            }
            return answer(true,screenText(i,int(args["lines"].number(0))));
        }catch(const std::exception& e){
            return answer(false,e.what());
        }
    }
    void drawToast(double t){
        if(t>=toast.until)return;
        float s=pad/20.f;
        std::vector<std::wstring> rows;
        size_t from=0;
        while(rows.size()<6){
            size_t nl=toast.text.find(L'\n',from);
            auto row=toast.text.substr(from,nl==std::wstring::npos?std::wstring::npos:nl-from);
            if(row.size()>90)row=row.substr(0,89)+L"…";
            rows.push_back(row);
            if(nl==std::wstring::npos)break;
            from=nl+1;
        }
        size_t longest=0;
        for(auto& r:rows)longest=std::max(longest,r.size());
        float w=std::min(float(width)-2*pad,(longest*7.4f+44)*s),h=(rows.size()*20+22)*s;
        float bx=width-w-14*s,by=head+12*s;
        float age=float(t-toast.start),left=float(toast.until-t);
        float alpha=std::min({1.f,age/.15f,left/.4f});
        float rise=(1-std::min(1.f,age/.2f))*8*s;
        by-=rise;
        brush->SetColor(ColorF(0x050314,.35f*alpha));
        dc->FillRoundedRectangle(RoundedRect(RectF(bx-2*s,by,bx+w+2*s,by+h+4*s),12*s,12*s),brush.Get());
        brush->SetColor(ColorF(0x584674,alpha));
        dc->FillRoundedRectangle(RoundedRect(RectF(bx,by,bx+w,by+h),10*s,10*s),brush.Get());
        brush->SetColor(ColorF(0x1d1733,alpha));
        dc->FillRoundedRectangle(RoundedRect(RectF(bx+1,by+1,bx+w-1,by+h-1),9*s,9*s),brush.Get());
        rect(bx+12*s,by+12*s,3*s,h-24*s,accents[scene],alpha);
        dc->PushAxisAlignedClip(RectF(bx,by,bx+w-10*s,by+h),D2D1_ANTIALIAS_MODE_ALIASED);
        for(size_t r=0;r<rows.size();r++)text(rows[r],bx+24*s,by+(11+r*20)*s,w,20*s,0xf7f3ff,4,alpha);
        dc->PopAxisAlignedClip();
    }
    // Returns false when the last tab closed.
    bool closeTab(int i){
        if(i<0 || i>=int(tabs.size()))return true;
        tabs.erase(tabs.begin()+i);
        unread.erase(unread.begin()+i);
        if(tabs.empty())return false;
        if(i<active)--active;
        if(i<=active)select(std::min(active,int(tabs.size())-1));
        refresh=true;
        return true;
    }
    bool key(WPARAM k){
        bool ctrl=pressed(VK_CONTROL),shift=pressed(VK_SHIFT);
        if(k==Controls::SettingsKey || (ctrl && k==VK_OEM_COMMA)){
            panel.open=!panel.open;panel.drag=-1;refresh=true;return true;
        }
        if(panel.open && !ctrl && panelKey(k))return true;
        if(ctrl && shift && k=='T'){newTab();return true;}
        if(ctrl && shift && k=='W'){if(!closeTab(active))PostQuitMessage(0);return true;}
        if(ctrl && k==VK_TAB){
            int n=int(tabs.size());
            if(n>1)select((active+(shift?n-1:1))%n);
            return true;
        }
        if(ctrl && shift && k=='C'){copy();return true;}
        // Ctrl+C copies when text is selected, else it interrupts as usual.
        if(ctrl && !shift && k=='C' && anchor>=0){
            copy();
            double t=now();toast={L"Copied.",t,t+1.2};refresh=true;
            return true;
        }
        if(k==Controls::VideoKey || (ctrl && shift && k=='Y')){video();return true;}
        if(k==Controls::NotesKey){notePad();return true;}
        if(k==Controls::BrowserKey){webBrowser();return true;}
        if(ctrl && shift && k=='S'){shortsFeed();return true;}
        if(ctrl && shift && k=='B'){webBrowser();return true;}
        if(ctrl && shift && k=='N'){notePad();return true;}
        if(ctrl && shift && k=='P'){music.send(Music::Toggle);return true;}
        if(ctrl && pressed(VK_MENU) && player.open && (k==VK_UP||k==VK_DOWN)){resizeVideo(k==VK_UP?4:-4);return true;}
        if(ctrl && shift && k==VK_OEM_6){music.send(Music::Next);return true;}
        if(ctrl && shift && k==VK_OEM_4){music.send(Music::Previous);return true;}
        if(ctrl && shift && k=='M'){beatSync();return true;}
        if((ctrl && k=='V')||(shift && k==VK_INSERT)){paste();return true;}
        if(ctrl && (k==VK_OEM_PLUS||k==VK_OEM_MINUS||k=='0')){
            points=k=='0'?18:std::clamp(points+(k==VK_OEM_PLUS?2:-2),10,40);
            resizePending=true;return true;
        }
        if(k==VK_F6){intensity=(intensity+1)%3;fx=refresh=true;remember();return true;}
        if(k==VK_F7){scene=(scene+1)%3;fx=refresh=true;remember();return true;}
        if(k==VK_F8){fx=!fx;resetFX();refresh=true;remember();return true;}
        if(k==VK_F10){sound.toggle();refresh=true;remember();return true;}
        if(k==VK_F9){demo=!demo;refresh=true;sample=now();frames=0;return true;}
        if(shift && (k==VK_PRIOR||k==VK_NEXT)){wheel((k==VK_PRIOR?-1:1)*grid().Y);return true;}
        int mod=1+shift+2*pressed(VK_MENU)+4*ctrl;
        char suffix=0;
        switch(k){
            case VK_UP:suffix='A';break;
            case VK_DOWN:suffix='B';break;
            case VK_LEFT:suffix='D';break;
            case VK_RIGHT:suffix='C';break;
            case VK_HOME:suffix='H';break;
            case VK_END:suffix='F';break;
            case VK_TAB:if(shift){input("\033[Z");return true;}break;
            case VK_BACK:input(ctrl?"\x17":"\x7f",Erase);return true;
            case VK_ESCAPE:input("\033");return true;
            case VK_RETURN:input(shift?"\033\r":"\r",Submit);return true;
        }
        if(suffix){
            std::string seq=mod==1?(shell().mode(GHOSTTY_MODE_CURSOR_KEYS)?"\033O":"\033["):std::format("\033[1;{}",mod);
            input(seq+suffix);return true;
        }
        if(k>=VK_F1 && k<=VK_F4){input(std::string("\033O")+char('P'+k-VK_F1));return true;}
        int code=k==VK_INSERT?2:k==VK_DELETE?3:k==VK_PRIOR?5:k==VK_NEXT?6:0;
        if(k>=VK_F5 && k<=VK_F12){
            int fn[]={15,17,18,19,20,21,23,24}; code=fn[k-VK_F5];
        }
        if(code){input(std::format("\033[{}{}~",code,mod==1?"":std::format(";{}",mod)),k==VK_DELETE?Erase:Tap);return true;}
        return false;
    }
    static LRESULT CALLBACK proc(HWND w,UINT msg,WPARAM k,LPARAM l){
        auto a=(App*)GetWindowLongPtr(w,GWLP_USERDATA);
        if(a)switch(msg){
            case WM_CLOSE:PostQuitMessage(0);return 0;
            case WM_PAINT:ValidateRect(w,nullptr);a->refresh=true;return 0;
            case WM_ERASEBKGND:return 1;
            case WM_SIZE:if(k!=SIZE_MINIMIZED)a->resizePending=true;return 0;
            case WM_DPICHANGED:{
                auto r=(RECT*)l;
                SetWindowPos(w,nullptr,r->left,r->top,r->right-r->left,r->bottom-r->top,SWP_NOZORDER);
                a->resizePending=true;return 0;
            }
            case WM_GETMINMAXINFO:((MINMAXINFO*)l)->ptMinTrackSize={400,220};return 0;
            case WM_MOUSEWHEEL:{
                // Wheel over the grip strip resizes the video.
                POINT pt{short(LOWORD(l)),short(HIWORD(l))};ScreenToClient(w,&pt);
                if(a->gripHit(pt.x,pt.y)){
                    a->resizeVideo(GET_WHEEL_DELTA_WPARAM(k)>0?3:-3);return 0;
                }
                a->wheel(GET_WHEEL_DELTA_WPARAM(k)>0?-3:3);return 0;
            }
            case WM_SETCURSOR:
                if(LOWORD(l)==HTCLIENT){
                    POINT pt;GetCursorPos(&pt);ScreenToClient(w,&pt);
                    int inPanel=a->panel.open?a->panel.hit(float(pt.x),float(pt.y)):Panel::Outside;
                    int g=a->gripHit(pt.x,pt.y);
                    if(g==GripMove||a->drag.kind==GripMove){SetCursor(LoadCursor(nullptr,IDC_SIZEALL));return TRUE;}
                    if(g==GripResize||a->drag.kind==GripResize){
                        auto& b=a->player.corner;
                        bool side=pt.x<b.left||pt.x>b.right,end=pt.y<b.top-a->grip()||pt.y>b.bottom;
                        bool left=a->prefs.values[Settings::PipCorner]%2==0,top=a->prefs.values[Settings::PipCorner]<2;
                        auto edge=side&&!end?IDC_SIZEWE:end&&!side?IDC_SIZENS:left==top?IDC_SIZENWSE:IDC_SIZENESW;
                        SetCursor(LoadCursor(nullptr,edge));return TRUE;
                    }
                    auto shape=g==GripClose||g==GripWrap||a->controls.hit(pt.x,pt.y)||a->controls.hitTab(pt.x,pt.y).kind||a->miniHit(pt.x,pt.y)||inPanel>=0?IDC_HAND:
                        inPanel==Panel::Empty||pt.y>=a->height-a->foot||pt.y<a->head?IDC_ARROW:IDC_IBEAM;
                    SetCursor(LoadCursor(nullptr,shape));return TRUE;
                }
                break;
            case WM_LBUTTONDOWN:{
                SetFocus(w);
                if(a->miniClick(short(LOWORD(l)),short(HIWORD(l))))return 0;
                if(a->gripHit(short(LOWORD(l)),short(HIWORD(l)))){a->gripDown(short(LOWORD(l)),short(HIWORD(l)));return 0;}
                auto tab=a->controls.hitTab(short(LOWORD(l)),short(HIWORD(l)));
                if(tab.kind==Controls::TabSelect){if(tab.index!=a->active)a->select(tab.index);a->panel.open=false;return 0;}
                if(tab.kind==Controls::TabClose){if(!a->closeTab(tab.index))PostQuitMessage(0);return 0;}
                if(tab.kind==Controls::TabNew){a->newTab();return 0;}
            }
                if(int button=a->controls.hit(LOWORD(l),HIWORD(l))){a->key(button);return 0;}
                if(a->panel.open && a->panelClick(short(LOWORD(l)),short(HIWORD(l))))return 0;
                if(short(HIWORD(l))>=a->height-a->foot||short(HIWORD(l))<a->head)return 0;
                SetCapture(w);a->anchor=a->end=a->index(l);a->refresh=true;return 0;
            case WM_MOUSEMOVE:
                if(!a->fx||a->panel.open)a->refresh=true;
                if(a->drag.kind){a->gripMove(short(LOWORD(l)),short(HIWORD(l)));return 0;}
                if(a->player.framed())a->refresh=true;
                if(a->panel.drag>=0){a->set(a->panel.drag,a->panel.value(short(LOWORD(l)),a->panel.drag),false);return 0;}
                if(GetCapture()==w){a->end=a->index(l);a->refresh=true;}return 0;
            case WM_LBUTTONUP:
                if(a->drag.kind){a->gripUp(short(LOWORD(l)),short(HIWORD(l)));return 0;}
                if(a->panel.drag>=0){a->prefs.save(a->panel.drag);a->panel.drag=-1;ReleaseCapture();a->refresh=true;return 0;}
                ReleaseCapture();if(a->anchor==a->end)a->anchor=-1;a->refresh=true;return 0;
            case WM_MBUTTONDOWN:{
                auto tab=a->controls.hitTab(short(LOWORD(l)),short(HIWORD(l)));
                if(tab.kind==Controls::TabSelect && !a->closeTab(tab.index))PostQuitMessage(0);
                return 0;
            }
            case WM_RBUTTONDOWN:if(a->anchor>=0)a->copy();else a->paste();return 0;
            case WM_CHAR:{
                static wchar_t hi=0;
                if(IS_HIGH_SURROGATE(k)){hi=wchar_t(k);return 0;}
                std::wstring str;
                if(hi && IS_LOW_SURROGATE(k))str+=hi;
                hi=0; str+=wchar_t(k);
                a->input(utf8(str));return 0;
            }
        }
        return DefWindowProcW(w,msg,k,l);
    }

    GhosttyTerminalScrollbar bar{};
    void layout(){
        atlas.Reset();
        resize(hwnd,points);
        placePlayer();
        for(auto& tab:tabs){
            check(ResizePseudoConsole(tab->console,grid()));
            vt(ghostty_terminal_resize(tab->term,grid().X,grid().Y,cw,ch));
        }
        // The grid may have changed size, so the next frame repaints in full.
        resizePending=false; refresh=rebuild=switching=true;
        hz=refreshRate(hwnd);
        anchor=-1;x=-1;scroll=0;
    }
    void paint(double t,bool full,bool save){
        double dt=std::clamp(t-last,0.0001,0.04);
        if(t-last>.15){frames=0;sample=t;fps=0;}
        if(t-sample>=.5){fps=frames/(t-sample);sample=t;frames=0;hz=refreshRate(hwnd);}
        ++frames;last=t;
        if(!totalFrames++) firstFrame=t;
        if(rebuild){
            GhosttyTerminalScrollbar next{};
            ghostty_terminal_get(shell().term,GHOSTTY_TERMINAL_DATA_SCROLLBAR,&next);
            auto diff=int64_t(next.offset)-int64_t(bar.offset);
            // ConPTY can reset the history offset as part of a screen clear.
            bool resetHistory=next.total<bar.total && next.offset==0 && !manualScroll;
            bool moving=fx && !full && !resetHistory && diff && std::abs(diff)<=6;
            if(moving)travel=scroll=float(diff*ch);
            else if(full||diff)scroll=0;
            bool emit=(fx||sound.enabled) && !full && !manualScroll && (diff>=0 || resetHistory) && bar.offset+bar.len>=bar.total;
            if(resetHistory)resetFX();
            int shift=diff>0 && diff<grid().Y?int(diff):0;
            if(!emit)resetFX();
            else shiftFX(shift);
            bar=next;
            std::vector<Delta> pending;
            update(shell(),full,moving,shift,[&](int col,int row,bool removed,const std::wstring& glyph,Ink ink){
                if(!emit)return;
                pending.push_back({col,row,removed,glyph,ink});
            });
            if(cursor.password_input)resetFX();
            else transition(pending,t,fx);
            manualScroll=false;
            rebuild=false;
        }
        if(!fx)scroll=0;
        dc->BeginDraw();
        dc->Clear(ColorF(background));
        float bottom=float(pad+grid().Y*ch);
        float phase=float(t-started);
        unsigned accent=accents[scene];
        if(listening){
            bool sync=fx && prefs.values[Settings::BeatSync];
            double lastSfx=*std::max_element(std::begin(sound.last),std::end(sound.last));
            for(double b:music.takeBeats()){
                // Our own typing sounds also reach the speakers. Ignore those.
                if(sync && b-lastSfx>.12)beatAt=b;
            }
            {std::lock_guard g(music.lock);musicLevel=sync?music.level:0;}
            beat=sync?float(std::exp(-(t-beatAt)*7)):0;
            if(beat<.01f)beat=0;
        }
        shake(t,fx);
        dc->PushAxisAlignedClip(RectF(0,float(head),width,height-foot),D2D1_ANTIALIAS_MODE_ALIASED);
        dc->SetTransform(camera);
        dc->PushAxisAlignedClip(RectF(0,pad,width,bottom),D2D1_ANTIALIAS_MODE_ALIASED);
        auto layer=[&](ID2D1Bitmap* bmp,float offset,float opacity){
            dc->DrawBitmap(bmp,RectF(0,offset,width,height+offset),opacity,D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
        };
        if(scroll!=0){
            layer(previous.Get(),scroll-travel,1);
            if(scroll>0)rect(0,pad,width,scroll,background,.45f);
            else rect(0,bottom+scroll,width,-scroll,background,.45f);
        }
        dc->PushAxisAlignedClip(RectF(0,pad+scroll,width,bottom+scroll),D2D1_ANTIALIAS_MODE_ALIASED);
        layer(page.Get(),scroll,1);
        if(fx)textGlow(scroll);
        // Short exposure along the direction of travel, limited to two pixels.
        if(std::abs(scroll)>2){
            float blur=std::clamp(scroll*.08f,-2.f,2.f);
            layer(page.Get(),scroll+blur,.15f);
            layer(page.Get(),scroll+blur*.5f,.2f);
        }
        dc->PopAxisAlignedClip();
        if(fx)maskLetters(t,scroll);
        dc->PopAxisAlignedClip();
        // The page scrolls inside the grid. Let light and motion use the
        // surrounding padding, right up to the tab strip and footer.
        dc->PushAxisAlignedClip(RectF(0,0,width,height-foot-head),D2D1_ANTIALIAS_MODE_ALIASED);
        if(fx){
            animate(t,scroll,float(dt),phase);
            neon(t,scroll);
            letters(t,scroll);
        }
        if(anchor>=0){
            for(int i=std::min(anchor,end);i<=std::max(anchor,end);i++)
                rect(pad+(i%grid().X)*cw,pad+i/grid().X*ch,cw,ch,0x699eff,.38f);
        }
        float tx=float(pad+cursor.viewport_x*cw),ty=float(pad+cursor.viewport_y*ch);
        if(demo){
            tx=width*(.5f+.37f*float(sin(t*3.8)));
            ty=height*(.54f+.22f*float(sin(t*5.7)));
        }
        bool cursorMoving=false;
        if(demo || (cursor.visible && cursor.viewport_has_value)){
            if(!fx||x<0||!fading.empty()||std::hypot(x-tx,y-ty)>width*.55f){x=tx;y=ty;}
            float ox=x,oy=y;
            float a=1-std::exp(-float(dt)*72);
            x+=(tx-x)*a;y+=(ty-y)*a;
            if(std::hypot(tx-x,ty-y)<.2f){x=tx;y=ty;}
            else cursorMoving=true;
            float dx=(ox-x)*float(.018/dt),dy=(oy-y)*float(.018/dt);
            float cap=std::max(1.f,std::hypot(dx,dy)/(cw*9));
            dx/=cap;dy/=cap;
            float w=demo?cw:std::max(2,cw/4);
            if(fx){
                float speed=std::min(1.f,std::hypot(dx,dy)/cw);
                float cx=x+w*.5f,cy=y+scroll+ch*.5f;
                for(int i=12;i>0 && speed>.03f;i--){
                    float f=i/12.f;
                    bloom(cx+dx*f,cy+dy*f,cw*.74f,ch*(.76f-.48f*f),speed*.21f*(1-f),i>6);
                }
                bloom(cx,cy,ch*.94f,ch*1.16f,.19f+.085f*energy+.045f*std::sin(phase*4));
            }
            rect(x,y+scroll,w,ch,accent);
        }else x=-1;
        dc->PopAxisAlignedClip();
        dc->SetTransform(Matrix3x2F::Identity());
        dc->PopAxisAlignedClip();
        if(bar.total>bar.len && bar.offset+bar.len<bar.total){
            rect(shiftX?width-6.f:width-dock-6.f,head+pad+(bottom-pad)*bar.offset/bar.total,3,
                 std::max(8.f,(bottom-pad)*bar.len/bar.total),accent,.65f);
        }
        std::vector<std::wstring> labels;
        for(auto& tab:tabs)labels.push_back(tab->name);
        controls.drawTabs(*this,hwnd,labels,active,unread,miniWidth());
        drawMini(t);
        player.visible(!panel.open);
        browser.visible(!panel.open);
        notes.visible(!panel.open);
        // Neon frame around a docked pane, scaled by the Glow setting.
        auto frame=[&](RECT b,float extra){
            float s=pad/20.f,glow=prefs.factor(Settings::Glow),top=b.top-extra;
            for(int i=3;i>0 && fx;i--){
                brush->SetColor(ColorF(accent,.09f*glow*(4-i)));
                float o=i*3*s;
                dc->DrawRoundedRectangle(RoundedRect(RectF(b.left-o,top-o,b.right+o,b.bottom+o),8*s+o,8*s+o),brush.Get(),3*s);
            }
            brush->SetColor(ColorF(accent,.9f));
            dc->DrawRoundedRectangle(RoundedRect(RectF(b.left-1.5f*s,top-1.5f*s,b.right+1.5f*s,b.bottom+1.5f*s),6*s,6*s),brush.Get(),1.5f*s);
        };
        snapStep(t);
        if(player.framed()){
            // Grip strip: drag dots in the middle, resize at the inner end, × at the outer end.
            auto& b=player.corner;
            float s=pad/20.f,top=b.top-grip();
            frame(b,grip());
            rect(float(b.left),top,float(b.right-b.left),grip()-1*s,0x19132f);
            POINT mouse;GetCursorPos(&mouse);ScreenToClient(hwnd,&mouse);
            int hot=drag.kind?drag.kind:gripHit(mouse.x,mouse.y);
            if(hot==GripResize){
                // Light the edge to show it can be dragged.
                brush->SetColor(ColorF(0xffffff,.85f));
                dc->DrawRoundedRectangle(RoundedRect(RectF(b.left-3*s,top-3*s,b.right+3*s,b.bottom+3*s),7*s,7*s),brush.Get(),2.2f*s);
            }
            float mid=(b.left+b.right)*.5f,cy=top+grip()*.5f;
            for(int i=-2;i<=2;i++)dot(mid+i*7*s,cy,1.6f*s,hot==GripMove?0xffffff:0x8f82ad,1);
            bool left=prefs.values[Settings::PipCorner]%2==0;
            float rx=left?b.right-14*s:b.left+14*s,d=left?1.f:-1.f;
            unsigned rc=hot==GripResize?accent:0x8f82ad;
            for(int i=0;i<3;i++){
                float k=(3+i*3.5f)*s;
                line(rx+d*(5*s-k),cy+5*s,rx+d*5*s,cy+5*s-k,rc,1,1.3f*s);
            }
            float cxx=left?b.left+12*s:b.right-12*s;
            unsigned cc=hot==GripClose?0xff5bad:0x8f82ad;
            line(cxx-4*s,cy-4*s,cxx+4*s,cy+4*s,cc,1,1.4f*s);
            line(cxx-4*s,cy+4*s,cxx+4*s,cy-4*s,cc,1,1.4f*s);
            // Wrap button: lines beside a box when on, full lines when floating.
            float wx=left?b.left+36*s:b.right-36*s;
            bool wrapOn=prefs.values[Settings::VideoWrap]!=0;
            unsigned wc=hot==GripWrap?0xffffff:wrapOn?accent:0x8f82ad;
            for(int i=-1;i<=1;i++){
                float ly=cy+i*3.5f*s;
                if(wrapOn)line(wx-6*s,ly,wx,ly,wc,1,1.3f*s);
                else line(wx-6*s,ly,wx+6*s,ly,wc,1,1.3f*s);
            }
            if(wrapOn)rect(wx+2*s,cy-4.5f*s,4.5f*s,9*s,wc,.9f);
        }
        if(notes.shown)frame(notes.bounds,0);
        if(browser.shown){
            auto& b=browser.bounds;
            float s=pad/20.f,top=b.top-strip();
            frame(b,strip());
            rect(float(b.left),top,float(b.right-b.left),strip(),0x19132f);
            float pulse=browser.loading?.5f+.5f*std::sin(float(t)*9):1;
            dot(b.left+12*s,top+strip()*.5f,3.5f*s,browser.loading?0xff5bad:0x52f6ec,pulse);
            text(L"AGENT",b.left+22*s,top,52*s,strip(),accent,4);
            std::wstring where=browser.title.empty()?browser.url:browser.title+L"  ·  "+browser.url;
            dc->PushAxisAlignedClip(RectF(b.left+70*s,top,b.right-8*s,top+strip()),D2D1_ANTIALIAS_MODE_ALIASED);
            text(where,b.left+70*s,top,float(b.right-b.left),strip(),0xb0a2cc,5);
            dc->PopAxisAlignedClip();
        }
        controls.draw(*this,hwnd,title,fx,demo,panel.open,fps,hz,float(dt),player.open,notes.open,browser.open);
        panel.draw(*this,hwnd,fx,hz);
        drawToast(t);
        if(intro)splash.draw(*this,t-firstFrame);
        check(dc->EndDraw());
        if(save)snapshot();
        if(smoke && !topFrame && cursor.visible && cursor.viewport_y==0 && cursor.viewport_x>3 && phase>.45f){
            snapshot("first-row.bmp");
            topFrame=true;
        }
        if(benchmark && !typingFrame && drawn[Tap]>=210){snapshot("typing.bmp");typingFrame=true;}
        if(benchmark && !streamFrame && phase>2.05f){snapshot("stream.bmp");streamFrame=true;}
        if(benchmark && fadeFrames==7 && !fading.empty())snapshot("clear.bmp");
        if(benchmark && drawn[Erase]==6)snapshot("delete.bmp");
        if(benchmark && drawn[Submit]==9)snapshot("enter.bmp");
        // VSync: one frame per display refresh, paced by frameWait in run().
        check(swap->Present(1,0));
        scroll*=std::exp(-float(dt)*35);
        bool settling=scroll!=0 && std::abs(scroll)<.2f;
        if(settling)scroll=0;
        refresh=fx||cursorMoving||demo||scroll!=0||settling||panel.drag>=0||t<toast.until||(intro && Splash::active(t-firstFrame))||browser.loading||(listening && music.snapshot().playing);
    }


    int run(HINSTANCE instance,std::wstring args){
        args.erase(args.find_last_not_of(L" \t\r\n")+1);
        smoke=args==L"--smoke";
        bool testCodex=args==L"--test-codex";
        bool testTabs=args==L"--test-tabs";
        benchmark=args==L"--benchmark" || args==L"--test-fx";
        intro=!smoke && !testCodex && !testTabs && !benchmark;
        wchar_t dir[MAX_PATH]{};
        GetSystemDirectoryW(dir,MAX_PATH);
        std::wstring system=dir;
        command=L"\""+system+L"\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoLogo";
        if(benchmark){
            demo=true;
            command+=L" -NoProfile -Command \"1..60 | ForEach-Object { Write-Host ('Render test  /  row ' + $_) -ForegroundColor Cyan }; $v=Read-Host; Write-Host ('INPUT_' + $v); foreach ($chunk in ('Streaming',' terminal',' output',' one',' token',' at',' a',' time')) { Write-Host -NoNewline -ForegroundColor Magenta $chunk; Start-Sleep -Milliseconds 70 }; Start-Sleep -Milliseconds 1450; Clear-Host; Write-Host READY; $key=[Console]::ReadKey($true); if($key.Key -eq 'Escape'){ $key=[Console]::ReadKey($true); if($key.Key -eq 'V'){Write-Host ALT_V_OK} } elseif($key.Key -eq 'V' -and ($key.Modifiers -band [ConsoleModifiers]::Alt)){Write-Host ALT_V_OK}; Start-Sleep 15\"";
        }
        if(args==L"--wsl"){command=L"\""+system+L"\\wsl.exe\"";title=L"WSL";}
        if(smoke)command+=L" -NoProfile";
        if(testTabs)command+=L" -NoProfile";
        if(!benchmark && !testCodex && !testTabs && args!=L"--wsl" && args!=L"--plain")command+=promptCommand;
        if(testCodex)command+=L" -Command \"Write-Host $env:TERM; codex.exe\"";
        WNDCLASSW wc{};
        wc.hInstance=instance; wc.lpfnWndProc=proc; wc.lpszClassName=L"ADHDWindow";
        wc.hCursor=LoadCursor(nullptr,IDC_IBEAM);
        win(RegisterClassW(&wc)!=0);
        hwnd=CreateWindowW(wc.lpszClassName,L"ADHD     /     Miami Vice",WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,CW_USEDEFAULT,1100,710,nullptr,nullptr,instance,nullptr);
        win(hwnd!=nullptr);
        BOOL dark=TRUE;DwmSetWindowAttribute(hwnd,20,&dark,sizeof(dark));
        COLORREF caption=RGB(25,19,47),ink=RGB(255,117,186);
        DwmSetWindowAttribute(hwnd,35,&caption,sizeof(caption));
        DwmSetWindowAttribute(hwnd,36,&ink,sizeof(ink));
        init(hwnd);
        prepare();
        bool test=benchmark||testCodex||smoke||testTabs;
        prefs.load(test);
        intensity=prefs.values[Settings::Level];
        scene=prefs.values[Settings::Scene];
        fx=prefs.values[Settings::Visual];
        sound.volume=prefs.values[Settings::Volume];
        sound.init(test);
        if(!prefs.values[Settings::Audio] && sound.enabled)sound.toggle();
        
        resize(hwnd,points);
        // A launcher may itself be noninteractive. Advertise this terminal
        // to its children without touching the parent or persistent settings.
        win(SetEnvironmentVariableW(L"TERM",L"xterm-256color"));
        win(SetEnvironmentVariableW(L"COLORTERM",L"truecolor"));
        // Agents started in any tab reach this window through this pipe.
        auto pipe=std::format(L"\\\\.\\pipe\\ADHD-{}",GetCurrentProcessId());
        win(SetEnvironmentVariableW(L"ADHD_PIPE",pipe.c_str()));
        control.start(pipe);
        {
            wchar_t self[MAX_PATH]{};
            GetModuleFileNameW(nullptr,self,MAX_PATH);
            win(SetEnvironmentVariableW(L"ADHD_EXE",self));
        }
        listening=!smoke && !benchmark && !testCodex && !testTabs;
        if(listening)music.start();
        newTab();
        switching=false;
        SetWindowLongPtr(hwnd,GWLP_USERDATA,(LONG_PTR)this);
        // Pane hotkeys work while a pane has the keyboard. Closing a pane
        // hands the keyboard back to the shell.
        auto hotkey=[this](UINT k){
            switch(k){
                case 'Y':video();break;
                case 'S':shortsFeed();break;
                case 'B':webBrowser();break;
                case 'N':notePad();break;
                case 'T':newTab();break;
                default:return false;
            }
            if(!player.open && !browser.open && !notes.open)SetFocus(hwnd);
            return true;
        };
        player.onHotkey=browser.onHotkey=notes.onHotkey=hotkey;
        player.onShorts=[this]{shortsFeed();SetFocus(hwnd);};
        // Sign in once in the browser pane; the player shares its profile.
        player.onSignIn=[this]{signIn();};
        player.onChange=[this]{refresh=true;if(!player.open && dock)resizePending=true;};
        browser.onChange=[this]{refresh=true;if(!browser.open && dock)resizePending=true;};
        notes.onChange=[this]{refresh=true;if(!notes.open && dock)resizePending=true;};
        browser.onError=notes.onError=player.onError;
        player.onError=[this](std::wstring text){double t=now();toast={std::move(text),t,t+6};refresh=true;};
        if(!smoke && !testCodex && !testTabs && args!=L"--test-fx")ShowWindow(hwnd,benchmark?SW_SHOWNOACTIVATE:SW_SHOW);
        HANDLE timer=CreateWaitableTimerExW(nullptr,nullptr,CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,TIMER_ALL_ACCESS);
        if(!timer)timer=CreateWaitableTimerW(nullptr,FALSE,nullptr);
        win(timer!=nullptr);
        started=sample=now();
        bool frameReady=false;
        int step=0;
        bool sent=false,found=false,up=false,down=false,scrolled=false;
        while(true){
            MSG m;
            while(PeekMessage(&m,nullptr,0,0,PM_REMOVE)){
                if(m.message==WM_QUIT)return 0;
                // Let the foreground CLI read its own image clipboard via Meta-v.
                if(m.hwnd==hwnd && m.message==WM_SYSKEYDOWN && m.wParam=='V' && (m.lParam&(1L<<29))
                   && !pressed(VK_CONTROL) && !pressed(VK_SHIFT)){
                    if(!(m.lParam&(1L<<30)))input("\033v",Paste);
                    continue;
                }
                if(m.hwnd==hwnd && m.message==WM_KEYDOWN && key(m.wParam)) continue;
                TranslateMessage(&m);
                DispatchMessage(&m);
            }
            for(int i=int(tabs.size())-1;i>=0;i--){
                if(WaitForSingleObject(tabs[i]->process,0)!=WAIT_OBJECT_0)continue;
                if(smoke||benchmark||testCodex||testTabs)return 3;
                if(!closeTab(i))return 0;
            }
            double t=now();
            if(smoke && !sent && t-started>.65){
                SetWindowPos(hwnd,nullptr,0,0,1000,620,SWP_NOMOVE|SWP_NOZORDER);
                input("Write-Host -ForegroundColor Cyan ('AD' + 'HD_OK'); claude.exe --version; codex.exe --version\r");
                sent=true;
            }
            if(benchmark)scene=std::min(2,int((t-started)/1.6));
            // Hidden tab test: two shells, switch back, close the first.
            if(testTabs){
                auto screen=[&]{std::wstring all;for(auto& c:lines)all+=c;return all;};
                auto has=[&](const wchar_t* mark){return screen().find(mark)!=std::wstring::npos;};
                double age=t-started;
                if(step==0 && age>1.2){input("echo ('TAB' + '_ONE')\r");++step;}
                else if(step==1 && age>2.4){newTab();++step;}
                else if(step==2 && age>3.6){input("echo ('TAB' + '_TWO')\r");++step;}
                else if(step==3 && age>4.8){
                    if(tabs.size()!=2||active!=1||!has(L"TAB_TWO")||has(L"TAB_ONE"))return 6;
                    select(0);++step;
                }else if(step==4 && age>5.4){
                    if(!has(L"TAB_ONE")||has(L"TAB_TWO"))return 7;
                    closeTab(0);++step;
                }else if(step==5 && age>6.0){
                    return tabs.size()==1 && active==0 && has(L"TAB_TWO") && !has(L"TAB_ONE")?0:8;
                }
            }
            if(benchmark && step<12 && t-started>.8+step*.08){
                constexpr int codes[]={'O','X',VK_BACK,'K',' ','M','I','A','M','I','!',VK_RETURN};
                PostMessage(hwnd,step==2||step==11?WM_KEYDOWN:WM_CHAR,codes[step],0);
                ++step;
            }
            if(benchmark && !sent && t-started>4.45){
                PostMessage(hwnd,WM_SYSKEYDOWN,'V',1L<<29);
                sent=true;
            }
            if(benchmark && !up && t-started>2.7){wheel(-3);up=true;}
            if(benchmark && !down && t-started>3.2){wheel(3);down=true;}
            for(int i=0;i<int(tabs.size());i++){
                if(!tabs[i]->pump())continue;
                if(i==active)rebuild=refresh=true;
                else if(!unread[i])unread[i]=refresh=true;
            }
            control.serve([&](const std::string& request){return handleRequest(request);});
            if(tabs.empty())return 0;
            bool full=resizePending||switching,visible=!IsIconic(hwnd);
            if(resizePending && visible)layout();
            bool save=(smoke||benchmark) && t-started>5;
            if(!frameReady && WaitForSingleObject(frameWait,0)==WAIT_OBJECT_0)frameReady=true;
            if((refresh||save||full) && frameReady && visible){
                paint(t,full,save);
                frameReady=false;
                switching=false;
                if(testCodex){
                    std::wstring screen;
                    for(auto& c:lines)screen+=c.empty()?L" ":c;
                    if(screen.find(L"TERM is set")!=std::wstring::npos)return 4;
                    if(t-started>5){
                        bool tui=screen.find(L"OpenAI Codex")!=std::wstring::npos ||
                                 screen.find(L"Skip until next version")!=std::wstring::npos ||
                                 screen.find(L"trust the contents")!=std::wstring::npos ||
                                 screen.find(L"Sign in with ChatGPT")!=std::wstring::npos;
                        return tui?0:5;
                    }
                }
                if((smoke||benchmark) && (save||rebuild||!found||!scrolled)){
                    std::wstring screen;
                    for(auto& c:lines)screen+=c;
                    found|=screen.find(benchmark?L"INPUT_OK":L"ADHD_OK")!=std::wstring::npos;
                    scrolled|=bar.offset+bar.len<bar.total;
                    if(save){
                        DEVMODE mode{}; mode.dmSize=sizeof(mode);
                        EnumDisplaySettingsW(nullptr,ENUM_CURRENT_SETTINGS,&mode);
                        std::ofstream("smoke.txt")<<utf8(screen)<<"\n"<<fps<<" fps "<<(software?"WARP":"GPU")
                            <<" primary "<<mode.dmDisplayFrequency<<" Hz, average "<<(totalFrames-1)/(t-firstFrame)<<" fps"
                            <<"\nFX draws (tap enter erase arrival departure) "<<drawn[Tap]<<" "<<drawn[Submit]<<" "
                            <<drawn[Erase]<<" "<<drawn[Arrive]<<" "<<drawn[Depart]<<" glyph draws (pop fly) "<<popped<<" "<<flown<<" clear frames "<<fadeFrames<<" shake "<<peak[0]<<" "<<peak[1]<<" particles "<<particlePeak<<" audio "<<sound.submitted<<" samples "<<sound.renderedSamples();
                        bool effects=(!sound.available()||sound.renderedSamples()>0)&&peak[0]>0&&peak[1]>0&&particlePeak>0&&fadeFrames>0&&fading.empty()&&screen.find(L"ALT_V_OK")!=std::wstring::npos&&popped&&flown&&drawn[Tap]&&drawn[Submit]&&drawn[Erase]&&drawn[Arrive]&&drawn[Depart];
                        return found && (!benchmark||(scrolled&&effects))?0:2;
                    }
                }
            }
            // Animating: sleep until the swap chain wants a frame, so the
            // render rate matches the display refresh. Tests also poll.
            std::vector<HANDLE> waits{control.event};
            for(auto& tab:tabs){waits.push_back(tab->process);waits.push_back(tab->ready);}
            DWORD base=DWORD(waits.size());
            bool anim=(refresh||resizePending)&&!IsIconic(hwnd);
            if(anim && !frameReady)waits.push_back(frameWait);
            else if(anim || smoke || benchmark){
                waits.push_back(timer);
                LARGE_INTEGER delay{};delay.QuadPart=-10000LL*(anim?1:10);
                SetWaitableTimer(timer,&delay,0,nullptr,nullptr,FALSE);
            }
            DWORD woke=MsgWaitForMultipleObjectsEx(DWORD(waits.size()),waits.data(),INFINITE,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
            if(waits.size()>base && waits[base]==frameWait && woke==WAIT_OBJECT_0+base)frameReady=true;
        }
    }
};

int WINAPI wWinMain(HINSTANCE h,HINSTANCE,LPWSTR args,int){
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(nullptr,COINIT_APARTMENTTHREADED);
    if(std::wstring_view(args).starts_with(L"--mcp"))return mcp::serve();
    if(std::wstring_view(args).starts_with(L"--music"))return mcp::music(args+7);
    try {App app;return app.run(h,args);}
    catch(const std::exception& e){
        if(std::wstring_view(args)==L"--smoke")std::ofstream("smoke.txt")<<e.what();
        else MessageBoxA(nullptr,e.what(),"ADHD",MB_ICONERROR);
        return 1;
    }
}




















