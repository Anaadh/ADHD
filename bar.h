#pragma once
#include <array>
#include <vector>
struct Controls {
    std::array<float,35> times{};
    int head=0;
    double elapsed=0,beatTime=0;
    // Settings comes first so it stays visible in narrow windows.
    static constexpr int SettingsKey=0x10000;
    static constexpr int VideoKey=0x10001,NotesKey=0x10002,BrowserKey=0x10003;
    // The panes come right after Settings so they stay visible in narrow windows.
    static constexpr int buttonCount=9;
    static constexpr int codes[buttonCount]={SettingsKey,NotesKey,VideoKey,BrowserKey,VK_F6,VK_F7,VK_F8,VK_F9,VK_F10};
    RECT buttons[buttonCount]{};
    // Tab strip across the top of the window. Its height is g.head.
    enum TabKind { TabNone, TabSelect, TabClose, TabNew };
    struct TabHit {int kind=TabNone,index=-1;};
    std::vector<RECT> tabRects,closeRects;
    RECT plusRect{};
    TabHit hitTab(int x,int y)const{
        for(int i=0;i<int(closeRects.size());i++)if(PtInRect(&closeRects[i],{x,y}))return {TabClose,i};
        for(int i=0;i<int(tabRects.size());i++)if(PtInRect(&tabRects[i],{x,y}))return {TabSelect,i};
        if(PtInRect(&plusRect,{x,y}))return {TabNew,-1};
        return {};
    }
    void drawTabs(Reactive& g,HWND hwnd,const std::vector<std::wstring>& names,int active,const std::vector<bool>& unread,float reserve=0){
        int count=int(names.size());
        float s=g.pad/20.f,top=0,h=float(g.head),w=float(g.width);
        unsigned accent=g.accents[g.scene];
        // Same color as the DWM caption so the strip reads as part of the title bar.
        g.rect(0,top,w,h,0x19132f);
        g.rect(0,top+h-1,w,1,0x37254f);
        POINT mouse;GetCursorPos(&mouse);ScreenToClient(hwnd,&mouse);
        auto hover=hitTab(mouse.x,mouse.y);
        tabRects.assign(count,{});
        closeRects.assign(count,{});
        plusRect={};
        float x=10*s,limit=w-46*s-reserve;
        float tw=std::clamp((limit-x)/std::max(1,count)-4*s,84*s,200*s);
        float y0=top+4*s,y1=top+h-4*s,cy=(y0+y1)*.5f;
        for(int i=0;i<count && x+tw<=limit;i++){
            bool on=i==active,lit=hover.index==i;
            g.brush->SetColor(ColorF(on?0x31244fu:lit?0x261d42u:0x1a1433u));
            g.dc->FillRoundedRectangle(RoundedRect(RectF(x,y0,x+tw,y1),7*s,7*s),g.brush.Get());
            if(on){
                g.bloom(x+tw*.5f,y1-1*s,tw*.55f,7*s,.55f);
                g.rect(x+9*s,y1-2*s,tw-18*s,2*s,accent);
            }
            g.dc->PushAxisAlignedClip(RectF(x+8*s,y0,x+tw-26*s,y1),D2D1_ANTIALIAS_MODE_ALIASED);
            g.text(std::format(L"{}",i+1),x+11*s,y0,20*s,y1-y0,on?accent:0x8f82ad,5);
            g.text(names[i],x+27*s,y0,tw,y1-y0,on?0xf5f0ff:0xb0a2cc,4);
            g.dc->PopAxisAlignedClip();
            float cx=x+tw-15*s;
            if(on||lit){
                bool hot=lit&&hover.kind==TabClose;
                if(hot)g.dot(cx,cy,9*s,0xff5bad,.25f);
                for(int d:{-1,1})g.line(cx-4*s,cy-d*4*s,cx+4*s,cy+d*4*s,hot?0xffffff:0xb0a2cc,1,1.4f*s);
                closeRects[i]={LONG(cx-10*s),LONG(y0),LONG(cx+10*s),LONG(y1)};
            }else if(i<int(unread.size()) && unread[i])g.dot(cx,cy,3*s,0x52f6ec,1);
            tabRects[i]={LONG(x),LONG(y0),LONG(x+tw),LONG(y1)};
            x+=tw+4*s;
        }
        bool hot=hover.kind==TabNew;
        g.brush->SetColor(ColorF(hot?0x31244fu:0x1a1433u));
        g.dc->FillRoundedRectangle(RoundedRect(RectF(x,y0,x+28*s,y1),7*s,7*s),g.brush.Get());
        float px=x+14*s;
        g.line(px-5*s,cy,px+5*s,cy,hot?0xffffff:0xb0a2cc,1,1.5f*s);
        g.line(px,cy-5*s,px,cy+5*s,hot?0xffffff:0xb0a2cc,1,1.5f*s);
        plusRect={LONG(x),LONG(y0),LONG(x+28*s),LONG(y1)};
    }
    int hit(int x,int y){
        for(int i=0;i<buttonCount;i++)if(PtInRect(&buttons[i],{x,y}))return codes[i];
        return 0;
    }
    void draw(Reactive& g,HWND hwnd,const std::wstring& title,bool fx,bool demo,bool panel,double fps,int hz,float dt,bool video=false,bool notes=false,bool browser=false){
        float s=g.pad/20.f,top=float(g.height-g.foot),w=float(g.width),h=float(g.foot);
        float mid=top+h*.5f;
        unsigned aqua=0x52f6ec,pink=0xff5bad;
        g.rect(0,top,w,h,0x19132f);
        g.rect(0,top,w,1,0x37254f);
        float icon=38*s;
        for(int i=-8;i<=8;i++){
            float r=std::sqrt(81.f-i*i)*1.95f*s;
            g.rect(icon-r,mid+i*2*s,r*2,(i<0?2:1.3f)*s,i<-3?0xffc47e:i<1?0xff827f:i<5?pink:0xc85ada);
        }
        g.line(icon-7*s,mid-5*s,icon-1*s,mid,0x241236,1,3*s);
        g.line(icon-1*s,mid,icon-7*s,mid+5*s,0x241236,1,3*s);
        g.line(icon+1*s,mid+5*s,icon+9*s,mid+5*s,0x241236,1,3*s);
        g.text(title,70*s,mid-22*s,160*s,22*s,0xf5f0ff,4);
        g.text(std::format(L"{} × {}",g.grid().X,g.grid().Y),70*s,mid,110*s,22*s,0xb0a2cc,5);
        
        float edge=w-12*s,x=176*s;
        POINT mouse;GetCursorPos(&mouse);ScreenToClient(hwnd,&mouse);
        int hover=hit(mouse.x,mouse.y);
        for(auto& r:buttons)r={};
        const wchar_t* labels[]={L"Settings",L"Notes",L"YouTube",L"Browser",g.levels[g.intensity],g.names[g.scene],
            fx?L"FX on":L"FX off",demo?L"Stop":L"Demo",g.sound.available()?(g.sound.enabled?L"SFX on":L"Muted"):L"No SFX"};
        const wchar_t* icons[]={L"\uf013",L"\uf249",L"\uf16a",L"\uf0ac",L"F6",L"F7",L"F8",L"F9",L"F10"};
        bool lit[]={panel,notes,video,browser,false,false,false,false,false};
        for(int i=0;i<buttonCount && x+103*s<edge;i++){
            unsigned tint=i%2?pink:aqua;
            auto b=RoundedRect(RectF(x,mid-16*s,x+96*s,mid+16*s),8*s,8*s);
            g.brush->SetColor(ColorF(hover==codes[i]||lit[i]?0x483462u:0x2b2045u));
            g.dc->FillRoundedRectangle(b,g.brush.Get());
            g.text(icons[i],x+11*s,mid-16*s,24*s,32*s,tint,5);
            g.text(labels[i],x+39*s,mid-16*s,57*s,32*s,0xece5ff,4);
            buttons[i]={LONG(x),LONG(mid-16*s),LONG(x+96*s),LONG(mid+16*s)};
            x+=104*s;
        }
        if(x+125*s<edge){
            g.text(fps>0?std::format(L"{:.0f} FPS",fps):std::format(L"{} Hz",hz),edge-108*s,mid-22*s,99*s,22*s,aqua,5);
            g.text(fps>0?std::format(L"{:.2f} ms",1000/fps):L"VSync",edge-108*s,mid,99*s,22*s,0xb0a2cc,5);
        }
        elapsed+=dt;
        if(elapsed>=.045){
            // One refresh interval sits low; a dropped frame reaches full height.
            times[head]=std::clamp((dt*hz-.85f)*.9f,.08f,1.f);
            head=(head+1)%int(times.size());
            elapsed=0;
        }
        if(x+235*s<edge){
            for(int i=0;i<int(times.size());i++){
                float v=times[(head+i)%times.size()];
                float hh=(3+v*24)*s;
                g.rect(edge-(226-i*3)*s,mid+9*s-hh,1.7f*s,hh,v>.6f?pink:aqua,.36f+.018f*i);
            }
        }
        if(fx){
            float p=float(beatTime+=dt);
            float center=w*(.5f+.46f*std::sin(p*.64f));
            for(int i=-36;i<=36;i++)g.rect(center+i*4*s,top,4*s,1,i<0?pink:aqua,.82f*std::exp(-i*i*.004f));
        }
    }
};


