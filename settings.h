#pragma once
#include <array>
#include <filesystem>
#include <shlobj.h>
#include <algorithm>
#include <string>

struct Settings {
    enum Id { Shake, Particles, Blur, Volume, Glow, Level, Scene, Visual, Audio, ShakeOn, BeatSync, PipCorner, PipSize, ShortsSize, VideoWrap, Count };
    static constexpr std::array<int,Count> defaults{100,100,100,50,100,1,0,1,1,1,1,3,34,26,0};
    static constexpr std::array<int,Count> limits{200,200,200,100,200,2,2,1,1,1,1,3,80,60,1};
    static constexpr const wchar_t* names[Count]={L"Shake",L"Particles",L"MotionBlur",L"Volume",L"Glow",
        L"Intensity",L"Scene",L"VisualFX",L"Audio",L"ShakeEnabled",L"BeatSync",L"VideoCorner",L"VideoSize",L"ShortsSize",L"VideoWrap"};
    std::array<int,Count> values=defaults;
    std::filesystem::path path;
    bool failed=false;
    float factor(int i)const{return .01f*values[i];}

    int particles(int base)const{return (base*values[Particles]+50)/100;}
    void load(bool test=false){
        // Tests start from defaults and never touch the user's saved file.
        if(test){path=std::filesystem::absolute(L"settings-test.ini");return;}
        {
            PWSTR dir=nullptr;
            if(FAILED(SHGetKnownFolderPath(FOLDERID_LocalAppData,0,nullptr,&dir))){failed=true;return;}
            path=std::filesystem::path(dir)/L"ADHD"/L"settings.ini";
            CoTaskMemFree(dir);
        }
        for(int i=0;i<Count;i++){
            wchar_t buf[32]{};
            if(!GetPrivateProfileStringW(L"Terminal",names[i],L"",buf,32,path.c_str()))continue;
            wchar_t* end=nullptr;
            long n=wcstol(buf,&end,10);
            if(end!=buf && !*end && n>=0 && n<=limits[i])values[i]=int(n);
        }
    }
    void save(int i){
        if(path.empty())return;
        std::error_code ec;
        std::filesystem::create_directories(path.parent_path(),ec);
        failed=bool(ec)||!WritePrivateProfileStringW(L"Terminal",names[i],std::to_wstring(values[i]).c_str(),path.c_str());
    }
};

