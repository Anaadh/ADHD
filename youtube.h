#pragma once
#include "session.h"
#include <WebView2.h>
#include <WebView2EnvironmentOptions.h>
#include <wrl.h>
#include <shellapi.h>
#include <filesystem>
#include <fstream>
#include <functional>

// Corner YouTube player. A WebView2 child of the ADHD window shows a small
// local page. The page plays a link in a YouTube embed or asks for one.
struct Player {
    static constexpr const wchar_t* host=L"player.adhd.example";
    Microsoft::WRL::ComPtr<ICoreWebView2Environment> env;
    Microsoft::WRL::ComPtr<ICoreWebView2Controller> controller;
    Microsoft::WRL::ComPtr<ICoreWebView2> view;
    bool open=false,creating=false,fullscreen=false,shown=false,ready=false;
    bool shorts=false; // portrait Shorts feed that moves on by itself
    RECT corner{},whole{};
    std::wstring link;
    std::function<void()> onShorts,onSignIn,onChange;
    std::function<bool(UINT)> onHotkey; // Ctrl+Shift+key; true when ADHD used it
    std::function<void(std::wstring)> onError;

    ~Player(){if(controller)controller->Close();}
    static std::filesystem::path folder(const wchar_t* name){
        wchar_t base[MAX_PATH]{};
        if(!GetEnvironmentVariableW(L"LOCALAPPDATA",base,MAX_PATH))GetTempPathW(MAX_PATH,base);
        auto dir=std::filesystem::path(base)/L"ADHD"/name;
        std::error_code ec;
        std::filesystem::create_directories(dir,ec);
        return dir;
    }
    static std::wstring encode(std::wstring_view text){
        std::wstring out;
        for(unsigned char c:utf8(text)){
            if(isalnum(c)||c=='-'||c=='_'||c=='.'||c=='~')out+=wchar_t(c);
            else out+=std::format(L"%{:02X}",c);
        }
        return out;
    }
    // The page parses the link, so the address bar of the embed is never typed by hand.
    static void writePage(const std::filesystem::path& dir){
        std::ofstream(dir/L"player.html",std::ios::binary)<<R"html(<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;height:100%;background:#0d0a1a;overflow:hidden;font:13px "Segoe UI",sans-serif;color:#ece5ff}
iframe{border:0;width:100%;height:100%;display:block}
form{display:flex;flex-direction:column;align-items:center;justify-content:center;height:100%;gap:10px;margin:0}
input{width:80%;padding:8px 10px;border-radius:8px;border:1px solid #584674;background:#1d1733;color:#fff;outline:none;font:inherit}
input:focus{border-color:#ff5bad;box-shadow:0 0 14px #ff5bad55}
.t{color:#52f6ec;letter-spacing:.12em;font-weight:600;font-size:12px}
.h{color:#8f82ad;font-size:11px}
.e{color:#ff827f;min-height:1em;font-size:12px}
.s{color:#ff5bad;font-size:12px;text-decoration:none}
.s:hover{text-shadow:0 0 8px #ff5bad}
</style></head><body>
<form id="f"><div class="t">PASTE A YOUTUBE LINK</div><input id="u" placeholder="https://youtu.be/..." autofocus spellcheck="false"><div class="e" id="e"></div><a class="s" id="s" href="#">or watch Shorts</a><a class="s" id="g" href="#">Sign in to YouTube</a><div class="h">Ctrl+Shift+Y closes the player</div></form>
<script>
function parse(s){
  s=(s||'').trim();let id='',list='',start=0;
  try{
    const u=new URL(s),h=u.hostname.replace(/^(www|m|music)\./,'');
    if(h==='youtu.be')id=u.pathname.slice(1,12);
    else if(h.endsWith('youtube.com')||h.endsWith('youtube-nocookie.com')){
      id=u.searchParams.get('v')||'';
      const m=u.pathname.match(/^\/(shorts|embed|live|v)\/([\w-]{11})/);if(m)id=m[2];
    }else return null;
    list=u.searchParams.get('list')||'';
    const t=(u.searchParams.get('t')||u.searchParams.get('start')||'').match(/^(?:(\d+)h)?(?:(\d+)m)?(\d+)?s?$/);
    if(t)start=(+t[1]||0)*3600+(+t[2]||0)*60+(+t[3]||0);
  }catch(e){if(/^[\w-]{11}$/.test(s))id=s;}
  if(!/^[\w-]{11}$/.test(id))id='';
  return id||list?{id,list,start}:null;
}
function play(p){
  const q=new URLSearchParams({autoplay:'1',playsinline:'1',rel:'0',iv_load_policy:'3',modestbranding:'1',color:'white'});
  if(p.list)q.set('list',p.list);
  if(p.start)q.set('start',p.start);
  const f=document.createElement('iframe');
  f.allow='autoplay; encrypted-media; picture-in-picture; fullscreen';
  f.allowFullscreen=true;
  f.referrerPolicy='strict-origin-when-cross-origin';
  f.src='https://www.youtube.com/embed/'+(p.id||'videoseries')+'?'+q;
  document.body.replaceChildren(f);
}
const first=parse(new URLSearchParams(location.search).get('u'));
if(first)play(first);
document.getElementById('s').onclick=e=>{e.preventDefault();window.chrome.webview.postMessage('shorts');};
document.getElementById('g').onclick=e=>{e.preventDefault();window.chrome.webview.postMessage('signin');};
document.getElementById('f').onsubmit=e=>{
  e.preventDefault();
  const p=parse(document.getElementById('u').value);
  if(p)play(p);else document.getElementById('e').textContent='That is not a YouTube link.';
};
</script></body></html>
)html";
    }
    void fail(HRESULT hr){
        creating=open=false;
        if(onError)onError(hr==HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
            ?L"The YouTube player needs the Microsoft Edge WebView2 Runtime."
            :std::format(L"The YouTube player could not start (0x{:08X}).",unsigned(hr)));
        if(onChange)onChange();
    }
    void navigate(){
        if(!view)return;
        std::wstring url=std::format(L"https://{}/player.html",host);
        if(shorts)url=L"https://www.youtube.com/shorts/"+shortId(link);
        else if(!link.empty())url+=L"?u="+encode(link);
        view->Navigate(url.c_str());
        // An empty player asks for a link, so it takes the keyboard.
        if(link.empty() && !shorts)controller->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    }
    // The id of a youtube.com/shorts/ID link, or empty for the feed start.
    static std::wstring shortId(const std::wstring& url){
        size_t at=url.find(L"/shorts/");
        if(at==std::wstring::npos)return {};
        std::wstring id=url.substr(at+8,11);
        for(wchar_t c:id)if(!(iswalnum(c)||c==L'-'||c==L'_'))return {};
        return id.size()==11?id:std::wstring{};
    }
    void show(HWND parent,std::wstring url,bool feed=false){
        link=std::move(url);
        shorts=feed;
        open=true;
        if(controller){navigate();apply(true);return;}
        if(creating)return;
        creating=true;
        auto page=folder(L"player");
        writePage(page);
        using Microsoft::WRL::Callback;
        auto options=Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
        options->put_AdditionalBrowserArguments(L"--autoplay-policy=no-user-gesture-required");
        auto created=[this,parent,page](HRESULT r,ICoreWebView2Environment* e)->HRESULT{
            if(FAILED(r)||!e){fail(r);return S_OK;}
            env=e;
            HRESULT hr=env->CreateCoreWebView2Controller(parent,Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
                [this,page](HRESULT r,ICoreWebView2Controller* c)->HRESULT{
                    creating=false;
                    if(FAILED(r)||!c){fail(r);return S_OK;}
                    controller=c;
                    controller->get_CoreWebView2(&view);
                    setup(page);
                    if(!open){hide();return S_OK;}
                    navigate();
                    apply(true);
                    return S_OK;
                }).Get());
            if(FAILED(hr))fail(hr);
            return S_OK;
        };
        // Same profile and options as the browser pane: one YouTube sign-in covers both.
        HRESULT hr=CreateCoreWebView2EnvironmentWithOptions(nullptr,folder(L"Browser").c_str(),options.Get(),
            Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(created).Get());
        if(FAILED(hr))fail(hr);
    }
    void setup(const std::filesystem::path& page){
        using Microsoft::WRL::Callback;
        Microsoft::WRL::ComPtr<ICoreWebView2_3> v3;
        if(SUCCEEDED(view.As(&v3)))
            v3->SetVirtualHostNameToFolderMapping(host,page.c_str(),COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS);
        Microsoft::WRL::ComPtr<ICoreWebView2Settings> settings;
        if(SUCCEEDED(view->get_Settings(&settings))){
            settings->put_AreDevToolsEnabled(FALSE);
            settings->put_AreDefaultContextMenusEnabled(FALSE);
            settings->put_IsStatusBarEnabled(FALSE);
            settings->put_IsZoomControlEnabled(FALSE);
        }
        Microsoft::WRL::ComPtr<ICoreWebView2Controller2> c2;
        if(SUCCEEDED(controller.As(&c2)))c2->put_DefaultBackgroundColor({255,13,10,26});
        EventRegistrationToken token;
        // Shorts loop forever on their own. On youtube.com/shorts this script
        // turns the loop off and moves to the next Short when one ends.
        // Shorts show the video only: the YouTube page around it is hidden,
        // and the feed moves on by itself when a Short ends.
        view->AddScriptToExecuteOnDocumentCreated(LR"js((()=>{
  if(location.hostname!=='www.youtube.com')return;
  const css=`html,body{background:#000!important;overflow:hidden!important}
body *{visibility:hidden!important}
body *:has(video.adhd-on){transform:none!important;filter:none!important;contain:none!important;will-change:auto!important;clip-path:none!important}
video.adhd-on{visibility:visible!important;position:fixed!important;left:0!important;top:0!important;width:100vw!important;height:100vh!important;
  object-fit:cover!important;z-index:2147483646!important;background:#000!important;transform:none!important;cursor:pointer!important}
#adhd-ui,#adhd-ui *{visibility:visible!important}
#adhd-ui{position:fixed;inset:0;z-index:2147483647;pointer-events:none;font:600 12px "Segoe UI",sans-serif;color:#fff}
#adhd-bar{position:absolute;left:0;right:0;bottom:0;height:3px;background:#ffffff26}
#adhd-fill{height:100%;width:0;background:#ff5bad;box-shadow:0 0 8px #ff5bad}
#adhd-tip{position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);background:#000a;border-radius:20px;padding:8px 14px;opacity:0;transition:opacity .25s}
#adhd-tip.on{opacity:1}`;
  let ui,fill,tip,tipTimer=0;
  const show=t=>{if(!tip)return;tip.textContent=t;tip.classList.add('on');clearTimeout(tipTimer);tipTimer=setTimeout(()=>tip.classList.remove('on'),900);};
  addEventListener('DOMContentLoaded',()=>{
    if(!location.pathname.startsWith('/shorts'))return;
    const st=document.createElement('style');st.textContent=css;document.head.appendChild(st);
    ui=document.createElement('div');ui.id='adhd-ui';
    ui.innerHTML='<div id="adhd-bar"><div id="adhd-fill"></div></div><div id="adhd-tip"></div>';
    document.body.appendChild(ui);fill=ui.querySelector('#adhd-fill');tip=ui.querySelector('#adhd-tip');
    show('Click: pause · Wheel: next · M: mute');
  });
  let last=0,lastSrc='',moved=0,current=null;
  const go=down=>{
    if(Date.now()-moved<700)return;
    moved=Date.now();
    const b=document.querySelector(down?'#navigation-button-down button,button[aria-label="Next video"]':'#navigation-button-up button,button[aria-label="Previous video"]');
    if(b){b.click();return;}
    const k=down?'ArrowDown':'ArrowUp';
    document.dispatchEvent(new KeyboardEvent('keydown',{key:k,code:k,keyCode:down?40:38,which:down?40:38,bubbles:true}));
  };
  // The Short in view: the one playing, else the one nearest the middle.
  const pick=()=>{
    const all=[...document.querySelectorAll('video')];
    let v=all.find(v=>!v.paused&&v.readyState>1);
    if(!v){let best=1e9;for(const x of all){const r=x.getBoundingClientRect();if(!r.height)continue;const d=Math.abs(r.top+r.height/2-innerHeight/2);if(d<best){best=d;v=x;}}}
    return v;
  };
  setInterval(()=>{
    if(!location.pathname.startsWith('/shorts'))return;
    const v=pick();
    if(v!==current){if(current)current.classList.remove('adhd-on');current=v;if(v)v.classList.add('adhd-on');}
    if(!v||!(v.duration>0))return;
    v.loop=false;
    if(fill)fill.style.width=(100*v.currentTime/v.duration)+'%';
    const src=v.currentSrc||location.pathname;
    if(src!==lastSrc){lastSrc=src;last=0;}
    // Some players seek back to 0 instead of ending: treat a wrap as the end.
    if(!v.paused&&(v.ended||v.currentTime>=v.duration-.3||(last>v.duration-1.5&&v.currentTime<1)))go(true);
    last=v.currentTime;
  },200);
  document.addEventListener('ended',e=>{if(location.pathname.startsWith('/shorts')&&e.target.tagName==='VIDEO')go(true);},true);
  // The page under the video is hidden, so the video takes the clicks.
  document.addEventListener('click',e=>{
    if(!location.pathname.startsWith('/shorts')||!current||e.target!==current)return;
    e.preventDefault();e.stopPropagation();
    if(current.paused){current.play();show('▶');}else{current.pause();show('❚❚');}
  },true);
  document.addEventListener('wheel',e=>{
    if(!location.pathname.startsWith('/shorts'))return;
    e.preventDefault();e.stopPropagation();
    if(Math.abs(e.deltaY)>20)go(e.deltaY>0);
  },{capture:true,passive:false});
  document.addEventListener('keydown',e=>{
    if(!location.pathname.startsWith('/shorts')||!current)return;
    if(e.key==='m'||e.key==='M'){current.muted=!current.muted;show(current.muted?'Muted':'Sound on');e.preventDefault();e.stopPropagation();}
    if(e.key===' '){current.paused?current.play():current.pause();e.preventDefault();e.stopPropagation();}
  },true);
})();)js",nullptr);
        view->add_WebMessageReceived(Callback<ICoreWebView2WebMessageReceivedEventHandler>(
            [this](ICoreWebView2*,ICoreWebView2WebMessageReceivedEventArgs* a)->HRESULT{
                wchar_t* text=nullptr;
                if(SUCCEEDED(a->TryGetWebMessageAsString(&text)) && text){
                    if(std::wstring_view(text)==L"shorts" && onShorts)onShorts();
                    if(std::wstring_view(text)==L"signin" && onSignIn)onSignIn();
                    CoTaskMemFree(text);
                }
                return S_OK;
            }).Get(),&token);
        // ADHD hotkeys still work while the player has the keyboard.
        controller->add_AcceleratorKeyPressed(Microsoft::WRL::Callback<ICoreWebView2AcceleratorKeyPressedEventHandler>(
            [this](ICoreWebView2Controller*,ICoreWebView2AcceleratorKeyPressedEventArgs* a)->HRESULT{
                COREWEBVIEW2_KEY_EVENT_KIND kind;UINT key;
                a->get_KeyEventKind(&kind);a->get_VirtualKey(&key);
                if(kind==COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && onHotkey &&
                   (GetAsyncKeyState(VK_CONTROL)&0x8000) && (GetAsyncKeyState(VK_SHIFT)&0x8000) && onHotkey(key))
                    a->put_Handled(TRUE);
                return S_OK;
            }).Get(),&token);
        view->add_ContainsFullScreenElementChanged(Callback<ICoreWebView2ContainsFullScreenElementChangedEventHandler>(
            [this](ICoreWebView2* v,IUnknown*)->HRESULT{
                BOOL full=FALSE;v->get_ContainsFullScreenElement(&full);
                fullscreen=full;apply(true);
                if(onChange)onChange();
                return S_OK;
            }).Get(),&token);
        // "Watch on YouTube" and other links open in the default browser.
        view->add_NewWindowRequested(Callback<ICoreWebView2NewWindowRequestedEventHandler>(
            [](ICoreWebView2*,ICoreWebView2NewWindowRequestedEventArgs* a)->HRESULT{
                wchar_t* uri=nullptr;
                if(SUCCEEDED(a->get_Uri(&uri)) && uri){
                    if(std::wstring_view(uri).starts_with(L"https://"))ShellExecuteW(nullptr,L"open",uri,nullptr,nullptr,SW_SHOWNORMAL);
                    CoTaskMemFree(uri);
                }
                a->put_Handled(TRUE);
                return S_OK;
            }).Get(),&token);
        ready=true;
    }
    void hide(){
        open=fullscreen=shown=ready=shorts=false;
        if(controller)controller->Close();
        controller.Reset();view.Reset();
        if(onChange)onChange();
    }
    // corner: normal bounds. full: whole client area for video fullscreen.
    void place(RECT normal,RECT full){corner=normal;whole=full;apply(true);}
    // Hidden while the settings panel is open, since a child window covers drawing.
    void visible(bool on){if(on!=shown)apply(on);}
    void apply(bool on){
        if(!controller)return;
        shown=on && open;
        controller->put_Bounds(fullscreen?whole:corner);
        controller->put_IsVisible(shown);
    }
    bool framed()const{return ready && shown && !fullscreen;}
};
