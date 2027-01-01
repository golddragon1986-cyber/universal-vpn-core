// The volume holds the last ten complete runs. Stream only the revision.
// Render expanded tables lazily so a long subscription is cheap to browse.
(()=>{
'use strict';
window.panelI18n?.add({
 'Протокол':'Protocol','Авто':'Auto',
 'Число потоков зависит от пинга и лимитов.':'The stream count depends on latency and transfer limits.',
 'Потоки':'Parallel streams','Время на канал':'Time per route','Объём на канал':'Data per route',
 'История замеров':'Test history','Максимум за серию':'Maximum for this run',
 'Выберите время или объём теста на канал':'Choose a time or data limit per route',
 'Отсчёт начинается после проверки задержки.':'Timing starts after the latency check.',
 'Время делится поровну между загрузкой и отдачей.':'Time is split evenly between download and upload.',
 'Загрузка':'Download','Отдача':'Upload','Без ограничения по объёму':'No data limit',
 'Данные теста':'Test data','Каналы':'Channels','Время':'Time','Объём':'Data',
 'Замеров пока нет':'No tests yet','Не удалось прочитать историю замеров':'Could not load test history',
 'Не удалось сохранить результат на роутере':'Could not save this result on the router',
 'Остановлено':'Stopped','Ошибка замера':'Test failed','С ошибками':'Partial results',
 'Время поделено между четырьмя проходами. Измеряется только загрузка.':'Time is split across four passes. Only download is measured.',
 'Завершено':'Completed'
});
const tr=s=>window.uiText?.(s)||s;
const css=el('style');
css.textContent=String.raw`
.sp-limits{display:flex;flex-wrap:wrap;gap:12px 18px;align-items:end;min-width:0}
#speed-console>.sp-limits{width:min(100%,820px);margin:0 auto;border-top:1px solid #2e4056;padding:14px clamp(16px,4cqi,38px)}
.sp-limits label{flex:0 1 144px}
#speed-native .sp-limits .sp-server{flex:1 1 230px;max-width:310px;min-width:0}
#speed-console>.sp-limits label{flex:1 1 140px}
@container speed (max-width:640px){
 #speed-console>.sp-limits label{flex-basis:calc(50% - 10px)}
}
#speed-console>.sp-limits .sp-limit-help{flex:1 0 100%;min-width:0}
.sp-limit-help{flex:1 1 210px;font-size:12px;color:var(--muted);align-self:center;line-height:1.55}
.sp-limit-help.warn{color:var(--orange)}
#sp-archive{padding:0;overflow:hidden}
#sp-archive h3{display:flex;justify-content:space-between;align-items:center;padding:14px var(--inset)}
#sp-archive h3 small{font-weight:500;color:var(--muted)}
#sp-archive details{border-top:1px solid var(--line);background:transparent;border-radius:0;padding:0}
#sp-archive details[open] summary{background:#1c293c}
#sp-archive summary{cursor:pointer;display:flex;align-items:center;gap:12px;min-height:54px;padding:12px var(--inset);list-style:none}
#sp-archive summary::-webkit-details-marker{display:none}
#sp-archive summary:before{content:'';flex:none;width:7px;height:7px;border:solid #a9bedb;border-width:0 2px 2px 0;transform:rotate(-45deg)}
#sp-archive details[open] summary:before{transform:rotate(45deg)}
#sp-archive summary:hover{background:#202e43}
.sp-summary{display:grid;min-width:0;flex:1;align-items:center;grid-template-columns:154px 96px minmax(0,1fr) auto;gap:6px 12px;font-size:13px;font-weight:500}
.sp-summary time{white-space:nowrap;color:var(--ink)}
.sp-summary .sp-subtitle{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.sp-summary small{color:var(--muted);font-size:12px}
.sp-summary .sp-failed{color:var(--orange)}
.sp-stat{display:flex;gap:12px;align-items:center;justify-content:flex-end;flex-wrap:wrap}
.sp-stat span:first-child{color:#54e5cd}
.sp-stat span+span{color:#b59aff}
.sp-body{padding:14px var(--inset)}
.sp-body .sp-meta{font-size:12px;color:var(--muted);display:flex;flex-wrap:wrap;gap:4px 18px;margin-bottom:12px}
.sp-body small{display:block;color:var(--muted)}
.sp-body small.sp-failed{color:var(--orange)}
.sp-body button.link{min-height:0;border:0;background:none;color:var(--blue);text-align:left;padding:0}
.sp-body button.link:disabled{opacity:1;color:inherit}
#sp-warning{color:var(--orange);padding:0 16px 14px}
@container diagnostics (max-width:760px){
 .sp-summary{grid-template-columns:1fr auto;gap:6px 10px}
 .sp-summary small{text-align:right}
 .sp-stat{gap:6px}
}
@container diagnostics (max-width:520px){
 .sp-limits{gap:8px}
 .sp-limits label{flex:1 1 40%}
 .sp-limits .sp-limit-help{flex-basis:100%}
 .sp-summary{grid-template-columns:minmax(0,1fr) auto}
 .sp-summary time{font-size:12px}
 .sp-summary .sp-subtitle,.sp-summary .sp-stat{grid-column:1/-1;justify-content:start}
 .sp-body{padding:10px}
}
`;
document.head.append(css);
const times=[0,5,10,20],sizes=[0,5,10,20,40,80,160];
const units=(value,unit)=>value?value+' '+tr(unit):tr('Нет');
function limits(source,defaults){
 const key='uvpnc.speed.'+source;
 let stored;
 try{stored=JSON.parse(localStorage.getItem(key))}catch{}
 const current=times.includes(stored?.seconds)&&sizes.includes(stored?.mib)?stored:defaults;
 const root=el('div','sp-limits'),note=el('div','sp-limit-help');
 const select=(type,title,values,unit)=>{
   const label=el('label','form-field'),c=writeControl(el('select'));
   label.append(el('span','',title));
   c.id='sp-'+source+'-'+type;
   for(const v of values){
     const label=type==='family'?(v?'IPv'+v:'Авто'):type==='streams'?(v?String(v):'Авто'):v?v+' '+unit:'Нет';
     c.add(new Option(label,v))
   }
   c.value=values.includes(current[type])?current[type]:defaults[type]??values[0];label.append(c);root.append(label);return c
 };
 const seconds=select('seconds','Время на канал',times,'с');
 const mib=select('mib','Объём на канал',sizes,'МиБ');
 const family=source==='client'?select('family','Протокол',[0,4,6],''):null;
 const streams=source==='client'?select('streams','Потоки',[1,4,8,16,0],''):null;
 const read=()=>({seconds:+seconds.value,mib:+mib.value,...(streams?{streams:+streams.value,family:+family.value}:{})});
 const valid=()=>!!(+seconds.value||+mib.value);
 const explain=()=>{
   const p=read();
   note.classList.toggle('warn',!valid());
   note.replaceChildren();
   if(!valid()){note.append(el('span','','Выберите время или объём теста на канал'));return}
   if(source==='router'){
     note.append(el('span','','Время поделено между четырьмя проходами. Измеряется только загрузка.'));
     return
   }
   if(p.mib)note.append(el('span','','Загрузка'),' '+units(p.mib*3/5,'МиБ'),' · ',el('span','','Отдача'),' '+units(p.mib*2/5,'МиБ'),' ');
   if(p.seconds){
     if(p.mib)note.append(' · ');
     note.append(el('span','','Время делится поровну между загрузкой и отдачей.'))
   }
   if(!p.streams)note.append(' ',el('span','','Число потоков зависит от пинга и лимитов.'))
 };
 const api={root,read,valid,refresh:explain,lock:disabled=>{
   for(const control of controls)control.disabled=disabled||!!window.readerMode?.active
 }};
 const controls=streams?[seconds,mib,family,streams]:[seconds,mib];
 for(const c of controls)c.onchange=()=>{
   try{localStorage.setItem(key,JSON.stringify(read()))}catch{}
   explain();api.onchange?.()
 };
 root.append(note);explain();return api
}
function showBudget(host,p,count){
 host.replaceChildren();
 if(!p.seconds&&!p.mib)return;
 const title=el('span','','Максимум за серию');
 host.append(title,' · ',[p.seconds?units(p.seconds*count,'с'):'',p.mib?units(p.mib*count,'МиБ'):''].filter(Boolean).join(' / '));
 if(count>1)host.append(' · ',el('span','','Каналы'),' '+count)
}
let serial=0,seen,active=false,firstLoad=true,paintClient,paintRouter,onHistory,entries=[];
let warned=false;
const warn=msg=>{warned=!!msg;$('sp-warning').hidden=!msg;$('sp-warning').textContent=msg||''};
const status={error:'Ошибка замера',partial:'С ошибками',canceled:'Остановлено',done:'Завершено'};
function item(row,opened){
 const d=el('details'),head=el('summary'),grid=el('div','sp-summary'),body=el('div','sp-body');
 d.dataset.run=row.id;
 const date=new Date(row.at),stamp=el('time','',date.toLocaleDateString('ru-RU')+' · '+date.toLocaleTimeString('ru-RU',{hour12:false}));
 stamp.dateTime=date.toISOString();
 const many=row.routes.length>1,one=row.routes[0],source=row.source==='client';
 const caption=el('span','sp-subtitle');
 if(many)caption.append(el('span','','Каналы'),' · '+row.routes.length);
 else if(one){
   const label=one.label||one.name||({selected:'Основной маршрут',DIRECT:'Напрямую',scenario:'По сценарию'}[one.route])||one.route;
   caption.textContent=routeCaption(one.route,routeCaption(label))+(one.colo?' · '+one.colo:'')
 }
 if(!source)caption.append(' · '+(row.server==='cloudflare'?'Cloudflare':'WTnet'));
 const result=el('span','sp-stat');
 if(!many&&source&&Number.isFinite(one?.down)){
   result.append(el('span','','↓ '+fmt(one.down,1)));
   if(Number.isFinite(one.up))result.append(el('span','','↑ '+fmt(one.up,1)));
   result.append(el('small','','Мбит/с'))
 }
 if(!result.childNodes.length||row.status!=='done')result.append(el('small',row.status==='done'?'':'sp-failed',status[row.status]||'—'));
 grid.append(stamp,el('small','',source?'С клиента':'С роутера'),caption,result);
 head.append(grid);d.append(head,body);
 const render=()=>{
   if(!d.open||body.childNodes.length)return;
   const meta=el('div','sp-meta'),p=row.limits||{};
   if(!source){
     const server=el('span');
     server.append(el('span','','Сервер измерения'),' · '+(row.server==='cloudflare'?'Cloudflare':'WTnet'));
     meta.append(server)
   }
   for(const [label,value] of [['Время на канал',units(p.seconds,'с')],['Объём на канал',units(p.mib,'МиБ')],['Данные теста',size(row.bytes||0)]]){
     const n=el('span');n.append(el('span','',label),' · '+value);meta.append(n)
   }
   if(source){
     const automatic=row.streams===0;
     const count=automatic?one?.streams:(row.streams||1);
     const n=el('span');n.append(el('span','','Потоки'),' · ');
     if(automatic)n.append(el('span','','Авто'));
     if(count)n.append(automatic?' ('+count+')':String(count));
     const ip=one?.ip,actual=ip?(ip.includes(':')?6:4):0;
     const proto=el('span');proto.append(el('span','','Протокол'),' · ');
     if(row.family)proto.append('IPv'+row.family);
     else{
       proto.append(el('span','','Авто'));
       if(actual)proto.append(' (IPv'+actual+')')
     }
     meta.append(n,proto)
   }
   const area=el('div');area.id='sp-table-'+row.id;
   body.append(meta,area);
   if(row.error)body.append(el('p','warn',row.error));
   if(source)paintClient(area.id,row.routes.map(r=>({streams:row.streams??1,...r})));else paintRouter(area.id,row)
 };
 d.ontoggle=render;
 return {d,init:()=>{if(opened){d.open=true;render()}}}
}
async function load(openId){
 const ticket=++serial;
 try{
   const data=await window.moduleRun('speed','history');
   if(serial!==ticket||!Array.isArray(data.history))return false;
   seen=data.version;
   const host=$('sp-records');
   const open=new Set(openId?[]:[...host.querySelectorAll('details[open]')].map(n=>n.dataset.run));
   if(openId)open.add(openId);
   entries=data.history.slice(0,10);
   onHistory?.(entries);
   $('sp-count').textContent=entries.length+' / 10';
   const items=entries.map(r=>item(r,open.has(r.id)));
   host.replaceChildren(...items.map(r=>r.d));
   for(const r of items)r.init();
   if(!entries.length)host.append(el('div','empty','Замеров пока нет'));
   if(!warned||firstLoad)warn('');
   firstLoad=false;
   return !openId||entries.some(r=>r.id===openId)
 }catch(e){if(serial===ticket)warn('Не удалось прочитать историю замеров');return false}
}
function mount(host,clientTable,routerTable,onLoad){
 onHistory=onLoad;
 paintClient=clientTable;paintRouter=routerTable;
 const archive=el('div','box');archive.id='sp-archive';
 const title=el('h3'),count=el('small');count.id='sp-count';
 title.append(el('span','','История замеров'),count);
 const records=el('div');records.id='sp-records';
 const notice=el('div');notice.id='sp-warning';notice.hidden=true;notice.setAttribute('role','alert');
 archive.append(title,notice,records);host.append(archive)
}
function watch(report){
 if(!$('sp-archive'))return;
 const visible=!$('diag-speed-panel').closest('[hidden]');
 if(!visible){active=false;return}
 if(!active||report?.history_version!=null&&seen!=null&&report.history_version>seen){
   active=true;
   if(report?.history_error)warn('Не удалось сохранить результат на роутере');
   const recent=!firstLoad&&report?.history_id&&!entries.some(r=>r.id===report.history_id);
   void load(recent?report.history_id:null)
 }
}
async function save(rows,canceled,config){
 const id=Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,'0')).join('');
 const routes=rows.map(({rate,...r})=>r.error?.includes('://')?{...r,error:'Ошибка замера'}:r);
 try{
   await window.moduleRun('speed','record',{id,routes,canceled,limits:config});
   warn('');
   return await load('c-'+id)
 }catch{
   warn('Не удалось сохранить результат на роутере');
   return false
 }
}
window.speedHistory={mount,watch,save,limits,showBudget};
})();
