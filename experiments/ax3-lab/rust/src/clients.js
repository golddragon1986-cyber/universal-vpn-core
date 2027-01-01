// The same client editor is used by the main page and quick setup.
(()=>{
'use strict';
const uuid=()=>Array.from(crypto.getRandomValues(new Uint8Array(32)),v=>v.toString(16).padStart(2,'0')).join('');
const raw=(tag,t)=>{const n=el(tag,'',t);n.translate=false;return n};
const dom=(tag,cls,...kids)=>{const n=el(tag,cls);n.append(...kids);return n};
function ipRange(input){
  const ip=s=>{
    if(!/^\d{1,3}(?:\.\d{1,3}){3}$/.test(s)||s.split('.').some(p=>+p>255))return NaN;
    return s.split('.').reduce((n,c)=>n*256+Number(c),0);
  };
  const s=String(input||'').trim();
  if(s.includes('-')){
    const parts=s.split('-').map(x=>ip(x.trim()));
    return parts.length===2&&parts[0]<=parts[1]?parts:null;
  }
  const [addr,len='32',extra]=s.split('/'),v=ip(addr);
  if(extra!==undefined||!Number.isFinite(v)||!/^\d{1,2}$/.test(len)||+len>32)return null;
  const n=2**(32-Number(len)),a=Math.floor(v/n)*n;
  return [a,a+n-1];
}
function canonical(s){
  const p=ipRange(s);
  if(!p)throw Error('Проверьте адрес, маску или диапазон IPv4');
  const str=n=>[24,16,8,0].map(shift=>(n>>>shift)&255).join('.');
  if(s.includes('/')&&ipRange(s.trim().split('/')[0])[0]!==p[0])throw Error('Укажите адрес начала сети для выбранной маски');
  return str(p[0])+(p[0]===p[1]?'':s.includes('-')?'-'+str(p[1]):'/'+Number(s.split('/')[1]));
}
const css=el('style');
css.textContent=`
.cp-card{container:cp-card / inline-size;--cp-actions:200px;padding:var(--inset);gap:12px;min-width:0}
.cp-header-tools{gap:8px}
.cp-meta{display:flex;flex-wrap:wrap;gap:6px 16px}
.cp-tools{display:grid;grid-template-columns:1.55fr 1fr 1fr auto auto;gap:8px;align-items:end;margin:0}
.cp-field{display:grid;gap:6px;min-width:0}
.cp-field>small{font-size:var(--control-size)}
.cp-card :is(button,input,select){min-height:var(--control-height);font-size:var(--control-size);padding:6px 9px}
.cp-card :is(input,select){height:var(--control-height);width:100%;margin:0;text-overflow:ellipsis}
.cp-card select{padding-right:29px}
.cp-matrix :is(select,option).is-current{color:var(--green);font-weight:700}
.cp-matrix{border-collapse:collapse;table-layout:fixed;width:100%;min-width:0}
.cp-matrix th,.cp-matrix td{padding:10px 7px;border-bottom:1px solid var(--line);overflow-wrap:anywhere;min-width:0}
.cp-matrix th{text-align:left}
.cp-matrix th:last-child{text-align:right}
.cp-matrix td{vertical-align:top}
.cp-matrix tr:last-child td{border-bottom:0}
.cp-matrix th:nth-child(1){width:22%}.cp-matrix th:nth-child(2){width:21%}.cp-matrix th:nth-child(3){width:25%}
.cp-matrix input,.cp-matrix select{display:block}
.cp-matrix small{display:block;font-size:12px;line-height:1.45;margin:3px 1px 0}
.cp-matrix small:empty{display:none}
.cp-matrix td>span:first-child,.cp-matrix .cp-actions>small{display:flex;align-items:center;min-height:var(--control-height);margin:0}
.cp-matrix .cp-actions{display:grid;grid-template-columns:104px 84px;gap:6px;justify-content:end}
.cp-matrix .cp-actions button{padding-inline:6px}
.cp-matrix .cp-actions>:only-child{grid-column:1/-1;justify-self:end}
.cp-matrix .cp-actions .cp-remove{color:var(--red)}
.cp-changed{background:#cea44c0d}
.cp-matrix .cp-deleted{background:#d94b5910}
.cp-card .cp-pages{justify-content:flex-end;font-size:13px;gap:10px}
.cp-message:empty,.cp-meta:empty{display:none}
.cp-sync{display:grid;gap:4px;padding:10px 12px;border:1px solid var(--line);border-radius:8px;font-size:13px;overflow-wrap:anywhere}
.cp-sync:empty{display:none}
.cp-sync summary{cursor:pointer}
.cp-sync summary~div{margin-top:5px}
.cp-card .cp-option{align-self:center}
.cp-more{display:grid;gap:inherit;min-width:0}
.cp-more>.box{padding:var(--inset);gap:12px}
.cp-matrix input[readonly]{border-color:transparent;background:transparent}
.cp-card button:disabled{cursor:default}
@container cp-card (min-width:781px){
  .cp-tools{grid-template-columns:18% calc((82% - var(--cp-actions)) / 2) minmax(0,1fr) 68px calc(var(--cp-actions) - 68px);gap:0}
  .cp-tools label{padding-inline:6px}
  .cp-tools label:first-child,.cp-matrix :is(td,th):first-child{padding-left:0}
  .cp-tools button{margin-left:6px}
  .cp-matrix :is(td,th){padding:10px 6px}
  .cp-matrix :is(td,th):last-child{padding-right:0}
  .cp-matrix th:nth-child(1){width:18%}
  .cp-matrix th:nth-child(2){width:calc((82% - var(--cp-actions)) / 2)}
  .cp-matrix th:nth-child(3){width:auto}
  .cp-matrix th:nth-child(4){width:var(--cp-actions)}
}
@container cp-card (max-width:780px){
  .cp-tools{grid-template-columns:minmax(0,1fr) minmax(0,1fr) auto auto}
  .cp-tools label:first-child{grid-column:1/-1}
  .cp-matrix,.cp-matrix tbody{display:block;width:100%}
  .cp-matrix thead{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}
  .cp-matrix tr{display:grid;gap:10px;grid-template-columns:repeat(2,minmax(0,1fr));padding-block:12px;border-top:1px solid var(--line)}
  .cp-matrix tr td{display:block;padding:0;border:none;text-align:left;align-self:start}
  .cp-matrix tr td[data-label]::before{content:attr(data-label);color:var(--muted);display:block;font-size:12px;margin-bottom:4px}
  .cp-matrix .cp-actions{grid-template-columns:1fr 1fr}
  .cp-matrix .cp-actions>:only-child{justify-self:start}
}
@container cp-card (max-width:560px){
  .cp-tools{grid-template-columns:repeat(2,minmax(0,1fr))}
  .cp-matrix tr td{grid-column:1/-1}
  .cp-card .cp-pages{justify-content:center}
}
@container cp-card (max-width:370px){
  .cp-tools label,.cp-matrix tr td{grid-column:1/-1}
  .cp-header-tools{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));width:100%;gap:8px}
  .cp-header-tools button:last-child{grid-column:1/-1}
}
`;
document.head.append(css);
const words={
  'Синхронизация сетей LAN':'Sync LAN networks',
  'Сверить сети LAN и пробросы панели с RouterOS и сразу применить изменения через очередь':'Sync LAN networks and panel port forwards with RouterOS and apply immediately via the queue',
  'Пробросы панели':'Panel port forwards','Доступны в LAN':'Available on LAN',
  'Добавлены пробросы':'Port forwards added','Удалены пробросы':'Port forwards removed',
  'Конфликт порта 19091':'Port 19091 conflict',
  'Сверяем сети LAN с RouterOS…':'Comparing LAN networks with RouterOS…',
  'Сети LAN обновлены':'LAN networks updated','Сети LAN без изменений':'No changes to LAN networks',
  'Добавлены':'Added','Удалены':'Removed','Без изменений':'Unchanged',
  'Сохранены вручную или защищены':'Manual or protected entries retained',
  'Пропущены':'Skipped','Доступ к панели выделен в отдельный список':'Panel access moved to a separate list',
  'Аренда больше не найдена':'Lease no longer found','Удалить маршрут':'Remove route',
  'Включены':'Enabled','Отключены':'Disabled','Всего':'Total','Соединений':'Connections',
  'Клиенты контейнера':'Container clients','Все сценарии':'All scenarios',
  'Фильтр по маршруту':'Filter by route','Фильтр по сценарию':'Filter by scenario',
  'IP, сеть, диапазон или имя':'IP, subnet, range or name','Поиск клиентов':'Find clients','Показать клиентов':'Show clients',
  'Все состояния':'All states','Добавить клиента':'Add client','Списком':'Add multiple','Сбросить поиск':'Clear search',
  'Адрес клиента':'Client address','Имя клиента':'Client name','Маршрут клиента':'Client route','Вернуть':'Restore',
  'Динамическая запись':'Dynamic entry','Только чтение':'Read only','Локальная политика':'Local policy',
  'Ожидает добавления':'Pending addition','Будет удалён':'Pending deletion','Будет изменён':'Pending change',
  'Доступ к панели':'Panel access','Нет клиентов по заданному запросу':'No matching clients','Управление':'Actions',
  'Показаны данные последнего опроса. Для изменений обновите список RouterOS.':'Last known data. Refresh the RouterOS list before making changes.',
  'Не удалось прочитать список RouterOS':'Could not read the RouterOS list','Список RouterOS изменился. Проверьте черновик перед применением.':'RouterOS list changed. Check the draft before applying.',
  'Читаем списки RouterOS…':'Loading RouterOS lists…','Локально, без записи в список':'Local policy only',
  'Проверить изменения и маршруты':'Review changes and routes','Адрес или сеть':'Address or subnet','Проверить изменения':'Review changes',
  'Общие списки доступа к панели будут отделены при изменении адресов.':'Shared access lists will be separated when addresses change.',
  'Подключение к RouterOS не настроено. Доступны локальные политики и экспорт RSC.':'RouterOS is not configured. Local policies and RSC export are available.',
  'Проверьте адрес, маску или диапазон IPv4':'Check the IPv4 address, subnet or range',
  'Клиенты загружаются…':'Loading clients…',
  'Удалить клиента из черновика?':'Remove this client from the draft?','Отменить действие':'Undo action',
  'Данные клиента изменились. Обновите список и повторите действие':'Client data has changed. Refresh the list and try again.',
  'Перехват выключен':'Capture disabled','Черновик':'Draft','Управляется через DHCP':'Managed via DHCP',
  'Такой адрес уже есть в списке RouterOS':'This RouterOS list already includes this address',
  'Изменение клиента':'Edit client','Настройки DHCP-клиента':'DHCP client settings'
};
const localize=s=>window.uiText(s);
const field=(t,v)=>dom('label','cp-field',el('small','',t),v);
function menu(pairs,value,label){
 const c=el('select');c.setAttribute('aria-label',label);
 for(const [key,text] of pairs)c.add(new Option(text,key));
 if(!pairs.some(([k])=>k===value))c.add(new Option(value+' · '+localize('Недоступно'),value));
 c.value=value; c.title=c.selectedOptions[0]?.textContent||'';
 return c;
}
function input(value,label){
 const n=el('input');n.value=value||'';n.setAttribute('aria-label',label);n.autocomplete='off';n.spellcheck=false;return n;
}
const identity=r=>JSON.stringify([r.list||'',r.address?.replace(/\/32$/,'')]);
const clientName=address=>'Контейнер · '+address;
const signature=r=>JSON.stringify([r.address,r.name||'',r.list||'',r.route||'RULES',r.enabled]);
function combine(net,applied,snapshot){
 const policies=list(net.clients),saved=new Map(applied.map(r=>[r.id,r]));
 const pending=new Map(list(net.captured).map(r=>[r.id,r]));
 const rows=[],used=new Set();
 const unique=(items,k)=>{
   const matches=items.filter(v=>!v.dhcp_owner&&identity(v)===k);
   return matches.length===1?matches[0]:null;
 };
 const live=list(snapshot.clients);
 for(const info of [...live,...list(net.captured).filter(o=>o.action==='add')]){
   const change=pending.get(info.id);
   pending.delete(info.id);
   const item=change&&change.action!=='delete'?change:info;
   const prev=unique(applied,identity(info));
   const record=policies.find(p=>p.id==='ros-'+info.id)||unique(policies,identity(item));
   if(record)used.add(record.id);
   if(prev)used.add(prev.id);
   const removed=change?.action==='delete';
   const row=record||{id:prev?.id||'ros-'+info.id,name:item.name||'',list:item.list,address:item.address,route:'RULES',enabled:item.enabled};
   rows.push({row,info,change,prev,removed,added:change?.action==='add',changed:!!change||!!record&&(!prev||signature(prev)!==signature(row)),
     readonly:!snapshot.live||info.editable===false||info.dynamic||info.readonly});
 }
 const ids=new Set(policies.map(c=>c.id));
 for(const row of policies){
   if(used.has(row.id))continue;
   const prev=saved.get(row.id);
   rows.push({row,prev,added:!prev,changed:!prev||signature(row)!==signature(prev)});
 }
 for(const prev of applied)if(!used.has(prev.id)&&!ids.has(prev.id)&&!prev.dhcp_owner){
   rows.push({row:prev,prev,removed:true,changed:true});
 }
 return {rows,stale:pending.size>0||list(net.captured).some(o=>o.action==='add'&&snapshot.baseline!==o.baseline)};
}
function exactClients(rows){
 const result=new Map();
 for(const {row,removed} of rows){
   if(removed)continue;
   const span=ipRange(row.address);
   if(span&&span[0]===span[1])result.set(row.address.split(/[\/-]/)[0].trim(),row.id)
 }
 return result
}
function make(root,embedded){
 window.panelI18n?.add(words);
 const url=new URL(location.href);
 let context,view,net,connected,loading=false,saving=false,updated=0,stamp='',lastGeneration='';
 let snapshot={clients:[],lists:{},live:false},leases=[],leaseError='',routerError='',error='',liveDHCP=false;
 const query=input(embedded?'':url.searchParams.get('q'),'Поиск клиентов');query.type='search';query.placeholder='IP, сеть, диапазон или имя';
 const routeFilter=menu([['','Все маршруты']],'','Фильтр по маршруту');
 const scenarioFilter=menu([['','Все сценарии']],'','Фильтр по сценарию');
 let path=embedded?'':url.searchParams.get('client_route')||'';
 let scenarioId=embedded?'':url.searchParams.get('client_scenario')||'';
 let index=1,revealId='';
 const title=el('h2','','Клиенты контейнера'),meta=el('div','cp-meta'),message=el('div','cp-message warn'),tools=dom('div','flex wrap cp-header-tools');
 message.setAttribute('role','status');
 const container=dom('div','box stack cp-card'),leasesHost=el('div','stack'),footer=el('div','cp-more');
 const report=el('div','cp-sync');report.setAttribute('role','status');
 const refresh=button('Обновить',()=>syncLan()),bulk=button('Списком',()=>context.bulk('clients',editorOptions())),
       add=button('Добавить клиента',()=>context.editor('clients',null,editorOptions()));add.className='primary';
 refresh.title='Сверить сети LAN и пробросы панели с RouterOS и сразу применить изменения через очередь';
 tools.append(...(embedded&&window.inFirstSetup?.()?[]:[refresh]),bulk,add);
 const search=dom('form','cp-tools',field('Поиск клиентов',query),field('Маршрут',routeFilter),field('Сценарий',scenarioFilter));
 const submit=el('button','','Найти');submit.type='submit';
 search.append(submit,button('Сбросить поиск',resetSearch));
 const table=el('table','wide cp-matrix'),tbody=table.createTBody(),head=table.createTHead().insertRow();
 const columns=['Адрес или сеть','Маршрут','Сценарий','Действия'];
 for(const label of columns)head.append(el('th','',label));
 const pages=el('div','flex cp-pages'),count=el('small'),pagination=dom('div','spread cp-pagination',count,pages);
 container.append(dom('div','spread',title,tools),meta,report,search,message,table,pagination);
 const stats=embedded?null:window.createClientStats({ipRange,raw,dom,input,menu});
 let manage,statistics;
 let showingStats=false;
 function switchView(show){
   if(show===showingStats)return;
   const dest=new URL(location.href);
   if(show)dest.searchParams.set('view','stats');else dest.searchParams.delete('view');
   history.pushState(null,'',dest);route()
 }
 if(stats){
   manage=button('Список клиентов',()=>switchView(false));
   statistics=button('Статистика',()=>switchView(true));
   root.replaceChildren(dom('div','segments',manage,statistics),container,leasesHost,footer,stats.host)
 }else root.replaceChildren(container,leasesHost,footer);
 function resetSearch(){
   query.value=routeFilter.value=scenarioFilter.value='';
   filter()
 }
 function filter(){
   index=1;path=routeFilter.value;scenarioId=scenarioFilter.value;stamp='';
   draw();
   if(!embedded){
     const u=new URL(location.href);
     u.searchParams.delete('source');u.searchParams.delete('status');
     for(const [key,value] of Object.entries({q:query.value.trim(),client_route:path,client_scenario:scenarioId}))
       if(value)u.searchParams.set(key,value);else u.searchParams.delete(key);
     history.replaceState(history.state,'',u);
   }
 }
 search.onsubmit=e=>{e.preventDefault();filter()};query.oninput=routeFilter.onchange=scenarioFilter.onchange=filter;
 function available(){return root.isConnected&&!root.closest('[hidden]')&&!document.hidden}
 async function load(){
   if(!connected||!available()||loading||saving)return;
   loading=true;refresh.disabled=true;const rev=view.revision;draw();
   const [addresses,dhcp]=await Promise.allSettled([context.run('router_clients'),context.run('leases')]);
   loading=false;
   if(!available()||view.revision!==rev){updated=0;if(available())void load();return}
   updated=Date.now();
   if(addresses.status==='fulfilled'){
     snapshot=addresses.value;
     routerError=snapshot.live?'':'Показаны данные последнего опроса. Для изменений обновите список RouterOS.';
   }else{
     snapshot={...snapshot,live:false};routerError=addresses.reason.message||'Не удалось прочитать список RouterOS';
   }
   liveDHCP=dhcp.status==='fulfilled';
   if(liveDHCP){leases=list(dhcp.value.leases);leaseError=''}
   else leaseError=dhcp.reason.message;
   draw();
 }
 // Only the explicit top button can reconcile networks. Polling, tab changes
 // and the independent DHCP refresh must remain read-only.
 async function syncLan(){
   if(!connected||loading||saving)return;
   report.replaceChildren(el('span','','Сверяем сети LAN с RouterOS…'));
   try{
     const {lan_sync:r}=await save('client_sync',{});
     const count=list(r.added).length+list(r.removed).length;
     const added=list(r.panel_added),removed=list(r.panel_removed),conflicts=list(r.panel_conflicts);
     const details=el('details');details.open=!!(count||added.length||removed.length||conflicts.length);
     details.append(dom('summary','',el('b',count?'positive':'',count?'Сети LAN обновлены':'Сети LAN без изменений'),
        el('span','hint',' · +'+list(r.added).length+' / −'+list(r.removed).length+' · '),
        el('span','','Пробросы панели'),el('span',conflicts.length?'warn':'hint',' · +'+added.length+' / −'+removed.length+' · '+new Date().toLocaleTimeString())));
     for(const [key,label] of [['added','Добавлены'],['removed','Удалены'],['unchanged','Без изменений'],
                                ['kept','Сохранены вручную или защищены'],['skipped','Пропущены']]){
       const rows=list(r[key]);
       if(rows.length)details.append(dom('div','',el('span','hint',label),raw('span',' · '+rows.join(', '))))
     }
     if(r.management_separated)details.append(el('div','hint','Доступ к панели выделен в отдельный список'));
     for(const [addresses,label,link] of [[added,'Добавлены пробросы',true],[removed,'Удалены пробросы',false],
         [list(r.panel_unchanged),'Доступны в LAN',true],[conflicts,'Конфликт порта 19091',false]]){
       if(!addresses.length)continue;
       const line=dom('div','',el('span',addresses===conflicts?'warn':'hint',label));
       for(const ip of addresses){
         const endpoint=raw(link?'a':'span',ip+':19091');
         if(link&&/^\d{1,3}(?:\.\d{1,3}){3}$/.test(ip)){
           endpoint.href='http://'+ip+':19091/';endpoint.target='_blank';endpoint.rel='noopener noreferrer'
         }
         line.append(' · ',endpoint)
       }
       details.append(line)
     }
     report.replaceChildren(details);
   }catch(e){
     report.replaceChildren(el('span','negative',e.message||localize('Не удалось прочитать список RouterOS')))
   }
   await load()
 }
 async function save(action,args){
   if(saving)throw Error('Дождитесь завершения операции');
   saving=true;error='';draw();
   try{return await context.edit('clients',action,args)}
   finally{saving=false;stamp='';draw()}
 }
 const changes=async (fn)=>{
   try{await fn()}catch(e){error=e.message;toast(error,true);stamp='';draw()}
 };
 const lists=()=>Object.entries(snapshot.lists||{}).filter(([,v])=>v.editable!==false).map(([k])=>k);
 function makeChange(item,record,undo=false){
   const {row,prev,info,change}=item;
   const args={key:row.id,row:record?{...record,address:item.persisted&&record.address===row.address?row.address:canonical(record.address)}:null};
   if(record&&!undo&&(!item.persisted||record.address!==row.address)&&
      (!record.name||record.name===clientName(row.address))){
     args.row.name=clientName(args.row.address)
   }
   if(undo){
     args.row=prev||null;
     if(change)args.capture={id:change.id,action:'cancel'};
     return args;
   }
   if(item.persisted&&record&&record.list!==row.list)throw Error('Сохраните исходное название списка RouterOS');
   if(item.readonly||row.dhcp_owner)throw Error('Только чтение');
   if(record?.list&&[...list(snapshot.clients),...list(net.captured)].some(candidate=>
     candidate.id!==info?.id&&identity(candidate)===identity(args.row)))throw Error('Такой адрес уже есть в списке RouterOS');
   if(info){
     if(!snapshot.live)throw Error('Список RouterOS изменился. Проверьте черновик перед применением.');
     if(!record)args.capture={id:info.id,action:item.added?'cancel':'delete'};
     else{
       if(record.list!==info.list)throw Error('Сохраните исходное название списка RouterOS');
       if(item.added)args.capture={...change,address:args.row.address,enabled:record.enabled,name:args.row.name};
       else if(args.row.address!==info.address||record.enabled!==info.enabled)
         args.capture={id:info.id,action:'edit',list:info.list,address:args.row.address,name:info.name||'',enabled:record.enabled};
       else if(change)args.capture={id:info.id,action:'cancel'};
     }
   }else if(!item.persisted&&record?.list){
     if(!snapshot.live||!lists().includes(record.list))throw Error('Выберите доступный список RouterOS');
     args.capture={id:uuid(),action:'add',baseline:snapshot.baseline,list:record.list,address:args.row.address,name:args.row.name,enabled:record.enabled};
   }
   return args;
 }
 function stage(item,row,undo=false){return save('client_change',makeChange(item,row,undo))}
 function reveal(id){
   revealId=id;
   resetSearch()
 }
 async function leaseAction(lease,action,route){
   const {id,owner,address}=lease;
   await save('client_lease',{id,owner,address,action,route});
   if(action==='add'){
     const client=list(net.clients).find(c=>c.dhcp_owner===owner);
     if(client)reveal(client.id)
   }
 }
 function editorOptions(){
   const available=connected&&snapshot.live?lists():[];
   const lan=state.veth?.profile?.lan||'uvpn-main-lan';
   const group=available.includes(lan)?lan:available[0]||'';
   return {lists:available,group,save:row=>stage({row},row),
     batch:rows=>save('client_change',{items:rows.map(row=>makeChange({row},row))})};
 }
 function editAddress(item){
    const row=item.row;
    if(item.readonly||item.removed||row.dhcp_owner)return raw('span',row.address||'—');
    const f=input(row.address,'Адрес клиента '+row.address);
    f.maxLength=40;f.disabled=saving;
    f.onkeydown=e=>{
     if(e.key==='Escape'){f.value=row.address;f.blur()}
     if(e.key==='Enter'){e.preventDefault();f.blur()}
    };
    f.onchange=()=>{if(f.value.trim()!==row.address)void changes(()=>stage(item,{...row,address:f.value.trim()}))};
    return f;
 }
 function drawRow(item){
    const {row:r,removed,added,info,changed,readonly}=item;
    const tr=tbody.insertRow();tr.dataset.clientId=r.id;
    tr.className=removed?'cp-deleted':changed?'cp-changed':'';
    const [address,policy,scenarioCell,buttons]=columns.map(t=>{const c=tr.insertCell();c.dataset.label=t;return c});
    const ip=editAddress(item);
    const details=[r.address,r.list||localize('Локальная политика'),...list(info?.interfaces),
      info?.protected&&localize('Общие списки доступа к панели будут отделены при изменении адресов.')].filter(Boolean).join('\n');
    // Resolve current counters on demand, avoiding a subnet scan on each poll.
    ip.title=details;
    ip.onmouseenter=ip.onfocus=()=>{
      const s=context.meters(r.address);
      ip.title=[details,
        s&&('↓ '+size(s.download)+' / ↑ '+size(s.upload)+' · '+localize('Соединений')+' '+(s.active||0))].filter(Boolean).join('\n');
    };
    address.append(ip);
    const lease=r.dhcp_owner&&leases.find(l=>l.owner===r.dhcp_owner);
    const pending=lease&&list(net.dhcp).find(op=>op.id===lease.id)?.action;
    const locked=!!r.dhcp_owner&&(!liveDHCP||!lease||loading||pending==='disable'||pending==='unpin'||
      (lease.disabled&&pending!=='enable')||(lease.dynamic&&!lease.active));
    const live=item.prev||(!added&&info?{enabled:info.enabled,route:'RULES'}:null);
    const applied=live?.enabled&&info?.active!==false?live.route||'RULES':null;
    const {route,scenario}=context.personal.controls(r.route,r.address,value=>changes(()=>
      lease?leaseAction(lease,'route',value):stage(item,{...r,route:value})),applied);
    route.disabled=scenario.disabled=removed||readonly||saving||locked;
    policy.append(route);
    scenarioCell.append(scenario);
    const status=removed?'Будет удалён':added?'Ожидает добавления':changed?'Будет изменён':!r.enabled?'Отключён':
     info?.active===false?'Перехват выключен':info?.protected?'Доступ к панели':'';
    if(status)route.title+='\n'+localize(status);
    const actions=el('div','cp-actions');buttons.append(actions);
    if(r.dhcp_owner&&liveDHCP&&!lease)address.append(el('small','warn','Аренда больше не найдена'));
    if(readonly)actions.append(el('small','',info?.dynamic?'Динамическая запись':'Только чтение'));
    else if(removed)actions.append(button('Вернуть',()=>changes(()=>stage(item,null,true)),saving));
    else{
      const toggle=button(r.enabled?'Включено':'Отключено',()=>changes(()=>r.dhcp_owner?
        save('toggle',{key:r.id}):stage(item,{...r,enabled:!r.enabled})),saving||locked);
      toggle.className=r.enabled?'positive':'dim';toggle.setAttribute('aria-pressed',String(r.enabled));
      const remove=button('Удалить',()=>changes(()=>{
        if(!r.dhcp_owner)return stage(item,null);
        // Cancel only an uncommitted reservation. Never unpin an actual DHCP lease.
        if(pending==='pin'&&lease.dynamic)return leaseAction(lease,'cancel');
        return save('remove',{key:r.id})
      }),saving||!!(r.dhcp_owner&&added&&!liveDHCP));
      remove.className='cp-remove';actions.append(toggle,remove);
    }
 }
 function draw(){
   if(showingStats){
     stats.update(context,leases,snapshot,liveDHCP);
     return
   }
   const applied=view.pending&&Array.isArray(view.applied_clients)?view.applied_clients:list(net.clients);
   const {rows,stale}=combine(net,applied,snapshot);
   const routes=new Map(),scenarios=new Map();
   const matchesRoute=p=>!path||(path==='MAIN'?p.inherited:p.channel===path);
   for(const item of rows){
     const p=item.assignment=context.personal.assignment(item.row.route||'RULES');
     if(p.inherited)routes.set('MAIN','Основной маршрут');
     if(p.channel)routes.set(p.channel,p.routeLabel)
   }
   function fill(control,all,items,value){
     const key=JSON.stringify([...items]);
     if(control.dataset.choices!==key){
       control.dataset.choices=key;
       control.replaceChildren(new Option(all,''),...[...items].map(([id,name])=>{
         const option=new Option(name,id);
         if(id.startsWith('CHANNEL-')||id.startsWith('BAL-'))option.translate=false;
         return option
       }))
     }
     control.value=items.has(value)?value:'';
     control.title=control.selectedOptions[0].textContent;
     return control.value
   }
   if(rows.length||!connected||updated){
     path=fill(routeFilter,'Все маршруты',routes,path);
     for(const {assignment:p} of rows)if(matchesRoute(p))scenarios.set(p.scenario,p.scenarioLabel);
     scenarioId=fill(scenarioFilter,'Все сценарии',scenarios,scenarioId)
   }
   const q=query.value.trim().toLowerCase(),range=ipRange(q);
   const filtered=rows.filter(({row:r,assignment:p,info})=>{
     if(!matchesRoute(p)||scenarioId&&p.scenario!==scenarioId)return false;
     if(!range)return !q||[r.address,r.name,r.list,info?.name,...list(info?.interfaces)].some(v=>v?.toLowerCase().includes(q));
     const span=ipRange(r.address);
     return range&&span&&range[0]<=span[1]&&range[1]>=span[0];
   }).sort((a,b)=>(ipRange(a.row.address)?.[0]??Infinity)-(ipRange(b.row.address)?.[0]??Infinity));
   const n=filtered.length,total=Math.max(1,Math.ceil(n/25));
   if(revealId){
     const pos=filtered.findIndex(it=>it.row.id===revealId);
     if(pos>=0)index=1+Math.floor(pos/25)
   }
   index=Math.min(total,index);
   const first=(index-1)*25,items=filtered.slice(first,first+25);
   const key=JSON.stringify([items,index,total,saving,liveDHCP,context.choices,view.revision,view.active,view.planned,view.channel,view.preferred,
     items.some(it=>it.row.dhcp_owner)&&[loading,leases.map(l=>[l.id,l.owner,l.disabled,l.active,l.dynamic])]]);
   if(key!==stamp){
     stamp=key;tbody.replaceChildren();
     for(const item of items)drawRow({...item,persisted:true});
     pages.replaceChildren();
     if(total>1)pages.append(button('Назад',()=>{index--;draw()},index===1),el('span','',index+' / '+total),
       button('Далее',()=>{index++;draw()},index===total));
   }
   const stat=(label,x)=>el('small','',localize(label)+' · '+x);
   meta.replaceChildren(stat('Всего',rows.length),stat('Включены',rows.filter(r=>!r.removed&&r.row.enabled).length),
     stat('Черновик',rows.filter(r=>r.changed).length));
   if(snapshot.observed)meta.append(stat('Обновлено',new Date(snapshot.observed*1000).toLocaleTimeString()));
   count.textContent=n?(first+1)+'–'+(first+items.length)+' / '+n:localize(loading?'Клиенты загружаются…':'Нет клиентов по заданному запросу');
   pagination.hidden=!!n&&total===1;
   table.hidden=!n;
   if(revealId){
     const row=[...tbody.rows].find(r=>r.dataset.clientId===revealId);
     revealId='';
     row?.scrollIntoView({block:'center'});
     row?.querySelector('select:enabled')?.focus({preventScroll:true})
   }
   message.textContent=error||routerError||(!connected?'Подключение к RouterOS не настроено. Доступны локальные политики и экспорт RSC.':
     stale?'Список RouterOS изменился. Проверьте черновик перед применением.':loading&&!updated?'Читаем списки RouterOS…':'');
   refresh.hidden=!connected;refresh.disabled=loading||saving;add.disabled=bulk.disabled=saving;
   leasesHost.hidden=!connected&&!list(net.dhcp).length;
   if(!leasesHost.hidden)window.renderClientLeases(leasesHost,{
     leases,clients:list(net.clients),pending:list(net.dhcp),version:lastGeneration,live:liveDHCP,
     loading,error:leaseError,busy:saving,refresh:load,exact:exactClients(rows),reveal,
     submit:leaseAction
   });
 }
 function update(ctx){
   context=ctx;view=ctx.s;net=view.network;
   if(stats){
     showingStats=new URL(location.href).searchParams.get('view')==='stats';
     manage.setAttribute('aria-pressed',String(!showingStats));
     statistics.setAttribute('aria-pressed',String(showingStats));
     container.hidden=footer.hidden=showingStats;
     if(showingStats)leasesHost.hidden=true;
     stats.host.hidden=!showingStats;
   }
   if(connected!==!!view.router_configured){
     connected=!!view.router_configured;updated=0;snapshot={clients:[],lists:{},live:false};
     leases=[];leaseError=routerError='';liveDHCP=false;
   }
   const generation=JSON.stringify([view.active,view.revision,view.pending,connected,view.veth?.cidr,view.veth?.gateway]);
   if(generation!==lastGeneration){
     lastGeneration=generation;
     footer.replaceChildren(ctx.find(),connected?ctx.changes():ctx.policyExport());
     if(!view.pending)updated=0;
   }
   draw();
   if(Date.now()-updated>=30000)void load();
 }
 return {update,load};
}
window.renderClientPage=(root,ctx)=>{
  if(!root._clientPanel)root._clientPanel=make(root,ctx.embedded);
  root._clientPanel.update(ctx);
};
function reload(){document.getElementById('clients')?._clientPanel?.load()}
document.addEventListener('visibilitychange',reload);
document.getElementById('refresh')?.addEventListener('click',reload);
})();
