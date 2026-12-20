#pragma once
#include "graphics.h"
#include <random>
#include "settings.h"

// Paint translucent light over the cached terminal. Keep bright detail in
// the margins and the reserved status strip, away from the text baseline.
struct Ambient : Graphics {
    Settings prefs;
    struct Particle {float u,v,s,phase;};
    std::vector<Particle> stars;
    ComPtr<ID2D1RadialGradientBrush> halo;
    ComPtr<ID2D1RadialGradientBrush> light[3][2];
    int scene=0;
    const wchar_t* names[3]={L"Orbit",L"Rain",L"Signal"};
    unsigned accents[3]={0x38f4ef,0xff61b8,0xffae72};
    unsigned secondary[3]={0xff56b2,0x52e8ff,0xff509e};
    void prepare(){
        std::mt19937 gen(1337);
        auto rnd=[&]{return float(gen())/gen.max();};
        for(int i=0;i<300;i++)stars.push_back({rnd(),rnd(),rnd(),rnd()*6.283f});
        D2D1_GRADIENT_STOP stops[]={{0,ColorF(0xffffffu,1)},{.42f,ColorF(0xffffffu,.42f)},{1,ColorF(0xffffffu,0)}};
        ComPtr<ID2D1GradientStopCollection> stopsObj;
        check(dc->CreateGradientStopCollection(stops,3,&stopsObj));
        check(dc->CreateRadialGradientBrush(RadialGradientBrushProperties(Point2F(),Point2F(),1,1),
                                            stopsObj.Get(),&halo));
        for(int i=0;i<3;i++)for(int j=0;j<2;j++){
            unsigned c=j?secondary[i]:accents[i];
            D2D1_GRADIENT_STOP ramp[]={{0,ColorF(c,1)},{.22f,ColorF(c,.61f)},
                                        {.58f,ColorF(c,.14f)},{1,ColorF(c,0)}};
            ComPtr<ID2D1GradientStopCollection> palette;
            check(dc->CreateGradientStopCollection(ramp,4,&palette));
            check(dc->CreateRadialGradientBrush(RadialGradientBrushProperties(Point2F(),Point2F(),1,1),
                                                palette.Get(),&light[i][j]));
        }
    }
    void bloom(float x,float y,float rx,float ry,float alpha,bool alt=false){
        if(rx<=0||ry<=0||alpha<=0||!prefs.values[Settings::Glow])return;
        auto& l=light[scene][alt];
        l->SetCenter(Point2F(x,y));l->SetRadiusX(rx);l->SetRadiusY(ry);
        // The Glow setting scales every light.
        l->SetOpacity(std::min(1.f,alpha*prefs.factor(Settings::Glow)));
        dc->FillEllipse(Ellipse(Point2F(x,y),rx,ry),l.Get());
    }
    void dot(float px,float py,float r,unsigned color,float opacity){
        brush->SetColor(ColorF(color,opacity));
        dc->FillEllipse(Ellipse(Point2F(px,py),r,r),brush.Get());
    }
    void glow(float px,float py,float r,float opacity){
        halo->SetCenter(Point2F(px,py));
        halo->SetRadiusX(r);halo->SetRadiusY(r);
        halo->SetOpacity(opacity);
        dc->FillEllipse(Ellipse(Point2F(px,py),r,r),halo.Get());
    }
    void line(float x1,float y1,float x2,float y2,unsigned c,float alpha,float thick=1){
        brush->SetColor(ColorF(c,alpha));
        dc->DrawLine(Point2F(x1,y1),Point2F(x2,y2),brush.Get(),thick);
    }
    void atmosphere(float t,float energy){
        auto c=accents[scene],b=secondary[scene];
        float w=float(width),h=float(height-foot-head);
        dc->PushAxisAlignedClip(RectF(0,0,w,h),D2D1_ANTIALIAS_MODE_ALIASED);
        bloom(w*(.2f+.12f*std::sin(t*.33f)),h,w*.55f,h*.32f,.05f+.07f*energy,true);
        bloom(w*(.8f+.13f*std::cos(t*.26f)),0,w*.48f,h*.27f,.038f+.055f*energy);
        for(int i=0;i<prefs.particles(150);i++){
            const auto& p=stars[i];
            float shimmer=.5f+.5f*std::sin(t*(1.5f+p.s)+p.phase);
            float px=p.u*w,py=p.v*h;
            if(scene==0){
                px+=28*std::sin(t*.38f+p.phase);
                py+=20*std::cos(t*.6f+7*p.v);
                float a=.045f+(.26f+.16f*energy)*shimmer*p.s;
                if(p.s>.85f)glow(px,py,7,a*.19f);
                dot(px,py,.6f+p.s*.85f,p.u<.5f?c:b,a);
            }else if(scene==1){
                py=std::fmod(py+t*(95+235*p.s),h+64)-32;
                float len=6+25*p.s;
                float a=.022f+.095f*p.s;
                line(px,py,px+len*.15f,py-len,c,a);
                line(px,py,px+len*.05f,py-len*.33f,c,a*1.7f);
                dot(px,py,1,c,a*2);
            }else{
                py=h*(.82f+(.04f+.05f*energy)*std::sin(p.u*9-t*1.7f)+.04f*std::sin(p.u*15+t*2.3f));
                py+=(p.v-.5f)*h*.25f*shimmer;
                dot(px,py,.65f+p.s,c,.09f+.23f*shimmer);
            }
        }
        if(scene==2){
            for(int j=0;j<5;j++){
                float prev=0;
                for(int i=0;i<=160;i++){
                    float u=i/160.f;
                    float py=h*(.82f+(.04f+.05f*energy)*std::sin(u*9-t*1.7f+j*.14f)+.04f*std::sin(u*15+t*2.3f+j*.21f));
                    if(i)line((i-1)*w/160,prev,i*w/160,py,j?b:c,j?.08f:.21f);
                    prev=py;
                }
            }
        }
        for(int side=0;side<2;side++){
            float y=h*(.5f+.47f*std::sin(t*.88f+side*3.14f));
            float x=side?w-3:1;
            for(int j=-25;j<=25;j++)rect(x,y+j*4,2,4,side?b:c,.75f*std::exp(-j*j*.008f));
        }
        dc->PopAxisAlignedClip();
    }
};


