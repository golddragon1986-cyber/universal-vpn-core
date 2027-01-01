// Client measurement console. Keep personal addresses/results in this tab.
(()=>{
'use strict';
const labels={
 'С клиента':'From client','С роутера':'From router',
 'Сервер измерения':'Test server','Автовыбор у выхода VPN':'Automatic at VPN exit',
 'Cloudflare · ближайший':'Cloudflare · nearest',
 'WTnet · Германия':'WTnet · Germany',
 'Проверьте сервер измерения':'Check the test server',
 'Cloudflare выбирает ближайший узел по сети для каждого маршрута. Два прохода в один поток и два в четыре потока.':'Cloudflare selects the nearest network location per route. Two single-stream passes and two four-stream passes.',
 'Выход в интернет':'Internet exit','Маршрут теста':'Test route','Загрузка':'Download',
 'Отдача':'Upload','Пинг':'Ping','Джиттер':'Jitter','Старт':'Start','Повторить':'Repeat',
 'Подбираем потоки':'Choosing stream count',
 'Cloudflare ограничил частоту запросов (HTTP 429).':'Cloudflare rate limit reached (HTTP 429).',
 'Попробуйте 4 потока после паузы.':'Try 4 streams after the pause.',
 'Пауза':'Paused',
 'Нет адреса IPv4 для теста Cloudflare':'No IPv4 address for the Cloudflare test',
 'Нет адреса IPv6 для теста Cloudflare':'No IPv6 address for the Cloudflare test',
 'Запрошен IPv4, Cloudflare видит IPv6. Выберите другой канал или «Авто».':'IPv4 requested, Cloudflare sees IPv6. Select a different route or Auto.',
 'Запрошен IPv6, Cloudflare видит IPv4. Выберите другой канал или «Авто».':'IPv6 requested, Cloudflare sees IPv4. Select a different route or Auto.',
 'Идёт подключение':'Connecting','Определяем задержку':'Measuring latency',
 'Измеряем загрузку':'Measuring download','Измеряем отдачу':'Measuring upload',
 'Тест остановлен':'Test stopped','Результаты замера':'Test results',
 'Остановить':'Stop','Узел':'Site','Канал теста':'Test channel','Проверяем маршрут':'Checking route',
 'Узел назначает Cloudflare по маршруту от выходного IP.':'Cloudflare selects a location based on the route from the exit IP.',
 'Примените черновик, чтобы проверить новые каналы. Сейчас используются действующие маршруты.':'Apply the draft to check new channels. The test uses active routes.',
 'Объём теста до':'Test limit','Каналов для теста':'Test routes','Ошибка измерения':'Measurement failed',
 'Тест доступен администратору':'Only administrators can run this test',
 'Проверка по HTTPS с этого устройства':'HTTPS test from this device',
 'Определение узла':'Server discovery',
 'Cloudflare отклонил запрос (HTTP 403). Повторите замер позже.':'Cloudflare refused the request (HTTP 403). Try again later.',
 'Cloudflare запросил проверку браузера (HTTP 403). Замер остановлен.':'Cloudflare requested a browser challenge (HTTP 403). The test stopped.',
 'Доступно после остановки теста на роутере':'Stop the router test first',
 'Превышено время измерения':'Measurement timed out','Неполный ответ Cloudflare':'Incomplete Cloudflare response',
 'Не удалось определить узел Cloudflare':'Could not identify the Cloudflare location',
 'Во время теста изменился узел Cloudflare':'Cloudflare location changed during the test',
 'Модуль HTTPS недоступен':'HTTPS module unavailable','Ошибка HTTPS в браузере':'Browser HTTPS error',
 'Ошибка TLS. Проверьте сертификат и время на устройстве.':'TLS error. Check the certificate and device clock.',
 'Mihomo не подтвердил канал теста':'Mihomo could not verify the test channel',
 'Канал закрыл соединение с Cloudflare':'Connection to Cloudflare closed',
 'Проверка прервана из-за изменения настроек':'Test interrupted by a configuration change',
 'Нет соединения с Cloudflare через этот канал':'Could not connect to Cloudflare through this route',
 'Не удалось загрузить модуль HTTPS':'Could not load the HTTPS module',
 'Некорректный ответ Cloudflare':'Invalid Cloudflare response',
 'Сеанс измерения завершён':'Test session ended','Не удалось измерить скорость':'Could not measure speed',
 'Общий сценарий':'Shared scenario','Показать результат канала':'Show channel result',
 'Тест завершён':'Test completed','Устройство':'Device','Сеть Cloudflare':'Cloudflare network',
 'Готово с ошибками':'Completed with errors','Прямое соединение':'Direct connection'
};
const style=String.raw`
#speed-console{--down:#54e5cd;--up:#b59aff;--edge:#36526c;overflow:hidden;padding:0;background:radial-gradient(ellipse at 50% 42%,#192e48 0,transparent 58%),#121d2e;container:speed / inline-size}
.sp-metrics{display:grid;grid-template-columns:repeat(4,1fr);margin:0 auto;width:min(820px,100%);padding:24px 12px 0}
.sp-metrics>div{text-align:center;min-width:0}
.sp-metrics>div+div{border-left:1px solid #2b3c53}
.sp-metrics span{display:inline-flex;align-items:center;gap:6px;color:#c2d0e3;font-size:13px;font-weight:550}
.sp-metrics span svg{width:18px;height:18px;color:var(--accent)}
.sp-metrics b{display:block;color:var(--ink);font-size:clamp(23px,3.8cqi,34px);line-height:1.16;font-weight:570;margin:6px 0 1px;letter-spacing:-.03em}
.sp-metrics small{font-size:12px;color:var(--muted)}
.sp-area{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));align-items:stretch;width:min(100%,820px);margin:0 auto;border-top:1px solid #2e4056;padding:18px 0 20px}
.sp-side{display:grid;gap:7px;min-width:0;align-content:start;padding:0 clamp(16px,4cqi,38px)}
.sp-side+.sp-side{border-left:1px solid #2e4056}
.sp-location{display:flex;align-items:center;min-height:var(--control-height);flex-wrap:wrap;gap:3px 12px}
.sp-side strong{font-size:18px;line-height:1.3}
.sp-side select{width:100%;text-overflow:ellipsis}
.sp-side span,.sp-side label{color:var(--muted);font-size:var(--control-size)}
.sp-side em{color:var(--ink);font-size:14px;font-style:normal;overflow-wrap:anywhere}
.sp-side .sp-flag{display:flex;align-items:center;gap:7px;color:var(--ink);font-weight:550;margin-bottom:3px}
.sp-flag svg{width:20px;height:20px;color:var(--blue)}
.sp-side .sp-cloud svg{width:28px;height:22px;color:#ffab52}
.sp-address{display:flex;align-items:baseline;gap:2px 6px;flex-wrap:wrap}
#sp-peer:not(:empty)::after{content:" →";color:#78a4d5}
#sp-peer:not(:empty)+span{display:none}
.sp-side .sp-pop{color:var(--down);font-weight:650;font-size:19px}
.sp-gauge{width:min(380px,92%);margin:12px auto 0;position:relative;display:grid;place-items:center;min-width:0;isolation:isolate}
.sp-gauge>svg{width:100%;height:auto;overflow:visible;stroke:none}
.sp-gauge text{font:550 12px system-ui;fill:#bad0e6}
#sp-arc{transition:stroke-dasharray .22s ease-out}
#sp-needle{transition:transform .22s ease-out;transform-origin:180px 166px}
#diagnostics #sp-launch{position:absolute;border-radius:50%;width:43%;aspect-ratio:1;top:50.3%;left:50%;transform:translate(-50%,-50%);border:2px solid #52dfd0;background:radial-gradient(circle at 50% 30%,#21445a,#102a42);font-size:clamp(18px,2.9cqi,27px);box-shadow:0 0 0 7px #54e5cd10,0 0 42px #48f6e429,inset 0 0 29px #24cbd922;padding:0;font-weight:550;letter-spacing:-.025em}
#diagnostics #sp-launch:hover:enabled:not(.sp-running){box-shadow:0 0 0 7px #54e5cd1f,0 0 40px #48f6e451;background:#1f4257}
#diagnostics #sp-launch.sp-running{background:#121d2e;display:flex;flex-direction:column;gap:2px;box-shadow:none;border-color:#58758b;font-size:var(--control-size)}
#diagnostics #sp-launch.sp-running:hover:enabled{border-color:var(--red)}
#sp-launch>*{pointer-events:none}
#sp-launch.sp-running b{font-size:clamp(27px,4cqi,38px);font-weight:560;letter-spacing:-.04em}
#sp-launch.sp-running small{color:var(--muted);font-size:12px}
#sp-launch.sp-running span{font-size:12px;color:var(--red);margin-top:3px}
.sp-phase{position:absolute;bottom:3%;width:88%;text-align:center;font-size:13px;color:var(--muted)}
.sp-phase>div{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sp-bottom{border-top:1px solid #2e4056;padding:13px 20px;display:flex;gap:6px 18px;justify-content:space-between;color:var(--muted);font-size:12px;flex-wrap:wrap;background:#101a29}
#sp-error{margin:0 18px 16px;color:var(--orange);text-align:center}
#sp-history table{width:100%;font-size:13px}
#sp-history .link{min-height:0;padding:0;border:0;background:none;color:var(--blue);text-align:left;text-decoration:underline;text-underline-offset:3px}
#sp-history .link:disabled{opacity:1;color:var(--ink);text-decoration:none}
#sp-history td{font-variant-numeric:tabular-nums}
#sp-history small{display:block;color:var(--muted);font-size:12px}
#sp-history .sp-failed{color:var(--orange)}
#sp-history tr:last-child td{border-bottom:0}
@container speed (max-width:730px){
 .sp-gauge{width:min(92%,328px);margin-top:5px}
 .sp-metrics{padding-top:18px}
}
@container speed (max-width:460px){
 .sp-metrics{grid-template-columns:repeat(2,minmax(0,1fr));row-gap:14px}
 .sp-metrics>div:nth-child(3){border:0}
 .sp-metrics b{font-size:23px}
 .sp-metrics span{font-size:12px}
 .sp-area{grid-template-columns:minmax(0,1fr);gap:12px;padding:14px 0}
 .sp-side{gap:4px}
 .sp-side strong{font-size:16px}
 .sp-side .sp-address{padding-top:3px}
 .sp-side+.sp-side{border-left:0;padding-top:12px;border-top:1px solid var(--line)}
 .sp-bottom{padding:10px 16px}
 .sp-phase{bottom:2%}
 #sp-launch.sp-running b{font-size:23px}
}
@media (prefers-reduced-motion:reduce){#sp-arc,#sp-needle{transition:none}}
`;
const icon=(d,cls='')=>'<svg class="'+cls+'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="'+d+'"/></svg>';
const ticks=[0,1,5,10,20,50,100,200,500,1000];
const number=x=>Number.isFinite(x)?fmt(x,1):'—';
function angle(rate){
  const n=ticks.findIndex(t=>t>=rate);
  if(n<0)return 1;
  return n?(n-1+(rate-ticks[n-1])/(ticks[n]-ticks[n-1]))/(ticks.length-1):0
}
function dial(){
  const xy=(f,r)=>{
    const a=(139+262*f)*Math.PI/180;
    return [180+Math.cos(a)*r,166+Math.sin(a)*r]
  };
  const path='M'+xy(0,123).join(' ')+' A123 123 0 1 1 '+xy(1,123).join(' ');
  let marks='';
  for(let i=0;i<=45;i++){
    const [x,y]=xy(i/45,138),[a,b]=xy(i/45,i%5?133:129);
    marks+='<path d="M'+a+' '+b+'L'+x+' '+y+'" stroke="'+(i%5?'#46617e':'#b0c9df')+'" stroke-width="'+(i%5?1:2)+'"/>'
  }
  ticks.forEach((v,i)=>{
    const [x,y]=xy(i/9,154);
    marks+='<text x="'+x+'" y="'+(y+4)+'" text-anchor="middle">'+v+'</text>'
  });
  return '<svg viewBox="0 0 360 330" aria-hidden="true"><defs><linearGradient id="sp-grad"><stop stop-color="#4de7c6"/><stop offset=".55" stop-color="#43bbff"/><stop offset="1" stop-color="#ad8aff"/></linearGradient></defs>'+
    marks+'<path d="'+path+'" stroke="#2c425c" fill="none" stroke-width="6" stroke-linecap="round"/>'+
    '<path id="sp-arc" d="'+path+'" stroke="url(#sp-grad)" stroke-width="6" fill="none" stroke-linecap="round" pathLength="1000" stroke-dasharray="0 1000"/>'+
    '<g id="sp-needle"><path d="M180 31l-4 23h8z" fill="#d9f9ff"/></g></svg>'
}
const metric=(id,name,unit,color,d)=>'<div style="--accent:'+color+'"><span>'+icon(d)+'<span>'+name+'</span></span><b id="sp-'+id+'">—</b><small>'+unit+'</small></div>';
const ui=()=>'<div class="stack" id="speed-browser"><div class="box" id="speed-console">'+
  '<div class="sp-metrics">'+
  metric('down','Загрузка','Мбит/с','var(--down)','M12 3v17M5 13l7 7 7-7')+
  metric('up','Отдача','Мбит/с','var(--up)','M12 21V4M5 11l7-7 7 7')+
  metric('ping','Пинг','мс','#ffc46e','M2 12h5l3-8 4 16 3-8h5')+
  metric('jitter','Джиттер','мс','#81aaff','M3 9v6m4-10v14m5-16v18m5-14v10m4-7v4')+'</div>'+
  '<div class="sp-gauge">'+dial()+'<button type="button" id="sp-launch" class="primary" data-write>Старт</button><div class="sp-phase" role="status" id="sp-phase"></div></div>'+
  '<div class="sp-area"><div class="sp-side"><label class="sp-flag" for="sp-channel">'+icon('M4 4h16v13H4zM2 20h20')+'<span>Маршрут теста</span></label>'+
  '<select id="sp-channel" data-write></select><div class="sp-address"><span id="sp-peer"></span><span>Выход в интернет</span> <em id="sp-ip">—</em></div></div>'+
  '<div class="sp-side"><span class="sp-flag sp-cloud">'+icon('M6 19a5 5 0 1 1 .5-10A7 7 0 0 1 20 11a4 4 0 0 1-1 8z')+'<span>Сервер измерения</span></span>'+
  '<div class="sp-location"><strong>Cloudflare</strong><em id="sp-colo" class="sp-pop">Авто</em></div><span>Узел назначает Cloudflare по маршруту от выходного IP.</span></div></div>'+
  '<div id="sp-error" role="alert" hidden></div><div class="sp-bottom"><span>Проверка по HTTPS с этого устройства</span><span id="sp-budget"></span></div></div>'+
  '<p id="sp-draft" class="warn" hidden>Примените черновик, чтобы проверить новые каналы. Сейчас используются действующие маршруты.</p>'+
  '<div id="sp-results" class="box stack" hidden><h3>Результаты замера</h3><div id="sp-history"></div></div></div><div id="speed-native" hidden></div>';
const tr=s=>window.uiText?.(s)||s;
const cities={FRA:'Frankfurt',HEL:'Helsinki',AMS:'Amsterdam',ARN:'Stockholm',CDG:'Paris',LHR:'London',ALA:'Almaty',WAW:'Warsaw',RIX:'Riga',TLL:'Tallinn',VIE:'Vienna',ZRH:'Zürich',IST:'Istanbul',MAD:'Madrid',MXP:'Milan',NRT:'Tokyo',SIN:'Singapore',SJC:'San Jose',IAD:'Ashburn',EWR:'Newark',LAX:'Los Angeles',MRS:'Marseille'};
const phaseTitle={calibrate:'Подбираем потоки',connect:'Идёт подключение',ping:'Определяем задержку',down:'Измеряем загрузку',up:'Измеряем отдачу',canceled:'Тест остановлен',done:'Тест завершён',error:'Ошибка измерения',partial:'Готово с ошибками'};
let view,job,config,saving=false,mode='client',phase='',results=[],current,frame,refreshRouter,legacyBusy=false,version='';
const paths=()=>[...new Map(list(view.health_nodes).filter(x=>x.channel?.startsWith('CHANNEL-')).map(x=>[x.channel,x])).values()];
function choices(){
 const options=[['scenario','Общий сценарий'],['DIRECT','Прямое соединение']];
 if(view.channel!=='REJECT')options.unshift(['selected','Основной маршрут']);
 if(paths().length)options.push(['channels','Все включённые каналы']);
 return options.concat(paths().map(n=>[n.channel,n.label||n.name||n.channel]))
}
// Only a refusal inside the verified Cloudflare connection starts a pause.
const throttle=/^Cloudflare · HTTP 429(?: · (trace|ping|down|up) · ([1-9]\d{0,8}))?$/;
const pauseKey='uvpnc.speed.cloudflareRetryAt';
let retryAt=0,pauseTimer;
function readPause(){
  try{
    const until=Number(localStorage.getItem(pauseKey));
    if(Number.isSafeInteger(until)&&until>Date.now()&&until-Date.now()<1e12)retryAt=Math.max(retryAt,until)
  }catch{}
}
function pauseFor(message,at=Date.now()){
  const match=throttle.exec(message);
  if(!match)return false;
  const until=at+1000*Number(match[2]||120);
  if(until<=retryAt||until<=Date.now())return false;
  retryAt=until;
  try{localStorage.setItem(pauseKey,String(retryAt))}catch{}
  return true
}
function syncPauses(entries){
  for(const entry of entries){
    if(entry.source!=='client'||!Number.isSafeInteger(entry.at)||entry.at>Date.now()+30000)continue;
    for(const row of entry.routes)if(pauseFor(row.error,entry.at))queueDraw()
  }
}
function remaining(){return Math.max(0,Math.ceil((retryAt-Date.now())/1000))}
readPause();
window.addEventListener('storage',e=>{
  if(e.key===pauseKey){readPause();if($('sp-launch'))queueDraw()}
});
function failureText(message){
  const limited=throttle.exec(message);
  if(limited){
    const phase={trace:'Определение узла',ping:'Пинг',down:'Загрузка',up:'Отдача'}[limited[1]];
    return (phase?tr(phase)+' · ':'')+tr('Cloudflare ограничил частоту запросов (HTTP 429).')+' '+tr('Попробуйте 4 потока после паузы.')
  }
  // Old history entries have no stage. Do not infer it from the route.
  const denied=/^Cloudflare · HTTP 403(?: · (trace|ping|down|up)( · challenge)?)?$/.exec(message);
  if(!denied)return message;
  const phase={trace:'Определение узла',ping:'Пинг',down:'Загрузка',up:'Отдача'}[denied[1]];
  const reason=denied[2]?'Cloudflare запросил проверку браузера (HTTP 403). Замер остановлен.':
    'Cloudflare отклонил запрос (HTTP 403). Повторите замер позже.';
  return (phase?tr(phase)+' · ':'')+tr(reason)
}
function display(row){
  const n=el('div');n.translate=false;
  const pick=button(row.name,()=>{
    if(job||saving)return;
    const c=$('sp-channel');
    if(!Array.from(c.options).some(o=>o.value===row.route))return;
    if(mode!=='client')selectMode('client');
    c.value=row.route;current=row;phase=row.phase;budget();draw()
  },!!view.read_only||!choices().some(([k])=>k===row.route));
  pick.className='link';pick.title=tr('Показать результат канала');n.append(pick);
  if(row.error)n.append(el('small','sp-failed',failureText(row.error)));
  if(row.phase==='canceled')n.append(el('small','sp-failed',tr('Тест остановлен')));
  return n
}
function historyTable(){
  $('sp-results').hidden=!results.length;
  if(!results.length)return;
  drawRows('sp-history',results)
}
function siteLabel(code){
  return [code,cities[code]].filter(Boolean).join(' · ')
}
window.speedSiteLabel=siteLabel;
function drawRows(id,rows){
  const details=rows.length>1;
  table(id,['Канал теста','Сервер измерения',...(details?['Протокол','Потоки']:[]),'Загрузка','Отдача','Пинг','Джиттер'],
    rows.map(r=>{
      // r.ip is the public client exit observed by Cloudflare, not its server.
      const location=el('span','',siteLabel(r.colo)||'—');
      location.translate=false;
      const extra=details?[r.ip?(r.ip.includes(':')?'IPv6':'IPv4'):'—',String(r.streams||'—')]:[];
      return [display(r),location,...extra,...['down','up','ping','jitter'].map(k=>Number.isFinite(r[k])?
        number(r[k])+' '+tr(['up','down'].includes(k)?'Мбит/с':'мс'):'—')]
    }))
}
function draw(){
  frame=null;
  const r=current||{},rate=r.rate||0;
  for(const key of ['down','up','ping','jitter'])text('sp-'+key,number(key===phase&&rate?rate:r[key]));
  text('sp-ip',r.ip||'—');
  text('sp-colo',siteLabel(r.colo)||'Авто');
  const ratio=angle(job?rate:(r.down||0));
  $('sp-arc').setAttribute('stroke-dasharray',(ratio*1000)+' 1000');
  $('sp-needle').style.transform='rotate('+(-131+ratio*262)+'deg)';
  $('sp-phase').replaceChildren();
  if(job&&r.name)$('sp-phase').append(el('div','',r.name+(r.streams?' · ×'+r.streams:'')));
  if(phase)$('sp-phase').append(el('span','',phaseTitle[phase]));
  const start=$('sp-launch');
  const wait=remaining();
  clearTimeout(pauseTimer);
  start.classList.toggle('sp-running',!!job);
  if(job){
    if(!start.firstElementChild)start.replaceChildren(el('b'),el('small','','Мбит/с'),el('span'));
    start.firstElementChild.textContent=number(rate);
    const action=tr(job.signal.aborted?'Остановка…':'Остановить');
    if(start.lastElementChild.textContent!==action)start.lastElementChild.textContent=action;
    start.setAttribute('aria-label',action)
  }else if(wait){
    const time=Math.floor(wait/60)+':'+String(wait%60).padStart(2,'0');
    start.textContent=tr('Пауза')+' '+time;start.removeAttribute('aria-label');
    pauseTimer=setTimeout(queueDraw,Math.min(1000,retryAt-Date.now()))
  }else{
    start.textContent=results.length?'Повторить':'Старт';start.removeAttribute('aria-label')
  }
  const msg=r.error?failureText(r.error):wait?failureText('Cloudflare · HTTP 429'):(view.read_only?'Тест доступен администратору':legacyBusy?'Доступно после остановки теста на роутере':'');
  text('sp-error',msg);$('sp-error').hidden=!msg;
  config.lock(!!job||saving);
  $('sp-channel').disabled=!!job||saving||!!view.read_only;
  $('sp-router').disabled=!!job||saving;
  start.disabled=!!view.read_only||saving||(!job&&(wait>0||legacyBusy||!config.valid()))||!!job?.signal.aborted
}
function queueDraw(){if(!frame)frame=requestAnimationFrame(draw)}
function budget(){
 const count=$('sp-channel').value==='channels'?paths().length:1;
 window.speedHistory.showBudget($('sp-budget'),config.read(),count)
}
function controls(){
 const entries=choices(),key=JSON.stringify([entries,view.channel,view.peer,view.pending]);
 if(version!==key&&!job){
   if(version){current=null;phase='';results=[];historyTable();queueDraw()}
   version=key;
   const c=$('sp-channel'),original=c.value;
   c.replaceChildren(...entries.map(([key,label])=>{const opt=new Option(label,key);if(key.startsWith('CHANNEL-'))opt.translate=false;return opt}));
   if(entries.some(([key])=>key===original))c.value=original;
   $('sp-peer').textContent=view.peer||'';$('sp-draft').hidden=!view.pending;budget();
 }
}
async function run(){
 if(job){job.abort();draw();return}
 if(view.read_only||legacyBusy||saving||remaining()||!config.valid())return;
 const limits=config.read();
 const choice=$('sp-channel').value,context=view,all=choices().filter(([key])=>choice==='channels'?key.startsWith('CHANNEL-'):key===choice);
 job=new AbortController();
 results=[];historyTable();
 try{
   for(const [route,name] of all){
     if(job.signal.aborted)break;
     current={name:route.startsWith('CHANNEL-')?name:tr(name),route};phase='connect';draw();
     try{
       const running=job,entry=current;
       await window.clientSpeedTest(route,context,job.signal,delta=>{
         if(job!==running||current!==entry||running.signal.aborted)return;
         Object.assign(current,delta);if(delta.phase)phase=delta.phase;queueDraw()
       },limits);
     }catch(e){
       if(job.signal.aborted)current.phase='canceled';
       else {current.error=e.message||'Не удалось измерить скорость';current.phase='error'}
     }
     results.push(current);historyTable();
     // A batch can share the same exit IP. Do not retry or move to the next
     // route after a rate limit, even if the request was a latency probe.
     if(pauseFor(current.error)||remaining())break;
     if(view.revision!==context.revision||view.active!==context.active){
       current.phase='error';current.error='Проверка прервана из-за изменения настроек';break
     }
   }
 }finally{
   phase=job.signal.aborted?'canceled':results.every(r=>r.error)?'error':results.some(r=>r.error)?'partial':'done';
   const canceled=job.signal.aborted;
   job=null;saving=true;draw();
   const saved=results.length&&await window.speedHistory.save(results,canceled,limits);
   saving=false;
   controls();draw();
   if(saved){$('sp-results').hidden=true;$('sp-history').replaceChildren()}
   else historyTable()
 }
}
function selectMode(next){
 mode=next;
 $('sp-browser').setAttribute('aria-pressed',String(mode==='client'));
 $('sp-router').setAttribute('aria-pressed',String(mode==='router'));
 $('speed-browser').hidden=mode!=='client';$('speed-native').hidden=mode!=='router';
 if(mode==='router')refreshRouter();else draw()
}
window.addEventListener('pagehide',()=>job?.abort());
window.renderSpeedConsole=(v,running,renderRouter)=>{
 view=v;refreshRouter=renderRouter;const host=$('diag-speed-panel');
 if(!$('sp-launch')){
   window.panelI18n?.add(labels);
   const css=el('style');css.textContent=style;document.head.append(css);
   $('diag-speed-modes').innerHTML='<button id="sp-browser" data-view-only type="button" aria-pressed="true">С клиента</button><button id="sp-router" data-view-only type="button" aria-pressed="false">С роутера</button>';
   host.innerHTML=ui();
   config=window.speedHistory.limits('client',{seconds:10,mib:40,streams:4,family:0});
   config.onchange=()=>{budget();draw()};
   $('speed-console').querySelector('.sp-area').after(config.root);
   window.speedHistory.mount(host,drawRows,window.renderRouterMeasurement,syncPauses);
   $('sp-channel').onchange=()=>{current=null;phase='';budget();draw()};
   $('sp-browser').onclick=()=>selectMode('client');$('sp-router').onclick=()=>selectMode('router');
   $('sp-launch').onclick=run;draw()
 }
 if(legacyBusy!==running){legacyBusy=running;queueDraw()}
 controls();
 if(mode==='router')refreshRouter()
};
})();
