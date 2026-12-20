#pragma once
#include "session.h"
#include <WebView2.h>
#include <WebView2EnvironmentOptions.h>
#include <wrl.h>
#include <filesystem>
#include <functional>
#include <memory>

// Agent browser. A WebView2 pane docked on the right of the ADHD window.
// Agents drive it through MCP tools; the user watches it live and can also
// click and type in it. It keeps its own profile, so sign-ins persist.
struct Browser {
    Microsoft::WRL::ComPtr<ICoreWebView2Environment> env;
    Microsoft::WRL::ComPtr<ICoreWebView2Controller> controller;
    Microsoft::WRL::ComPtr<ICoreWebView2> view;
    bool open=false,creating=false,ready=false,shown=false,loading=false,lastOk=true;
    // A newer navigation cancels an older one. Only the latest one decides
    // whether the page is still loading.
    int starts=0;
    UINT64 latest=0;
    RECT bounds{};
    std::wstring url,title,pending;
    std::function<void()> onChange;
    std::function<bool(UINT)> onHotkey;
    std::function<void(std::wstring)> onError;

    ~Browser(){if(controller)controller->Close();}
    static std::filesystem::path profile(){
        wchar_t base[MAX_PATH]{};
        if(!GetEnvironmentVariableW(L"LOCALAPPDATA",base,MAX_PATH))GetTempPathW(MAX_PATH,base);
        auto dir=std::filesystem::path(base)/L"ADHD"/L"Browser";
        std::error_code ec;
        std::filesystem::create_directories(dir,ec);
        return dir;
    }
    // Bare words become a search; a host name gets https://.
    static std::wstring address(std::wstring in){
        while(!in.empty() && iswspace(in.back()))in.pop_back();
        while(!in.empty() && iswspace(in.front()))in.erase(in.begin());
        if(in.empty())return L"about:blank";
        if(in.find(L"://")!=std::wstring::npos || in.starts_with(L"about:") || in.starts_with(L"data:"))return in;
        if(in.find(L' ')==std::wstring::npos && in.find(L'.')!=std::wstring::npos)return L"https://"+in;
        if(in.starts_with(L"localhost"))return L"http://"+in;
        std::wstring q;
        for(unsigned char c:utf8(in)){
            if(isalnum(c)||c=='-'||c=='_'||c=='.'||c=='~')q+=wchar_t(c);
            else if(c==' ')q+=L'+';
            else q+=std::format(L"%{:02X}",c);
        }
        return L"https://www.bing.com/search?q="+q;
    }
    void fail(HRESULT hr){
        creating=open=false;
        if(onError)onError(hr==HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
            ?L"The browser needs the Microsoft Edge WebView2 Runtime."
            :std::format(L"The browser could not start (0x{:08X}).",unsigned(hr)));
        if(onChange)onChange();
    }
    void show(HWND parent,std::wstring to={}){
        open=true;
        if(!to.empty())pending=address(to);
        if(controller){
            if(!pending.empty()){view->Navigate(pending.c_str());pending.clear();}
            apply(true);
            return;
        }
        if(creating)return;
        creating=true;
        using Microsoft::WRL::Callback;
        auto options=Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
        // Must match the YouTube player, which shares this profile.
        options->put_AdditionalBrowserArguments(L"--autoplay-policy=no-user-gesture-required");
        auto created=[this,parent](HRESULT r,ICoreWebView2Environment* e)->HRESULT{
            if(FAILED(r)||!e){fail(r);return S_OK;}
            env=e;
            HRESULT hr=env->CreateCoreWebView2Controller(parent,Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
                [this](HRESULT r,ICoreWebView2Controller* c)->HRESULT{
                    creating=false;
                    if(FAILED(r)||!c){fail(r);return S_OK;}
                    controller=c;
                    controller->get_CoreWebView2(&view);
                    setup();
                    if(!open){hide();return S_OK;}
                    std::wstring to=pending.empty()?L"https://www.bing.com/":pending;
                    pending.clear();
                    view->Navigate(to.c_str());
                    apply(true);
                    return S_OK;
                }).Get());
            if(FAILED(hr))fail(hr);
            return S_OK;
        };
        HRESULT hr=CreateCoreWebView2EnvironmentWithOptions(nullptr,profile().c_str(),options.Get(),
            Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(created).Get());
        if(FAILED(hr))fail(hr);
    }
    void setup(){
        using Microsoft::WRL::Callback;
        Microsoft::WRL::ComPtr<ICoreWebView2Controller2> c2;
        if(SUCCEEDED(controller.As(&c2)))c2->put_DefaultBackgroundColor({255,13,10,26});
        Microsoft::WRL::ComPtr<ICoreWebView2Settings> settings;
        if(SUCCEEDED(view->get_Settings(&settings)))settings->put_IsStatusBarEnabled(FALSE);
        EventRegistrationToken token;
        auto changed=[this]{if(onChange)onChange();};
        view->add_SourceChanged(Callback<ICoreWebView2SourceChangedEventHandler>(
            [this,changed](ICoreWebView2* v,ICoreWebView2SourceChangedEventArgs*)->HRESULT{
                wchar_t* s=nullptr;
                if(SUCCEEDED(v->get_Source(&s)) && s){url=s;CoTaskMemFree(s);}
                changed();return S_OK;
            }).Get(),&token);
        view->add_DocumentTitleChanged(Callback<ICoreWebView2DocumentTitleChangedEventHandler>(
            [this,changed](ICoreWebView2* v,IUnknown*)->HRESULT{
                wchar_t* s=nullptr;
                if(SUCCEEDED(v->get_DocumentTitle(&s)) && s){title=s;CoTaskMemFree(s);}
                changed();return S_OK;
            }).Get(),&token);
        view->add_NavigationStarting(Callback<ICoreWebView2NavigationStartingEventHandler>(
            [this,changed](ICoreWebView2*,ICoreWebView2NavigationStartingEventArgs* a)->HRESULT{
                a->get_NavigationId(&latest);
                ++starts;loading=true;changed();return S_OK;
            }).Get(),&token);
        view->add_NavigationCompleted(Callback<ICoreWebView2NavigationCompletedEventHandler>(
            [this,changed](ICoreWebView2*,ICoreWebView2NavigationCompletedEventArgs* a)->HRESULT{
                UINT64 id=0;a->get_NavigationId(&id);
                if(id!=latest)return S_OK;
                BOOL ok=FALSE;a->get_IsSuccess(&ok);
                lastOk=ok;loading=false;changed();return S_OK;
            }).Get(),&token);
        controller->add_AcceleratorKeyPressed(Microsoft::WRL::Callback<ICoreWebView2AcceleratorKeyPressedEventHandler>(
            [this](ICoreWebView2Controller*,ICoreWebView2AcceleratorKeyPressedEventArgs* a)->HRESULT{
                COREWEBVIEW2_KEY_EVENT_KIND kind;UINT key;
                a->get_KeyEventKind(&kind);a->get_VirtualKey(&key);
                if(kind==COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && onHotkey &&
                   (GetAsyncKeyState(VK_CONTROL)&0x8000) && (GetAsyncKeyState(VK_SHIFT)&0x8000) && onHotkey(key))
                    a->put_Handled(TRUE);
                return S_OK;
            }).Get(),&token);
        // Pop-ups open in the same pane, so the agent never loses the page.
        view->add_NewWindowRequested(Callback<ICoreWebView2NewWindowRequestedEventHandler>(
            [this](ICoreWebView2*,ICoreWebView2NewWindowRequestedEventArgs* a)->HRESULT{
                wchar_t* uri=nullptr;
                if(SUCCEEDED(a->get_Uri(&uri)) && uri){view->Navigate(uri);CoTaskMemFree(uri);}
                a->put_Handled(TRUE);
                return S_OK;
            }).Get(),&token);
        ready=true;
    }
    void hide(){
        open=ready=shown=loading=false;
        if(controller)controller->Close();
        controller.Reset();view.Reset();
        url.clear();title.clear();
        if(onChange)onChange();
    }
    void place(RECT r){bounds=r;apply(true);}
    void visible(bool on){if(on!=shown)apply(on);}
    void apply(bool on){
        if(!controller)return;
        shown=on && open;
        controller->put_Bounds(bounds);
        controller->put_IsVisible(shown);
    }
    // Chrome DevTools Protocol call. The reply arrives later on the UI thread;
    // the shared state outlives a caller that stopped waiting.
    struct Reply {bool done=false;HRESULT hr=E_PENDING;std::string json;};
    std::shared_ptr<Reply> devtools(const wchar_t* method,const std::string& params){
        auto reply=std::make_shared<Reply>();
        if(!view){reply->done=true;reply->hr=E_NOT_VALID_STATE;return reply;}
        HRESULT hr=view->CallDevToolsProtocolMethod(method,wide(params).c_str(),
            Microsoft::WRL::Callback<ICoreWebView2CallDevToolsProtocolMethodCompletedHandler>(
                [reply](HRESULT r,LPCWSTR json)->HRESULT{
                    reply->hr=r;
                    if(json)reply->json=utf8(json);
                    reply->done=true;
                    return S_OK;
                }).Get());
        if(FAILED(hr)){reply->done=true;reply->hr=hr;}
        return reply;
    }
};
