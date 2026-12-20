#pragma once
// Music: a mini player for whatever app is playing (Spotify first) through
// the Windows media controls, and beat detection from the sound the PC plays.
// Both run on their own threads; the UI reads a snapshot under a lock.
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Media.Control.h>
#include <atomic>
#include <chrono>
#include <cmath>
#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

struct Music {
    enum Command { None, Toggle, Play, Pause, Next, Previous };
    struct State {
        bool available=false,playing=false;
        std::wstring title,artist,app;
        double position=0,duration=0,stamp=0; // stamp: when position was read
    };
    std::mutex lock;
    State state;
    std::deque<Command> commands;
    std::vector<double> beats;  // detected beat times, now() clock
    float level=0;              // loudness 0..1, adaptive
    float bass=0;               // bass loudness 0..1, adaptive
    std::atomic<bool> stop{};
    std::thread media,listen;
    HANDLE wake=CreateEventW(nullptr,FALSE,FALSE,nullptr);

    static double clock(){
        return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
    }
    void start(){
        media=std::thread([this]{mediaLoop();});
        listen=std::thread([this]{audioLoop();});
    }
    ~Music(){
        stop=true;
        SetEvent(wake);
        if(media.joinable())media.join();
        if(listen.joinable())listen.join();
        CloseHandle(wake);
    }
    void send(Command c){
        {std::lock_guard g(lock);commands.push_back(c);}
        SetEvent(wake);
    }
    State snapshot(){std::lock_guard g(lock);return state;}
    // Beats since the last call, oldest first.
    std::vector<double> takeBeats(){std::lock_guard g(lock);auto b=std::move(beats);beats.clear();return b;}

    // ---- Media controls -------------------------------------------------
    void mediaLoop(){
        using namespace winrt::Windows::Media::Control;
        try{winrt::init_apartment(winrt::apartment_type::multi_threaded);}catch(...){}
        GlobalSystemMediaTransportControlsSessionManager manager{nullptr};
        double nextRead=0;
        while(!stop){
            try{
                if(!manager)manager=GlobalSystemMediaTransportControlsSessionManager::RequestAsync().get();
                // Spotify first, then whatever Windows calls current.
                GlobalSystemMediaTransportControlsSession session{nullptr};
                for(auto s:manager.GetSessions()){
                    std::wstring id{s.SourceAppUserModelId()};
                    for(auto& c:id)c=towlower(c);
                    if(id.find(L"spotify")!=std::wstring::npos){session=s;break;}
                }
                if(!session)session=manager.GetCurrentSession();
                std::deque<Command> todo;
                {std::lock_guard g(lock);todo.swap(commands);}
                if(session){
                    for(auto c:todo){
                        switch(c){
                            case Toggle:session.TryTogglePlayPauseAsync().get();break;
                            case Play:session.TryPlayAsync().get();break;
                            case Pause:session.TryPauseAsync().get();break;
                            case Next:session.TrySkipNextAsync().get();break;
                            case Previous:session.TrySkipPreviousAsync().get();break;
                            default:break;
                        }
                    }
                    if(!todo.empty())nextRead=0;
                }
                if(clock()>=nextRead){
                    State s;
                    if(session){
                        s.available=true;
                        s.app=session.SourceAppUserModelId();
                        auto info=session.GetPlaybackInfo();
                        s.playing=info.PlaybackStatus()==GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
                        try{
                            auto props=session.TryGetMediaPropertiesAsync().get();
                            s.title=props.Title();s.artist=props.Artist();
                        }catch(...){}
                        auto tl=session.GetTimelineProperties();
                        s.duration=std::chrono::duration<double>(tl.EndTime()-tl.StartTime()).count();
                        s.position=std::chrono::duration<double>(tl.Position()-tl.StartTime()).count();
                        // The timeline is a snapshot from when the app last reported it.
                        auto updated=winrt::clock::to_sys(tl.LastUpdatedTime());
                        double age=std::chrono::duration<double>(std::chrono::system_clock::now()-updated).count();
                        if(s.playing && age>0 && age<3600)s.position+=age;
                        if(s.duration>0)s.position=std::clamp(s.position,0.0,s.duration);
                        s.stamp=clock();
                    }
                    std::lock_guard g(lock);
                    state=std::move(s);
                    nextRead=clock()+.5;
                }
            }catch(...){
                manager=nullptr;
                std::lock_guard g(lock);
                state={};
            }
            WaitForSingleObject(wake,250);
        }
        winrt::uninit_apartment();
    }

    // ---- Beat detection -------------------------------------------------
    // Captures the default output device in loopback, keeps a low band
    // (kick drum and bass) and marks a beat when its energy jumps above the
    // recent average. Works with any app, including Spotify.
    void audioLoop(){
        CoInitializeEx(nullptr,COINIT_MULTITHREADED);
        while(!stop){
            capture();
            // The device changed or vanished: try again shortly.
            for(int i=0;i<20 && !stop;i++)Sleep(100);
        }
        CoUninitialize();
    }
    void capture(){
        IMMDeviceEnumerator* devices=nullptr;IMMDevice* device=nullptr;
        IAudioClient* client=nullptr;IAudioCaptureClient* reader=nullptr;
        WAVEFORMATEX* format=nullptr;
        auto cleanup=[&]{
            if(client)client->Stop();
            if(reader)reader->Release();
            if(client)client->Release();
            if(device)device->Release();
            if(devices)devices->Release();
            if(format)CoTaskMemFree(format);
        };
        if(FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,IID_PPV_ARGS(&devices))) ||
           FAILED(devices->GetDefaultAudioEndpoint(eRender,eConsole,&device)) ||
           FAILED(device->Activate(__uuidof(IAudioClient),CLSCTX_ALL,nullptr,(void**)&client)) ||
           FAILED(client->GetMixFormat(&format)) ||
           FAILED(client->Initialize(AUDCLNT_SHAREMODE_SHARED,AUDCLNT_STREAMFLAGS_LOOPBACK,200000,0,format,nullptr)) ||
           FAILED(client->GetService(IID_PPV_ARGS(&reader))) ||
           FAILED(client->Start())){cleanup();return;}
        bool isFloat=format->wFormatTag==WAVE_FORMAT_IEEE_FLOAT ||
            (format->wFormatTag==WAVE_FORMAT_EXTENSIBLE &&
             reinterpret_cast<WAVEFORMATEXTENSIBLE*>(format)->SubFormat==KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
        int channels=format->nChannels,bits=format->wBitsPerSample;
        double rate=format->nSamplesPerSec;
        if((!isFloat && bits!=16) || (isFloat && bits!=32) || channels<1){cleanup();return;}
        // One-pole low-pass around 150 Hz for the bass band.
        float lp=0,lpk=float(1-std::exp(-2*3.14159265*150/rate));
        int block=int(rate/86); // about 11.6 ms per analysis block
        int filled=0;
        double sumAll=0,sumBass=0;
        std::deque<float> history; // bass energy, about 1.5 s
        float peakAll=1e-4f,peakBass=1e-4f;
        double lastBeat=0;
        while(!stop){
            Sleep(8);
            UINT32 packet=0;
            if(FAILED(reader->GetNextPacketSize(&packet)))break;
            while(packet){
                BYTE* data=nullptr;UINT32 frames=0;DWORD flags=0;
                if(FAILED(reader->GetBuffer(&data,&frames,&flags,nullptr,nullptr))){cleanup();return;}
                bool silent=flags&AUDCLNT_BUFFERFLAGS_SILENT;
                for(UINT32 i=0;i<frames;i++){
                    float x=0;
                    if(!silent){
                        for(int c=0;c<channels;c++)
                            x+=isFloat?reinterpret_cast<float*>(data)[i*channels+c]
                                      :reinterpret_cast<int16_t*>(data)[i*channels+c]/32768.f;
                        x/=channels;
                    }
                    lp+=(x-lp)*lpk;
                    sumAll+=x*x;sumBass+=lp*lp;
                    if(++filled<block)continue;
                    float eAll=float(std::sqrt(sumAll/filled)),eBass=float(std::sqrt(sumBass/filled));
                    filled=0;sumAll=sumBass=0;
                    // Slow-falling peaks make the levels independent of volume.
                    peakAll=std::max(eAll,peakAll*.9995f);peakBass=std::max(eBass,peakBass*.9995f);
                    float avg=0;
                    for(float h:history)avg+=h;
                    if(!history.empty())avg/=float(history.size());
                    double t=clock();
                    bool beat=history.size()>40 && eBass>avg*1.45f && eBass>peakBass*.3f && eBass>.004f && t-lastBeat>.28;
                    history.push_back(eBass);
                    if(history.size()>130)history.pop_front();
                    std::lock_guard g(lock);
                    level=eAll>.0005f?std::min(1.f,eAll/peakAll):0;
                    bass=eBass>.0005f?std::min(1.f,eBass/peakBass):0;
                    if(beat){
                        lastBeat=t;
                        if(beats.size()<16)beats.push_back(t);
                    }
                }
                reader->ReleaseBuffer(frames);
                if(FAILED(reader->GetNextPacketSize(&packet)))break;
            }
        }
        cleanup();
    }
};
