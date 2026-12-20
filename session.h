#pragma once
#include <windows.h>
#include <ghostty/vt.h>
#include <atomic>
#include <mutex>
#include <thread>
#include <condition_variable>
#include <vector>
#include <string>
#include <stdexcept>
#include <algorithm>
#include <format>

inline void check(HRESULT hr) {
    if (FAILED(hr)) throw std::runtime_error(std::format("Windows error 0x{:08X}", unsigned(hr)));
}
inline void win(BOOL ok) { if (!ok) check(HRESULT_FROM_WIN32(GetLastError())); }
inline void vt(GhosttyResult result) {
    if (result != GHOSTTY_SUCCESS) throw std::runtime_error(std::format("Ghostty error {}", int(result)));
}
inline std::wstring wide(std::string_view s) {
    std::wstring r(MultiByteToWideChar(CP_UTF8,0,s.data(),int(s.size()),nullptr,0),0);
    MultiByteToWideChar(CP_UTF8,0,s.data(),int(s.size()),r.data(),int(r.size()));
    return r;
}
inline std::string utf8(std::wstring_view s) {
    std::string r(WideCharToMultiByte(CP_UTF8,0,s.data(),int(s.size()),nullptr,0,nullptr,nullptr),0);
    WideCharToMultiByte(CP_UTF8,0,s.data(),int(s.size()),r.data(),int(r.size()),nullptr,nullptr);
    return r;
}

struct Session {
    HPCON console{};
    HANDLE input{}, output{}, process{}, ready = CreateEvent(nullptr,FALSE,FALSE,nullptr);
    std::thread reader, writer;
    std::mutex lock;
    std::condition_variable wake;
    std::string incoming, outgoing;
    std::atomic<bool> stop{};
    GhosttyTerminal term{};
    GhosttyRenderState state{};
    GhosttyRenderStateRowIterator iter{};
    GhosttyRenderStateRowCells cells{};
    int id=0;
    std::wstring name;

    static void reply(GhosttyTerminal, void* user, const uint8_t* bytes, size_t n) {
        static_cast<Session*>(user)->send({reinterpret_cast<const char*>(bytes),n});
    }
    void start(COORD size, std::wstring command, const wchar_t* cwd=nullptr) {
        vt(ghostty_terminal_new(nullptr,&term,size.X,size.Y));
        vt(ghostty_render_state_new(nullptr,&state));
        vt(ghostty_render_state_row_iterator_new(nullptr,&iter));
        vt(ghostty_render_state_row_cells_new(nullptr,&cells));
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_USERDATA,this));
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_WRITE_PTY,(const void*)reply));
        GhosttyColorRgb fg{240,234,255}, bg{15,12,32};
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND,&fg));
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND,&bg));
        // Miami Vice ANSI colors. Preserve the standard extended color cube.
        unsigned theme[]={0x211933,0xff6088,0x60f6c4,0xffc37d,0x8aafff,0xff70ca,0x53e9f5,0xddd7ef,
                          0x958aaf,0xff91ab,0x92ffd8,0xffdc91,0xb0caff,0xffa3df,0x93ffff,0xfffaff};
        GhosttyColorRgb palette[256]{};
        for(int i=0;i<16;i++)palette[i]={BYTE(theme[i]>>16),BYTE(theme[i]>>8),BYTE(theme[i])};
        auto shade=[](int i){return BYTE(i?55+i*40:0);};
        for(int i=0;i<216;i++)palette[i+16]={shade(i/36),shade(i/6%6),shade(i%6)};
        for(int i=0;i<24;i++){BYTE a=BYTE(8+i*10);palette[i+232]={a,a,a};}
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_COLOR_PALETTE,palette));
        size_t history = 32*1024*1024;
        vt(ghostty_terminal_set(term,GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES,&history));

        HANDLE inRead, outWrite;
        win(CreatePipe(&inRead,&input,nullptr,0));
        win(CreatePipe(&output,&outWrite,nullptr,0));
        check(CreatePseudoConsole(size,inRead,outWrite,0,&console));
        CloseHandle(inRead);
        CloseHandle(outWrite);
        STARTUPINFOEXW si{};
        si.StartupInfo.cb=sizeof(si);
        SIZE_T bytes=0;
        InitializeProcThreadAttributeList(nullptr,1,0,&bytes);
        std::vector<BYTE> storage(bytes);
        si.lpAttributeList=reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
        win(InitializeProcThreadAttributeList(si.lpAttributeList,1,0,&bytes));
        win(UpdateProcThreadAttribute(si.lpAttributeList,0,PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                                      console,sizeof(console),nullptr,nullptr));
        PROCESS_INFORMATION pi{};
        win(CreateProcessW(nullptr,command.data(),nullptr,nullptr,FALSE,EXTENDED_STARTUPINFO_PRESENT,
                           nullptr,cwd,&si.StartupInfo,&pi));
        DeleteProcThreadAttributeList(si.lpAttributeList);
        process=pi.hProcess;
        CloseHandle(pi.hThread);
        reader=std::thread([this] {
            char buf[32768];
            DWORD n;
            while(ReadFile(output,buf,sizeof(buf),&n,nullptr) && n) {
                std::unique_lock guard(lock);
                wake.wait(guard,[&]{return stop || incoming.size()<1024*1024;});
                if (!stop) { incoming.append(buf,n); SetEvent(ready); }
            }
        });
        writer=std::thread([this] {
            for (;;) {
                std::string chunk;
                {
                    std::unique_lock guard(lock);
                    wake.wait(guard,[&]{return stop || !outgoing.empty();});
                    if(stop) break;
                    chunk.swap(outgoing);
                }
                DWORD n;
                for(size_t i=0;i<chunk.size() && !stop;i+=n)
                    if(!WriteFile(input,chunk.data()+i,DWORD(chunk.size()-i),&n,nullptr) || !n) return;
            }
        });
    }
    void send(std::string_view bytes) {
        std::lock_guard guard(lock);
        outgoing.append(bytes);
        wake.notify_all();
    }
    bool pump() {
        std::string bytes;
        {
            std::lock_guard guard(lock);
            bytes.swap(incoming);
            wake.notify_all();
        }
        if(bytes.empty()) return false;
        ghostty_terminal_vt_write(term,(const uint8_t*)bytes.data(),bytes.size());
        return true;
    }
    bool mode(GhosttyMode key) {
        GhosttyTerminalModeConfig cfg{key,false};
        return ghostty_terminal_get(term,GHOSTTY_TERMINAL_DATA_MODE,&cfg)==GHOSTTY_SUCCESS && cfg.value;
    }
    ~Session() {
        { std::lock_guard guard(lock); stop=true; wake.notify_all(); }
        if(writer.joinable()) {
            CancelSynchronousIo(writer.native_handle());
            writer.join();
        }
        if(input) CloseHandle(input);
        // Keep draining output while closing the pseudoconsole.
        if(console) ClosePseudoConsole(console);
        if(reader.joinable()) reader.join();
        if(output) CloseHandle(output);
        if(process) CloseHandle(process);
        CloseHandle(ready);
        if(cells) ghostty_render_state_row_cells_free(cells);
        if(iter) ghostty_render_state_row_iterator_free(iter);
        if(state) ghostty_render_state_free(state);
        if(term) ghostty_terminal_free(term);
    }
};


