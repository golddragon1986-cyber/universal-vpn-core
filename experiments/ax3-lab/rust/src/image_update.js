// Full-image updates run on RouterOS. Keep the waiting view in this document
// until the operation and the live image ID have both been confirmed.
(()=>{
'use strict';
// The caller supplies one read-only probe and an operation already accepted by RouterOS.
function waitForContainer({op,probe,render,done,now=Date.now}) {
 const interval=10000;
 let next=now()+interval, tries=0, pending=null, stopped=false, timer, oldSince=null, oldHits=0;
 const due=()=>now()-op.started;
 function dispose(){
  stopped=true;clearTimeout(timer);pending?.abort();
  document.removeEventListener('visibilitychange',wake);
  window.removeEventListener('online',wake);
 }
 function finish(state,log){
  dispose();render({state,tries});done(state,log);
 }
 function wake(){if(!document.hidden&&!stopped&&!pending)tick()}
 function tick(){
  clearTimeout(timer);
  if(stopped||pending)return;
  if(due()>=(op.restart?300000:2400000)){finish('unknown');return}
  const left=next-now();
  if(left<=0){check();return}
  render({state:due()>=120000?'slow':'waiting',tries,left:Math.ceil(left/1000)});
  timer=setTimeout(tick,Math.min(250,left));
 }
 async function check(){
  if(stopped||pending)return;
  clearTimeout(timer);tries++;
  const request=pending=new AbortController();
  const limit=setTimeout(()=>request.abort(),4000);
  render({state:due()>=120000?'slow':'waiting',tries,checking:true});
  let r;
  try{ r=await probe(request.signal) }catch{}finally{clearTimeout(limit)}
  if(stopped)return;
  pending=null;
  // A new server can require its first administrator or a fresh login.
  // Authentication is a navigation event, never a successful job receipt.
  if(!request.signal.aborted&&r===accessRequired)return finish('access');
  if(op.restart){
   if(!request.signal.aborted&&Number.isSafeInteger(r?.container_start)&&r.container_start!==op.before&&r.ready===true&&r.trial===false)
    return finish('restarted');
   next=now()+interval;tick();return
  }
  // Pre-receipt panels can only report their own health. Never claim a
  // verified RouterOS commit based on a browser HTTP response.
  if(!request.signal.aborted&&op.legacy&&r?.legacy&&r.version===op.to&&r.ready===true&&r.trial===false){
   oldSince??=now();oldHits++;
   if(oldHits>=3&&now()-oldSince>=15000)return finish('legacy');
  }else{oldSince=null;oldHits=0}
  if(!request.signal.aborted&&r?.id===op.id){
   if(r.state==='ready'&&r.healthy===true&&r.digest===op.target)return finish('ready');
   const restored=r.previous===op.previous&&r.target===op.target&&
     /^[a-f0-9]{64}$/.test(r.restored_digest)&&r.digest===r.restored_digest;
   if(r.state==='rollback'&&r.healthy===true&&(r.digest===op.previous||restored))return finish('rollback',r.log);
   if(r.state==='failed'||r.state==='unknown')return finish(r.state,r.log);
  }
  if(!request.signal.aborted&&r?.busy===false&&r.id!==op.id&&due()>=90000)return finish('unknown');
  next=now()+interval;tick();
 }
 document.addEventListener('visibilitychange',wake);
 window.addEventListener('online',wake);
 tick();
 return {check,dispose};
}

const accessRequired=Symbol('verified login required');
const button=document.getElementById('image-check'),note=document.getElementById('image-info');
const key='uvpnc.ax3.image.v1',receipt=key+'.result';
const read=k=>{try{return JSON.parse(sessionStorage.getItem(k))}catch{return null}};
const store=(k,v)=>{try{if(v)sessionStorage.setItem(k,JSON.stringify(v));else sessionStorage.removeItem(k)}catch{}};
const tr=(ru,en)=>document.documentElement.lang==='en'?en:ru;
// This code runs in the OLD tab. A 401 alone can also come from a proxy.
// Verify the panel's public session response before leaving the waiting view.
async function needsAccess(signal){
 const own=signal?null:new AbortController();
 const timer=own?setTimeout(()=>own.abort(),4000):null;
 try{
  const res=await fetch('/api/auth/session',{cache:'no-store',credentials:'same-origin',redirect:'error',signal:signal||own.signal});
  if(!res.ok)return false;
  const v=await res.json();
  return v?.ok===true&&v.user===null&&typeof v.setup==='boolean'&&typeof v.wizard==='boolean'&&(!v.wizard||v.setup);
 }catch{return false}
 finally{if(timer!==null)clearTimeout(timer)}
}
window.updateNeedsAccess=needsAccess;
const details=async (signal,op)=>{
 const response=await fetch(op?.restart?'/api/native/upgrade-check':'/api/native/image-state',{cache:'no-store',credentials:'same-origin',redirect:'error',signal});
 if(op&&response.status===401){
  if(await needsAccess(signal))return accessRequired;
  return null;
 }
 if(op?.legacy){
  const body=response.ok?await response.json().catch(()=>null):null;
  if(body?.state)return body;
  const health=await fetch('/api/native/upgrade-check',{cache:'no-store',credentials:'same-origin',redirect:'error',signal});
  if(health.ok)return {...await health.json(),legacy:true};
  return null;
 }
 if(!response.ok)throw Error('HTTP '+response.status);
 return response.json();
};
const valid=op=>op&&/^[a-f0-9]{32}$/.test(op.id)&&[op.previous,op.target].every(v=>/^[a-f0-9]{64}$/.test(v))
 &&op.previous!==op.target&&Number.isFinite(op.started)&&Date.now()-op.started<2400000;
const restartKey='uvpnc.container.restart';
const restartButton=document.getElementById('container-restart');
let watcher;
function wait(op){
 if(watcher)return;
 button.disabled=true;
 window.lockVersions?.(true);
 const modal=document.createElement('dialog');
 modal.setAttribute('aria-label',op.restart?tr('Перезапуск контейнера','Container restart'):tr('Обновление контейнера','Container update'));
 modal.addEventListener('cancel',e=>e.preventDefault());
 const pane=document.createElement('div');
 pane.className='box';pane.style.cssText='max-width:510px;width:100%;margin:auto;text-align:center;padding:clamp(16px,4vw,30px)';
 modal.appendChild(pane);
 const ui=pane.attachShadow({mode:'open'});
 ui.innerHTML=`<style>
 :host{--state:var(--blue)}svg{display:block;width:100%;max-height:135px;color:#8ca9d0}
 .route{stroke:var(--state);stroke-dasharray:3 10;animation:travel 2s linear infinite}
 @keyframes travel{to{stroke-dashoffset:-52}}
 .orbit{stroke:var(--state);stroke-dasharray:27 101;transform-origin:250px 72px;animation:spin 2.8s linear infinite}
 @keyframes spin{to{transform:rotate(360deg)}}
 .finish,.exclamation,.terminal .active,.failed .check{display:none}
 .terminal .finish,.failed .exclamation{display:block}.terminal .route{animation:none}
 h2{margin:8px 0;font-size:clamp(22px,4vw,26px);line-height:1.2}
 p,small{color:var(--muted);font-size:14px;line-height:1.5}p{margin:0 auto 15px;max-width:400px}
 b{display:block;color:var(--state);font-size:16px;margin:17px auto 12px;font-variant-numeric:tabular-nums}
 button{background:var(--raised);border:1px solid var(--line);border-radius:8px;color:inherit;cursor:pointer;padding:9px 16px;font:inherit}
 button:focus-visible,button:hover{outline:2px solid var(--blue)}button:disabled{opacity:.6}
 @media(prefers-reduced-motion:reduce){.route,.orbit{animation:none}}
 </style><div aria-hidden="true">
   <svg viewBox="0 0 500 144" fill="none" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
    <path d="M124 72H376" stroke="#304564"/>
    <path class="route" d="M124 72H207M293 72H376"/>
    <g stroke="currentColor">
     <rect x="57" y="46" width="65" height="45" rx="5" fill="#141f30"/>
     <path d="M57 91h65l7 7H50z" fill="#29405f"/>
     <path d="M66 56h47M66 65h10v16H66zM83 65h22M83 73h18M83 81h12" stroke="#729fff" stroke-width="2.5"/>
     <path d="M375 64l12-15h49l12 15" fill="#263954"/>
     <rect x="375" y="64" width="73" height="27" rx="4" fill="#141f30"/>
     <path d="M380 94h6M437 94h6M392 56h14M412 56h5"/>
     <path d="M382 77h9v7h-9zM396 77h9v7h-9zM410 77h9v7h-9zM424 77h9v7h-9z" stroke-width="1.5"/>
     <path d="M384 71h2m12 0h2m12 0h2m12 0h2" stroke="#57dfaf"/>
     <circle cx="441" cy="77" r="2" fill="var(--state)" stroke="none"/>
    </g>
    <circle cx="250" cy="72" r="41" fill="#152235" stroke="#385375"/>
    <g class="active">
     <circle class="orbit" cx="250" cy="72" r="41" stroke-width="3"/>
     <path fill="#ff702f" d="M250 48l21 12v24l-21 12-21-12V60z"/><path fill="#ffae49" d="M229 60l21 12v24l-21-12z"/><path fill="#ffe5ab" d="M229 60l21-12 21 12-21 12z"/>
    </g>
    <g class="finish" stroke="var(--state)" stroke-width="4">
     <circle cx="250" cy="72" r="40" stroke-width="2.5"/>
     <path class="check" d="M232 72l12 12 24-25"/><path class="exclamation" d="M250 54v22m0 11v1"/>
    </g>
   </svg>
  </div>
 <small></small><div role="status"><h2></h2><p></p></div><b role="timer"></b><button type="button"></button>`;
 const q=sel=>ui.querySelector(sel);
 q('small').textContent=op.restart?'Universal VPN Core':op.from+' → '+op.to;
 document.body.appendChild(modal);modal.showModal();
 const btn=q('button');
 btn.textContent=tr('Проверить сейчас','Check now');
 let stage;
 function render({state,checking,tries,left}){
  const slow=state==='slow';
  if(stage!==state){
   stage=state;
   pane.style.setProperty('--state',slow?'var(--orange)':'var(--blue)');
   q('h2').textContent=op.restart?(slow?tr('Ждём запуска панели','Waiting for the panel'):tr('Перезапускаем контейнер','Restarting the container')):op.internal?tr('Обновляем образ во внутренней памяти','Updating the image on internal storage'):op.usb?tr('Обновляем образ на USB','Updating the image on USB'):slow?tr('Панель пока недоступна','Waiting for the panel'):tr('Обновляем контейнер','Updating the container');
   q('p').textContent=op.restart?tr('VPN, DNS и панель временно недоступны. Вкладка подключится автоматически. Может потребоваться повторный вход.','VPN, DNS and the panel are temporarily unavailable. This tab will reconnect automatically. You may need to sign in again.'):op.internal?tr('Прежний контейнер сохранится до проверки запуска. При переключении VPN ненадолго отключится. Не выключайте и не перезагружайте роутер.','The previous container stays in place until startup is confirmed. VPN will pause briefly. Do not reboot or switch off the router.'):
    op.usb?tr('Во время загрузки VPN продолжает работать. При переключении связь ненадолго прервётся. Не извлекайте USB и не выключайте роутер. Вкладка подключится автоматически.','The VPN stays online during download and pauses briefly during the switch. Keep USB connected and the router powered on. This tab will reconnect automatically.'):
    op.ram?tr('Резервная копия находится в ОЗУ. Не выключайте и не перезагружайте роутер. Вкладка подключится автоматически.','The rollback copy is in RAM. Keep the router powered on and do not reboot. This tab will reconnect automatically.'):
    slow?tr('Продолжаем проверку. Если связь не вернётся, проверьте контейнер в WinBox.','Still checking. If the panel stays offline, check the container in WinBox.'):
    tr('VPN и панель временно недоступны. Вкладка подключится автоматически. Не выключайте роутер.','VPN and panel access will pause. This tab will reconnect automatically. Keep the router powered on.');
  }
  if(!op.restart&&(state==='waiting'||state==='slow')){
   if(!q('p').textContent.includes(power()))q('p').textContent+=' '+power();
  }
  btn.disabled=!!checking;
  q('b').textContent=checking?tr('Проверяем связь…','Checking…'):tr('Проверка через '+left+' с','Checking in '+left+' s');
 }
 function done(state,log){
  if(state==='access'){
   // The public setup/login page doesn't load this script. Only the
   // authenticated panel resumes the saved read-only probe after sign-in.
   const now=Date.now();
   q('h2').textContent=tr('Требуется вход в панель','Panel sign-in required');
   q('p').textContent=op.restart?tr('После входа проверим запуск контейнера.','We will verify the container after sign-in.'):tr('После входа проверим итог обновления.','The update result will be checked after sign-in.')+' '+power();
   q('b').textContent='';
   btn.disabled=false;btn.textContent=tr('Открыть панель','Open panel');
   btn.onclick=()=>location.replace('/');
   if(!Number.isFinite(op.accessAt)||now-op.accessAt>=30000){
    store(op.restart?restartKey:key,{...op,accessAt:now});
    location.replace('/');
   }
   return;
  }
  if(op.restart){
   store(restartKey,null);
   const ready=state==='restarted';
   pane.style.setProperty('--state',ready?'var(--green)':'var(--orange)');
   q('div').className=ready?'terminal':'terminal failed';
   q('h2').textContent=ready?tr('Контейнер перезапущен','Container restarted'):tr('Перезапуск не подтверждён','Restart unconfirmed');
   q('p').textContent=ready?tr('Панель и ядро готовы. Возвращаемся в «Настройки ядра».','Panel and core are ready. Returning to Core settings.'):
    tr('Проверьте контейнер в WinBox. Команда повторно не отправлялась.','Check the container in WinBox. The command was not sent again.');
   q('b').textContent='';
   btn.hidden=ready;btn.disabled=false;btn.textContent=tr('Вернуться в панель','Return to panel');
   const back=()=>location.replace('/?tab=core');
   btn.onclick=back;
   if(ready)setTimeout(back,2000);
   return
  }
  store(key,null);
  if(state==='legacy'){
   q('div').className='terminal';
   q('h2').textContent=tr('Панель и ядро отвечают','Panel and core are responding');
   q('p').textContent=tr('Старая панель не передаёт итог задания. Проверьте запись ready в image-update.txt на роутере.','The older panel cannot report the job result. Check image-update.txt on the router for ready.')+' '+power();
   q('b').textContent=op.to;
   btn.disabled=false;btn.textContent=tr('Открыть панель','Open panel');btn.onclick=()=>location.replace('/?tab=components');
   return;
  }
  const ok=state==='ready',bad=state==='failed'||state==='unknown';
  q('div').className='terminal'+(bad?' failed':'');
  pane.style.setProperty('--state',ok?'var(--green)':'var(--orange)');
  const title=ok?tr('Образ обновлён','Image updated'):state==='unknown'?tr('IMG_UNKNOWN · Нет подтверждения','IMG_UNKNOWN · Result unconfirmed'):bad?tr('Обновление не выполнено','Update failed'):tr('Восстановлен прежний образ','Previous image restored');
  q('h2').textContent=title;
  q('p').textContent=bad&&op.usb?tr('Проверьте журнал и состояние контейнеров в WinBox. Оставьте USB подключённым.','Check the log and container status in WinBox. Keep USB connected.'):bad?tr('Не перезагружайте роутер. Проверьте контейнер, RAM-диск uvpn-upgrade и журнал в WinBox.','Do not reboot. Check the container, uvpn-upgrade RAM disk and log in WinBox.'):tr('Панель и ядро готовы. Возвращаемся в «Компоненты».','Panel and core are ready. Returning to Components.');
  const reason=log?.job===op.id?logText(log):'';
  if(reason)q('p').textContent+=' '+reason;
  q('b').textContent=bad?tr('Задание ','Job ')+op.id:ok?op.to:op.from;
  if(!bad){btn.hidden=true;store(receipt,{title,reason,at:Date.now(),started:op.started});setTimeout(()=>location.replace('/?tab=components'),2100)}
  else{btn.disabled=false;btn.textContent=tr('Открыть диагностику','Open diagnostics');btn.onclick=()=>{modal.close();modal.remove();watcher=null;button.disabled=false;window.lockVersions?.(false);store(receipt,{title,reason,at:Date.now(),started:op.started});location.replace('/?tab=components')}}
 }
 watcher=waitForContainer({op,probe:signal=>details(signal,op),render,done});
 btn.onclick=()=>watcher.check();
 return ()=>{watcher.dispose();watcher=null;modal.close();modal.remove();button.disabled=false;window.lockVersions?.(false)}
}

if(restartButton)restartButton.onclick=async()=>{
 if(watcher||window.containerRestartWaiting||restartButton.disabled||state.read_only||!state.router_configured)return;
 const before=state.container_start;
 if(!Number.isSafeInteger(before))return;
 if(!confirm(tr('Перезапустить контейнер Universal VPN Core? VPN, DNS и панель на время отключатся. Может потребоваться повторный вход.',
                'Restart the Universal VPN Core container? VPN, DNS and the panel will briefly disconnect. You may need to sign in again.')))return;
 const op={restart:true,before,started:Date.now()};
 window.containerRestartWaiting=true;restartButton.disabled=true;
 store(restartKey,op);
 const dismiss=wait(op);
 try{
  await window.moduleRun('system','container-restart',{confirm:true,before})
 }catch(e){
  // A disconnect is expected. Only an explicit refusal cancels the waiter.
  if(e.unconfirmed)return;
  dismiss();store(restartKey,null);
  window.containerRestartWaiting=false;restartButton.disabled=false;
  toast(e.message,true);
  if(e.status===401||e.status===403)window.checkPanelSession?.()
 }
};

const picker=document.getElementById('release-target'),listButton=document.getElementById('release-list');
const more=document.getElementById('release-more'),summary=document.getElementById('release-info');
const archive=document.getElementById('image-archive');
const options=new Map();
let page=0,blocked=false;
const quick=()=>tr('Последний выпуск','Latest release');
const normal=()=>tr('Проверить / обновить образ','Check / update image');
button.textContent=normal();
document.querySelector('#image-update h3').textContent=tr('Образ контейнера','Container image');
listButton.textContent=tr('Выбрать версию','Choose version');
picker.setAttribute('aria-label',tr('Целевая версия UvpnC','Target UvpnC version'));
more.textContent=tr('Ещё','Load more');
summary.textContent='';
window.lockVersions=lock=>{
 picker.disabled=listButton.disabled=more.disabled=lock;
 archive.disabled=lock||blocked||!!archive.dataset.required;
 button.disabled=lock||blocked;
};
async function loadVersions(n){
 if(watcher||listButton.disabled)return;
 window.lockVersions(true);
 summary.textContent=tr('Получаем список выпусков…','Loading releases…');
 try{
  const data=await window.moduleRun('upgrade','versions',{page:n});
  if(n===1){
   options.clear();picker.replaceChildren(new Option(quick(),''));
   archive.checked=false;delete archive.dataset.required;
   window.releaseSelection=undefined;window.useRelease(undefined);blocked=false;
   button.textContent=normal();note.textContent=data.base+' · '+data.platform;
  }
  for(const item of data.items){
   const tag=item.release.tag;
   if(options.has(tag))continue;
   options.set(tag,item);
   const hint=item.current?tr('текущий образ','current image'):item.migration?tr('нужен перенос','migration required'):item.lower?tr('откат','downgrade'):'';
   picker.add(new Option([tag.slice(1),hint].filter(Boolean).join(' · '),tag));
  }
  page=n;more.hidden=!data.more;picker.hidden=false;
  listButton.textContent=tr('Обновить список','Refresh list');
  summary.textContent=[data.platform,tr('Образ ','Image ')+data.base,tr('Панель ','Panel ')+data.panel,
    options.size?tr('Выберите нужный выпуск.','Select a release.'):tr('Нет выпусков для этой сборки.','No releases for this build.')].join(' · ');
 }catch(e){summary.textContent=e.message;showUpdateError(e.issue,'list')}
 finally{window.lockVersions(false)}
}
listButton.onclick=()=>loadVersions(1);
more.onclick=()=>loadVersions(page+1);
picker.onchange=async()=>{
 if(watcher||picker.disabled)return;
 const item=options.get(picker.value);
 window.releaseSelection=undefined;window.useRelease(item?null:undefined);
 blocked=!!item;
 archive.checked=false;delete archive.dataset.required;
 button.textContent=normal();note.textContent='';
 if(!item){summary.textContent=quick();window.lockVersions(false);return}
 window.lockVersions(true);
 summary.textContent=tr('Проверяем выпуск…','Verifying release…');
 try{
  const r=await window.moduleRun('upgrade','preview',item.release);
  if(r.item.tag!==item.release.tag||r.item.manifest!==item.release.manifest)
   throw Error(tr('Выпуск изменился. Обновите список.','Release changed. Refresh the list.'));
  window.releaseSelection=item.release;window.useRelease({...r.item,selected:true});
  blocked=!!r.image_error||r.same;
  if(r.github_only){archive.checked=true;archive.dataset.required='1'}
  const version=r.item.version;
  button.textContent=r.same?tr('Образ установлен','Image installed'):r.image_error?tr('Образ несовместим','Incompatible image'):r.lower?tr('Откатить образ до ','Downgrade image to ')+version:tr('Установить образ ','Install image ')+version;
  summary.textContent=[r.base+' → '+version,'Mihomo '+r.item.core,
   r.item.component_updates?tr('Панель и ядро можно выбрать отдельно ниже.','The panel and core can also be installed separately below.'):
    tr('Замена отдельных компонентов недоступна.','Individual component updates unavailable.'),
   r.image_error?tr(r.image_error,'Image incompatible. A separate data migration may be required.'):''].filter(Boolean).join(' · ');
  note.textContent=r.same?tr('Уже установлен','Already installed'):r.image_error?'':r.lower?tr('Откат заменит панель и ядро.','Downgrading replaces the panel and core.'):tr('Включает панель и ядро.','Includes panel and core.');
  if(r.github_only)note.textContent+=' '+tr('Для этого выпуска нужен GitHub TAR и место под второй образ.','This release needs a GitHub TAR and space for a second image.');
 }catch(e){summary.textContent=e.message;showUpdateError(e.issue,'preview',item.release.tag.slice(1))}
 finally{window.lockVersions(false)}
};
// The report is built from an allowlist. Do not copy raw HTTP failures,
// paths, credentials, router commands or the component staging tokens.
const diagnose=document.getElementById('update-diagnose'),issuesHost=document.getElementById('update-issues');
const saveReport=document.getElementById('update-report'),useArchive=document.getElementById('update-archive');
diagnose.textContent=tr('Проверить готовность','Check readiness');
saveReport.textContent=tr('Скачать отчёт','Download report');
useArchive.textContent=tr('Выбрать GitHub TAR','Select GitHub TAR');
function diagnosticReport(data){
 const safe=(s,re)=>typeof s==='string'&&re.test(s)?s:undefined;
 const number=x=>Number.isSafeInteger(x)&&x>=0?x:undefined;
 const list=xs=>(xs||[]).map(x=>({
  code:safe(x.code,/^[A-Z_]{3,48}$/),component:safe(x.component,/^(all|panel|mihomo)$/),
  scope:safe(x.scope,/^[a-z_]{1,24}$/),blocking:x.blocking===true,
  required:number(x.required),free:number(x.free)
 }));
 const ver=/^\d{1,4}\.\d{1,6}(?:b|rc)(-upx)?$/,id=/^[0-9a-f]{32}$/;
 const c=data.capacity||{},last=data.last||{};
 return {schema:1,at:new Date().toISOString(),panel:safe(data.panel,ver),image:safe(data.base,ver),
  target:safe(data.selected,ver),platform:safe(data.platform,/^(arm64|armv7|amd64|386)(-upx)?$/),
  operation:safe(data.operation,/^(list|preview|check|install|diagnose)$/),
  source:safe(data.source,/^(github|docker|registry)$/),
  capacity:{ram:number(c.ram),total:number(c.total),disk:number(c.disk),data:number(c.data),bytes:number(c.bytes)},
  issues:list(data.issues),components:list(data.components),job:safe(data.job?.id,id),
  stage:safe(data.job?.stage,/^[a-z]{3,16}$/),last:{job:safe(last.job,id),result:safe(last.result,/^(ready|rollback|failed)$/),
   reason:safe(last.reason,/^[a-z]{2,18}$/),step:safe(last.step,/^[a-zA-Z0-9 ]{1,64}$/),
   date:safe(last.date,/^[0-9: -]{1,32}$/),attempts:number(last.attempts),free:number(last.free),need:number(last.need)}};
}
function publishReport(data){
 const clean=diagnosticReport({...releaseContext,...data,selected:data.selected||window.releaseSelection?.tag?.slice(1)});
 saveReport.href='data:application/json;charset=utf-8,'+encodeURIComponent(JSON.stringify(clean,null,2));
 saveReport.hidden=false;
}
function resetIssues(){
 issuesHost.hidden=true;issuesHost.replaceChildren();useArchive.hidden=true;saveReport.hidden=true;
 saveReport.removeAttribute('href');
}
function line(text,cls='hint'){
 const node=document.createElement('div');node.className=cls;node.textContent=text;issuesHost.append(node);
 issuesHost.hidden=false;return node;
}
function describeIssue(i){
 if(!i?.code)return;
 const title=[i.component==='panel'?tr('Панель','Panel'):i.component==='mihomo'?'Mihomo':'',i.code,tr(i.message,i.message_en||i.message)].filter(Boolean);
 const row=line(title.join(' · '),i.blocking===false?'hint':'warn');row.dataset.updateCode=i.code;
 line(tr(i.action,i.action_en||i.action));
 if(i.required>i.free){
  const gap=Math.ceil((i.required-i.free)/1048576);
  line(tr('Нужно '+Math.ceil(i.required/1048576)+' МиБ. Не хватает '+gap+' МиБ.',
    'Requires '+Math.ceil(i.required/1048576)+' MiB. Short by '+gap+' MiB.'));
 }
 if((['NET_DOCKER','ROS_REGISTRY','IMG_DOWNLOAD'].includes(i.code)||i.code.startsWith('IMG_HUB_'))&&!archive.checked&&!archive.parentElement.hidden)
  useArchive.hidden=false;
}
const releaseContext={};
function showUpdateError(issue,operation='diagnose',selected,source){
 resetIssues();
 if(!issue)return;
 if(operation==='check'||operation==='install'){
  const stage=operation==='install'?tr('После подтверждения','After confirmation'):tr('До подтверждения','Before confirmation');
  line([stage,selected,source==='github'?'GitHub TAR':source==='docker'?'Docker Hub':''].filter(Boolean).join(' · '));
 }
 describeIssue(issue);publishReport({issues:[issue],operation,selected,source});
}
window.showUpdateError=showUpdateError;
function showDiagnosis(r){
 resetIssues();
 const issues=r.issues||[],components=r.components||[];
 const active=components.filter(i=>i.blocking),old=components.filter(i=>!i.blocking);
 const clean=r.image_ready===true&&!issues.length&&!active.length;
 line(clean?tr('Локальные проверки пройдены','Local checks passed'):tr('Есть препятствия для обновления','Update blockers detected'),clean?'positive':'warn');
 const versions=[r.platform,r.base&&tr('Образ ','Image ')+r.base,r.panel&&tr('Панель ','Panel ')+r.panel].filter(Boolean);
 if(versions.length)line(versions.join(' · '));
 if(r.capacity){
  const mb=x=>(x/1048576).toFixed(1)+tr(' МиБ',' MiB');
  line(tr('Свободно · ОЗУ ','Free · RAM ')+mb(r.capacity.ram)+tr(' · диск образа ',' · image disk ')+mb(r.capacity.disk)+tr(' · том данных ',' · data ')+mb(r.capacity.data));
 }
 if(r.job)line(tr('Задание ','Job ')+r.job.id+' · '+r.job.stage);
 for(const i of [...issues,...active])describeIssue(i);
 if(clean)line(tr('Выберите выпуск и проверьте его перед установкой. Сетевой доступ и размеры зависят от выпуска.','Choose a release and check it before installing. Connectivity and space depend on the target.'));
 if(r.last||old.length){
  line(tr('Предыдущие операции','Previous operations'),'dim');
  if(r.last)line([r.last.date,r.last.result,r.last.step,r.last.job].filter(Boolean).join(' · '));
  if(r.last_issue)describeIssue(r.last_issue);
  if(r.last?.reason==='ram'||r.last?.step==='snapshot growth')line(logText(r.last));
  for(const i of old)describeIssue(i);
 }
 publishReport(r);
}
async function runDiagnosis(){
 if(diagnose.disabled||watcher||button.disabled&&!blocked)return;
 diagnose.disabled=true;window.lockVersions(true);resetIssues();
 line(tr('Проверяем файлы, состояние ядра и RouterOS…','Checking files, core and RouterOS…'));
 try{
  const result=await window.moduleRun('image','diagnose',{});
  showDiagnosis(result);
  window.refreshComponents?.();
 }catch(e){
  showUpdateError(e.issue);
  line(tr('Проверка не завершена. ','Check incomplete. ')+e.message,'warn');
 }finally{
  diagnose.disabled=false;diagnose.textContent=tr('Проверить повторно','Recheck');
  window.lockVersions(false);
 }
}
diagnose.onclick=runDiagnosis;
useArchive.onclick=()=>{
 if(archive.disabled||watcher)return;
 archive.checked=true;resetIssues();
 line(tr('Выбран GitHub TAR. Снова проверьте образ, установка не запускалась.','GitHub TAR selected. Check the image again. No installation was started.'));
};
function power(){
 return tr('Не выключайте и не перезагружайте роутер минимум 5 минут с начала обновления и до его завершения.','Do not power off or reboot the router for at least 5 minutes from the start and until the update finishes.');
}
function rebootHint(){
 return tr('Перед повторной попыткой можно перезагрузить роутер и снова проверить свободную ОЗУ. Это прервёт соединения. После запуска процессы могут занять память снова.',
 'Before retrying you can reboot the router and check free RAM again. Connections will drop. Processes can reclaim memory after startup.');
}
function logText(log){
 if(!log||log.reason==='ok')return '';
 const reasons={
  unfinished:tr('Нет записи о завершении обновления. Перед перезагрузкой проверьте контейнеры, uvpn-upgrade и журнал в WinBox.','No completion record. Check containers, uvpn-upgrade and the WinBox log before rebooting.'),
  ram:tr('После остановки свободно '+(log.free/1048576).toFixed(2)+' МиБ, требуется '+Math.ceil(log.need/1048576)+' МиБ. Не хватает '+Math.ceil((log.need-log.free)/1048576)+' МиБ.',
   'After stop '+(log.free/1048576).toFixed(2)+' MiB was free, '+Math.ceil(log.need/1048576)+' MiB required. Free '+Math.ceil((log.need-log.free)/1048576)+' MiB more.'),
  disk:log.step==='snapshot growth'&&log.need>log.free?
    tr('После проверки снимка на диске не хватает '+Math.ceil((log.need-log.free)/1048576)+' МиБ.','After snapshot verification the disk needs '+Math.ceil((log.need-log.free)/1048576)+' MiB more.'):
    tr('Проверьте свободное место и подключение диска контейнера.','Check available space and the container disk connection.'),
  integrity:tr('Образ или параметры контейнера не прошли проверку.','Image or container verification failed.'),
  direct:tr('Образ недоступен без VPN. Проверьте DNS и доступ к Docker Hub.','Image unavailable without VPN. Check DNS and Docker Hub connectivity.'),
  backup:tr('Не удалось сохранить или проверить резерв в ОЗУ.','RAM backup or verification failed.'),
  verifier:tr('Проверьте резерв, загрузчик и прямой доступ к Docker Hub.','Check the backup, helper and direct access to Docker Hub.'),
  download:tr('Не удалось получить или проверить слой образа.','Image download or layer verification failed.'),
  startup:tr('Новая панель и ядро не подтвердили готовность.','Panel and core did not confirm startup.'),
  switch:tr('Не удалось переключить контейнеры.','Container switch failed.'),
  recovery:tr('Восстановление не подтверждено. Не перезагружайте роутер. Проверьте uvpn-upgrade в WinBox.','Recovery unconfirmed. Do not reboot. Inspect uvpn-upgrade in WinBox.')
 };
 return [reasons[log.reason],log.attempts>1?tr('Попыток RouterOS — ','RouterOS attempts — ')+log.attempts:''].filter(Boolean).join(' ');
}
function limitsText(c){
 const r=c.resources;
 if(!r)return '';
 const mb=n=>(n/1048576).toFixed(2)+tr(' МиБ',' MiB');
 const volume=r.volume==='internal'?tr('внутренний диск','internal storage'):r.volume;
 const lines=[tr('Свободная ОЗУ — ','Free RAM — ')+mb(r.free_ram),
  tr('Диск контейнера ','Container disk ')+volume+' — '+mb(r.disk)+tr(' свободно',' free')];
 if(r.volume!=='internal')lines.push(tr('Внутренняя память роутера — ','Internal router storage — ')+mb(r.flash)+tr(' свободно',' free'));
 if(r.usb&&r.usb_lack)lines.push(tr('Для обновления на USB освободите ещё '+r.usb_lack+' МиБ.','Free another '+r.usb_lack+' MiB to update on USB.'));
 if(r.launch_mib)lines.push(tr('Для запуска UPX после подготовки потребуется '+r.launch_mib+' МиБ свободной ОЗУ.','UPX startup needs '+r.launch_mib+' MiB free RAM after staging.'));
 if(r.disk_lack)lines.push(tr('Нужно не менее 1 МиБ на диске контейнера и томе данных. Освободите ещё '+r.disk_lack+' МиБ.','Container and data volumes need 1 MiB free each. Free another '+r.disk_lack+' MiB.'));
 if(r.start_lack)lines.push(tr('До запуска нужно '+(r.start_mib||32)+' МиБ свободной ОЗУ. Не хватает '+r.start_lack+' МиБ.','Startup needs '+(r.start_mib||32)+' MiB free RAM. Free another '+r.start_lack+' MiB.'));
 if(r.capacity_lack)lines.push(tr('Общей ОЗУ меньше порога на '+r.capacity_lack+' МиБ. Освободите место на USB.','Total RAM falls short by '+r.capacity_lack+' MiB. Free space on USB.'));
 else if(r.stop_lack)lines.push(tr('После остановки должно освободиться ещё '+r.stop_lack+' МиБ. При нехватке памяти роутер попробует запустить прежний контейнер.','Stopping the VPN must free another '+r.stop_lack+' MiB. If it does not, the router will try to restart the old container.'));
 if(r.start_lack&&!r.capacity_lack)lines.push(rebootHint());
 return lines.join('\n');
}
button.onclick=async()=>{
 if(button.disabled||watcher)return;
 button.disabled=true;
 window.lockVersions?.(true);
 window.showUpdateError?.(null);
 note.textContent=tr('Проверяем версию образа и резервную копию…','Checking the image and backup…');
 let op,build,source=window.document?.getElementById('image-archive')?.checked?'github':'docker';
 try{
  const selected=window.releaseSelection;
  const c=await window.moduleRun('image','check',{verify_source:true,...(selected?{release:selected}:{}),...(source==='github'?{archive:true}:{})});
  const next=c.candidate;
  build=next?.build;
  source=next?.archive?'github':c.source==='Registry'?'registry':source;
  if(selected&&(next?.release?.tag!==selected.tag||next.release.manifest!==selected.manifest))
    throw Error(tr('Выбранный выпуск изменился. Обновите список.','The selected release changed. Refresh the list.'));
  if(!next){note.textContent=c.current+tr(' · Новых образов нет',' · No newer image');return}
  const ram=c.mode==='ram',usb=c.mode==='usb',internal=c.mode==='internal';
  const limits=limitsText(c);
  if(c.blocked||c.resources?.blocked){
   note.style.whiteSpace='pre-line';
   note.textContent=tr('Установка недоступна.','Installation unavailable.')+'\n'+limits;
   window.showUpdateError?.(c.issue||c.resources?.issue,'check',build,source);
   return;
  }
  const transfer=c.download_bytes??next.size;
  const cached=c.reuse?tr(' · Слоёв из кеша — ',' · Cached layers — ')+c.reuse:'';
  note.textContent=c.current+' → '+next.build+' · '+c.source+' · '+(transfer/1048576).toFixed(1)+' MiB'+cached+(ram?' · RAM':'');
  const stream=ram&&c.stream===true;
  if(internal)note.textContent+=tr(' · Внутренняя память',' · Internal storage');
  if(usb)note.textContent+=' · USB '+c.volume;
  if(stream)note.textContent+=tr(' · Потоковая запись',' · Streaming');
  const warning=stream?tr('После остановки нужно '+c.ram_mib+' МиБ свободной ОЗУ. Роутер проверит резервную копию в ОЗУ, удалит старый контейнер и запишет новый прямо на диск. Том настроек сохранится. Не перезагружайте роутер и не отключайте питание. Резерв исчезнет.',
   'Needs '+c.ram_mib+' MiB free RAM after stop. The router checks the backup in RAM, removes the old container and streams the new one to disk. The settings volume is kept. Rebooting or losing power destroys the backup.')+'\n\n':ram?tr('После остановки нужно '+c.ram_mib+' МиБ свободной ОЗУ. Архив и пробная распаковка останутся в RAM. После проверки резерва старый контейнер будет удалён. Том настроек сохранится. Не отключайте питание. При перезагрузке резерв пропадёт.',
   'Needs '+c.ram_mib+' MiB free RAM after stop. The backup and test extraction stay in RAM. After verification the old container is removed. The data volume is kept. Do not reboot or power off, or the backup will be lost.')+'\n\n':'';
  const description=internal?tr('Для установки рядом с текущим контейнером нужно '+c.disk_mib+' МиБ на внутреннем диске. Архив загрузится в ОЗУ. При переключении VPN прервётся. Если новый контейнер не запустится, роутер попробует вернуть прежний.',
   'Installing alongside the current container requires '+c.disk_mib+' MiB on internal storage. The download uses RAM. VPN pauses at switchover. If startup fails, the router will try to restore the previous container.'):
   usb?tr('На USB свободно '+c.free_disk_mib+' МиБ. Для загрузки и распаковки нужно '+c.disk_mib+' МиБ. VPN продолжит работать до проверки образа. При переключении связь прервётся. Если запуск не подтвердится, роутер попробует вернуть прежний контейнер. Не извлекайте USB и не выключайте питание.',
   'USB has '+c.free_disk_mib+' MiB free. Download and extraction require '+c.disk_mib+' MiB. The VPN stays online until image verification, then pauses during the switch. If startup fails, the router will try to restart the previous container. Keep USB and power connected.'):
    warning+tr('На время замены VPN и панель отключатся. При ошибке запуска роутер попробует вернуть прежний образ.','VPN and panel access will pause. The router will try to restore the previous image if startup fails.');
  const question=c.terminal_only?tr('ROS_FETCH · Подготовить файл для запуска администратором в RouterOS? Панель не смогла проверить Fetch.','ROS_FETCH · Prepare a RouterOS job for the administrator? The Fetch probe failed.'):next.downgrade?tr('Откатить образ контейнера?','Downgrade the container image?'):tr('Обновить образ контейнера?','Update container image?');
  const backup=tr('Сохраните копию настроек вне роутера. Том данных останется текущим. Изменения внутри образа будут потеряны.','Back up settings off the router. The current data volume will be reused. Changes inside the image will be lost.');
  const legacy=next.legacy_health?tr('Старая панель не поддерживает выбор версий. RouterOS проверит её запуск через Fetch.','The older panel has no version picker. RouterOS will check startup using Fetch.'):'';
  if(!confirm([question+'\n'+note.textContent,limits,description,backup,legacy,power()].filter(Boolean).join('\n\n')))return;
  const id=Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,'0')).join('');
  op={id,previous:c.previous,target:next.id,started:Date.now(),from:c.current,to:next.build,ram,usb,internal,legacy:next.legacy_health===true};
  store(key,op);
  note.textContent=tr('Готовим образ. Не выключайте роутер.','Preparing the image. Keep the router powered on.');
  const result=await window.moduleRun('image','install',{confirm:true,id,previous:op.previous,target:op.target,mode:internal?'internal':usb?'usb':ram?'ram':'legacy-usb',stream,
   ...(next.archive?{archive:true}:{}),
   ...(c.terminal_only?{terminal_only:true}:{}),
   ...(next.release?{release:next.release,downgrade:next.downgrade===true}:{}),...(usb||internal?{location:c.location}:{})});
  if(result?.terminal){
   store(key,null);
   const task=result.terminal;
   note.style.whiteSpace='pre-line';note.style.overflowWrap='anywhere';note.parentElement.style.minWidth='0';
   note.textContent=tr('Установка не запущена. Не удалось проверить Fetch из панели. Скопируйте файл в Files на роутере, проверьте его командой /import и запустите после проверки.','Installation has not started. The panel could not verify Fetch. Upload the file to Files, run /import to check it, then confirm.')+'\n';
   const link=document.createElement('a');
   link.textContent=tr('Скачать задание RouterOS','Download RouterOS job');
   link.download=task.name;
   link.href='data:text/plain;charset=utf-8,'+encodeURIComponent(task.script);
   const instructions=document.createElement('pre');
   instructions.style.cssText='white-space:pre-wrap;overflow-wrap:anywhere;user-select:all';
   instructions.textContent='/import file-name="'+task.name+'"';
   const command=instructions.cloneNode();
   command.textContent=task.command;
   note.append(link,instructions,tr('Запуск для ','Start ')+op.from+' → '+op.to,command,power());
   return;
  }
  wait(op);
 }catch(e){
  if(op&&e.unconfirmed){wait(op);return}
  store(key,null);note.textContent=e.message;window.showUpdateError?.(e.issue,op?'install':'check',build||window.releaseSelection?.tag?.slice(1),source);
 }finally{if(!watcher){button.disabled=false;window.lockVersions?.(false)}}
};
const saved=read(key);
if(valid(saved))wait(saved);else store(key,null);
// A saved restart is a one-shot receipt, never an instruction to reopen
// the progress dialog or navigate away from the newly authenticated page.
const restarting=read(restartKey);
store(restartKey,null);
if(!watcher&&restartButton&&restarting?.restart===true&&Number.isSafeInteger(restarting.before)
  &&Number.isFinite(restarting.started)&&Date.now()-restarting.started<300000&&restarting.started<=Date.now()){
 const op={restart:true,before:restarting.before,started:restarting.started};
 window.containerRestartWaiting=true;
 const verification=waitForContainer({
  op, probe:signal=>details(signal,op),render:()=>{},
  done(result){
   window.containerRestartWaiting=false;
   if(restartButton.closest('#core:not([hidden])'))window.render?.();
   if(result==='restarted')toast(tr('Контейнер перезапущен. Панель и ядро готовы.','Container restarted. Panel and core are ready.'));
   else toast(tr('Перезапуск не подтверждён. Проверьте контейнер в WinBox.','Restart unconfirmed. Check the container in WinBox.'),true)
  }
 });
 verification.check()
}
let loaded=false;
window.renderImageUpdate=()=>{
 if(loaded)return;
 loaded=true;
 details().then(v=>{
 Object.assign(releaseContext,{base:v.build,platform:v.platform,panel:v.panel});
 if(!v.enabled)return;
 document.getElementById('image-update').hidden=false;
 document.getElementById('archive-option').hidden=v.mode!=='auto';
 const last=read(receipt);store(receipt,null);
 const arch=v.platform||'arm64';
 const variant=arch.replace('-upx','').toUpperCase()+' · '+(arch.endsWith('-upx')?'UPX':'Full');
 if(!watcher){
  const recent=last&&Date.now()-last.at<300000;
  const reason=recent&&last.reason?last.reason:logText(v.log);
  if(v.last_issue||v.state==='unknown'||recent&&last.title.includes('IMG_UNKNOWN'))runDiagnosis();
  note.style.whiteSpace='pre-line';
  note.textContent=[[v.build,variant,v.mode==='auto'?tr('Автовыбор диска или ОЗУ','Auto-select disk or RAM'):v.mode==='ram'?tr('Обновление через RAM','Update via RAM'):'',recent?last.title:''].filter(Boolean).join(' · '),
   reason&&v.log?.date?v.log.date+' · '+reason:reason,
   recent&&Date.now()-last.started<300000?power():'',
   !recent&&v.log?.reason==='ram'&&v.log.result==='rollback'?rebootHint():''].filter(Boolean).join('\n');
 }
 }).catch(()=>{loaded=false});
};
})();
