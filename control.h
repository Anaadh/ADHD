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
                        done.wait_for(guard,std::chrono::seconds(10),[&]{return job.finished||stop.load();});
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

inline const char* tools=R"json([
{"name":"list_tabs","description":"List the tabs in the ADHD terminal window. Each entry has id, index, title, active, unread (printed output while in the background) and self (the tab this agent runs in).","inputSchema":{"type":"object","properties":{}}},
{"name":"new_tab","description":"Open a new shell tab. Optionally run a command in it, start it in a folder and give it a title. Returns the new tab id.","inputSchema":{"type":"object","properties":{"title":{"type":"string","description":"Tab label"},"command":{"type":"string","description":"Command to type into the new shell and run"},"cwd":{"type":"string","description":"Absolute starting folder"},"focus":{"type":"boolean","description":"Switch to the new tab (default true)"}}}},
{"name":"close_tab","description":"Close a tab and end its shell. Closing the agent's own tab requires force.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"force":{"type":"boolean"}},"required":["id"]}},
{"name":"select_tab","description":"Switch the window to a tab.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}},
{"name":"rename_tab","description":"Change a tab's label.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"title":{"type":"string"}},"required":["id","title"]}},
{"name":"send_text","description":"Type text into a tab's shell as keyboard input. Newlines become Enter. Set enter to press Enter after the text.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"text":{"type":"string"},"enter":{"type":"boolean"}},"required":["id","text"]}},
{"name":"read_tab","description":"Read the visible screen text of a tab.","inputSchema":{"type":"object","properties":{"id":{"type":"integer"},"lines":{"type":"integer","description":"Only the last N non-empty lines"}},"required":["id"]}},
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
                .set("instructions",Json::str("Controls the tabs of the ADHD terminal this agent may be running in. Call list_tabs first; the entry with self=true is your own tab, so do not type into it or close it.")));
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
            reply(id,Json::object()
                .set("content",Json::array().push(Json::object().set("type",Json::str("text")).set("text",Json::str(text))))
                .set("isError",Json::boolean(!ok)));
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
