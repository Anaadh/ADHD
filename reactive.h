#pragma once
#include "letters.h"
#include "sound.h"
#include <d2d1effects.h>

struct Reactive : Letters {
    Sound sound;
    double impactTime=-1,lastClear=-1;
    bool clearing=false;
    float peak[2]{};
    float beat=0,musicLevel=0; // 0..1 beat pulse and loudness from Music
    unsigned particlePeak=0;
    void impactSparks(double t){
        float u=float(t-impactTime)/(clearing?.44f:.36f);
        if(u<0||u>=1)return;
        int count=prefs.particles((clearing?42:22)*(intensity+1));
        particlePeak=std::max(particlePeak,unsigned(count));
        for(int i=0;i<count;i++){
            float k=i*2.399963f;
            float v=(u-.12f*std::abs(std::sin(k)))*(1.13f+.28f*std::cos(k*3));
            if(v<=0||v>=1)continue;
            float fade=(1-v)*(1-v)*(.56f+.2f*intensity);
            float ease=v*(2-v);
            float px,py,dx,dy;
            if(clearing){
                float edge=i%2?1.f:-1.f;
                px=width*(.5f+.46f*edge);
                py=(height-foot-head)*(.54f+.43f*std::sin(k));
                dx=-edge*ch*(2.6f+2.3f*std::cos(k*4));
                dy=ch*std::sin(k*3)*2;
            }else{
                px=width*(.5f+.48f*std::sin(k));
                py=float(height-foot-head);
                dx=ch*std::cos(k*4)*1.5f;
                dy=-ch*(1.8f+1.6f*std::sin(3*k));
            }
            px+=dx*ease;py+=dy*ease+ch*v*v*.7f;
            auto tint=i%2?accents[scene]:secondary[scene];
            float tail=.115f*(1-v);
            line(px,py,px-dx*tail,py-dy*tail,tint,fade*.8f,ch*.045f);
            dot(px,py,ch*.057f,tint,fade);
            if(i%4==0)bloom(px,py,ch*.39f,ch*.39f,fade*.55f,i%8==0);
        }
    }
    void shake(double t,bool on){
        // The terminal sits below the tab strip.
        // A beat nudges the text down a little, then it springs back.
        float bump=on&&prefs.values[Settings::ShakeOn]?std::round(beat*beat*3.5f*prefs.factor(Settings::Shake)*pad/20.f):0;
        camera=Matrix3x2F::Translation(float(shiftX),head+bump);
        float age=float(t-impactTime);
        float u=age/(clearing?.22f:.155f);
        if(!on||!prefs.values[Settings::ShakeOn]||u<0||u>=1)return;
        float strength=prefs.factor(Settings::Shake)*(.45f+.56f*intensity)*pad/20.f*(1-u)*(1-u);
        float dx=std::round(strength*(clearing?10.f:4.f)*std::sin(32*u));
        float dy=std::round(strength*(clearing?7.f:8.f)*std::sin(22*u));
        peak[clearing]=std::max(peak[clearing],std::hypot(dx,dy));
        camera=Matrix3x2F::Translation(dx+shiftX,dy+head+bump);
    }
    // Neon text: blur the cached page and add it back, so every glyph glows
    // in its own color. The terminal background is subtracted first.
    ComPtr<ID2D1Effect> blurFx,tintFx;
    void textGlow(float offset){
        float k=.6f*prefs.factor(Settings::Glow)*(.8f+.2f*intensity);
        if(k<=0)return;
        if(!blurFx){
            check(dc->CreateEffect(CLSID_D2D1GaussianBlur,&blurFx));
            check(dc->CreateEffect(CLSID_D2D1ColorMatrix,&tintFx));
            check(blurFx->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE,D2D1_BORDER_MODE_HARD));
            check(tintFx->SetValue(D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT,TRUE));
            tintFx->SetInputEffect(0,blurFx.Get());
        }
        blurFx->SetInput(0,page.Get());
        check(blurFx->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,ch*.24f));
        float r=(background>>16&255)/255.f,g=(background>>8&255)/255.f,b=(background&255)/255.f;
        D2D1_MATRIX_5X4_F m{k,0,0,0, 0,k,0,0, 0,0,k,0, 0,0,0,0, -r*k,-g*k,-b*k,1};
        check(tintFx->SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX,m));
        dc->DrawImage(tintFx.Get(),Point2F(0,offset),D2D1_INTERPOLATION_MODE_LINEAR,D2D1_COMPOSITE_MODE_PLUS);
    }
    // Edge light on Enter and clears, and a soft underglow on the input line.
    void neon(double t,float offset){
        float h=float(height-foot-head);
        float u=float(t-impactTime)/(clearing?.5f:.38f);
        if(impactTime>=0 && u>=0 && u<1){
            float a=(1-u)*(1-u)*(clearing?.5f:.32f)*(.7f+.3f*intensity);
            float r=ch*(1.6f+2.6f*u);
            bloom(0,h*.5f,r,h*.8f,a);
            bloom(float(width),h*.5f,r,h*.8f,a,true);
            if(clearing){
                bloom(width*.5f,0,width*.7f,r,a*.6f,true);
                bloom(width*.5f,h,width*.7f,r,a*.6f);
            }
        }
        if(cursor.visible && cursor.viewport_has_value && !cursor.password_input){
            float left=float(pad),right=pad+cursor.viewport_x*cw*1.f;
            if(right-left>cw){
                float cy=pad+(cursor.viewport_y+.92f)*ch+offset;
                bloom((left+right)*.5f,cy,(right-left)*.62f+ch,ch*.42f,.05f+.13f*energy,scene%2==1);
            }
        }
    }
    enum Kind { Tap, Submit, Erase, Arrive, Depart, Paste, Count };
    struct Burst {
        Kind kind;
        int col,row,len;
        double birth;
        unsigned seed;
    };
    struct Delta {int col,row;bool removed;std::wstring glyph;Ink ink;};
    struct Run {int col,row,end;float drift;};
    std::vector<Run> fading;
    ComPtr<ID2D1Bitmap1> clearInk;
    bool multiRow=false;
    double fadeStart=0;
    float energy=0;
    std::deque<Burst> keys, spans;
    unsigned sequence=0, drawn[Count]{}, fadeFrames=0;
    const wchar_t* levels[3]={L"Soft",L"Vivid",L"Max"};
    bool manualScroll=false;
    void resetFX(){keys.clear();spans.clear();flights.clear();fading.clear();clearInk.Reset();energy=0;impactTime=-1;}
    void press(Kind k,double t,bool on){
        if(cursor.password_input || !cursor.viewport_has_value)return;
        sound.play(k==Submit?Sound::Enter:k==Erase?Sound::Back:k==Paste?Sound::Paste:Sound::Key,t);
        if(!on)return;
        if(k==Submit){impactTime=t;clearing=false;}
        if(keys.size()>=16)keys.pop_front();
        int col=cursor.viewport_x;
        if(k==Erase)col=std::max(0,col-1);
        keys.push_back({k,col,cursor.viewport_y,1,t,++sequence});
    }
    void shiftFX(int rows){
        if(!rows)return;
        fading.clear();clearInk.Reset();
        moveLetters(rows);
        for(auto* q:{&keys,&spans}){
            for(auto& e:*q)e.row-=rows;
            std::erase_if(*q,[&](auto& e){return e.row<0||e.row>=grid().Y;});
        }
    }
    bool emptyCell(int col,int row)const{
        const auto& cell=lines[row*grid().X+col];
        return cell.empty()||cell==L" ";
    }
    void transition(const std::vector<Delta>& changes,double t,bool on){
        if(changes.empty())return;
        int cleared=0,added=0;
        for(auto& d:changes){
            if(!d.removed)++added;
            else if(emptyCell(d.col,d.row))++cleared;
        }
        // A clear is one event, even if the terminal rewrites its prompt
        // in the same frame. Never animate old ink over replacement text.
        if(cleared>=6 && cleared>added/2){
            bool clear=(added<12 || cleared>added*2) && t-lastClear>.35 &&
                (cleared>=18 || changes.front().row!=changes.back().row);
            if(clear){sound.play(Sound::Clear,t);lastClear=t;}
            if(!on)return;
            resetFX();
            if(clear){impactTime=t;clearing=true;}
            fadeStart=t;
            // Draw the old glyphs once. Small clears move by letter, dense
            // clears move in short groups so the screen stays coherent.
            auto prop=BitmapProperties1(D2D1_BITMAP_OPTIONS_TARGET,
                PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM,D2D1_ALPHA_MODE_PREMULTIPLIED));
            check(dc->CreateBitmap(SizeU(width,height),nullptr,0,&prop,&clearInk));
            dc->SetTarget(clearInk.Get());
            dc->BeginDraw();
            dc->Clear(ColorF(0u,0.f));
            int group=std::max(1,(cleared+159)/160);
            for(auto& d:changes){
                if(!d.removed || !emptyCell(d.col,d.row))continue;
                text(d.glyph,pad+d.col*cw,pad+d.row*ch,2*cw,ch,d.ink.fg,d.ink.style);
                if(!fading.empty()){
                    auto& r=fading.back();
                    if(r.row==d.row && r.end==d.col && r.end-r.col<group){
                        r.end++;
                        continue;
                    }
                }
                fading.push_back({d.col,d.row,d.col+1,std::sin(2.31f*d.col+1.97f*d.row)});
            }
            check(dc->EndDraw());
            dc->SetTarget(target.Get());
            multiRow=fading.front().row!=fading.back().row;
            return;
        }
        if(!on)return;
        float motion=std::clamp(16.f/std::max(16,added),.16f,1.f);
        int order=0,exits=0;
        for(auto& d:changes){
            if(d.removed){
                std::erase_if(flights,[&](auto& f){return f.x==d.col && f.y==d.row;});
                // Mixed updates can erase cells while streaming new output.
                // Keep small replacements animated without replaying a full redraw.
                bool erased=emptyCell(d.col,d.row);
                if(exits<24 && (erased || added<=6)){
                    ++exits;
                    launch(d.col,d.row,true,d.glyph,d.ink,t,0,erased?1.f:.55f);
                    ++drawn[Depart];
                }
                continue;
            }
            if(++order<=added-224)continue;
            launch(d.col,d.row,false,d.glyph,d.ink,t,order-1,motion);
            if(added>64)continue;
            if(!spans.empty()){
                auto& e=spans.back();
                if(e.birth==t && e.row==d.row && d.col<=e.col+e.len+1){
                    e.len=d.col-e.col+1;
                    continue;
                }
            }
            if(spans.size()>=30)spans.pop_front();
            spans.push_back({Arrive,d.col,d.row,1,t,++sequence});
        }
        finishAtlas();
    }
    void fadeClear(double t){
        if(fading.empty())return;
        float u=float((t-fadeStart)/.11);
        if(u>=1){fading.clear();clearInk.Reset();return;}
        ++fadeFrames;
        float amount=(.56f+.32f*intensity)*(multiRow?.82f:1.f);
        float alpha=(1-u*u)*(1-u*u);
        float p=u*(2-u)*amount;
        int row=-1;
        bool blank=false;
        int gap=0;
        auto emptyRow=[&](int y){
            for(int col=0;col<grid().X;col++)if(!emptyCell(col,y))return false;
            return true;
        };
        int budget=12+12*intensity;
        int sparkStride=std::max(2,(int(fading.size())+budget-1)/budget);
        int n=0;
        for(auto& r:fading){
            // Leave the whole prompt row clean, including space after the cursor.
            if(r.row!=row){
                row=r.row;
                blank=emptyRow(row);
                gap=0;
                int dir=row==0?1:-1;
                for(int y=row+dir;y>=0 && y<grid().Y && gap<2 && emptyRow(y);y+=dir)++gap;
            }
            if(!blank){
                if(multiRow)continue;
                bool occupied=false;
                for(int i=r.col;i<r.end;i++)if(!emptyCell(i,row)){occupied=true;break;}
                if(occupied)continue;
            }
            float left=pad+r.col*cw,top=pad+row*ch,w=(r.end-r.col)*cw;
            float dx=(r.drift*1.12f-.4f)*cw*p;
            float dy=(row==0?ch:-ch)*std::min(gap*.8f+.07f,(1.22f+.43f*r.drift)*p);
            float tilt=std::min(1.f,2.f*cw/w)*r.drift*36*p;
            if(!gap)tilt*=.35f;
            auto center=Point2F(left+w*.5f,top+ch*.5f);
            float z=1-.38f*u*u;
            auto src=RectF(left,top,left+w,top+ch);
            if(u>.08f && prefs.values[Settings::Blur]){
                dc->SetTransform(Matrix3x2F::Scale(z,z,center)*Matrix3x2F::Rotation(tilt*.8f,center)*
                                 Matrix3x2F::Translation(dx*.8f,dy*.8f)*camera);
                dc->DrawBitmap(clearInk.Get(),src,alpha*.18f*prefs.factor(Settings::Blur),D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,src);
            }
            dc->SetTransform(Matrix3x2F::Scale(z,z,center)*Matrix3x2F::Rotation(tilt,center)*
                             Matrix3x2F::Translation(dx,dy)*camera);
            dc->DrawBitmap(clearInk.Get(),RectF(left,top,left+w,top+ch),alpha,
                           D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,RectF(left,top,left+w,top+ch));
            dc->SetTransform(camera);
            if(n++%sparkStride==0){
                exitSparks(center.x+dx,center.y+dy*.5f,u,r.drift,true);
            }
        }
    }
    void animate(double t,float offset,float dt,float phase){
        float gain=.42f+.29f*intensity,scale=ch/24.f;
        auto a=accents[scene],b=secondary[scene];
        float activity=std::min(1.f,keys.size()*.24f+spans.size()*.042f+beat*.85f+musicLevel*.3f);
        energy+=(activity-energy)*(1-std::exp(-dt*(activity>energy?15.f:4.f)));
        atmosphere(phase,energy*gain);
        if(beat>.02f){
            // Side light on each beat.
            float h=float(height-foot-head);
            bloom(0,h*.5f,width*.09f,h*.6f,beat*.3f*gain,scene%2==1);
            bloom(float(width),h*.5f,width*.09f,h*.6f,beat*.3f*gain,scene%2==0);
        }
        impactSparks(t);
        fadeClear(t);
        std::erase_if(spans,[&](const Burst& e){
            float u=float(t-e.birth)/.235f;
            if(u>=1)return true;
            ++drawn[Arrive];
            float left=float(pad+cw*e.col),top=pad+ch*e.row+offset,w=float(cw*e.len);
            float fade=(1-u)*(1-u)*gain;
            float front=left+w*(1-(1-u)*(1-u));
            bloom(front,top+ch*.64f,ch,ch*.84f,fade*.2f);
            if(e.len>2){
                float baseline=top+ch*.91f;
                bloom(front,baseline,std::min(w,2.f*ch),3*scale,fade*.7f);
                dot(front,baseline,1.1f*scale,a,fade);
                if(spans.size()<12)for(int i=0;i<prefs.particles(2+intensity);i++){
                    float angle=2.4f*i+e.seed%37;
                    dot(front+cw*std::cos(angle)*u,baseline-ch*u*(.7f+.6f*std::sin(angle)),
                        scale,i%2?a:b,fade*.83f);
                }
            }
            return false;
        });
        std::erase_if(keys,[&](const Burst& e){
            bool enter=e.kind==Submit,del=e.kind==Erase,paste=e.kind==Paste;
            float u=float(t-e.birth)/(enter?.56f:del?.10f:paste?.4f:.29f);
            if(u>=1)return true;
            ++drawn[e.kind];
            
            float px=pad+(e.col+.5f)*cw,py=pad+(e.row+.5f)*ch+offset;
            float p=1-(1-u)*(1-u),fade=(1-u)*gain;
            if(del){
                bloom(px,py,cw*1.5f,ch*.7f,fade*.3f,true);
                return false;
            }
            if(enter || paste){
                // A pair of tapered neon strokes travels along the baseline.
                float y=py+ch*.44f;
                for(int side:{-1,1}){
                    float reach=side<0?px:width-px;
                    if(paste)reach=std::min(reach,ch*4.f);
                    float head=px+side*reach*p;
                    float tail=std::min(reach*p,6.f*ch);
                    bool alt=side<0;
                    for(int j=0;j<18;j++){
                        float q=1-j/18.f;
                        float x=head-side*tail*j/18.f;
                        line(x,y,x-side*tail/18,y,alt?b:a,fade*q*q,scale*(.6f+1.2f*q));
                    }
                    bloom(head-side*tail*.2f,y,tail*.65f,ch*.33f,.44f*fade,alt);
                    bloom(head,y,ch*.65f,ch*.5f,.7f*fade,alt);
                    dot(head,y,1.55f*scale,0xffffff,fade);
                }
                bloom(px,y,ch*3,ch*.75f,.44f*fade*fade);
            }
            float strength=fade/(1+.13f*(keys.size()-1));
            float reach=ch*(enter?3.6f:paste?2.4f:1.42f)*(.7f+.32f*intensity);
            int count=prefs.particles(enter?22+12*intensity:paste?14+6*intensity:5+4*intensity);
            for(int i=0;i<count;i++){
                float k=i*2.39996f+(e.seed%53)*.9f;
                float d=reach*(.68f+.32f*std::cos(3*k));
                float direction=i%2?1.f:-1.f;
                auto position=[&](float v){
                    float ease=v*(2-v);
                    if(scene==0){
                        float theta=k+v*1.65f;
                        return Point2F(px+d*ease*std::cos(theta),py+d*ease*std::sin(theta)-v*ch*.45f);
                    }
                    if(scene==1)return Point2F(px+d*ease*std::sin(k),py-d*ease+ch*v*v*.72f);
                    return Point2F(px+direction*d*ease,py+.28f*ch*std::sin(k+v*5)*ease);
                };
                auto pos=position(u),prev=position(std::max(0.f,u-(scene==1?.18f:.105f)));
                unsigned color=i%2?a:b;
                line(prev.x,prev.y,pos.x,pos.y,color,strength*.77f,scale*1.1f);
                dot(pos.x,pos.y,scale*(.75f+.65f*(1-u)),color,strength);
                if(i%4==0)bloom(pos.x,pos.y,ch*.31f,ch*.31f,strength*.55f,i%2==0);
            }
            return false;
        });
    }

};






