// Keep the existing Promise contract for editors. The request to enqueue
// returns immediately and an opaque, per-request receipt carries the result.
(() => {
  'use strict';
  const transport=window.request;
  if(typeof transport!=='function')return;
  const call=(action,args={})=>transport('native/run',{module:'queue',action,args});
  const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
  const nonce=()=>Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,'0')).join('');
  const queueable=(path,data)=>!!data&&(
    path==='native/edit'&&['vpn','network','geo','automation','library','channel','system','scenario'].includes(data.module)||
    ['native/apply','native/draft','native/discard','native/switch','native/policy','native/probe'].includes(path)||
    path==='native/run'&&['system/versions','system/package','geo/categories','vpn/probe','network/flush'].includes(data.module+'/'+data.action));
  const titles={scenario:'Сценарии',vpn:'VPN',network:'Сеть',geo:'GeoDAT',library:'Сценарии',automation:'Задачи',
    router:'RouterOS',speed:'Скорость',system:'Система',channel:'Маршрут',components:'Клиенты',corelog:'Журнал ядра'};
  const names={
    'memory-apply':'Изменение лимитов ОЗУ','container-restart':'Запрос перезапуска контейнера',
    legacy:'Проверка сценария 0.7.3',up:'Перемещение вверх',down:'Перемещение вниз',reorder:'Изменение порядка',
    client_change:'Изменение клиента',client_lease:'Настройки DHCP-клиента',client_sync:'Синхронизация сетей LAN',router_restore:'Восстановление правил и маршрутов RouterOS',router_disable:'Отключение конфликтующих правил RouterOS',guard_install:'Установка аварийного режима RouterOS',guard_update:'Изменение аварийного режима RouterOS',router_retry:'Повторный откат RouterOS',
    catalog:'Каталог GeoDAT',routes_page:'Список маршрутов',browse:'Содержимое набора',automation:'Настройки балансировки',
    subscription:'Параметры подписки',usage:'Обновление трафика',upsert:'Изменение настроек',remove:'Удаление',toggle:'Состояние',
    inspect:'Просмотр',connection:'Параметры соединения',reset:'Сброс параметров',assign_client:'Выбор клиента',
    apply:'Применение настроек',draft:'Подготовка черновика',discard:'Отмена черновика',probe:'Проверка соединения',
    switch:'Переключение сценария',policy:'Условия отбора',pool:'Проверка пула',versions:'Каталог версий',package:'Установка пакета',
    restore:'Восстановление копии',backup:'Резервная копия',clone:'Клонирование',clone_profile:'Копирование отбора',
    select:'Выбор маршрута',refresh:'Обновление',start:'Запуск',stop:'Остановка',install:'Установка',restart:'Перезапуск',
    rollback:'Возврат прежней версии',profile_channel:'Состояние профиля',set_enabled:'Состояние соединений',edit:'Изменение настроек',add:'Добавление',
    create:'Создание',delete:'Удаление',rename:'Переименование',save_task:'Сохранение задачи',delete_task:'Удаление задачи',
    profile_strategy:'Стратегия балансировки профиля',save_balancer:'Сохранение балансировщика',delete_balancer:'Удаление балансировщика',run_task:'Запуск задачи',
    categories:'Проверка категорий',preset:'Обновление GeoDAT',settings:'Настройки',flush:'Очистка DNS',
    import:'Импорт соединений',import_file:'Импорт сценария',save:'Сохранение',clear:'Очистка журнала',domain_refresh:'Обновление доменов'
  };
  const labels={done:'Готово',partial:'Частично',running:'Выполняется',queued:'Ожидает',error:'Ошибка',canceled:'Отменено',interrupted:'Прервано'};
  const active=row=>['running','queued'].includes(row.state);
  const failure=row=>['error','interrupted'].includes(row.state);
  // Old panels may still supply failed draft saves in /events. Match the
  // backend's draft_error without treating provider updates as local edits.
  const draftActions={
    scenario:['draft','settings','select'],channel:['select'],library:['create','clone','rename','delete','import_file'],
    network:['upsert','replace','reset','remove','toggle','up','down','client_change','client_lease',
      'domain_filters','domain_clear','domain_dns','domain_add','domain_enable','domain_disable','domain_delete'],
    automation:['save_task','delete_task','save_balancer','delete_balancer','profile_strategy','clone_profile'],
    geo:['target','mirrors','register','delete'],
    vpn:['import','profile_channel','automation','assign_client','set_enabled','delete','reset']
  };
  function draftError(row){
    if(row.immediate||row.state!=='error')return false;
    if(!row.module)return row.action==='draft';
    if(row.module==='vpn'&&row.action==='connection')return row.edit===true;
    if(row.module==='vpn'&&row.action==='subscription')return row.draft_only===true;
    return Array.isArray(draftActions[row.module])&&draftActions[row.module].includes(row.action);
  }
  function publicEntry(row){
    if(!row.module&&row.action==='discard')return false;
    if(row.action==='probe'&&(!row.module||row.module==='vpn'))return false;
    if(draftError(row))return false;
    return row.state!=='done'||![
      'geo/catalog','geo/browse','network/routes_page','router/inspect','scenario/inspect'
    ].includes(row.module+'/'+row.action);
  }
  // Match the Python toolbar: the count is active work, "!" means unseen failures.
  const readKey='uvpnc.rust.reviewed-failures';
  const readSeen=()=>{
    try{return new Set(list(JSON.parse(localStorage.getItem(readKey))))}
    catch{return new Set()}
  };
  let seen=readSeen(),failures=[],outstanding=0,remote=0,preview=false,limit=6;
  function counter(n=remote,failed=false){
    const link=$('queue-count'),count=$('queue-total');
    if(!link||!count)return;
    const unread=failed||failures.some(key=>!seen.has(key));
    count.textContent=String(Math.max(outstanding,n)||(unread?'!':''));
    link.classList.toggle('warn',unread);
  }
  window.addEventListener('storage',e=>{
    if(e.key===readKey){seen=readSeen();counter()}
  });
  function summary(data){
    remote=Number(data.running)||0;
    failures=list(data.failures).map(pair=>pair.join(':'));
    counter(remote,data.error&&!Array.isArray(data.failures));
  }
  window.queueSummary=summary;
  function markRead(){
    if(!failures.some(k=>!seen.has(k)))return;
    failures.forEach(k=>seen.add(k));
    seen=new Set([...seen].slice(-60));
    try{localStorage.setItem(readKey,JSON.stringify([...seen]))}catch{}
    counter();
  }
  const msg=s=>window.uiText?.(s)??s;
  const kinds={rules:'Правила',routes:'Маршруты',clients:'Клиенты',groups:'DNS-группы',hosts:'Записи DNS',zones:'Зоны DNS',dhcp:'DHCP'};
  const explanations={
    legacy:'Проверка и преобразование сценария в формате 0.7.3. Эта операция не изменяет рабочую конфигурацию.',
    apply:'Применение настроек общего черновика.',draft:'Подготовка настроек сценария для общего черновика.',
    discard:'Отмена неприменённых изменений.',probe:'Проверка доступности соединения.',
    versions:'Проверка доступных версий компонентов.',flush:'Очистка кеша DNS.',
    switch:'Выбор сценария для маршрутизации.',policy:'Настройка отбора серверов.',
    domain_refresh:'Обновление автоматического списка доменов.'
  };
  const scenarioEdit=r=>r.immediate&&(r.action==='draft'||r.action==='settings');
  const sectionName=r=>scenarioEdit(r)?'Сценарии':titles[r.module]||'Панель';
  const operationName=r=>scenarioEdit(r)?'Настройки сценария':names[r.action]||r.action||'Запрос панели';
  const description=r=>r.immediate?'Изменения применяются сразу через очередь.':
    explanations[r.action]||(r.edit?'Изменение настроек в общем черновике.':'');
  function details(r,opened){
    const d=el('details','job-details');d.dataset.key=String(r.key);d.open=opened.has(d.dataset.key);
    const desc=description(r);
    const line=(k,v)=>{if(v!==undefined&&v!=='')d.append(el('div','',msg(k)+' · '+v))};
    const date=t=>timestamp(t,true)+' '+timestamp(t);
    d.append(el('summary','','Подробности'));
    if(desc)d.append(el('p','',msg(desc)));
    line('Раздел',[msg(sectionName(r)),msg(kinds[r.kind]||'')].filter(Boolean).join(' → '));
    line('Версия настроек',r.revision);
    if(r.queued)line('В очереди с',date(r.at));
    if(r.started||!r.queued)line('Начало',date(r.started||r.at));
    if(r.queued&&r.started)line('Ожидание',renderTime(Math.max(0,r.started-r.at)*1000));
    if(r.ms!=null)line('Выполнение',renderTime(r.ms));
    line('Результат',msg(labels[r.state]||r.state));
    if(r.message){
      const text=el('p',failure(r)?'negative':'');
      text.textContent=String(r.message).split('\n').map(txt).join('\n');
      text.style.whiteSpace='pre-line';text.style.overflowWrap='anywhere';
      d.append(text)
    }
    return d;
  }
  window.panelI18n?.add({
    'Отчёт':'Report','Отчёт по команде':'Command report','Скачать журнал':'Download log',
    'Журнал выполнения':'Execution log','Завершение':'Finished','Команда':'Command',
    'Подробный журнал для этой операции не записан.':'No detailed log was recorded for this operation.',
    'Журнал превышает лимит хранения.':'The execution log exceeds the storage limit.',
    'Загрузка отчёта…':'Loading report…','Не удалось получить отчёт':'Could not load report',
    'Хранятся последние 100 завершённых команд. Отменить можно только ожидающую команду.':'The last 100 completed commands are kept. Only waiting commands can be cancelled.'
  });
  async function report(key){
    const dialog=el('dialog');dialog.id='command-report';
    const card=el('div','dialog-card stack'),head=el('div','spread wrap');
    const title=el('h2','','Отчёт по команде');title.id='command-title';
    dialog.setAttribute('aria-labelledby',title.id);
    const close=button('Закрыть',()=>dialog.close());
    const download=button('Скачать журнал',()=>{});download.hidden=true;
    const tools=el('div','flex wrap');tools.append(download,close);
    head.append(title,tools);
    const info=el('div','hint','Загрузка отчёта…');
    const trace=el('pre');trace.hidden=true;trace.translate=false;
    trace.tabIndex=0;trace.setAttribute('aria-label',msg('Журнал выполнения'));
    card.append(head,info,trace);dialog.append(card);
    dialog.onclose=()=>dialog.remove();
    document.body.append(dialog);dialog.showModal();close.focus();
    try{
      const data=await call('report',{key});
      if(!dialog.open)return;
      const r=data.entry;
      if(!r||r.key!==key)throw Error(msg('Не удалось получить отчёт'));
      const date=t=>timestamp(t,true)+' '+timestamp(t);
      const event=msg(operationName(r));
      const section=[msg(sectionName(r)),msg(kinds[r.kind]||'')].filter(Boolean).join(' → ');
      info.textContent='№'+r.key+' · '+section+' · '+event;
      const lines=[msg('Команда')+' · '+[r.module,r.action].filter(Boolean).join(' / ')];
      if(description(r))lines.push(msg(description(r)));
      if(r.revision!=null)lines.push(msg('Версия настроек')+' · '+r.revision);
      if(r.queued)lines.push(msg('В очереди с')+' · '+date(r.at));
      if(!r.queued||r.started)lines.push(msg('Начало')+' · '+date(r.started||r.at));
      if(r.queued&&r.started)lines.push(msg('Ожидание')+' · '+renderTime(Math.max(0,r.started-r.at)*1000));
      if(data.log)lines.push('',msg('Журнал выполнения'),data.log.trimEnd());
      else if(r.state!=='canceled')lines.push('',msg(r.execution_limited?'Журнал превышает лимит хранения.':'Подробный журнал для этой операции не записан.'));
      lines.push('');
      if(r.finished)lines.push(msg('Завершение')+' · '+date(r.finished));
      if(r.ms!=null)lines.push(msg('Выполнение')+' · '+renderTime(r.ms));
      lines.push(msg('Результат')+' · '+msg(labels[r.state]||r.state));
      if(r.message)lines.push(String(r.message));
      trace.textContent=lines.join('\n');trace.hidden=false;
      download.onclick=()=>{
        const a=el('a'),url=URL.createObjectURL(new Blob([info.textContent+'\n'+trace.textContent+'\n'],{type:'text/plain;charset=utf-8'}));
        a.href=url;a.download='uvpnc-command-'+r.key+'.txt';a.click();setTimeout(()=>URL.revokeObjectURL(url),2000)
      };
      download.hidden=false
    }catch(e){info.className='negative';info.textContent=e.message||msg('Не удалось получить отчёт')}
  }
  function recent(pending){
    const host=$('recent-jobs');
    const running=pending.filter(r=>r.state==='running').length;
    const waiting=pending.length-running;
    $('queue-summary').textContent=pending.length?
      msg('Выполняется')+' '+running+' · '+msg('В очереди')+' '+waiting:
      msg(failures.length?'Есть ошибки':'Очередь пуста');
    const rows=latest.slice(0,limit);
    $('queue-more').hidden=latest.length<=limit;
    if(!stamp(host.id,[rows,document.documentElement.lang]))return;
    const expanded=new Set(Array.from(host.querySelectorAll('details[open]'),d=>d.dataset.key));
    const scroll=host.scrollTop;
    const items=rows.map(r=>{
      const li=el('li'),head=el('div','spread');
      const name=msg(operationName(r));
      head.append(el('strong','','№'+r.key+' · '+name),badge(labels[r.state]||r.state,
        failure(r)?'negative':r.state==='done'?'positive':active(r)||r.state==='partial'?'warn':'dim'));
      const stampTime=r.started||r.at;
      li.append(head,el('small','',[msg(sectionName(r)),timestamp(stampTime,true),timestamp(stampTime),
        r.ms==null?'':renderTime(r.ms)].filter(Boolean).join(' · ')));
      li.append(details(r,expanded));
      return li;
    });
    host.replaceChildren(...(items.length?items:[el('li','dim','Действий пока нет')]));
    host.scrollTop=scroll;
  }
  async function wait(path,body){
    const id=nonce();
    const show=path!=='native/discard'&&path!=='native/probe'&&!(path==='native/run'&&body.module==='vpn'&&body.action==='probe');
    if(show){outstanding++;counter()}
    let response,ok=false,rejected=false;
    try{
       const item=await call('submit',{path,body,nonce:id});
       let retries=0;
       const start=Date.now();
       while(true){
          const elapsed=Date.now()-start;
          if(elapsed>15*60*1000)throw Error(path==='native/discard'?'Не удалось подтвердить отмену черновика. Обновите страницу.':!show?'Истекло время проверки соединения.':'Проверьте результат операции №'+item.key+' в очереди.');
          await pause(retries?1500:elapsed<1500?130:elapsed<12000?550:1300);
          try{response=await call('result',{nonce:id});retries=0}
          catch(e){
             if(e.message.startsWith('Результат недоступен')||++retries>3)throw Error(show?'Операция №'+item.key+' · '+e.message:e.message);
             continue;
          }
          if(response.state!=='finished')continue;
          const result=response.result;
          void call('ack',{nonce:id}).catch(()=>{});
          if(!result||result.ok===false){
            rejected=result?.draft_rejected===true;
            throw Error(result?.message||'Операция завершилась с ошибкой');
          }
          ok=true;return result;
       }
    }finally{
       if(show){
         outstanding--;counter(remote,!ok&&!rejected);
         if(visible())schedule(100);
       }
    }
  }
  window.inFirstSetup=()=>typeof page!=='undefined'&&page==='quick-setup'&&!!state.quick_setup_id&&!window.readerMode?.active;
  window.request=(path,data)=>{
    if(!window.readerMode?.active&&queueable(path,data)){
      if(window.inFirstSetup()){
        if(['native/edit','native/draft','native/discard'].includes(path))
          return transport(path,{...data,setup_draft:state.quick_setup_id});
        if(path==='native/apply'&&data.finish_setup===state.quick_setup_id)return wait(path,data);
        if(path==='native/run'&&data.module==='geo'&&data.action==='categories')return transport(path,data);
        throw Error('Эта операция доступна после завершения настройки')
      }
      return wait(path,data)
    }
    return transport(path,data)
  };
  const full=()=>$('queue')&&!$('queue').closest('[hidden]');
  const visible=()=>!document.hidden&&(preview||full());
  const live=()=>window.telemetryLive?.()===true;
  let filter,find,tableHost,status,timer,polling=false,latest=[],clear;
  const renderTime=ms=>ms<1000?fmt(ms)+' мс':fmt(ms/1000,1)+' с';
  function draw(){
    const total=latest.length,pending=latest.filter(active),failed=latest.filter(failure);
    summary({running:pending.length,failures:latest.slice(0,30).filter(failure).map(r=>[r.key,r.at])});
    if(preview)recent(pending);
    if(visible())markRead();
    if(!full()||!tableHost?.isConnected)return;
    const query=find.value.trim().toLowerCase();
    const rows=latest.filter(row=>(
       (!filter.value||filter.value==='active'&&active(row)||filter.value==='error'&&failure(row)||row.state===filter.value)&&
       (!query||[row.key,sectionName(row),operationName(row),labels[row.state],row.action,row.message,kinds[row.kind],description(row)].join(' ').toLowerCase().includes(query))
    )).sort((a,b)=>Number(active(b))-Number(active(a))||(active(a)?a.key-b.key:b.key-a.key));
    status.textContent='В работе и ожидают · '+pending.length+'   /   Ошибок · '+failed.length+'   /   Показано · '+rows.length+' из '+total;
    clear.disabled=total===pending.length;
    const time=pending.length?Math.floor(Date.now()/1000):0;
    if(!stamp(tableHost.id,[rows,time]))return;
    const expanded=new Set(Array.from(tableHost.querySelectorAll('details[open]'),d=>d.dataset.key));
    const old=tableHost.firstElementChild,scroll=old?.scrollTop||0;
    table(tableHost.id,['Операция','Начало','Раздел','Состояние','Время','Действие'],rows.map(r=>{
       const title=el('div');title.append(el('strong','','№'+r.key+' · '+operationName(r)));
       title.append(details(r,expanded));
       const elapsed=active(r)?Math.max(0,time-(r.started||r.at))*1000:r.ms;
       const cancel=r.state==='queued'&&r.queued?writeButton('Отменить',async e=>{
          const b=e.currentTarget;b.disabled=true;
          try{await call('cancel',{key:r.key});toast('Операция отменена')}
          catch(error){toast(error.message,true)}finally{b.disabled=false;schedule(50)}
       }):!active(r)&&!window.readerMode?.active?button('Отчёт',()=>report(r.key)):'—';
       return [title,timestamp(r.at,true),sectionName(r),
          badge(labels[r.state]||r.state,failure(r)?'negative':r.state==='done'?'positive':active(r)||r.state==='partial'?'warn':'dim'),
          elapsed==null?'—':renderTime(elapsed),cancel]
    }),'Подходящих операций нет');
    if(tableHost.firstElementChild)tableHost.firstElementChild.scrollTop=scroll;
  }
  function schedule(delay){
     clearTimeout(timer);timer=null;
     if(visible()&&!live()&&!polling)timer=setTimeout(poll,delay);
  }
  function accept(entries){
    latest=list(entries).filter(publicEntry);
    if(visible())draw();
  }
  window.addEventListener('uvpnc-telemetry',({detail})=>{
    if(!live()){if(visible()&&!timer)schedule(0);return}
    clearTimeout(timer);timer=null;
    if(Array.isArray(detail?.entries))accept(detail.entries);
  });
  async function poll(force=false){
    clearTimeout(timer);timer=null;
    if(!visible()||polling||(!force&&live()))return;
    // An event received during a manual refresh wins over the older response.
    const before=latest;
    polling=true;
    try{
       const data=await transport('native/events');
       if(before===latest)accept(data.entries);
    }catch(error){
       if(before!==latest||!visible())return;
       if(status)status.textContent=error.message||'Нет подключения к очереди';
       if(preview)$('queue-summary').textContent=msg('Нет связи с очередью');
    }
    finally{polling=false;schedule(latest.some(active)||outstanding?1200:5000)}
  }
  function mount(){
    const panel=el('div','box stack'),tools=el('div','flex wrap');
    filter=el('select');filter.setAttribute('aria-label','Состояние операций');
    for(const [key,value] of [['','Все состояния'],['active','В работе и ожидают'],['error','Ошибки и прерванные'],['partial','Частично'],['done','Успешные'],['canceled','Отменённые']])filter.add(new Option(value,key));
    find=el('input');find.type='search';find.placeholder='Номер, операция или ошибка';find.setAttribute('aria-label','Найти операцию');
    filter.onchange=find.oninput=draw;
    clear=writeButton('Очистить завершённые',async()=>{
       if(!confirm('Очистить историю завершённых операций?'))return;
       clear.disabled=true;
       try{await window.moduleRun('system','clear',{})}
       catch(error){toast(error.message,true)}
       finally{clear.disabled=false;schedule(100)}
    });
    status=el('div','dim','Проверяем состояние…');status.setAttribute('role','status');
    tableHost=el('div');tableHost.id='action-queue-grid';
    tools.append(filter,find,button('Обновить',()=>poll(true)),clear);
    panel.append(el('h2','','Очередь операций'),tools,status,tableHost,el('p','hint','Хранятся последние 100 завершённых команд. Отменить можно только ожидающую команду.'));
    $('queue').replaceChildren(panel);
  }
  window.queuePreview=open=>{
    preview=open;
    window.dispatchEvent(new CustomEvent('uvpnc-queue',{detail:open}));
    if(open){
      limit=6;$('recent-jobs').scrollTop=0;
      if(live())draw();else poll();
    }else if(!full()){clearTimeout(timer);timer=null}
  };
  $('queue-more').onclick=()=>{
    limit+=10;
    draw();
  };
  $('queue-refresh').onclick=async e=>{
    const b=e.currentTarget;b.disabled=true;
    try{await Promise.all([poll(true),refresh()])}finally{b.disabled=false}
  };
  document.addEventListener('visibilitychange',()=>{
    if(visible())poll();else{clearTimeout(timer);timer=null}
  });
  window.renderQueue=()=>{
    if(!full()||document.hidden)return;
    if(!tableHost?.isConnected){mount();if(live())draw()}
    if(!timer&&!live())schedule(0);
  };
})();
