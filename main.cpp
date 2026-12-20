#include "reactive.h"
#include "bar.h"
#include "panel.h"
#include "prompt.h"
#include "control.h"
#include "splash.h"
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
        int col=std::clamp((short(LOWORD(l))-pad)/cw,0,grid().X-1);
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
    void paste(){
        if(!OpenClipboard(hwnd))return;
        std::wstring data;
        if(auto mem=GetClipboardData(CF_UNICODETEXT)){
            if(auto p=(wchar_t*)GlobalLock(mem)){data=p; GlobalUnlock(mem);}
        }
        CloseClipboard();
        if(data.empty())return;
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
            case WM_MOUSEWHEEL:a->wheel(GET_WHEEL_DELTA_WPARAM(k)>0?-3:3);return 0;
            case WM_SETCURSOR:
                if(LOWORD(l)==HTCLIENT){
                    POINT pt;GetCursorPos(&pt);ScreenToClient(w,&pt);
                    int inPanel=a->panel.open?a->panel.hit(float(pt.x),float(pt.y)):Panel::Outside;
                    auto shape=a->controls.hit(pt.x,pt.y)||a->controls.hitTab(pt.x,pt.y).kind||inPanel>=0?IDC_HAND:
                        inPanel==Panel::Empty||pt.y>=a->height-a->foot||pt.y<a->head?IDC_ARROW:IDC_IBEAM;
                    SetCursor(LoadCursor(nullptr,shape));return TRUE;
                }
                break;
            case WM_LBUTTONDOWN:{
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
                if(a->panel.drag>=0){a->set(a->panel.drag,a->panel.value(short(LOWORD(l)),a->panel.drag),false);return 0;}
                if(GetCapture()==w){a->end=a->index(l);a->refresh=true;}return 0;
            case WM_LBUTTONUP:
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
        for(auto& tab:tabs){
            check(ResizePseudoConsole(tab->console,grid()));
            vt(ghostty_terminal_resize(tab->term,grid().X,grid().Y,cw,ch));
        }
        resizePending=false; refresh=rebuild=true;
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
            rect(width-6,head+pad+(bottom-pad)*bar.offset/bar.total,3,
                 std::max(8.f,(bottom-pad)*bar.len/bar.total),accent,.65f);
        }
        std::vector<std::wstring> labels;
        for(auto& tab:tabs)labels.push_back(tab->name);
        controls.drawTabs(*this,hwnd,labels,active,unread);
        controls.draw(*this,hwnd,title,fx,demo,panel.open,fps,hz,float(dt));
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
        refresh=fx||cursorMoving||demo||scroll!=0||settling||panel.drag>=0||t<toast.until||(intro && Splash::active(t-firstFrame));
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
        newTab();
        switching=false;
        SetWindowLongPtr(hwnd,GWLP_USERDATA,(LONG_PTR)this);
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
                if(m.message==WM_SYSKEYDOWN && m.wParam=='V' && (m.lParam&(1L<<29))
                   && !pressed(VK_CONTROL) && !pressed(VK_SHIFT)){
                    if(!(m.lParam&(1L<<30)))input("\033v",Paste);
                    continue;
                }
                if(m.message==WM_KEYDOWN && key(m.wParam)) continue;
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
    try {App app;return app.run(h,args);}
    catch(const std::exception& e){
        if(std::wstring_view(args)==L"--smoke")std::ofstream("smoke.txt")<<e.what();
        else MessageBoxA(nullptr,e.what(),"ADHD",MB_ICONERROR);
        return 1;
    }
}




















