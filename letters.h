#pragma once
#include "ambient.h"
#include <deque>

// A circular texture atlas holds only the active transitions. The terminal page
// stays complete so disabling FX instantly shows the final state.
struct Letters : Ambient {
    Matrix3x2F camera=Matrix3x2F::Identity();
    struct Flight {
        int x,y;
        double start;
        int slot;
        bool leaving;
        float spin,motion,duration;
    };
    std::deque<Flight> flights;
    ComPtr<ID2D1Bitmap1> atlas;
    int nextSlot=0;
    bool writing=false;
    D2D1_RECT_F tile(int slot) const {
        float x=float((slot%16)*(cw*2+4)),y=float((slot/16)*(ch+4));
        return RectF(x,y,x+2*cw+4,y+ch+4);
    }
    void finishAtlas(){
        if(!writing)return;
        check(dc->EndDraw());
        dc->SetTarget(target.Get());
        writing=false;
    }
    unsigned popped=0,flown=0;
    int intensity=1;
    void moveLetters(int rows){
        for(auto& f:flights)f.y-=rows;
        std::erase_if(flights,[](const Flight& f){return f.y<0;});
    }
    void launch(int x,int y,bool leaving,const std::wstring& glyph,Ink ink,double t,int order,float motion){
        if(glyph.empty() || glyph==L" ")return;
        // A rewrite cancels the incoming copy before the old glyph departs.
        std::erase_if(flights,[&](const Flight& f){return f.x==x && f.y==y && (!f.leaving || leaving);});
        if(!atlas){
            auto prop=BitmapProperties1(D2D1_BITMAP_OPTIONS_TARGET,
                PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM,D2D1_ALPHA_MODE_PREMULTIPLIED));
            check(dc->CreateBitmap(SizeU(16*(cw*2+4),14*(ch+4)),nullptr,0,&prop,&atlas));
        }
        if(!writing){dc->SetTarget(atlas.Get());dc->BeginDraw();writing=true;}
        int slot=nextSlot++%224;
        if(nextSlot==224)nextSlot=0;
        while(!flights.empty() && flights.front().slot==slot) flights.pop_front();
        auto r=tile(slot);
        dc->PushAxisAlignedClip(r,D2D1_ANTIALIAS_MODE_ALIASED);
        dc->Clear(ColorF(0u,0.f));
        text(glyph,r.left+2,r.top+2,cw*2,ch,ink.fg,ink.style);
        dc->PopAxisAlignedClip();
        float spin=std::sin(x*11.31f+y*3.54f+1.f);
        double delay=leaving?0:std::min(order,16)*.0025*motion;
        float duration=leaving?.12f:.09f+.085f*motion;
        flights.push_back({x,y,t+delay,slot,leaving,spin,motion,duration});
    }
    void maskLetters(double t,float offset){
        std::erase_if(flights,[&](const Flight& f){return t-f.start>=f.duration;});
        // Hide cached glyphs before any glow or particles cross the cell boundary.
        for(auto& f:flights)if(!f.leaving){
            int idx=f.y*grid().X+f.x;
            rect(pad+f.x*cw,pad+f.y*ch+offset,cw,ch,inks[idx].bg);
        }
    }
    void exitSparks(float x,float y,float u,float seed,bool bulk){
        float p=u*(2-u),scale=ch/24.f;
        float fade=std::sin(3.14159f*u)*(.52f+.18f*intensity)*(bulk?.63f:1.f);
        int count=prefs.particles(bulk?3:4+2*intensity);
        for(int i=0;i<count;i++){
            float angle=seed*.38f+(i-(count-1)*.5f)*.94f;
            float reach=ch*(bulk?.48f:.78f)*(.9f+.19f*std::cos(i*4.f+seed));
            float vx=std::sin(angle)*reach,vy=-std::cos(angle)*reach;
            float px=x+vx*p,py=y+vy*p+ch*.23f*u*u;
            unsigned color=(i%2)?accents[scene]:secondary[scene];
            float tail=.21f*(1-u);
            line(px-vx*tail,py-vy*tail,px,py,color,fade*.66f,scale);
            dot(px,py,scale*(1.4f-.65f*u),color,fade);
        }
    }
    void letters(double t,float offset){
        for(auto& f:flights){
            float amount=(.46f+intensity*.42f)*f.motion;
            bool out=f.leaving;
            float u=float(t-f.start)/f.duration;
            if(u<0)continue;
            if(out)++flown;else ++popped;
            float px=pad+(f.x+.5f)*cw,py=pad+(f.y+.5f)*ch+offset;
            auto sample=[&](float v,float alpha){
                float q=1-v;
                float zoom,dx,dy,rot;
                if(out){
                    zoom=1+.16f*std::sin(v*5)-.46f*v*v;
                    dx=cw*(f.spin*1.65f-1.15f)*v*amount;
                    dy=(f.y==0?ch:-ch)*(3.45f*v-1.68f*v*v)*amount;
                    rot=(f.spin*62-22)*v*amount;
                    alpha*=(1-v*v)*(1-v*v)*f.motion;
                }else{
                    // Damped landing. The squared envelope settles at zero velocity.
                    float spring=q*q*std::cos(6.5f*v);
                    zoom=1-.43f*amount*spring;
                    dx=cw*.28f*f.spin*q*q*q*amount;
                    dy=ch*amount*(.36f*q*q*q*q+.14f*spring);
                    if(f.y==grid().Y-1)dy=-dy;
                    rot=f.spin*8*spring*amount;
                    alpha*=1-.45f*f.motion*std::max(0.f,1-v*5);
                }
                auto m=Matrix3x2F::Translation(-cw*.5f,-ch*.5f)*Matrix3x2F::Scale(zoom,zoom)*
                       Matrix3x2F::Rotation(rot)*Matrix3x2F::Translation(px+dx,py+dy);
                dc->SetTransform(m*camera);
                auto src=tile(f.slot);
                dc->DrawBitmap(atlas.Get(),RectF(-2,-2,cw*2+2,ch+2),alpha,
                               D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,src);
            };
            float cutoff=out?.87f:.48f;
            if(prefs.values[Settings::Blur] && f.motion>.35f && u<cutoff){
                float exposure=.012f*prefs.factor(Settings::Blur)/f.duration;
                float blur=f.motion*(1-u/cutoff);
                for(int j=3;j>0;j--){
                    float prev=u-exposure*j/3;
                    if(prev>0)sample(prev,blur*(.22f-.045f*j));
                }
            }
            sample(u,1);
            if(out){
                dc->SetTransform(camera);
                if(f.motion>.6f)exitSparks(px,py,u,f.spin,false);
            }
        }
        dc->SetTransform(camera);
    }
};




