#pragma once
#include <xaudio2.h>
#include <array>
#include <cmath>
#include <vector>
#include <random>
#include <wrl/client.h>

// Precompute mono cues. XAudio2 consumes immutable samples asynchronously.
struct Sound {
    enum Cue { Key, Back, Enter, Clear, Paste, Count };
    Microsoft::WRL::ComPtr<IXAudio2> engine;
    IXAudio2MasteringVoice* master=nullptr;
    IXAudio2SourceVoice* voices[6]{};
    std::array<std::vector<float>,Count> clips;
    double last[Count]{};
    bool enabled=false,silentMode=false;
    int volume=50;
    void setVolume(int percent){
        volume=percent;
        if(available())master->SetVolume(enabled&&!silentMode?percent/50.f:0.f);
    }
    unsigned submitted=0,notes=0;
    void init(bool silent){
        if(FAILED(XAudio2Create(&engine)) || FAILED(engine->CreateMasteringVoice(&master)))return;
        WAVEFORMATEX fmt{WAVE_FORMAT_IEEE_FLOAT,1,48000,192000,4,32,0};
        for(auto& v:voices){
            if(FAILED(engine->CreateSourceVoice(&v,&fmt)) || FAILED(v->Start()))return;
        }
        std::mt19937 rng(4321);
        const float lengths[]={.038f,.058f,.145f,.19f,.085f};
        for(int cue=0;cue<Count;cue++){
            auto& clip=clips[cue];
            clip.resize(int(lengths[cue]*48000));
            float noise=0;
            for(size_t i=0;i<clip.size();i++){
                float t=i/48000.f,u=float(i)/(clip.size()-1);
                noise=.79f*noise+.21f*(2.f*float(rng())/rng.max()-1);
                auto tone=[&](float hz,float sweep=0.f){
                    return std::sin(6.2831853f*t*(hz+sweep*u*.5f));
                };
                float s=0;
                switch(cue){
                    case Key:s=.014f*tone(620,-210)+.007f*tone(1530,-350)+.034f*noise;break;
                    case Back:s=.019f*tone(490,-265)+.024f*noise;break;
                    case Enter:s=.032f*tone(245,-145)+.014f*tone(659)+.009f*tone(988)*u*3;break;
                    case Clear:s=.025f*tone(350,-230)+.04f*noise+.009f*tone(523,-270);break;
                    case Paste:s=.015f*tone(440,210)+.009f*tone(660,315);break;
                }
                float attack=std::min(1.f,t/.002f);
                clip[i]=s*attack*attack*(1-u)*(1-u)*std::exp(-1.7f*u);
            }
        }
        silentMode=silent;
        enabled=true;
        setVolume(volume);
    }
    void play(Cue cue,double t){
        if(!enabled || !volume || t-last[cue]<(cue==Clear?.38:cue==Enter?.085:.046))return;
        last[cue]=t;
        for(auto* v:voices){
            XAUDIO2_VOICE_STATE state{};
            v->GetState(&state,XAUDIO2_VOICE_NOSAMPLESPLAYED);
            if(state.BuffersQueued)continue;
            auto& clip=clips[cue];
            XAUDIO2_BUFFER buf{};
            buf.AudioBytes=UINT32(clip.size()*sizeof(float));
            buf.pAudioData=reinterpret_cast<const BYTE*>(clip.data());
            // Reuse these voices across cues. End-of-stream would reset
            // SamplesPlayed whenever a short clip finishes.
            v->SetFrequencyRatio(cue==Key?.95f+.025f*((notes++*3)%5):1.f);
            if(SUCCEEDED(v->SubmitSourceBuffer(&buf)))++submitted;
            return;
        }
    }
    UINT64 renderedSamples() const {
        UINT64 total=0;
        for(auto* v:voices)if(v){
            XAUDIO2_VOICE_STATE state{};
            v->GetState(&state);
            total+=state.SamplesPlayed;
        }
        return total;
    }
    bool available() const {return !clips[Key].empty();}
    void toggle(){
        if(!available())return;
        enabled=!enabled;
        setVolume(volume);
    }
    ~Sound(){
        for(auto* v:voices)if(v)v->DestroyVoice();
        if(master)master->DestroyVoice();
    }
};



