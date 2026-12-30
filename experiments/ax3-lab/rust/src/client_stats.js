// The client ledger is indexed by IP. Never add subnet totals to its rows.
(()=>{
'use strict';
let requested;
document.getElementById('usage-clients').addEventListener('click',e=>{
  if(!e.ctrlKey&&!e.metaKey&&!e.shiftKey&&!e.altKey&&e.button===0)requested=''
});
window.showClientStats=ip=>{
  requested=ip;
  history.pushState(null,'','?tab=clients&view=stats');route()
};
const words={
 'Список клиентов':'Client list','Статистика':'Statistics','Статистика клиентов':'Client statistics',
 'Найти клиента':'Find client','IP, сеть, имя или MAC':'IP, subnet, name or MAC',
 'Активные':'Active','Все':'All','Фильтр по соединениям':'Filter by connections','По трафику':'Most traffic',
 'По приёму':'Most received','По передаче':'Most sent','По соединениям':'Most connections',
 'По IP-адресу':'IP address','Сортировка клиентов':'Sort clients','Поиск по статистике':'Search statistics',
 'Учёт с':'Accounting since','Последний замер':'Last sample','Адресов':'Addresses',
 'Активных соединений':'Active connections','Доля трафика':'Traffic share',
 'Открыть соединения':'View connections','Применённая политика':'Applied policy',
 'Сервер DHCP':'DHCP server',
 'Ищем политику…':'Looking up policy…','Политика недоступна':'Policy unavailable',
 'Нет клиентов по заданному запросу':'No matching clients','Нет замеров по клиентам':'No client measurements yet',
 'Сбросить фильтры':'Reset filters','Нет свежих данных':'No recent data',
 'Показаны только соединения через Mihomo. Трафик учитывается по IP. Имя и MAC относятся к текущей аренде DHCP.':
   'Only connections through Mihomo are shown. Traffic is counted by IP. The name and MAC refer to the current DHCP lease.',
 'Нет свежих данных о соединениях.':'No recent connection data.',
 'Часть адресов объединена в «Прочие».':'Some addresses are grouped under Other.',
 'Показаны первые 4096 соединений.':'Only the first 4096 connections are shown.',
 'Доступны только замеры открытых соединений.':'Only sampled open connections are counted.',
 'Ошибка сохранения счётчиков.':'Could not save counters.',
 'Прочие':'Other',
 'Суммарно':'Total','Соединений':'Connections',
 'Доля от всего учтённого трафика до фильтрации':'Share of all recorded traffic before filtering',
 'После следующего замера':'After the next sample',
 'Скорость приёма':'Download rate','Скорость передачи':'Upload rate','Интервал замера':'Sample interval',
 'Значения по выбранным адресам':'Totals for matching addresses'
};
const style=el('style');
style.textContent=`
#client-stats{container:client-stats / inline-size;min-width:0;padding:var(--inset);gap:12px}
.cs-tools{display:flex;flex-wrap:wrap;gap:8px;align-items:center}
.cs-tools>:is(input,select,button){font-size:var(--control-size);padding:6px 9px}
.cs-tools input[type=search]{flex:1 1 200px;min-width:0}
.cs-tools select{width:auto;max-width:100%}
.cs-view{display:flex;align-items:stretch;gap:3px;padding:3px;border:1px solid var(--control-border);border-radius:8px;background:var(--input-bg)}
.cs-view button{background:transparent;border:0;border-radius:6px;color:var(--muted);padding:4px 11px;font-size:var(--control-size);min-height:calc(var(--control-height) - 8px)}
.cs-view button[aria-pressed=true]{color:white;background:#2c456e}
@container client-stats (max-width:440px){.cs-tools .cs-view{flex:1}.cs-view button{flex:1}}
.cs-summary{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));border:1px solid var(--line);border-radius:10px;overflow:hidden}
.cs-summary>div{padding:10px 14px;min-width:0}
.cs-summary>div+div{border-left:1px solid var(--line)}
.cs-summary b{display:block;font-variant-numeric:tabular-nums;font-size:18px;margin-top:3px}
#client-stats table{table-layout:fixed;font-variant-numeric:tabular-nums}
#client-stats :is(th,td){min-width:0;padding:10px 6px;text-align:right;overflow-wrap:anywhere}
@container client-stats (min-width:761px){
 #client-stats :is(th,td):first-child:not(:only-child){padding-left:0}
 #client-stats :is(th,td):last-child:not(:only-child){padding-right:0}
}
#client-stats :is(th,td):first-child{width:30%;text-align:left}
#client-stats th:nth-child(2){width:14%}
#client-stats .cs-address{background:none;border:0;display:flex;align-items:center;gap:8px;color:var(--blue);text-align:left;padding:0;min-height:32px;max-width:100%}
.cs-address:before{content:'▸';color:var(--muted)}
.cs-address[aria-expanded=true]:before{content:'▾'}
.cs-address:hover span{text-decoration:underline}
.cs-name{font-weight:500;overflow-wrap:anywhere;margin-left:16px}
.cs-share{position:relative;display:flex;align-items:center;justify-content:flex-end;gap:9px}
.cs-share progress{width:62px;max-width:42%;height:5px}
#client-stats .cs-open td{background:var(--alt)}
#client-stats .cs-extra td{padding:14px;background:var(--alt)}
.cs-details{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:14px;text-align:left;align-items:center}
.cs-details small{margin-bottom:3px}
.cs-details button{grid-column:-2/-1;justify-self:end}
@container client-stats (max-width:760px){
 .cs-summary{grid-template-columns:1fr 1fr}
 .cs-summary>div:nth-child(odd){border-left:0}
 .cs-summary>div:nth-child(n+3){border-top:1px solid var(--line)}
 .cs-summary b{font-size:16px}
 .cs-details{grid-template-columns:1fr 1fr}
 .cs-details button{grid-column:1/-1;justify-self:start}
 #client-stats table,#client-stats tbody{display:block}
 #client-stats thead{position:absolute;clip-path:inset(50%);width:1px;height:1px;overflow:hidden}
 #client-stats tr.cs-open{background:var(--alt)}
 #client-stats tr{display:grid;grid-template-columns:1fr 1fr;border-top:1px solid var(--line)}
 #client-stats td,#client-stats td:first-child{width:auto;display:block;text-align:left;border:none;padding:6px 8px}
 #client-stats td:first-child{grid-column:1/-1}
 #client-stats tr[data-ip] td:first-child{grid-column:1}
 #client-stats tr[data-ip] td:nth-child(2){align-self:center;text-align:right}
 #client-stats tr[data-ip] td:last-child{grid-column:1/-1;display:flex;align-items:center;gap:12px}
 #client-stats tr[data-ip] td:last-child:before{margin:0}
 .cs-share{flex:1}
 .cs-share progress{width:auto;flex:1;max-width:none}
 #client-stats td[data-label]:before{content:attr(data-label);display:block;color:var(--muted);font-size:12px;margin-bottom:4px}
 .cs-share{justify-content:flex-end}
 .cs-tools input[type=search]{flex-basis:100%}
}
@container client-stats (max-width:440px){
 .cs-tools select{flex:1 1 100%;width:100%}
 .cs-summary>div{padding:8px}
 .cs-details{grid-template-columns:1fr}
}
`;
const bytes=n=>Number.isFinite(n)&&n>=0?n:0;
const collator=new Intl.Collator('en',{numeric:true});
const OTHER='__other__';
window.createClientStats=({ipRange,raw,dom,input,menu})=>{
 window.panelI18n?.add(words);
 if(!style.isConnected)document.head.append(style);
 const host=el('div','box stack');host.id='client-stats';
 const query=input('','Поиск по статистике');query.type='search';query.placeholder='IP, сеть, имя или MAC';
 let activeOnly=false;
 const active=button('Активные',()=>{choose(true);filter()});
 const allClients=button('Все',()=>{choose(false);filter()});
 const group=dom('div','cs-view',active,allClients);
 group.setAttribute('role','group');group.setAttribute('aria-label','Фильтр по соединениям');
 function choose(value){
   activeOnly=value;
   active.setAttribute('aria-pressed',String(value));
   allClients.setAttribute('aria-pressed',String(!value));
 }
 choose(false);
 const sort=menu([['total','По трафику'],['download','По приёму'],['upload','По передаче'],
   ['live','По соединениям'],['ip','По IP-адресу']],'total','Сортировка клиентов');
 const reset=button('Сбросить фильтры',()=>{query.value='';choose(false);sort.value='total';filter();query.focus()});
 const tools=dom('div','cs-tools',query,sort,group,reset);
 const meta=el('div','cp-meta'),summary=el('div','cs-summary'),warning=el('small','warn');
 const table=el('table','wide'),head=table.createTHead().insertRow(),body=table.createTBody();
 const columns=['IP-адрес','Соединений','Принято','Отправлено','Суммарно','Доля трафика'];
 for(const label of columns){const th=el('th','',label);th.scope='col';head.append(th)}
 head.lastElementChild.title='Доля от всего учтённого трафика до фильтрации';
 summary.setAttribute('role','group');summary.setAttribute('aria-label','Значения по выбранным адресам');
 const blank=el('div','empty'),pages=el('div','flex'),pageInfo=el('small');
 const pager=dom('div','spread',pageInfo,pages);
 host.append(dom('div','spread',el('h2','','Статистика клиентов'),meta),tools,summary,warning,
   table,blank,pager,el('small','hint','Показаны только соединения через Mihomo. Трафик учитывается по IP. Имя и MAC относятся к текущей аренде DHCP.'));
 let ctx,rows=[],grand=0,liveOK=false,partial=false,pageNo=0,selected='',lookupKey='',policy=null;
 let last,previous,interval=0;
 const date=t=>new Date(t*1000).toLocaleString(window.panelI18n?.language==='en'?'en-GB':'ru-RU',
   {day:'2-digit',month:'2-digit',year:'numeric',hour:'2-digit',minute:'2-digit'});
 const metric=(caption,value,cls='')=>dom('div','',el('small','',caption),el('b',cls,value));
 function filter(){pageNo=0;selected='';draw()}
 query.oninput=sort.onchange=filter;
 function update(context,leases,snapshot,liveDHCP){
   ctx=context;
   const s=ctx.s,t=s.traffic||{},counts=t.clients||{};
   liveOK=!!(t.online&&t.live);
   partial=!!(t.live_capped||t.source==='sampled'&&t.capped);
   active.disabled=!liveOK;
   if(!liveOK&&activeOnly){choose(false);pageNo=0}
   const live=liveOK?t.live:{};
   // A subnet policy is not a traffic record. Use only individual IPs here.
   const byIP=new Map(),all=new Set([...Object.keys(counts),...Object.keys(live)]);
   const applied=s.pending&&Array.isArray(s.applied_clients)?s.applied_clients:list(s.network.clients);
   for(const c of [...list(snapshot.clients),...applied]){
     const range=ipRange(c.address);
     if(!range||range[0]!==range[1])continue;
     const ip=c.address.split(/[\/-]/)[0].trim();
     all.add(ip);
     if(c.name&&c.name!==ip&&!c.name.startsWith('Контейнер · '))byIP.set(ip,c.name)
   }
   const dhcp=new Map();
   if(liveDHCP)for(const l of leases){
     if(l.address&&!l.disabled&&(!l.dynamic||l.active)&&(!dhcp.has(l.address)||l.active))dhcp.set(l.address,l)
   }
   if(!t.online||!t.sampled){previous=last=null}
   else if(last?.at!==t.sampled){
     previous=last?.since===t.since&&last?.source===t.source?last:null;
     last={at:t.sampled,since:t.since,source:t.source,counts}
   }
   interval=previous?last.at-previous.at:0;
   grand=0;
   rows=Array.from(all,ip=>{
     const entry=counts[ip],lease=dhcp.get(ip),alias=byIP.get(ip);
     const name=lease?.host||alias||lease?.comment?.replace(/^uvpn-main: dhcp-pin(?:\s*\|\s*|$)/,'').trim()||'';
     const download=bytes(entry?.download),upload=bytes(entry?.upload),total=download+upload;
     grand+=total;
     return {ip,name,alias,lease,download,upload,total,measured:!!entry,
       live:ip===OTHER||!liveOK||partial&&!live[ip]?null:bytes(live[ip])}
   });
   meta.replaceChildren();
   if(t.since)meta.append(dom('small','',el('span','','Учёт с'),' ',raw('span',date(t.since))));
   if(t.sampled)meta.append(dom('small','',el('span','','Последний замер'),' ',raw('span',timestamp(t.sampled))));
   const alerts=[];
   if(!t.online)alerts.push('Нет свежих данных');
   else if(!liveOK)alerts.push('Нет свежих данных о соединениях.');
   if(t.source==='sampled')alerts.push('Доступны только замеры открытых соединений.');
   if((t.capped&&t.source==='core')||counts[OTHER])alerts.push('Часть адресов объединена в «Прочие».');
   if(partial)alerts.push('Показаны первые 4096 соединений.');
   if(t.save_error)alerts.push('Ошибка сохранения счётчиков.');
   warning.hidden=!alerts.length;warning.replaceChildren(...alerts.map(x=>dom('span','',x,' ')));
   if(requested!==undefined){
     selected=query.value=requested;requested=undefined;choose(false);pageNo=0;sort.value='total'
   }
   draw()
 }
 function details(row){
   const fields=el('div','cs-details');
   const add=(label,value)=>fields.append(dom('div','',el('small','',label),value));
   const {ip,lease}=row;
   if(lease?.mac)add('MAC',raw('span',lease.mac));
   if(lease?.server)add('Сервер DHCP',raw('span',lease.server));
   const prev=previous?.counts[ip];
   if(row.measured&&prev&&interval>0&&interval<=90&&row.download>=prev.download&&row.upload>=prev.upload){
     const rate=k=>fmt((row[k]-prev[k])*8/interval/1e6,3)+' Мбит/с';
     add('Скорость приёма',rate('download'));
     add('Скорость передачи',rate('upload'));
     add('Интервал замера',fmt(interval)+' с')
   }else if(row.measured&&last){
     add('Скорость приёма',el('span','hint','После следующего замера'))
   }
   if(ipRange(ip)){
     // Ask the panel for the applied match on expansion, never once per table row.
     const key=JSON.stringify([ip,ctx.s.active,ctx.s.revision]);
     if(key!==lookupKey){
       lookupKey=key;policy=el('span','hint','Ищем политику…');
       const cell=policy;
       ctx.run('lookup',{address:ip,applied:true}).then(data=>{
         if(policy!==cell)return;
         const c=data.client;
         cell.replaceChildren(...(c?[raw('span',c.address),' · ',ctx.policyCell(c.route)]:[el('span','','Общий сценарий')]))
       }).catch(()=>{cell.textContent='Политика недоступна'})
     }
     add('Применённая политика',policy)
   }
   fields.append(button('Открыть соединения',()=>window.showClientConnections(ip)));
   return fields
 }
 function draw(){
   const q=query.value.trim().toLowerCase(),range=ipRange(q);
   const filtered=rows.filter(r=>{
     if(activeOnly&&!r.live)return false;
     if(!q)return true;
     if(range){
       const point=ipRange(r.ip)?.[0];
       return point>=range[0]&&point<=range[1]
     }
     return [r.ip,r.name,r.alias,r.lease?.mac].some(x=>x?.toLowerCase().includes(q))
   });
   const field=sort.value;
   filtered.sort((a,b)=>{
     if(a.ip===OTHER||b.ip===OTHER)return (a.ip===OTHER)-(b.ip===OTHER);
     const order=field==='ip'?0:(b[field]??-1)-(a[field]??-1);
     return order||collator.compare(a.ip,b.ip)
   });
   const sum=k=>filtered.reduce((n,r)=>n+(r[k]||0),0);
   const addresses=filtered.filter(r=>r.ip!==OTHER).length;
   summary.replaceChildren(metric('Адресов',fmt(addresses)),
     metric('Активных соединений',liveOK?(partial?'≥ ':'')+fmt(sum('live')):'—'),
     metric('Принято',size(sum('download')),'receive'),metric('Отправлено',size(sum('upload')),'send'));
   const total=Math.max(1,Math.ceil(filtered.length/25));
   pageNo=Math.min(pageNo,total-1);
   const offset=pageNo*25,visible=filtered.slice(offset,offset+25);
   if(selected&&!visible.some(r=>r.ip===selected))selected='';
   if(!selected){lookupKey='';policy=null}
   const oldFocus=body.contains(document.activeElement)?document.activeElement:null;
   const focused=oldFocus?.closest('tr')?.dataset.ip;
   const fragment=document.createDocumentFragment();
   for(const row of visible){
     const tr=el('tr',row.ip===selected?'cs-open':'');
     tr.dataset.ip=row.ip;
     const cells=columns.map((label,i)=>{
       const c=tr.insertCell();if(i)c.dataset.label=label;return c
     });
     if(row.ip===OTHER)cells[0].append(el('span','','Прочие'));
     else{
       const show=button('',()=>{selected=row.ip===selected?'':row.ip;draw()});
       show.className='cs-address';show.setAttribute('aria-expanded',String(row.ip===selected));
       show.replaceChildren(raw('span',row.ip));cells[0].append(show);
       if(row.name){const name=raw('small',row.name);name.className='cs-name';cells[0].append(name)}
     }
     cells[1].append(el('span',row.live?'positive':'dim',row.live===null?'—':fmt(row.live)));
     for(const [i,k] of ['download','upload','total'].entries()){
       cells[i+2].append(el(i===2?'b':'span',['receive','send',''][i],row.measured?size(row[k]):'—'))
     }
     if(grand&&row.measured){
       const share=row.total/grand,bar=el('progress');
       bar.value=share;bar.setAttribute('aria-hidden','true');
       cells[5].append(dom('div','cs-share',bar,el('span','',share>0&&share<.0005?'< 0,1 %':pct(share*100))))
     }else cells[5].textContent='—';
     fragment.append(tr);
     if(row.ip===selected){
       const more=el('tr','cs-extra');more.dataset.ip=row.ip;
       const cell=more.insertCell();cell.colSpan=columns.length;
       cell.append(details(row));fragment.append(more)
     }
   }
   body.replaceChildren(fragment);
   if(focused){
     const selector=oldFocus.classList.contains('cs-address')?'.cs-address':'.cs-extra button';
     Array.from(body.querySelectorAll(selector)).find(b=>b.closest('tr').dataset.ip===focused)?.focus({preventScroll:true})
   }
   table.hidden=!visible.length;blank.hidden=!!visible.length;
   blank.textContent=rows.length?'Нет клиентов по заданному запросу':'Нет замеров по клиентам';
   pager.hidden=total===1;
   if(total>1){
     pageInfo.textContent=(offset+1)+'–'+(offset+visible.length)+' / '+filtered.length;
     pages.replaceChildren(button('Назад',()=>{pageNo--;draw()},pageNo===0),
       el('span','',pageNo+1+' / '+total),button('Далее',()=>{pageNo++;draw()},pageNo===total-1))
   }
 }
 window.addEventListener('uvpnc:language',()=>{if(host.isConnected&&!host.closest('[hidden]')&&ctx)draw()});
 return {host,update}
};
})();
