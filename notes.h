#pragma once
#include "session.h"
#include "json.h"
#include <WebView2.h>
#include <WebView2EnvironmentOptions.h>
#include <wrl.h>
#include <shellapi.h>
#include <filesystem>
#include <fstream>
#include <functional>
#include <sstream>

// Scratch pads docked on the right. Each pad is a markdown file in
// %LOCALAPPDATA%\ADHD\notes; current.txt names the open one, and a pad
// saves a moment after each change. Deleted pads move to notes\trash.
struct Notes {
    static constexpr const wchar_t* host=L"notes.adhd.example";
    Microsoft::WRL::ComPtr<ICoreWebView2Environment> env;
    Microsoft::WRL::ComPtr<ICoreWebView2Controller> controller;
    Microsoft::WRL::ComPtr<ICoreWebView2> view;
    bool open=false,creating=false,ready=false,shown=false;
    RECT bounds{};
    std::function<void()> onChange;
    std::function<bool(UINT)> onHotkey;
    std::function<void(std::wstring)> onError;

    ~Notes(){if(controller)controller->Close();}
    static std::filesystem::path folder(){
        wchar_t base[MAX_PATH]{};
        if(!GetEnvironmentVariableW(L"LOCALAPPDATA",base,MAX_PATH))GetTempPathW(MAX_PATH,base);
        auto dir=std::filesystem::path(base)/L"ADHD"/L"notes";
        std::error_code ec;
        std::filesystem::create_directories(dir,ec);
        return dir;
    }
    // A pad name becomes a file name: keep letters, digits, spaces, - _ .
    static std::wstring clean(std::wstring_view raw){
        std::wstring out;
        for(wchar_t c:raw){
            if(iswalnum(c)||c==L' '||c==L'-'||c==L'_'||c==L'.')out+=c;
            if(out.size()>=48)break;
        }
        while(!out.empty() && (out.back()==L' '||out.back()==L'.'))out.pop_back();
        while(!out.empty() && (out.front()==L' '||out.front()==L'.'))out.erase(0,1);
        return out;
    }
    static std::vector<std::wstring> pads(){
        std::vector<std::wstring> out;
        std::error_code ec;
        for(auto& e:std::filesystem::directory_iterator(folder(),ec))
            if(e.is_regular_file() && e.path().extension()==L".md")out.push_back(e.path().stem().wstring());
        std::ranges::sort(out,[](auto& a,auto& b){return _wcsicmp(a.c_str(),b.c_str())<0;});
        return out;
    }
    // The pad with this name, ignoring case, or empty when there is none.
    static std::wstring find(std::wstring_view name){
        std::wstring want=clean(name);
        for(auto& p:pads())if(_wcsicmp(p.c_str(),want.c_str())==0)return p;
        return {};
    }
    static std::wstring current(){
        std::wifstream in(folder()/L"current.txt");
        std::wstring name;std::getline(in,name);
        name=clean(name);
        if(name.empty() || !std::filesystem::exists(folder()/(name+L".md"))){
            auto all=pads();
            name=all.empty()?L"notes":all.front();
        }
        return name;
    }
    static void select(const std::wstring& name){
        std::wofstream(folder()/L"current.txt",std::ios::trunc)<<name;
        writeList();
    }
    static std::filesystem::path file(const std::wstring& name=current()){return folder()/(name+L".md");}
    static std::string load(const std::wstring& name=current()){
        std::ifstream in(file(name),std::ios::binary);
        std::stringstream s;s<<in.rdbuf();
        return s.str();
    }
    // Write a temporary file, then replace, so a crash never leaves half a note.
    static bool save(const std::string& text,const std::wstring& name=current()){
        if(clean(name).empty())return false;
        auto tmp=folder()/(name+L".md.tmp");
        {
            std::ofstream out(tmp,std::ios::binary|std::ios::trunc);
            out<<text;
            if(!out)return false;
        }
        return MoveFileExW(tmp.c_str(),file(name).c_str(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)!=0;
    }
    // pads.json tells the page which pads exist and which is open.
    static void writeList(){
        Json list=Json::array();
        for(auto& p:pads())list.push(Json::str(utf8(p)));
        std::ofstream(folder()/L"pads.json",std::ios::binary|std::ios::trunc)<<
            Json::object().set("current",Json::str(utf8(current()))).set("pads",std::move(list)).dump();
    }
    // Pad management. Each returns an empty string or the reason it failed.
    static std::wstring create(std::wstring_view raw){
        std::wstring name=clean(raw);
        if(name.empty())return L"Give the pad a name made of letters or digits.";
        if(!find(name).empty())return L"A pad named "+name+L" already exists.";
        if(!save("",name))return L"The pad could not be created.";
        select(name);return {};
    }
    static std::wstring rename(std::wstring_view from,std::wstring_view raw){
        std::wstring old=find(from),name=clean(raw);
        if(old.empty())return L"There is no pad named "+std::wstring(from)+L".";
        if(name.empty())return L"Give the pad a name made of letters or digits.";
        auto other=find(name);
        if(!other.empty() && _wcsicmp(other.c_str(),old.c_str())!=0)return L"A pad named "+name+L" already exists.";
        bool wasCurrent=old==current();
        if(!MoveFileExW(file(old).c_str(),file(name).c_str(),MOVEFILE_REPLACE_EXISTING))return L"The pad could not be renamed.";
        if(wasCurrent)select(name);else writeList();
        return {};
    }
    static std::wstring remove(std::wstring_view raw){
        std::wstring name=find(raw);
        if(name.empty())return L"There is no pad named "+std::wstring(raw)+L".";
        auto trash=folder()/L"trash";
        std::error_code ec;
        std::filesystem::create_directories(trash,ec);
        SYSTEMTIME st;GetLocalTime(&st);
        auto to=trash/std::format(L"{}-{:04}{:02}{:02}-{:02}{:02}{:02}.md",name,st.wYear,st.wMonth,st.wDay,st.wHour,st.wMinute,st.wSecond);
        if(!MoveFileExW(file(name).c_str(),to.c_str(),MOVEFILE_REPLACE_EXISTING))return L"The pad could not be deleted.";
        if(pads().empty())save("",L"notes");
        select(current());
        return {};
    }
    static void writePage(){
        std::ofstream(folder()/L"notes.html",std::ios::binary)<<
R"html(<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;height:100%;background:#120d22;color:#ece5ff;overflow:hidden}
body{display:flex;flex-direction:column;font:13px "Segoe UI",sans-serif}
header{display:flex;align-items:center;gap:6px;padding:7px 10px;background:#19132f;border-bottom:1px solid #37254f}
.t{color:#52f6ec;letter-spacing:.14em;font-weight:600;font-size:11px;margin-right:6px}
header button{background:#241b3d;color:#b0a2cc;border:0;border-radius:6px;padding:3px 9px;font:600 11px "Segoe UI";cursor:pointer}
header button.on{background:#ff5bad;color:#19132f}
header button:hover:not(.on){background:#31244f;color:#fff}
.st{color:#8f82ad;font-size:11px;min-width:42px;text-align:right}
#pad{min-width:60px;flex:1 1 auto;background:#241b3d;color:#ece5ff;border:1px solid #37254f;border-radius:6px;padding:2px 4px;font:600 11px "Segoe UI";outline:none}
#pad:focus{border-color:#52f6ec}
header button.ic{padding:3px 7px}
.st.dirty{color:#ff5bad}
main{flex:1;position:relative;overflow:hidden}
.mono{font:14px/1.6 "JetBrainsMonoNL Nerd Font Mono","JetBrains Mono",Consolas,monospace;tab-size:4;white-space:pre-wrap;word-wrap:break-word;overflow-wrap:anywhere}
#hl,#n{position:absolute;inset:0;margin:0;padding:12px 14px;box-sizing:border-box;overflow:auto}
#hl{color:#d8ccf5;pointer-events:none}
#n{resize:none;border:0;outline:none;background:transparent;color:transparent;caret-color:#ff5bad}
#n::selection{background:#ff5bad44;color:transparent}
#n::placeholder{color:#5d4f7d}
.h{color:#ff5bad;font-weight:700}.h1{color:#ff5bad}.h2{color:#ff7fc0}.h3{color:#ffa3d2}
.m{color:#52f6ec;font-weight:700}.b{color:#fff;font-weight:700}.i{color:#f2ecff;font-style:italic}
.c{color:#ffc47e;background:#2a1f42;border-radius:3px}.q{color:#a99bd0;font-style:italic}
.l{color:#7fb4ff}.d{color:#6f6290}.x{color:#6f6290;text-decoration:line-through}.f{color:#ffc47e}
#view{position:absolute;inset:0;overflow:auto;padding:6px 18px 24px;box-sizing:border-box;font:14px/1.6 "Segoe UI",sans-serif;color:#ece5ff}
#view h1,#view h2,#view h3,#view h4{margin:.9em 0 .35em;line-height:1.25}
#view h1{font-size:1.6em;color:#ff5bad;text-shadow:0 0 14px #ff5bad55}
#view h2{font-size:1.3em;color:#ff7fc0;border-bottom:1px solid #37254f;padding-bottom:.2em}
#view h3{font-size:1.1em;color:#52f6ec}#view h4{font-size:1em;color:#b0a2cc}
#view p{margin:.45em 0}#view ul,#view ol{margin:.3em 0;padding-left:1.5em}#view li{margin:.12em 0}
#view li::marker{color:#52f6ec}
#view li.task{list-style:none;margin-left:-1.3em}
#view li.task input{accent-color:#ff5bad;margin:0 .45em 0 0;vertical-align:-1px;cursor:pointer}
#view li.done>span{color:#6f6290;text-decoration:line-through}
#view code{font:12.5px "JetBrains Mono",Consolas,monospace;color:#ffc47e;background:#241b3d;padding:1px 5px;border-radius:4px}
#view pre{background:#1a1433;border:1px solid #37254f;border-radius:8px;padding:10px 12px;overflow:auto}
#view pre code{background:none;padding:0;color:#e8defc}
#view blockquote{margin:.5em 0;padding:.2em .9em;border-left:3px solid #ff5bad;color:#b0a2cc;background:#1a1433;border-radius:0 6px 6px 0}
#view a{color:#7fb4ff}#view hr{border:0;border-top:1px solid #37254f;margin:1em 0}
#view table{border-collapse:collapse;margin:.5em 0}#view th,#view td{border:1px solid #37254f;padding:4px 9px}#view th{background:#1a1433;color:#52f6ec}
#view .empty{color:#5d4f7d;font-style:italic;margin-top:1em}
::-webkit-scrollbar{width:8px}::-webkit-scrollbar-thumb{background:#37254f;border-radius:4px}
.hide{display:none!important}
</style></head><body>
<header><select id="pad" title="Switch pad"></select><button class="ic" id="bn" title="New pad">+</button><button class="ic" id="br" title="Rename pad">&#9998;</button><button class="ic" id="bd" title="Delete pad">&#128465;</button><button id="be">Edit</button><button id="bv">View</button><span class="st" id="st">saved</span></header>
<main>
<pre id="hl" class="mono" aria-hidden="true"></pre>
<textarea id="n" class="mono" spellcheck="false" placeholder="# Write anything&#10;- bullets with -&#10;- [ ] tasks with [ ]&#10;**bold**, *italic*, `code`&#10;&#10;Ctrl+E switches Edit and View. It saves by itself."></textarea>
<div id="view" class="hide"></div>
</main>
<script>
const n=document.getElementById('n'),hl=document.getElementById('hl'),view=document.getElementById('view'),st=document.getElementById('st');
let timer=0,last='',mode=localStorage.getItem('mode')||'edit';
const esc=s=>s.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
// Inline markdown for the source highlight. Markers stay visible.
function hlInline(s){
  return esc(s)
    .replace(/(`[^`]+`)/g,'<span class="c">$1</span>')
    .replace(/(\*\*|__)(?=\S)(.+?)\1/g,'<span class="d">$1</span><span class="b">$2</span><span class="d">$1</span>')
    .replace(/(^|[^*\w])([*_])(?=\S)([^*_]+?)\2(?![*\w])/g,'$1<span class="d">$2</span><span class="i">$3</span><span class="d">$2</span>')
    .replace(/(~~)(.+?)~~/g,'<span class="x">$1$2~~</span>')
    .replace(/(\[[^\]]*\]\([^)]*\))/g,'<span class="l">$1</span>')
    .replace(/(^|\s)(https?:\/\/\S+)/g,'$1<span class="l">$2</span>');
}
function highlight(){
  let fence=false;
  hl.innerHTML=n.value.split('\n').map(line=>{
    if(/^\s*```/.test(line)){fence=!fence;return '<span class="f">'+esc(line)+'</span>';}
    if(fence)return '<span class="c">'+esc(line)+'</span>';
    let m;
    if(m=line.match(/^(#{1,6})(\s.*)?$/))return '<span class="h h'+Math.min(3,m[1].length)+'">'+esc(line)+'</span>';
    if(/^\s*([-*_])(\s*\1){2,}\s*$/.test(line))return '<span class="d">'+esc(line)+'</span>';
    if(m=line.match(/^(\s*>+\s?)(.*)$/))return '<span class="m">'+esc(m[1])+'</span><span class="q">'+hlInline(m[2])+'</span>';
    if(m=line.match(/^(\s*)([-*+]|\d+[.)])(\s+)(\[[ xX]\])?(\s*)(.*)$/)){
      const done=m[4]&&/x/i.test(m[4]);
      return esc(m[1])+'<span class="m">'+esc(m[2])+'</span>'+m[3]+(m[4]?'<span class="m">'+esc(m[4])+'</span>':'')+m[5]+(done?'<span class="x">'+esc(m[6])+'</span>':hlInline(m[6]));
    }
    return hlInline(line);
  }).join('\n')+'\n';
  hl.scrollTop=n.scrollTop;
}
// Inline markdown for the rendered view.
function inline(s){
  const codes=[];
  s=esc(s).replace(/`([^`]+)`/g,(_,c)=>'\u0000'+(codes.push(c)-1)+'\u0000');
  s=s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g,(_,t,u)=>/^(https?:|mailto:)/i.test(u)?'<a href="'+u+'" target="_blank">'+t+'</a>':t)
     .replace(/(^|[\s(])(https?:\/\/[^\s<]+)/g,'$1<a href="$2" target="_blank">$2</a>')
     .replace(/(\*\*|__)(?=\S)(.+?)\1/g,'<b>$2</b>')
     .replace(/(^|[^*\w])([*_])(?=\S)([^*_]+?)\2(?![*\w])/g,'$1<i>$3</i>')
     .replace(/~~(.+?)~~/g,'<s>$1</s>');
  return s.replace(/\u0000(\d+)\u0000/g,(_,i)=>'<code>'+codes[i]+'</code>');
}
function render(){
  const lines=n.value.split('\n');let out='',i=0,para=[];
  const flush=()=>{if(para.length){out+='<p>'+para.map(inline).join('<br>')+'</p>';para=[];}};
  while(i<lines.length){
    const line=lines[i];let m;
    if(/^\s*```/.test(line)){flush();const body=[];i++;while(i<lines.length&&!/^\s*```/.test(lines[i]))body.push(lines[i++]);i++;out+='<pre><code>'+esc(body.join('\n'))+'</code></pre>';continue;}
    if(!line.trim()){flush();i++;continue;}
    if(m=line.match(/^(#{1,6})\s+(.*)$/)){flush();const k=Math.min(4,m[1].length);out+='<h'+k+'>'+inline(m[2])+'</h'+k+'>';i++;continue;}
    if(/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)){flush();out+='<hr>';i++;continue;}
    if(/^\s*>/.test(line)){flush();const q=[];while(i<lines.length&&/^\s*>/.test(lines[i]))q.push(lines[i++].replace(/^\s*>\s?/,''));out+='<blockquote>'+q.map(inline).join('<br>')+'</blockquote>';continue;}
    if(/^\s*\|.*\|\s*$/.test(line)&&i+1<lines.length&&/^\s*\|[\s:|-]+\|\s*$/.test(lines[i+1])){
      flush();const cells=l=>l.trim().replace(/^\||\|$/g,'').split('|').map(c=>inline(c.trim()));
      out+='<table><tr>'+cells(line).map(c=>'<th>'+c+'</th>').join('')+'</tr>';i+=2;
      while(i<lines.length&&/^\s*\|.*\|\s*$/.test(lines[i]))out+='<tr>'+cells(lines[i++]).map(c=>'<td>'+c+'</td>').join('')+'</tr>';
      out+='</table>';continue;
    }
    if(/^\s*([-*+]|\d+[.)])\s+/.test(line)){
      flush();
      // Nested lists by indent.
      const stack=[];
      while(i<lines.length&&(m=lines[i].match(/^(\s*)([-*+]|\d+[.)])\s+(\[[ xX]\]\s*)?(.*)$/))){
        const depth=m[1].replace(/\t/g,'    ').length,tag=/\d/.test(m[2])?'ol':'ul';
        while(stack.length&&depth<stack[stack.length-1].d){out+='</li></'+stack.pop().t+'>';}
        if(!stack.length||depth>stack[stack.length-1].d){out+='<'+tag+(tag==='ol'?' start="'+parseInt(m[2])+'"':'')+'>';stack.push({d:depth,t:tag});}
        else out+='</li>';
        if(m[3]){const done=/x/i.test(m[3]);out+='<li class="task'+(done?' done':'')+'"><input type="checkbox" data-line="'+i+'"'+(done?' checked':'')+'><span>'+inline(m[4])+'</span>';}
        else out+='<li>'+inline(m[4]);
        i++;
      }
      while(stack.length)out+='</li></'+stack.pop().t+'>';
      continue;
    }
    para.push(line);i++;
  }
  flush();
  view.innerHTML=out||'<div class="empty">Nothing here yet. Press Ctrl+E to write.</div>';
}
view.addEventListener('change',e=>{
  const box=e.target;if(box.type!=='checkbox')return;
  const lines=n.value.split('\n'),k=+box.dataset.line;
  lines[k]=lines[k].replace(/\[[ xX]\]/,box.checked?'[x]':'[ ]');
  n.value=lines.join('\n');changed();render();
});
function setMode(m){
  mode=m;localStorage.setItem('mode',m);
  document.getElementById('be').className=m==='edit'?'on':'';
  document.getElementById('bv').className=m==='view'?'on':'';
  n.classList.toggle('hide',m!=='edit');hl.classList.toggle('hide',m!=='edit');view.classList.toggle('hide',m!=='view');
  if(m==='view')render();else{highlight();n.focus();}
}
document.getElementById('be').onclick=()=>setMode('edit');
document.getElementById('bv').onclick=()=>setMode('view');
function saved(){st.textContent='saved';st.className='st';}
function send(){clearTimeout(timer);timer=0;if(n.value===last)return saved();last=n.value;window.chrome.webview.postMessage(JSON.stringify({save:n.value,pad:cur}));saved();}
function changed(){highlight();st.textContent='editing';st.className='st dirty';clearTimeout(timer);timer=setTimeout(send,400);}
// Replace the selection like typing does, so undo still works.
function put(text,selStart,selEnd){document.execCommand('insertText',false,text);if(selStart!==undefined){n.selectionStart=selStart;n.selectionEnd=selEnd??selStart;}}
function lineRange(){
  const v=n.value,a=v.lastIndexOf('\n',n.selectionStart-1)+1;
  let b=v.indexOf('\n',n.selectionEnd-(n.selectionEnd>n.selectionStart&&v[n.selectionEnd-1]==='\n'?1:0));if(b<0)b=v.length;
  return [a,b];
}
function wrap(mark){
  const a=n.selectionStart,b=n.selectionEnd,sel=n.value.slice(a,b);
  put(mark+sel+mark,a+mark.length,b+mark.length);
}
n.addEventListener('input',changed);
n.addEventListener('scroll',()=>{hl.scrollTop=n.scrollTop;});
n.addEventListener('blur',send);
n.addEventListener('keydown',e=>{
  const v=n.value;
  if(e.key==='Enter'&&!e.shiftKey&&!e.ctrlKey&&n.selectionStart===n.selectionEnd){
    const a=v.lastIndexOf('\n',n.selectionStart-1)+1,line=v.slice(a,n.selectionStart);
    const m=line.match(/^(\s*)([-*+]|(\d+)([.)]))(\s+)(\[[ xX]\]\s+)?(.*)$/);
    if(m){
      e.preventDefault();
      if(!m[7].trim()){ // empty item ends the list
        n.selectionStart=a;put('');return;
      }
      const marker=m[3]?(+m[3]+1)+m[4]:m[2];
      put('\n'+m[1]+marker+m[5]+(m[6]?'[ ] ':''));return;
    }
    const q=line.match(/^(\s*>+\s?)/);
    if(q){e.preventDefault();put('\n'+q[1]);return;}
  }
  if(e.key==='Tab'){
    e.preventDefault();
    const [a,b]=lineRange(),block=v.slice(a,b),s0=n.selectionStart,s1=n.selectionEnd;
    const multi=block.includes('\n')||/^\s*([-*+]|\d+[.)])\s/.test(block);
    if(!multi&&!e.shiftKey){put('    ');return;}
    const lines=block.split('\n');
    const next=lines.map(l=>e.shiftKey?l.replace(/^( {1,4}|\t)/,''):'    '+l).join('\n');
    n.selectionStart=a;n.selectionEnd=b;
    put(next,Math.max(a,s0+(e.shiftKey?Math.min(0,next.length-block.length):4)),s1+next.length-block.length);
    return;
  }
  if(e.ctrlKey&&!e.shiftKey&&!e.altKey){
    const k=e.key.toLowerCase();
    if(k==='b'){e.preventDefault();wrap('**');}
    if(k==='i'){e.preventDefault();wrap('*');}
    if(k==='s'){e.preventDefault();send();}
    if(k==='l'){ // toggle a task box on the current line
      e.preventDefault();
)html"
R"html(      const [a,b]=lineRange(),line=v.slice(a,b);let next;
      if(/\[[ ]\]/.test(line))next=line.replace('[ ]','[x]');
      else if(/\[[xX]\]/.test(line))next=line.replace(/\[[xX]\]/,'[ ]');
      else{const m=line.match(/^(\s*)([-*+]\s+)?(.*)$/);next=m[1]+(m[2]||'- ')+'[ ] '+m[3];}
      const at=n.selectionStart;n.selectionStart=a;n.selectionEnd=b;put(next,at+next.length-line.length);
    }
  }
});
document.addEventListener('keydown',e=>{
  if(e.ctrlKey&&!e.shiftKey&&e.key.toLowerCase()==='e'){e.preventDefault();setMode(mode==='edit'?'view':'edit');}
});
let cur='notes';
const pad=document.getElementById('pad'),post=m=>window.chrome.webview.postMessage(JSON.stringify(m));
async function reload(){
  const l=await fetch('pads.json?'+Date.now(),{cache:'no-store'}).then(r=>r.json()).catch(()=>null);
  const was=cur;
  if(l){cur=l.current;pad.innerHTML='';for(const p of l.pads){const o=document.createElement('option');o.value=o.textContent=p;pad.appendChild(o);}pad.value=cur;}
  const r=await fetch(encodeURIComponent(cur)+'.md?'+Date.now(),{cache:'no-store'}).catch(()=>null);
  const text=r&&r.ok?await r.text():'';
  if(text!==n.value){const at=was===cur?n.selectionStart:0;n.value=text;n.selectionStart=n.selectionEnd=Math.min(at,text.length);if(was!==cur)n.scrollTop=0;}
  last=text;saved();highlight();if(mode==='view')render();
}
pad.onchange=()=>{send();post({open:pad.value});};
document.getElementById('bn').onclick=()=>{const v=prompt('Name of the new pad:','');if(v&&v.trim()){send();post({create:v});}};
document.getElementById('br').onclick=()=>{const v=prompt('Rename "'+cur+'" to:',cur);if(v&&v.trim()&&v!==cur){send();post({rename:cur,to:v});}};
document.getElementById('bd').onclick=()=>{if(confirm('Delete the pad "'+cur+'"? It moves to the notes trash folder.')){send();post({remove:cur});}};
window.chrome.webview.addEventListener('message',e=>{if(e.data==='reload')reload();});
window.addEventListener('beforeunload',send);
reload().then(()=>{setMode(mode);if(mode==='edit'){n.selectionStart=n.selectionEnd=n.value.length;n.scrollTop=n.scrollHeight;}});
</script></body></html>
)html";
    }
    void fail(HRESULT hr){
        creating=open=false;
        if(onError)onError(std::format(L"The notes pad could not start (0x{:08X}).",unsigned(hr)));
        if(onChange)onChange();
    }
    void show(HWND parent){
        open=true;
        if(controller){
            ready=true;
            apply(true);focus();return;
        }
        if(creating)return;
        creating=true;
        writePage();
        if(!std::filesystem::exists(file()))save("",current());
        writeList();
        using Microsoft::WRL::Callback;
        auto options=Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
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
                    view->Navigate(std::format(L"https://{}/notes.html",host).c_str());
                    apply(true);
                    focus();
                    return S_OK;
                }).Get());
            if(FAILED(hr))fail(hr);
            return S_OK;
        };
        // The notes profile is separate from the player and the agent browser.
        HRESULT hr=CreateCoreWebView2EnvironmentWithOptions(nullptr,(folder()/L"profile").c_str(),options.Get(),
            Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(created).Get());
        if(FAILED(hr))fail(hr);
    }
    void setup(){
        using Microsoft::WRL::Callback;
        Microsoft::WRL::ComPtr<ICoreWebView2_3> v3;
        if(SUCCEEDED(view.As(&v3)))
            v3->SetVirtualHostNameToFolderMapping(host,folder().c_str(),COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS);
        Microsoft::WRL::ComPtr<ICoreWebView2Settings> settings;
        if(SUCCEEDED(view->get_Settings(&settings))){
            settings->put_AreDevToolsEnabled(FALSE);
            settings->put_IsStatusBarEnabled(FALSE);
            settings->put_IsZoomControlEnabled(FALSE);
        }
        Microsoft::WRL::ComPtr<ICoreWebView2Controller2> c2;
        if(SUCCEEDED(controller.As(&c2)))c2->put_DefaultBackgroundColor({255,18,13,34});
        EventRegistrationToken token;
        view->add_WebMessageReceived(Callback<ICoreWebView2WebMessageReceivedEventHandler>(
            [this](ICoreWebView2*,ICoreWebView2WebMessageReceivedEventArgs* a)->HRESULT{
                wchar_t* text=nullptr;
                if(SUCCEEDED(a->TryGetWebMessageAsString(&text)) && text){
                    Json msg;
                    std::wstring problem;
                    if(Json::parse(utf8(text),msg)){
                        if(msg.has("save")){
                            std::wstring name=find(wide(msg["pad"].text("notes")));
                            if(name.empty())name=clean(wide(msg["pad"].text("notes")));
                            if(!save(msg["save"].text(),name))problem=L"The notes could not be saved.";
                        }
                        if(msg.has("open")){auto name=find(wide(msg["open"].text()));if(!name.empty())select(name);reload();}
                        if(msg.has("create")){problem=create(wide(msg["create"].text()));reload();}
                        if(msg.has("rename")){problem=rename(wide(msg["rename"].text()),wide(msg["to"].text()));reload();}
                        if(msg.has("remove")){problem=remove(wide(msg["remove"].text()));reload();}
                    }
                    if(!problem.empty() && onError)onError(problem);
                    CoTaskMemFree(text);
                }
                return S_OK;
            }).Get(),&token);
        // A mode asked for before the page loaded applies once it has.
        view->add_NavigationCompleted(Callback<ICoreWebView2NavigationCompletedEventHandler>(
            [this](ICoreWebView2*,ICoreWebView2NavigationCompletedEventArgs*)->HRESULT{applyMode();return S_OK;}).Get(),&token);
        // Links in the notes open in the default browser.
        view->add_NewWindowRequested(Callback<ICoreWebView2NewWindowRequestedEventHandler>(
            [](ICoreWebView2*,ICoreWebView2NewWindowRequestedEventArgs* a)->HRESULT{
                wchar_t* uri=nullptr;
                if(SUCCEEDED(a->get_Uri(&uri)) && uri){
                    std::wstring_view u(uri);
                    if(u.starts_with(L"https://")||u.starts_with(L"http://")||u.starts_with(L"mailto:"))
                        ShellExecuteW(nullptr,L"open",uri,nullptr,nullptr,SW_SHOWNORMAL);
                    CoTaskMemFree(uri);
                }
                a->put_Handled(TRUE);
                return S_OK;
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
        ready=true;
    }
    // Edit (markdown source) or view (rendered). The page keeps the choice.
    bool wantView=false,setView=false;
    void applyMode(){
        if(view && setView)view->ExecuteScript(wantView?L"setMode('view')":L"setMode('edit')",nullptr);
    }
    void setMode(bool rendered){wantView=rendered;setView=true;applyMode();}
    // Tell an open pad that the file changed on disk.
    void reload(){if(view)view->PostWebMessageAsString(L"reload");}
    void focus(){if(controller)controller->MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);}
    void hide(){
        open=ready=false;
        if(controller)controller->put_IsVisible(FALSE);
        shown=false;
        auto close=[this]{
            if(open)return; // opened again before the save came back
            if(controller)controller->Close();
            controller.Reset();view.Reset();
        };
        // An edit typed in the last moment has not saved yet. Read the text
        // straight from the page, save it, then close.
        if(!view || FAILED(view->ExecuteScript(L"({t:document.getElementById('n').value,p:cur})",
            Microsoft::WRL::Callback<ICoreWebView2ExecuteScriptCompletedHandler>(
                [this,close](HRESULT hr,LPCWSTR result)->HRESULT{
                    Json got;
                    if(SUCCEEDED(hr) && result && Json::parse(utf8(result),got) && got["t"].type==Json::String){
                        std::wstring name=find(wide(got["p"].text()));
                        if(!name.empty())save(got["t"].text(),name);
                    }
                    close();
                    return S_OK;
                }).Get())))close();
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
};
