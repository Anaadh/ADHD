#pragma once
#include <array>
struct Controls {
    std::array<float,35> times{};
    int head=0;
    double elapsed=0,beatTime=0;
    // Settings comes first so it stays visible in narrow windows.
    static constexpr int SettingsKey=0x10000;
    static constexpr int codes[6]={SettingsKey,VK_F6,VK_F7,VK_F8,VK_F9,VK_F10};
    RECT buttons[6]{};
    int hit(int x,int y){
        for(int i=0;i<6;i++)if(PtInRect(&buttons[i],{x,y}))return codes[i];
        return 0;
    }
    void draw(Reactive& g,HWND hwnd,const std::wstring& title,bool fx,bool demo,bool panel,double fps,int hz,float dt){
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
        const wchar_t* labels[]={L"Settings",g.levels[g.intensity],g.names[g.scene],fx?L"FX on":L"FX off",demo?L"Stop":L"Demo",g.sound.available()?(g.sound.enabled?L"SFX on":L"Muted"):L"No SFX"};
        for(int i=0;i<6 && x+103*s<edge;i++){
            unsigned tint=i%2?pink:aqua;
            auto b=RoundedRect(RectF(x,mid-16*s,x+96*s,mid+16*s),8*s,8*s);
            g.brush->SetColor(ColorF(hover==codes[i]||(i==0&&panel)?0x483462u:0x2b2045u));
            g.dc->FillRoundedRectangle(b,g.brush.Get());
            g.text(i?std::format(L"F{}",5+i):std::wstring(L"\uf013"),x+11*s,mid-16*s,24*s,32*s,tint,5);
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


