// RouterOS DHCP list. The containing Clients page owns the fetch, draft and apply flow.
(() => {
'use strict';
const instances=new WeakMap();
const pageSize=50;
const headings=['Устройство','IP-адрес','MAC','Статус','Маршрут','Действия'];
const changes={route:'Маршрут в черновике',pin:'Закрепление в черновике',unpin:'Отвязка в черновике',enable:'Включение в черновике',disable:'Отключение в черновике'};
const guidance='Маршрут для динамической аренды закрепит адрес. Все изменения вступят в силу после применения общего черновика.';
const translations={
  'DHCP-клиенты':'DHCP clients','Тип аренды':'Lease type','Состояние':'Status',
  'Маршрут в черновике':'Route pending','Отменить маршрут':'Undo route change',
  [guidance]:'Assigning a route to a dynamic lease will reserve the address. All changes take effect after you apply the shared draft.',
  'Обновить':'Refresh','Аренд DHCP':'DHCP leases','Найдено':'Found','Страница':'Page','Назад':'Previous','Далее':'Next',
  'Загрузка DHCP-аренд…':'Loading DHCP leases…','Для работы с арендой нужен доступ к RouterOS.':'RouterOS access is required to manage leases.',
  'Аренд DHCP пока нет':'No DHCP leases yet','Совпадений не найдено':'No matches found',
  'Имя, IP или MAC':'Name, IP or MAC','Поиск DHCP-клиента':'Find a DHCP client',
  'DHCP-сервер':'DHCP server','Все DHCP-серверы':'All DHCP servers','Состояние DHCP-клиента':'DHCP client status',
  'Все состояния':'All states','Активные':'Active','Неактивные':'Inactive','Тип DHCP-аренды':'DHCP lease type',
  'Все аренды':'All leases','Закреплённые':'Static','Динамические':'Dynamic','Найти':'Find','Сбросить поиск':'Clear filters',
  'Устройство':'Device','IP-адрес':'IP address','Статус':'Status','Маршрут':'Route','Действия':'Actions',
  'В сети':'Online','Не в сети':'Offline','Динамическая':'Dynamic','Статическая':'Static',
  'Закрепить':'Reserve','Отвязать':'Release','Отключить':'Disable','Включить':'Enable','Отменить':'Undo',
  'Закрепление в черновике':'Reservation pending','Отвязка в черновике':'Release pending',
  'Включение в черновике':'Enable pending','Отключение в черновике':'Disable pending',
  'Отменить закрепление':'Undo reservation','Отменить отвязку':'Undo release',
  'Отменить включение':'Undo enabling','Отменить отключение':'Undo disabling',
  'Маршрут DHCP-клиента':'DHCP client route','Маршрут задан вручную':'Route configured manually',
  'По правилам сценария':'Use scenario rules','По общим правилам':'Use general rules','Основной маршрут':'Main route',
  'Через RouterOS (NAT)':'Via RouterOS (NAT)','Отключение закрепит динамическую аренду.':'Disabling a dynamic lease will also reserve its address.',
  'Отвязка удалит статическую аренду при применении.':'Applying this change will remove the static lease.',
  'Настройте маршрут в списке клиентов контейнера.':'Change the route in the container client list.',
  'Нужна активная динамическая аренда.':'An active dynamic lease is required.',
  'Не удалось сохранить действие DHCP':'Could not save DHCP action'
};
function install(){
  if(document.getElementById('client-leases-style'))return;
  window.panelI18n?.add(translations);
  const style=el('style');style.id='client-leases-style';
  style.textContent=`
.dl-panel{container:leases / inline-size;min-width:0;padding:16px;gap:12px}
.dl-panel :is(input,select,button){min-height:36px;font-size:13px;padding:6px 9px}
.dl-panel :is(input,select){height:36px}
.dl-panel .dl-heading{gap:8px 16px}
.dl-panel .dl-heading h2{margin:0}
.dl-panel .dl-filter{display:grid;grid-template-columns:1.55fr 1.15fr repeat(2,1fr) auto auto;gap:8px;align-items:end}
.dl-panel .dl-filter label{display:grid;min-width:0;gap:5px}
.dl-panel .dl-filter :is(input,select,button){min-width:0;width:100%;margin:0;padding-inline:9px;text-overflow:ellipsis}
.dl-panel .dl-filter button{white-space:normal}
.dl-panel .dl-info{display:flex;align-items:center;gap:5px 12px;flex-wrap:wrap}
.dl-panel .dl-count{display:inline-flex;gap:5px}
.dl-panel .dl-pager{display:flex;align-items:center;gap:6px;flex-wrap:wrap}
.dl-panel .dl-table{table-layout:fixed;border-collapse:collapse;width:100%}
.dl-panel .dl-table :is(th,td){min-width:0;text-align:left;padding:10px 7px;overflow-wrap:anywhere}
.dl-panel .dl-table td{vertical-align:top}
.dl-panel .dl-table td>:is(b,span):first-child{display:flex;align-items:center;min-height:36px}
.dl-panel .dl-table th:nth-child(1){width:17%}
.dl-panel .dl-table th:nth-child(2){width:13%}
.dl-panel .dl-table th:nth-child(3){width:16%}
.dl-panel .dl-table th:nth-child(4){width:13%}
.dl-panel .dl-table th:nth-child(5){width:19%}
.dl-panel .dl-table th:last-child{text-align:right}
.dl-panel .dl-table select{display:block;width:100%;padding-inline:7px;margin:0;text-overflow:ellipsis}
.dl-panel .dl-table .dl-actions{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:6px;max-width:210px;margin-left:auto}
.dl-panel .dl-actions button{min-width:0;padding-inline:5px;white-space:normal}
.dl-panel .dl-actions button:only-child{grid-column:2}
.dl-panel .dl-table tr.dl-pending td{background:color-mix(in srgb,var(--orange) 6%,transparent)}
.dl-panel .dl-alert{color:var(--red);overflow-wrap:anywhere}
.dl-panel [hidden]{display:none!important}
@container leases (max-width:980px){
  .dl-panel .dl-filter{grid-template-columns:minmax(0,1.2fr) minmax(0,1fr) auto}
  .dl-panel .dl-filter button:first-of-type{grid-column:3;grid-row:1}
}
@container leases (max-width:910px){
  .dl-panel .dl-table,.dl-panel .dl-table tbody{display:block}
  .dl-panel .dl-table thead{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}
  .dl-panel .dl-table tr{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:7px 14px;padding-block:12px;border-top:1px solid var(--line)}
  .dl-panel .dl-table td{display:block;border:0;padding:0}
  .dl-panel .dl-table td:before{display:block;content:attr(data-label);font-size:12px;color:var(--muted);margin-bottom:3px}
  .dl-panel .dl-table td:first-child{grid-row:1;grid-column:1}
  .dl-panel .dl-table td:nth-child(4){grid-row:1;grid-column:2}
  .dl-panel .dl-table tr.dl-pending td{background:none}
    .dl-panel .dl-table .dl-actions{margin-left:0;max-width:none}
}
@container leases (max-width:560px){
  .dl-panel .dl-filter{grid-template-columns:repeat(2,minmax(0,1fr))}
  .dl-panel .dl-filter button:first-of-type{grid-row:auto;grid-column:auto}
  .dl-panel .dl-table td:nth-child(n+5){grid-column:1/-1}
}
@container leases (max-width:345px){
  .dl-panel .dl-filter{grid-template-columns:minmax(0,1fr) minmax(0,1fr)}
  .dl-panel .dl-filter label{grid-column:1/-1}
  .dl-panel .dl-table tr{gap:7px}
  .dl-panel .dl-table td:nth-child(3){font-size:12px}
}`;
  document.head.append(style)
}
function raw(tag,value){
  const n=el(tag,'',value);n.translate=false;return n
}
function option(value,label,custom=false){
  const item=new Option(txt(label),value);
  if(custom)item.translate=false;
  return item
}
function select(name,label,options=[]){
  const input=el('select');input.name=name;input.setAttribute('aria-label',label);
  for(const [key,text] of options)input.append(option(key,text));
  return input
}
function count(label,value){
  const n=el('span','dl-count');n.append(el('span','',label),el('b','',value));return n
}
function leaseNote(lease){
  return String(lease.comment||'').replace(/^uvpn-main: dhcp-pin(?:\s*\|\s*|$)/,'').trim()
}
function mount(root){
  const panel=el('section','box stack dl-panel');panel.id='dhcp-clients';
  const heading=el('div','spread dl-heading'),refresh=button('Обновить',()=>ctx.refresh());
  refresh.id='dhcp-refresh';heading.append(el('h2','','DHCP-клиенты'),refresh);
  const form=el('form','dl-filter');form.id='dhcp-search';form.autocomplete='off';
  const search=el('input');search.type='search';search.name='q';search.placeholder='Имя, IP или MAC';
  search.setAttribute('aria-label','Поиск DHCP-клиента');
  const server=select('server','DHCP-сервер',[['','Все DHCP-серверы']]);
  const activity=select('status','Состояние DHCP-клиента',[['','Все состояния'],['active','Активные'],['off','Неактивные']]);
  const kind=select('type','Тип DHCP-аренды',[['','Все аренды'],['static','Закреплённые'],['dynamic','Динамические']]);
  const reset=button('Сбросить поиск',clear);reset.id='dhcp-search-reset';
  const field=(title,control)=>{
    const label=el('label');label.append(el('small','',title),control);return label
  };
  form.append(field('Поиск DHCP-клиента',search),field('DHCP-сервер',server),
    field('Состояние',activity),field('Тип аренды',kind),el('button','','Найти'),reset);
  const status=el('div','spread'),info=el('div','dl-info hint'),pager=el('div','dl-pager');
  info.id='dhcp-status';info.setAttribute('role','status');
  const prev=button('Назад',()=>{page--;draw()}),next=button('Далее',()=>{page++;draw()}),pageNo=count('Страница','1');
  pager.append(prev,pageNo,next);status.append(info,pager);
  const alert=el('div','dl-alert');alert.setAttribute('role','alert');
  const table=el('table','wide dl-table');table.setAttribute('aria-label','DHCP-клиенты');
  const header=table.createTHead().insertRow(),body=table.createTBody();body.id='dhcp-table-body';
  for(const name of headings){const th=el('th','',name);th.scope='col';header.append(th)}
  const blank=el('div','empty');
  panel.append(heading,el('div','hint',guidance),form,alert,status,blank,table);
  root.replaceChildren(panel);

  let ctx,page=0,submitting=false,localError='',serverKey='',tableKey='';
  function filter(){page=0;draw()}
  function clear(){search.value=server.value=activity.value=kind.value='';filter();search.focus({preventScroll:true})}
  search.oninput=server.onchange=activity.onchange=kind.onchange=filter;
  form.onsubmit=e=>{e.preventDefault();filter()};
  search.onkeydown=e=>{if(e.key==='Escape'){e.preventDefault();clear()}};
  async function submit(row,action,route){
    if(submitting||ctx.busy||!ctx.live||ctx.error)return;
    const lease=list(ctx.leases).find(v=>v.id===row.id);
    if(!lease)return;
    submitting=true;localError='';draw();
    try{await ctx.submit(lease,action,route)}
    catch(e){localError=e.message||'Не удалось сохранить действие DHCP'}
    finally{submitting=false;draw()}
  }
  function entry(lease,linked,action,locked){
    const tr=el('tr',action?'dl-pending':'');tr.dataset.leaseId=lease.id;
    const [device,ip,mac,state,policy,tools]=headings.map(label=>{
      const td=tr.insertCell();td.dataset.label=label;return td
    });
    const address=lease.address,comment=leaseNote(lease),name=linked?.name||comment||lease.host||lease.mac;
    const label=raw('b',name);
    label.title=[name,lease.host!==name&&lease.host,lease.server].filter(Boolean).map(txt).join('\n');
    device.append(label);
    ip.append(raw('span',address));mac.append(raw('span',lease.mac));
    state.append(el('span',lease.active?'positive':'dim',lease.active?'В сети':'Не в сети'));
    const disabled=action==='disable'||(action!=='enable'&&lease.disabled);
    const unpin=action==='unpin',inactive=lease.dynamic&&!lease.active;
    const invalid=!address||!lease.mac||!lease.id;
    const manual=address&&ctx.resolve(address,true);
    const exact=manual&&[address,address+'/32',address+'-'+address].includes(manual.address);
    const assigned=disabled||unpin?manual:linked||(address&&ctx.resolve(address));
    const key=assigned?.route||'RULES',choices=list(ctx.choices);
    const custom=v=>!['RULES','SELECTOR','BYPASS','DIRECT','REJECT','LOADBALANCE'].includes(v);
    if(disabled||unpin||exact){
      const personal=ctx.personal?.label(key);
      const name=personal||choices.find(([id])=>id===key)?.[1]||key;
      policy.append(!personal&&custom(key)?raw('span',name):el('span','',name));
      if(exact)policy.title='Маршрут задан вручную\nНастройте маршрут в списке клиентов контейнера.';
    }else{
      const route=select('route','Маршрут DHCP-клиента '+(address||lease.mac||''));
      for(const [id,title] of choices)route.append(option(id,title,custom(id)));
      if(!choices.some(([id])=>id===key)){
        const unavailable=option(key,key,true);unavailable.disabled=true;route.append(unavailable)
      }
      route.value=key;route.disabled=locked||invalid||inactive||!choices.length;
      if(inactive)route.title='Нужна активная динамическая аренда.';
      policy.append(route);
      if(ctx.personal)ctx.personal.attach(policy,route,address,value=>submit(lease,'route',value));
      else route.onchange=()=>submit(lease,'route',route.value)
    }
    const actions=el('div','dl-actions');tools.append(actions);
    const actionButton=(label,verb,off=false)=>{
      const b=button(label,()=>submit(lease,verb),locked||off);
      b.dataset.action=verb;actions.append(b);return b
    };
    if(action){
      const cancel=actionButton('Отменить','cancel');
      cancel.title={route:'Отменить маршрут',pin:'Отменить закрепление',unpin:'Отменить отвязку',disable:'Отменить отключение',enable:'Отменить включение'}[action]
    }else{
      if(lease.active){
        if(lease.dynamic)actionButton('Закрепить','pin',invalid);
        else actionButton('Отвязать','unpin',invalid).title='Отвязка удалит статическую аренду при применении.'
      }
      const toggle=actionButton(disabled?'Включить':'Отключить',disabled?'enable':'disable',invalid||inactive);
      if(lease.dynamic)toggle.title=inactive?'Нужна активная динамическая аренда.':'Отключение закрепит динамическую аренду.'
    }
    return tr
  }
  function draw(){
    const leases=list(ctx.leases),busy=!!ctx.busy||submitting;
    refresh.disabled=busy||!!ctx.loading;
    panel.setAttribute('aria-busy',String(!!ctx.loading||busy));
    const error=ctx.error||localError;
    alert.hidden=!error;alert.textContent=error||'';
    const names=[...new Set(leases.map(l=>l.server).filter(Boolean))].sort();
    if(server.value&&!names.includes(server.value))names.push(server.value);
    const key=JSON.stringify(names);
    if(serverKey!==key){
      const current=server.value;
      server.replaceChildren(option('','Все DHCP-серверы'),...names.map(n=>option(n,n,true)));
      server.value=current;serverKey=key
    }
    const owners=new Map(list(ctx.clients).filter(c=>c.dhcp_owner).map(c=>[c.dhcp_owner,c]));
    const pending=new Map(list(ctx.pending).map(r=>[r.id,r.action]));
    const q=search.value.trim().toLowerCase();
    const filtered=leases.filter(l=>
      (!server.value||l.server===server.value)&&(!activity.value||activity.value===(l.active?'active':'off'))&&
      (!kind.value||kind.value===(l.dynamic?'dynamic':'static'))&&
      (!q||[l.address,l.mac,l.host,l.comment,l.server,owners.get(l.owner)?.name].join(' ').toLowerCase().includes(q)));
    const pages=Math.max(1,Math.ceil(filtered.length/pageSize));page=Math.max(0,Math.min(pages-1,page));
    pager.hidden=pages<=1;prev.disabled=!page;next.disabled=page+1===pages;
    pageNo.lastChild.textContent=(page+1)+' / '+pages;
    const counters=[count('Аренд DHCP',leases.length)];
    if(q||server.value||activity.value||kind.value)counters.push(count('Найдено',filtered.length));
    if(ctx.loading)counters.push(el('span','','Загрузка DHCP-аренд…'));
    else if(!ctx.live&&!ctx.error)counters.push(el('span','','Для работы с арендой нужен доступ к RouterOS.'));
    if(info.textContent!==counters.map(n=>n.textContent).join(''))info.replaceChildren(...counters);
    blank.hidden=!!filtered.length||(!leases.length&&(ctx.loading||ctx.error||!ctx.live));
    blank.textContent=leases.length?'Совпадений не найдено':'Аренд DHCP пока нет';table.hidden=!filtered.length;
    const rows=filtered.slice(page*pageSize,(page+1)*pageSize);
    const locked=busy||!ctx.live||!!ctx.error;
    // Keep an open route menu and keyboard focus intact on the 30 second refresh.
    const fingerprint=JSON.stringify([locked,ctx.version,ctx.choices,ctx.clients,ctx.pending,rows.map(({seen,expires,...r})=>r)]);
    if(fingerprint!==tableKey){
      body.replaceChildren(...rows.map(l=>entry(l,owners.get(l.owner),pending.get(l.id),locked)));
      tableKey=fingerprint
    }
    rows.forEach((lease,i)=>{
      const status=body.rows[i].cells[3];
      const seen=lease.active&&(lease.seen||lease.expires)||'';
      const title=[lease.dynamic?'Динамическая':'Статическая',changes[pending.get(lease.id)],txt(seen)].filter(Boolean).join('\n');
      if(status.title!==title)status.title=title;
    })
  }
  return value=>{ctx=value;localError='';draw()}
}
window.renderClientLeases=(root,ctx)=>{
  install();
  if(!instances.has(root))instances.set(root,mount(root));
  instances.get(root)(ctx)
};
})();
