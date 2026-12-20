#pragma once
#include <windows.h>
#include <sddl.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include "json.h"

// Local control channel. Each ADHD window serves \\.\pipe\ADHD-<pid>, one
// JSON request and one JSON reply per connection. Only the window's own user
// account may connect, and remote clients are refused. Requests run on the UI
// thread through serve().
struct Control {
    std::wstring name;
    HANDLE event=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    std::mutex lock;
    std::condition_variable done;
    struct Job {std::string request,reply;bool finished=false;};
    std::deque<Job*> pending;
    std::thread thread;
    std::atomic<bool> stop{};

    void start(std::wstring pipe){
        name=std::move(pipe);
        thread=std::thread([this]{listen();});
    }
    template<class Handler> void serve(Handler handle){
        std::lock_guard guard(lock);
        if(pending.empty())return;
        for(auto* job:pending){job->reply=handle(job->request);job->finished=true;}
        pending.clear();
        done.notify_all();
    }
    void listen(){
        PSECURITY_DESCRIPTOR sd=nullptr;
        // SYSTEM and the pipe's owner only.
        if(!ConvertStringSecurityDescriptorToSecurityDescriptorW(L"D:P(A;;GA;;;SY)(A;;GA;;;OW)",SDDL_REVISION_1,&sd,nullptr))return;
        SECURITY_ATTRIBUTES sa{sizeof(sa),sd,FALSE};
        while(!stop){
            HANDLE pipe=CreateNamedPipeW(name.c_str(),PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE|PIPE_READMODE_MESSAGE|PIPE_WAIT|PIPE_REJECT_REMOTE_CLIENTS,
                1,1<<16,1<<16,0,&sa);
            if(pipe==INVALID_HANDLE_VALUE)break;
            bool connected=ConnectNamedPipe(pipe,nullptr)||GetLastError()==ERROR_PIPE_CONNECTED;
            if(connected && !stop){
                std::string request;
                char buf[1<<16];
                DWORD n=0;
                BOOL ok;
                do{
                    ok=ReadFile(pipe,buf,sizeof(buf),&n,nullptr);
                    if(n)request.append(buf,n);
                }while(!ok && GetLastError()==ERROR_MORE_DATA && request.size()<(8u<<20));
                if(ok){
                    Job job{std::move(request)};
                    {
                        std::unique_lock guard(lock);
                        pending.push_back(&job);
                        SetEvent(event);
                        done.wait_for(guard,std::chrono::seconds(60),[&]{return job.finished||stop.load();});
                        if(!job.finished){
                            std::erase(pending,&job);
                            job.reply=R"({"ok":false,"text":"ADHD did not answer in time."})";
                        }
                    }
                    DWORD written;
                    WriteFile(pipe,job.reply.data(),DWORD(job.reply.size()),&written,nullptr);
                    FlushFileBuffers(pipe);
                }
            }
            DisconnectNamedPipe(pipe);
            CloseHandle(pipe);
        }
        LocalFree(sd);
    }
    ~Control(){
        stop=true;
        {std::lock_guard guard(lock);done.notify_all();}
        if(thread.joinable()){
            // Wake a ConnectNamedPipe that is still waiting.
            HANDLE h=CreateFileW(name.c_str(),GENERIC_READ|GENERIC_WRITE,0,nullptr,OPEN_EXISTING,0,nullptr);
            if(h!=INVALID_HANDLE_VALUE)CloseHandle(h);
            thread.join();
        }
        CloseHandle(event);
    }
};

// ---------------------------------------------------------------------------
// MCP server: ADHD.exe --mcp. Speaks JSON-RPC over stdio and forwards each
// tool call to a running ADHD window. ADHD sets ADHD_PIPE and ADHD_TAB for
// every shell it starts, so an agent launched inside a tab finds its window.
namespace mcp {

inline std::wstring findPipe(){
    wchar_t env[512]{};
    if(GetEnvironmentVariableW(L"ADHD_PIPE",env,512))return env;
    WIN32_FIND_DATAW data;
    HANDLE find=FindFirstFileW(L"\\\\.\\pipe\\*",&data);
    std::wstring found;
    if(find!=INVALID_HANDLE_VALUE){
        do{
            if(std::wstring_view(data.cFileName).starts_with(L"ADHD-")){found=std::wstring(L"\\\\.\\pipe\\")+data.cFileName;break;}
        }while(FindNextFileW(find,&data));
        FindClose(find);
    }
    return found;
}

inline bool call(const std::string& request,std::string& reply){
    auto pipe=findPipe();
    if(pipe.empty())return false;
    std::string buf(16u<<20,'\0');
    DWORD n=0;
    if(!CallNamedPipeW(pipe.c_str(),(void*)request.data(),DWORD(request.size()),buf.data(),DWORD(buf.size()),&n,8000))return false;
    reply.assign(buf.data(),n);
    return true;
}

// ADHD.exe --music <action>: the shell commands play, skip, prev and np.
// ADHD is a GUI program, so the answer goes to a piped stdout.
inline int music(std::wstring_view action){
    while(!action.empty() && action.front()==L' ')action.remove_prefix(1);
    std::string act;
    for(wchar_t c:action)if(c!=L' ' && c<128)act+=char(towlower(c));
    if(act.empty())act="status";
    std::string raw,text;
    Json result;
    bool ok=false;
    if(!call(Json::object().set("tool",Json::str("music")).set("args",Json::object().set("action",Json::str(act))).dump(),raw))
        text="No ADHD window is running.";
    else if(!Json::parse(raw,result))text="ADHD sent a reply that is not JSON.";
    else{ok=result["ok"].flag();text=result["text"].text();}
    text+="\n";
    DWORD n;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE),text.data(),DWORD(text.size()),&n,nullptr);
    return ok?0:1;
}

inline const char* tools=R"json([
{"name":"list_tabs","description":"List the tabs in the ADHD terminal window. Each entry has id, index, title, active, unread (printed output while in the background) and self (the tab this agent runs in).","inputSchema":{"type":"object","properties":{}}},
{"name":"new_tab","description":"Open a new shell tab. Optionally run a command in it, start it in a folder and give it a title. Returns the new tab id.","inputSchema":{"type":"object","properties":{"title":{"type":"string","description":"Tab label"},"command":{"type":"string","description":"Command to type into the new shell and run"},"cwd":{"type":"string","description":"Absolute starting folder"},"focus":{"type":"boolean","description":"Switch to the new tab (default true)"}}}},
{"name":"close_tab","description":"Close a tab and end its shell. Closing the agent's own tab requires force.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"force":{"type":"boolean"}},"required":["id"]}},
{"name":"select_tab","description":"Switch the window to a tab.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
{"name":"rename_tab","description":"Change a tab's label.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"title":{"type":"string"}},"required":["id","title"]}},
{"name":"send_text","description":"Type text into a tab's shell as keyboard input. Newlines become Enter. Set enter to press Enter after the text.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"text":{"type":"string"},"enter":{"type":"boolean"}},"required":["id","text"]}},
{"name":"read_tab","description":"Read the visible screen text of a tab.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"lines":{"type":"integer","description":"Only the last N non-empty lines"}},"required":["id"]}},
{"name":"youtube","description":"Open the corner YouTube player in the ADHD window. Give a video, Shorts or playlist link to play it; give no url to show a box that asks for one. Pass shorts for a portrait Shorts feed that moves to the next Short by itself. Pass close to close the player.","inputSchema":{"type":"object","properties":{"url":{"type":"string","description":"YouTube link or 11-character video id"},"shorts":{"type":"boolean","description":"Portrait Shorts feed with autoscroll"},"corner":{"type":"string","description":"top-left, top-right, bottom-left or bottom-right"},"size":{"type":"number","description":"Width as a percent of the window, 10 to 80"},"close":{"type":"boolean"}}}},
{"name":"browser_open","description":"Open the agent browser pane on the right of the ADHD window, where the user watches it live. Optionally load a url. Returns the page title and address.","inputSchema":{"type":"object","properties":{"url":{"type":"string","description":"Address, host name or search words"}}}},
{"name":"browser_navigate","description":"Load an address in the agent browser and wait for it. Bare words search the web.","inputSchema":{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}},
{"name":"browser_read","description":"Read the visible text of the page, or of one element, and a list of its links, buttons and fields with selectors.","inputSchema":{"type":"object","properties":{"selector":{"type":"string","description":"CSS selector to read only part of the page"},"max_chars":{"type":"integer","description":"Default 20000"}}}},
{"name":"browser_click","description":"Click an element by CSS selector or by its visible text, then wait for any page load.","inputSchema":{"type":"object","properties":{"selector":{"type":"string"},"text":{"type":"string","description":"Visible text of a link or button"}}}},
{"name":"browser_type","description":"Type text into a field like a user. Replaces the field's text unless clear is false. Set submit to press Enter after.","inputSchema":{"type":"object","properties":{"text":{"type":"string"},"selector":{"type":"string","description":"Field to type into. Default: the focused element"},"clear":{"type":"boolean","description":"Default true"},"submit":{"type":"boolean"}},"required":["text"]}},
{"name":"browser_press","description":"Press a key in the page: Enter, Tab, Escape, Backspace, Delete, Space, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home or End.","inputSchema":{"type":"object","properties":{"key":{"type":"string"}},"required":["key"]}},
{"name":"browser_eval","description":"Run JavaScript in the page and return the result as text. Promises are awaited.","inputSchema":{"type":"object","properties":{"script":{"type":"string"}},"required":["script"]}},
{"name":"browser_screenshot","description":"Take a picture of the visible page.","inputSchema":{"type":"object","properties":{}}},
{"name":"browser_back","description":"Go back one page.","inputSchema":{"type":"object","properties":{}}},
{"name":"browser_close","description":"Close the browser pane. Sign-ins are kept for next time.","inputSchema":{"type":"object","properties":{}}},
{"name":"youtube_signin","description":"Open the Google sign-in for YouTube in the browser pane so the user can sign in. The YouTube player and Shorts share that sign-in. Never type the user's password; let them sign in themselves.","inputSchema":{"type":"object","properties":{}}},
{"name":"notes_show","description":"Open the notes pane beside the terminal so the user sees it, or close it with close. pad: switch to that pad first. mode: edit or view (rendered markdown).","inputSchema":{"type":"object","properties":{"close":{"type":"boolean"},"pad":{"type":"string"},"mode":{"type":"string"}}}},
{"name":"notes_pads","description":"Manage the user's scratch pads (persistent markdown notes). action: list (default), create (name), rename (name, to; name defaults to the open pad), delete (name; the file moves to a trash folder), switch (name: show it in the notes pane). Returns the pads; * marks the open one.","inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["list","create","rename","delete","switch"]},"name":{"type":"string"},"to":{"type":"string"}}}},
{"name":"notes_read","description":"Read a scratch pad: the one open in the notes pane, or pad.","inputSchema":{"type":"object","properties":{"pad":{"type":"string"}}}},
{"name":"notes_write","description":"Replace a scratch pad's text, or add to the end with append. Uses the open pad unless pad names another; a new pad name creates it. An open pad shows the change at once.","inputSchema":{"type":"object","properties":{"text":{"type":"string"},"append":{"type":"boolean"},"pad":{"type":"string"}},"required":["text"]}},
{"name":"music","description":"Control the music app the user is playing (Spotify first, else any app in the Windows media controls) and read what is playing. action: status, toggle, play, pause, next, previous, sync_on or sync_off. Sync makes the terminal effects follow the beat.","inputSchema":{"type":"object","properties":{"action":{"type":"string"}},"required":["action"]}},
{"name":"notify","description":"Show a message banner in the ADHD window for a few seconds.","inputSchema":{"type":"object","properties":{"text":{"type":"string"},"seconds":{"type":"number","description":"1 to 30, default 5"}},"required":["text"]}}
])json";

inline int serve(){
    HANDLE in=GetStdHandle(STD_INPUT_HANDLE),out=GetStdHandle(STD_OUTPUT_HANDLE);
    wchar_t tab[32]{};
    GetEnvironmentVariableW(L"ADHD_TAB",tab,32);
    std::string caller;
    for(wchar_t c:std::wstring(tab))caller+=char(c);
    Json toolList;
    Json::parse(tools,toolList);
    auto send=[&](const Json& msg){
        std::string line=msg.dump()+"\n";
        DWORD n;
        WriteFile(out,line.data(),DWORD(line.size()),&n,nullptr);
    };
    auto reply=[&](const Json& id,Json result){
        send(Json::object().set("jsonrpc",Json::str("2.0")).set("id",id).set("result",std::move(result)));
    };
    auto fail=[&](const Json& id,int code,std::string message){
        send(Json::object().set("jsonrpc",Json::str("2.0")).set("id",id)
            .set("error",Json::object().set("code",Json::num(code)).set("message",Json::str(std::move(message)))));
    };
    auto handle=[&](const std::string& line){
        Json msg;
        if(!Json::parse(line,msg) || msg.type!=Json::Object){fail(Json(),-32700,"Parse error");return;}
        const Json& id=msg["id"];
        std::string method=msg["method"].text();
        if(!msg.has("id"))return; // notifications need no reply
        if(method=="initialize"){
            std::string version=msg["params"]["protocolVersion"].text("2025-06-18");
            reply(id,Json::object().set("protocolVersion",Json::str(version))
                .set("capabilities",Json::object().set("tools",Json::object()))
                .set("serverInfo",Json::object().set("name",Json::str("adhd")).set("version",Json::str("0.1.0")))
                .set("instructions",Json::str("Controls the tabs of the ADHD terminal this agent may be running in. Call list_tabs first; the entry with self=true is your own tab, so do not type into it or close it. The browser_* tools drive a browser pane the user watches live beside the terminal. notes_pads lists and manages the user's persistent scratch pads; notes_read and notes_write read and change them.")));
        }else if(method=="ping")reply(id,Json::object());
        else if(method=="tools/list")reply(id,Json::object().set("tools",toolList));
        else if(method=="tools/call"){
            const Json& params=msg["params"];
            Json request=Json::object().set("tool",params["name"]).set("caller",Json::str(caller));
            request.set("args",params["arguments"].type==Json::Object?params["arguments"]:Json::object());
            std::string raw;
            Json result;
            bool ok=false;
            std::string text;
            if(!call(request.dump(),raw))text="No ADHD window is running. Start ADHD.exe first.";
            else if(!Json::parse(raw,result))text="ADHD sent a reply that is not JSON.";
            else{ok=result["ok"].flag();text=result["text"].text();}
            Json content=Json::array().push(Json::object().set("type",Json::str("text")).set("text",Json::str(text)));
            if(ok && result.has("image"))
                content.push(Json::object().set("type",Json::str("image")).set("data",result["image"]).set("mimeType",result["mime"]));
            reply(id,Json::object().set("content",std::move(content)).set("isError",Json::boolean(!ok)));
        }else fail(id,-32601,"Method not found: "+method);
    };
    std::string buffer;
    char chunk[1<<16];
    DWORD n;
    while(ReadFile(in,chunk,sizeof(chunk),&n,nullptr) && n){
        buffer.append(chunk,n);
        size_t pos;
        while((pos=buffer.find('\n'))!=std::string::npos){
            std::string line=buffer.substr(0,pos);
            buffer.erase(0,pos+1);
            if(!line.empty() && line.back()=='\r')line.pop_back();
            if(line.find_first_not_of(" \t")!=std::string::npos)handle(line);
        }
    }
    return 0;
}

}
