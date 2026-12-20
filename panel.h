#pragma once
#include "reactive.h"

struct Panel {
    bool open=false;
    int focus=0,drag=-1;
    float x=0,y=0,s=1;
    static constexpr float W=368,H=479,left=26,right=W-26;
    // Slider rows match Settings ids 0..4.
    static constexpr int Sliders=5;
    enum { Close=Sliders, Reset, Preview, ShakeToggle, Outside=-2, Empty=-1 };
    // Pill switch beside the shake label, in panel units.
    static constexpr float toggleX=150,toggleY=84,toggleW=38,toggleH=20;
    void layout(const Reactive& g){
        s=std::min({g.pad/20.f,(g.width-12)/W,(g.height-12)/H});
        s=std::max(.01f,s);
        x=std::round(g.width-W*s-std::min(16*s,(g.width-W*s)*.5f));
        y=std::max(6.f,std::round(g.height-g.foot-H*s-10*s));
    }
    int hit(float px,float py)const{
        px=(px-x)/s; py=(py-y)/s;
        if(px<0||px>W||py<0||py>H)return Outside;
        if(px>=W-56 && py<56)return Close;
        if(py>H-62 && py<H-12)return px<145?Reset:px>W-151?Preview:Empty;
        if(px>=toggleX-6 && px<=toggleX+toggleW+6 && py>=toggleY-6 && py<=toggleY+toggleH+4)return ShakeToggle;
        if(px>=left-11 && px<=right+11)
            for(int i=0;i<Sliders;i++)if(std::abs(py-(118+i*65))<=17)return i;
        return Empty;
    }
    int value(float px,int i)const{
        return int(std::round(std::clamp(((px-x)/s-left)/(right-left),0.f,1.f)*Settings::limits[i]));
    }
    void draw(Reactive& g,HWND hwnd,bool fx,int hz){
        if(!open)return;
        layout(g);
        POINT mouse;GetCursorPos(&mouse);ScreenToClient(hwnd,&mouse);
        int hover=hit(float(mouse.x),float(mouse.y));
        const auto& prefs=g.prefs;
        constexpr unsigned white=0xf7f3ff, dim=0xb4a6d1, mint=0x53f7e8,pink=0xff72b9;
        const unsigned colors[]={pink,0xffb782,0xb69aff,mint,0xffe27a};
        const wchar_t* labels[]={L"Screen shake",L"Particle amount",L"Motion blur",L"SFX volume",L"Glow"};
        float dpi=g.pad/20.f;
        g.dc->SetTransform(Matrix3x2F::Scale(s/dpi,s/dpi)*Matrix3x2F::Translation(x,y));
        auto box=[&](float l,float top,float w,float h,float radius,unsigned c,float alpha=1){
            auto r=RoundedRect(RectF(l*dpi,top*dpi,(l+w)*dpi,(top+h)*dpi),radius*dpi,radius*dpi);
            g.brush->SetColor(ColorF(c,alpha));
            g.dc->FillRoundedRectangle(r,g.brush.Get());
        };
        auto label=[&](std::wstring_view str,float l,float top,unsigned c,int style=4){
            g.text(str,l*dpi,top*dpi,W*dpi,24*dpi,c,style);
        };
        for(int j=5;j>0;j--)box(-j*2,3-j*2,W+4*j,H+4*j,16+j*2,0x050314,.12f);
        box(0,0,W,H,16,0x584674);
        box(1,1,W-2,H-2,15,0x1d1733);
        box(24,22,4,17,2,pink);
        label(L"Effect settings",38,18,white);
        label(std::format(L"VSync  /  {} Hz",hz),W-166,18,mint,5);
        box(W-48,15,30,30,8,hover==Close?0x554172:0x30254b);
        for(int d:{-1,1})g.line((W-38)*dpi,(30+d*5)*dpi,(W-28)*dpi,(30-d*5)*dpi,white,1,1.5f*dpi);
        label(prefs.failed?L"Save failed  ·  check settings.ini":drag>=0?L"Release to save":!fx?L"Visual FX off  ·  F8 to enable":L"Changes save automatically",left,44,prefs.failed?pink:dim,5);
        bool shakeOn=prefs.values[Settings::ShakeOn];
        {
            bool on=shakeOn,lit=hover==ShakeToggle;
            box(toggleX,toggleY,toggleW,toggleH,toggleH*.5f,on?pink:lit?0x56476f:0x44385e);
            float kx=toggleX+(on?toggleW-toggleH*.5f:toggleH*.5f);
            g.dot(kx*dpi,(toggleY+toggleH*.5f)*dpi,7*dpi,white,1);
            label(on?L"On":L"Off",toggleX+toggleW+8,toggleY-2,on?white:dim,5);
        }
        for(int i=0;i<Sliders;i++){
            float cy=118+i*65;
            int v=prefs.values[i];
            float knob=left+(right-left)*v/Settings::limits[i];
            auto color=i==0&&!shakeOn?dim:colors[i];
            bool selected=i==drag || i==focus || i==hover;
            label(labels[i],left,cy-36,white);
            if(i==3 && (!g.sound.enabled||!v)) label(g.sound.available()?L"Muted":L"No audio",126,cy-36,dim,5);
            label(std::format(L"{:3}%",v),right-28,cy-36,color,5);
            box(left,cy-2.5f,right-left,5,2.5f,0x44385e);
            if(v)box(left,cy-2.5f,knob-left,5,2.5f,color);
            if(i!=Settings::Volume)box(W*.5f-1,cy-5,2,10,1,white,.47f);
            if(selected)g.dot(knob*dpi,cy*dpi,12*dpi,color,.19f);
            g.dot(knob*dpi,cy*dpi,7*dpi,color,1);
            g.dot(knob*dpi,cy*dpi,3.6f*dpi,white,1);
        }
        box(left,H-73,right-left,1,0,0x403554);
        box(left,H-56,112,36,8,hover==Reset?0x49365e:0x30254b);
        label(L"Reset defaults",left+12,H-50,white);
        box(W-148,H-56,122,36,8,hover==Preview?0x98fff7:mint);
        label(L"Preview  ↵",W-120,H-50,0x17122e);
        g.dc->SetTransform(Matrix3x2F::Identity());
    }
};
