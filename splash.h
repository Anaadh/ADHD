#pragma once
#include "graphics.h"
#include <array>

// Launch splash: an ASCII plasma with a rainbow ADHD logo, drawn over the
// whole window for a short time after the first frame.
struct Splash {
    static constexpr double length=.5, fade=.15;
    static unsigned xterm(int i){
        static constexpr int level[]{0,95,135,175,215,255};
        i-=16;
        return level[i/36]*65536u+level[i/6%6]*256u+level[i%6];
    }
    static bool active(double age){return age>=0 && age<length;}
    void draw(Graphics& g,double age){
        if(!active(age))return;
        static constexpr int palette[]{196,202,208,214,220,226,190,154,118,82,46,47,48,49,50,51,
                                       45,39,33,27,21,57,93,129,165,201,200,199,198,197};
        static constexpr int count=int(std::size(palette));
        static constexpr std::wstring_view ramp=L" .:-=+*#%@";
        static constexpr std::array<std::wstring_view,5> logo{
            L"    _    ____  _   _ ____  ",
            L"   / \\  |  _ \\| | | |  _ \\ ",
            L"  / _ \\ | | | | |_| | | | |",
            L" / ___ \\| |_| |  _  | |_| |",
            L"/_/   \\_\\____/|_| |_|____/ "};
        float alpha=float(std::min(1.0,(length-age)/fade));
        g.rect(0,0,float(g.width),float(g.height),0x05030c,alpha);
        int cols=std::max(1,g.width/g.cw),rows=std::max(1,g.height/g.ch);
        float ox=(g.width-cols*g.cw)*.5f,oy=(g.height-rows*g.ch)*.5f;
        int lx=(cols-int(logo[0].size()))/2,ly=(rows-int(logo.size()))/2;
        // Time runs faster than the PowerShell version so half a second still moves.
        double t=age*4+1.7,frame=age*60;
        for(int y=0;y<rows;y++){
            std::wstring run;
            int start=0,color=-1,style=0;
            auto flush=[&]{
                if(!run.empty())g.text(run,ox+start*g.cw,oy+y*g.ch,run.size()*g.cw+g.cw,float(g.ch),
                                       xterm(palette[color]),style,alpha);
                run.clear();
            };
            for(int x=0;x<cols;x++){
                int ty=y-ly,tx=x-lx;
                wchar_t c;int ci,st=0;
                if(ty>=0 && ty<int(logo.size()) && tx>=0 && tx<int(logo[ty].size()) && logo[ty][tx]!=L' '){
                    c=logo[ty][tx]; ci=int(frame*.5+x)%count; st=1;
                }else{
                    double v=std::sin(x/6.0+t)+std::sin(y/3.0+t*.7)+std::sin((x+y)/8.0+t*1.3)
                            +std::sin(std::sqrt(x*x/4.0+y*y)/3.0-t);
                    double n=(v+4)/8;
                    c=ramp[size_t(n*(ramp.size()-1))];
                    ci=int(n*(count-1)+frame*.3)%count;
                }
                if(ci!=color || st!=style || run.empty()){flush();start=x;color=ci;style=st;}
                run+=c;
            }
            flush();
        }
    }
};
