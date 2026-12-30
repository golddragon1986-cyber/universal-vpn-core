// Both telemetry and fallback polling feed the same bounded journal.
(() => {
  'use strict';
  const levels=[['silent','Выкл. · silent'],['error','Ошибки · error'],['warning','Предупреждения · warning'],['info','Соединения · info'],['debug','Диагностика · debug']];
  const levelNames={error:'Ошибка',warning:'Предупреждение',info:'Информация',debug:'Диагностика'};
  const visible=()=>$('core-log')&&!$('core-log').closest('[hidden]')&&!document.hidden;
  const call=(action,args={})=>window.moduleRun('corelog',action,args);
  const elem=(tag,cls,...nodes)=>{const box=el(tag,cls);box.append(...nodes);return box};
  const flex=(...nodes)=>elem('div','flex wrap',...nodes);
  const select=items=>{
    const field=el('select');
    for(const [key,label] of items)field.add(new Option(label,key));
    return field;
  };
  const labeled=(text,field)=>elem('label','cl-field',text,field);
  let host,record,capacity,filter,source,protocol,query,status,saved,pause,grid,save,purge;
  const live=()=>window.telemetryLive?.()===true;
  let cache=[],epoch='',cursor=0,paused=null,polling=false,pending=false,dirty=false;
  let latest=null,lost=false,timer,sequence=0;
  function options(field,prefix,values) {
    const key=JSON.stringify(values);
    if(field._key===key)return;
    const value=field.value;
    if(document.activeElement===field)return;
    field._key=key;
    while(field.options.length>prefix)field.remove(field.options.length-1);
    for(const name of values)field.add(new Option(routeCaption(name),name));
    if([...field.options].some(o=>o.value===value))field.value=value;
  }
  function selected(){
    const term=query.value.trim().toLowerCase();
    return (paused||cache).filter(row=>(
       (!filter.value||row.level===filter.value)&&
       (!source.value||(source.value==='__system'?!row.vpns.length:row.vpns.includes(source.value)))&&
       (!protocol.value||row.protocols.includes(protocol.value))&&
       (!term||[row.message,...row.vpns,...row.vpns.map(name=>routeCaption(name)),...row.protocols].join(' ').toLowerCase().includes(term))
    )).reverse();
  }
  function draw(){
    const rows=selected();
    const settings=latest||{};
    status.textContent=(paused?'Отображение на паузе':(settings.status||'Подключение…'))+' · Показано '+rows.length+' из '+(paused||cache).length+
      (lost?' · Старые записи вытеснены':'')+(settings.level?' · '+settings.level:'');
    const old=grid.firstElementChild,scroll=old?.scrollTop||0;
    const anchor=scroll>0?[...old.querySelectorAll('tr[data-row]')].find(r=>r.getBoundingClientRect().top>=old.getBoundingClientRect().top):null;
    const offset=anchor?anchor.getBoundingClientRect().top:0;
    table(grid.id,['Время','Уровень','Источник','Сообщение'],rows.map(r=>[
      timestamp(r.time),badge(levelNames[r.level]||r.level,r.level==='error'?'negative':r.level==='warning'?'warn':'dim'),
      r.vpns.map(name=>routeCaption(name)).join(' → ')||'Системное',r.message
    ]),settings.level==='silent'&&!(paused||cache).length?'Запись выключена. Выберите уровень и сохраните настройки.':'Нет записей по заданным фильтрам');
    const zone=grid.firstElementChild;
    zone.querySelectorAll('tbody tr').forEach((row,i)=>row.dataset.row=rows[i].id);
    const match=anchor&&zone.querySelector('tr[data-row="'+anchor.dataset.row+'"]');
    zone.scrollTop=match?match.getBoundingClientRect().top-offset:scroll;
  }
  function accept(result){
    // A new stream replays the journal from zero, even for the same epoch.
    // Preserve the local cursor across reconnects and "clear screen".
    const restarted=epoch!==result.epoch;
    if(restarted){cache=[];cursor=0;lost=false}
    else if(result.cursor<cursor)return;
    if(cursor&&result.first>cursor+1)lost=true;
    const incoming=list(result.rows).filter(row=>row.id>cursor);
    const previous=cache.length;
    cache=cache.filter(row=>row.id>=result.first).concat(incoming).slice(-result.capacity);
    const changed=!latest||restarted||cache.length!==previous||incoming.length||result.status!==latest.status||result.level!==latest.level;
    epoch=result.epoch;cursor=result.cursor;latest=result;
    if(!dirty&&!pending){record.value=result.level;capacity.value=String(result.capacity)}
    if(!paused)updateFilters();
    if(changed&&!paused)draw();
  }
  function updateFilters(){
    const result=latest||{};
    options(source,2,[...new Set([...list(result.vpns),...cache.flatMap(r=>r.vpns)])].sort());
    options(protocol,1,[...new Set([...list(result.protocols),...cache.flatMap(r=>r.protocols)])].sort());
  }
  function schedule(delay=2000){
    clearTimeout(timer);timer=null;
    if(visible()&&!live()&&!paused&&!pending&&!polling)timer=setTimeout(poll,delay);
  }
  async function poll(){
    timer=null;
    if(!visible()||live()||paused||polling||pending)return;
    polling=true;
    const ticket=sequence;
    let more=false;
    try{
       const result=await call('logs',{after:cursor,epoch});
       if(ticket===sequence&&!live()){accept(result);more=result.more}
    }catch(error){
       if(ticket===sequence&&!live()&&!paused){status.textContent=error.message||'Нет подключения к ядру';latest=null}
    }
    finally{polling=false;schedule(more?180:2000)}
  }
  async function change(action,args){
    if(pending)return;
    sequence++;
    pending=true;save.disabled=true;purge.disabled=true;
    saved.textContent='Сохранение…';
    try{
      const data=await call(action,args);
      if(action==='settings'){
        dirty=false;
        saved.textContent='Параметры записи сохранены';
        if(latest)latest={...latest,level:data.level,capacity:data.capacity};
        cache=cache.slice(-data.capacity);
      }else{
        // A live event can already contain messages appended after the clear.
        cache=epoch===data.epoch?cache.filter(row=>row.id>data.cursor):[];
        cursor=epoch===data.epoch?Math.max(cursor,data.cursor):data.cursor;
        epoch=data.epoch;lost=false;
        if(paused)paused=[];
        saved.textContent='Буфер ядра очищен';
      }
      draw();
    }catch(error){saved.textContent=error.message||'Не удалось сохранить параметры'}
    finally{pending=false;save.disabled=false;purge.disabled=false;schedule(100)}
  }
  function download(){
    const rows=selected();
    if(!rows.length){toast('По заданным фильтрам записей нет',true);return}
    const lines=rows.map(r=>[new Date(r.time*1000).toISOString(),r.level,r.vpns.map(name=>routeCaption(name)).join(' → ')||'Системное',r.message].join('\t'));
    const url=URL.createObjectURL(new Blob([lines.join('\n')],{type:'text/plain;charset=utf-8'}));
    const a=el('a');a.href=url;a.download='mihomo-logs.txt';a.click();setTimeout(()=>URL.revokeObjectURL(url),1500);
  }
  function mount(){
    const style=el('style');
    style.textContent='#core-log .cl-field{display:grid;min-width:0;gap:6px;flex:1 1 152px;font-size:13px}#core-log .cl-field :is(select,input){width:100%;min-width:0}#core-log .cl-fields{align-items:flex-end}#core-log .table{max-height:min(65vh,560px);overflow:auto;overflow-anchor:none}#core-log th{position:sticky;top:0;z-index:1;background:var(--alt)}#core-log td{overflow-wrap:anywhere;white-space:normal}#core-log td:last-child{width:50%}@media(max-width:760px){#core-log td:last-child{width:auto}}';
    record=select(levels);capacity=select([128,256,512,1024,2048].map(n=>[n,n+' записей']));
    record.onchange=capacity.onchange=()=>{dirty=true;saved.textContent='Параметры изменены'};
    save=button('Сохранить настройки',()=>change('settings',{level:record.value,capacity:Number(capacity.value)}));
    saved=el('span','hint');saved.setAttribute('role','status');
    filter=select([['','Все уровни'],...levels.slice(1)]);
    source=select([['','Все маршруты'],['__system','Системные']]);
    protocol=select([['','Все протоколы']]);
    query=el('input');query.type='search';query.placeholder='Домен, адрес или сообщение';
    for(const f of [filter,source,protocol,query])f.oninput=draw;
    pause=button('Пауза',()=>{
       // Freeze only the displayed rows. Keep consuming bounded live updates.
       paused=paused?null:cache;pause.textContent=paused?'Продолжить':'Пауза';pause.setAttribute('aria-pressed',String(!!paused));
       if(!paused)updateFilters();
       draw();schedule(0);
    });
    pause.setAttribute('aria-pressed','false');
    const clear=button('Очистить экран',()=>{cache=[];if(paused)paused=[];lost=false;draw()});
    purge=button('Очистить буфер',()=>{if(confirm('Удалить все сохранённые в памяти записи журнала ядра?'))change('clear',{})});
    status=el('p','hint','Подключение…');status.setAttribute('role','status');
    grid=el('div');grid.id='core-log-table';
    const prefs=flex(labeled('Уровень записи ядра',record),labeled('Размер буфера',capacity),save);
    const filters=flex(labeled('Уровень',filter),labeled('VPN / маршрут',source),labeled('Протокол',protocol),labeled('Поиск',query));
    prefs.classList.add('cl-fields');filters.classList.add('cl-fields');
    prefs.dataset.preferences='';writeControl(purge);
    host.replaceChildren(style,elem('div','box stack',el('h2','','Журнал ядра Mihomo'),
       el('p','hint','События хранятся в памяти до перезапуска. Уровень записи действует на всё ядро. Для просмотра соединений включите info или debug.'),
       prefs,saved,filters,flex(pause,clear,purge,button('Скачать показанные',download)),status,grid,
       el('p','hint','Пауза и фильтры влияют только на экран. Названия маршрутов берутся из цепочки соединения. Панель показывает адреса и распознанные события без исходных строк и параметров запросов.')));
  }
  function ensureMounted(){
    if(host!==$('core-log')||!grid?.isConnected){host=$('core-log');mount();latest=null}
  }
  window.addEventListener('uvpnc-telemetry',({detail})=>{
    if(!visible())return;
    if(!live()){if(!timer)schedule(0);return}
    clearTimeout(timer);timer=null;
    if(!detail?.logs)return;
    sequence++;
    ensureMounted();
    accept(detail.logs);
  });
  window.renderCorelog=()=>{
    if(!visible())return;
    ensureMounted();
    if(!timer&&!live())schedule(0);
  };
})();
