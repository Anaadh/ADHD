// Chromium is a child of this helper. CDP only travels on inherited pipes 3/4.
const {spawn} = require('node:child_process')
const readline = require('node:readline')
const output = value => process.stdout.write(JSON.stringify(value)+'\n')
const chrome = spawn(process.env.ADHD_CHROMIUM || 'chromium', [
  '--headless=new', '--no-first-run','--no-default-browser-check','--remote-debugging-pipe',
  '--user-data-dir='+process.env.ADHD_PROFILE,'--autoplay-policy=no-user-gesture-required','about:blank'
], {stdio:['ignore','ignore','inherit','pipe','pipe']})
chrome.on('error',err=>{output({title:err.message});process.exit(1)})
chrome.on('exit',()=>process.exit())
const queue = new Map()
let counter=0, sessionId, buffer='', loading=false, shorts=false
function call(method, params={}, session=sessionId) {
  const id=++counter
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{queue.delete(id);reject(Error(method+' timed out'))},20000)
    queue.set(id,msg=>{
      clearTimeout(timer)
      if(msg.error)reject(Error(msg.error.message))
      else resolve(msg.result)
    })
    chrome.stdio[3].write(JSON.stringify({id,method,params,sessionId:session})+'\0')
  })
}
chrome.stdio[4].setEncoding('utf8')
chrome.stdio[4].on('data',chunk=>{
  buffer+=chunk
  let i
  while ((i=buffer.indexOf('\0'))>=0){
    const m=JSON.parse(buffer.slice(0,i))
    buffer=buffer.slice(i+1)
    const cb=queue.get(m.id)
    if(cb){queue.delete(m.id);cb(m);continue}
    if(m.method==='Page.screencastFrame')output({frame:m.params.data,seq:m.params.sessionId})
    if(m.method==='Page.frameNavigated'&&!m.params.frame.parentId){loading=true;output({loading})}
    if(m.method==='Page.loadEventFired'){
      loading=false
      status().then(output).catch(()=>{})
    }
    if(m.method==='Page.windowOpen'&&/^https?:/.test(m.params.url))call('Page.navigate',{url:m.params.url}).catch(()=>{})
  }
})
async function evaluate(expression){
  const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true,userGesture:true})
  if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description||r.exceptionDetails.text)
  return r.result.value
}
const status=()=>evaluate('({title:document.title,url:location.href,loading:false})')
const delay=ms=>new Promise(r=>setTimeout(r,ms))
async function loaded(){
  await delay(160)
  for(let i=0;loading&&i<120;i++)await delay(100)
  return status()
}
async function init(){
 const {targetInfos}=await call('Target.getTargets')
 const page=targetInfos.find(t=>t.type==='page')
 const targetId=page?.targetId||(await call('Target.createTarget',{url:'about:blank'})).targetId
 sessionId=(await call('Target.attachToTarget',{targetId,flatten:true})).sessionId
 await call('Page.enable')
 await call('Page.startScreencast',{format:'jpeg',quality:85,everyNthFrame:1})
}
function videoUrl(value,portrait){
 if(!value)return portrait?'https://www.youtube.com/shorts/':'about:blank'
 if(/^[\w-]{11}$/.test(value))return 'https://www.youtube.com/'+(portrait?'shorts/':'watch?v=')+value
 const u=new URL(/^https?:/.test(value)?value:'https://'+value)
 if(!/(^|\.)(youtube\.com|youtu\.be)$/.test(u.hostname))throw Error('Expected a YouTube link')
 return u.href
}
async function key(key,modifiers=0){
 const keys={Enter:13,Tab:9,Escape:27,Backspace:8,Delete:46,Space:32,ArrowUp:38,ArrowDown:40,ArrowLeft:37,ArrowRight:39,PageUp:33,PageDown:34,Home:36,End:35}
 if(key==='Space')key=' '
 const code=keys[key]||key.toUpperCase().charCodeAt(0)
 const text=key==='Enter'?'\r':key.length===1&&!(modifiers&3)?key:''
 for(const type of ['keyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key,modifiers,windowsVirtualKeyCode:code,text:type==='keyDown'?text:''})
}
async function handle(m){
 const a=m.args||{}
 switch(m.tool){
 case 'paste':return call('Input.insertText',{text:m.text})
 case 'ack':return call('Page.screencastFrameAck',{sessionId:m.frame})
 case 'resize':return call('Emulation.setDeviceMetricsOverride',{width:m.width,height:m.height,deviceScaleFactor:1,mobile:false})
 case 'mouse':return call('Input.dispatchMouseEvent',{type:m.kind,x:m.x,y:m.y,button:'left',clickCount:1})
 case 'wheel':return call('Input.dispatchMouseEvent',{type:'mouseWheel',x:m.x,y:m.y,deltaX:0,deltaY:m.dy})
 case 'browser_back':{
   const {entries,currentIndex}=await call('Page.getNavigationHistory')
   if(currentIndex>0)await call('Page.navigateToHistoryEntry',{entryId:entries[currentIndex-1].id})
   return loaded()
 }
 case 'browser_open':case 'browser_navigate':case 'youtube_signin':case 'youtube':{
   shorts=m.tool==='youtube'&&(!!a.shorts||a.url?.includes('/shorts/'))
   let url=(a.url||'').trim()
   if(m.tool==='youtube_signin')url='https://accounts.google.com/ServiceLogin?service=youtube'
   else if(m.tool==='youtube')url=videoUrl(url,shorts)
   else if(!url)return status()
   else if(!/^https?:\/\//i.test(url))url=/^([^\s/]+\.|localhost[:/])/.test(url)?'https://'+url:'https://www.google.com/search?q='+encodeURIComponent(url)
   loading=true
   const nav=await call('Page.navigate',{url})
   if(nav.errorText){loading=false;throw Error(nav.errorText)}
   const page=await loaded()
   if(m.tool==='youtube'&&url!=='about:blank'&&/(^|\.)youtube\.com$/.test(new URL(page.url).hostname)){
     await evaluate(`(()=>{
       const portrait=!!${shorts}
       const style=document.createElement('style')
       // Keep the site's video element and playback state. Only promote the active player.
       style.textContent='html:has(video.adhd-current),body:has(video.adhd-current){overflow:hidden!important} video.adhd-current{position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;object-fit:contain!important;z-index:2147483647!important;background:black}';
       document.head.append(style)
       let current
       function update(){
         const active=document.querySelector('ytd-reel-video-renderer[is-active] video')
         const v=active||[...document.querySelectorAll('video')].find(e=>!e.paused)||document.querySelector('video')
         if(!v)return
         if(portrait)v.loop=false
         if(current===v)return
         current?.classList.remove('adhd-current')
         current=v
         v.classList.add('adhd-current')
         v.controls=!portrait
         v.play().catch(()=>{})
         if(!v.dataset.adhd){
           v.dataset.adhd='1'
           v.addEventListener('ended',()=>{
             if(portrait&&current===v)document.querySelector('#navigation-button-down button,button[aria-label="Next video"]')?.click()
           })
         }
       }
       update()
       setInterval(update,500)
     })()`)
   }
   output(page)
   return page
 }
 case 'browser_eval':return evaluate(a.script)
 case 'browser_press':return key(a.key,a.modifiers)
 case 'browser_screenshot':return {image:(await call('Page.captureScreenshot',{format:'png'})).data}
 case 'browser_read':return evaluate(`(()=>{
   const root=document.querySelector(${JSON.stringify(a.selector||'body')})
   if(!root) throw Error('Element not found')
   return {title:document.title,url:location.href,text:root.innerText.slice(0,${Math.max(1,Math.min(200000,Number(a.max_chars)||20000))}),
     controls:[...root.querySelectorAll('a,button,input,textarea,select,[role=button]')].filter(e=>e.getClientRects().length).slice(0,150).map(e=>{
      let n=e,path=[]
      while(n&&n!==document.body){if(n.id){path.unshift('#'+CSS.escape(n.id));break}
      path.unshift(n.localName+':nth-child('+([...n.parentElement.children].indexOf(n)+1)+')');n=n.parentElement}
      return {selector:path.join('>'),label:(e.innerText||e.placeholder||e.ariaLabel||e.name||'').slice(0,120),href:e.href}
     })}
 })()`)
 case 'browser_click':case 'browser_type':{
   const el=a.selector?'document.querySelector('+JSON.stringify(a.selector)+')':m.tool==='browser_type'?'document.activeElement':`[...document.querySelectorAll('a,button,[role=button]')].find(e=>e.innerText.includes(${JSON.stringify(a.text||'')}))`
   if(m.tool==='browser_click'&&!a.selector&&!a.text)throw Error('Missing click target')
   const point=await evaluate(`(()=>{const e=${el};if(!e)throw Error('No match');e.scrollIntoView({block:'center'});e.focus();const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`)
   if(m.tool==='browser_click'){
     for(const kind of ['mousePressed','mouseReleased'])await handle({tool:'mouse',kind,...point})
   }else{
     if(a.clear!==false)await evaluate('document.activeElement.select?.()')
     await call('Input.insertText',{text:a.text})
     if(a.submit)await key('Enter')
   }
   return loaded()
 }
 default:throw Error('Unknown browser command')
 }
}
const ready=init().catch(error=>{output({title:error.message,loading:false});return error})
async function quit(){try{await call('Browser.close',{},null)}catch{chrome.kill()}}
const input=readline.createInterface({input:process.stdin})
input.on('close',quit)
input.on('line',async line=>{
 const msg=JSON.parse(line)
 if(msg.tool==='quit')return quit()
 try{
   const err=await ready
   if(err)throw err
   const result=await handle(msg)
   if(msg.id)output({id:msg.id,ok:true,text:typeof result==='string'?result:result?.image?'Screenshot':JSON.stringify(result??'OK'),image:result?.image})
 }catch(err){output({id:msg.id,ok:false,text:err.message,title:err.message,loading:false})}
})
