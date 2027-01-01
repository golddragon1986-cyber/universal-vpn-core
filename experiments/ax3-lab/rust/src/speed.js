// Speed diagnostics use the applied configuration. Keep completed passes on cancellation.
(() => {
  'use strict';
  const choices = {basic:'Основные маршруты', channels:'Все включённые каналы', all:'Все маршруты и каналы',
    scenario:'По сценарию', DIRECT:'Напрямую', selected:'Основной маршрут'};
  let view, config, target='basic', data, issue='', busy=false, reading=false, serial=0, timer;
  const serverKey='uvpnc.speed.router.server';
  let server='cloudflare';
  try{if(localStorage.getItem(serverKey)==='wtnet')server='wtnet'}catch{}
  const visible = () => $('speed-native') && !$('speed-native').closest('[hidden]') && !document.hidden;
  const live = () => window.telemetryLive?.()===true;
  function routeLabel(report,key,savedLabel) {
    if(key.startsWith('CHANNEL-')){
      const label=el('span','',savedLabel||list(view.health_nodes).find(n=>n.channel===key)?.label||key);
      label.translate=false;
      return label;
    }
    if (key==='selected') {
      const row=list(view.nodes).find(n=>n.channel===report.selected);
      return routeCaption(report.selected,row?.label||list(view.targets).find(t=>t.value===report.selected)?.label||report.selected||choices.selected);
    }
    if(key==='scenario') {
      const s=list(view.scenarios).find(r=>r.id===report.scenario);
      if(!s)return choices.scenario;
      const label=el('span','','Сценарий · '),name=s.name||s.label||s.id;
      label.append(window.editorLinks?.scenario(s.id,name)??name);
      return label;
    }
    return routeCaption(key,choices[key]||key);
  }
  function resultCell(row,stream,index,report){
    const pass=list(list(row.results).find(g=>g.streams===stream)?.passes)[index];
    const current=report.current;
    if(!pass)return current?.route===row.route&&current.streams===stream&&current.pass===index+1?'Замер…':'—';
    const box=el('div');
    if(Number.isFinite(pass.mbps))box.append(el('strong','',fmt(pass.mbps,1)+' Мбит/с'));
    else box.append(el('span','negative',list(pass.errors).join('. ')||'Нет данных'));
    const sites=list(pass.colos);
    if(sites.length)box.append(el('br'),el('small','dim',sites.map(window.speedSiteLabel).join(', ')));
    if(pass.retries)box.append(el('br'),el('small','dim','Повторов подключения — '+pass.retries));
    return box;
  }
  window.renderRouterMeasurement=(id,report)=>{
    table(id,['Маршрут','1 поток · 1','1 поток · 2','4 потока · 1','4 потока · 2'],
      report.routes.map(row=>[routeLabel(report,row.route,row.label),resultCell(row,1,0,report),resultCell(row,1,1,report),resultCell(row,4,0,report),resultCell(row,4,1,report)]))
  };
  function paint() {
    if(!visible()||!view)return;
    const host=$('speed-native'), applied=view.channel||view.preferred;
    // health_nodes is the applied list, even when the editor shows a draft.
    const channels=new Map(list(view.health_nodes).filter(n=>n.channel?.startsWith('CHANNEL-'))
      .map(n=>[n.channel,n.label||n.name||n.channel]));
    if(!stamp('speed-native',[data,issue,busy,view.pending,applied,view.active,view.revision,[...channels]]))return;
    const box=el('div','box stack'), controls=el('div','flex wrap'), running=!!data?.running;
    const title=el('h3','','С роутера');
    const select=el('select'); select.setAttribute('aria-label','Маршруты измерения');
    for(const [key,name] of Object.entries(choices)){
      if(!channels.size&&(key==='channels'||key==='all'))continue;
      if(key==='selected'&&applied==='REJECT')continue;
      select.add(new Option(name,key));
    }
    if(channels.size){
      const group=el('optgroup');group.label='Отдельный канал';
      for(const [key,name] of channels){
        const opt=new Option(name,key);opt.translate=false;group.append(opt);
      }
      select.append(group);
    }
    select.value=target;
    if(!select.value)select.value=target='basic';
    const budget=el('div','hint');
    if(!config){
      config=window.speedHistory.limits('router',{seconds:20,mib:160});
      const field=el('label','form-field sp-server'),picker=writeControl(el('select'));
      picker.id='sp-router-server';
      picker.add(new Option('Cloudflare · ближайший','cloudflare'));
      picker.add(new Option('WTnet · Германия','wtnet'));
      field.append(el('span','','Сервер измерения'),picker);
      config.root.prepend(field);
    }
    const picker=config.root.querySelector('#sp-router-server'),hint=el('p','hint');
    picker.value=running?(data.server||'wtnet'):server;
    picker.disabled=running||busy||!!view.read_only;
    function showServer(){
      hint.textContent=picker.value==='cloudflare'?
        'Cloudflare выбирает ближайший узел по сети для каждого маршрута. Два прохода в один поток и два в четыре потока.':
        'Загрузка по HTTPS с speedtest.wtnet.de. Два прохода в один поток и два в четыре потока.'
    }
    picker.onchange=()=>{
      server=picker.value;
      try{localStorage.setItem(serverKey,server)}catch{}
      showServer()
    };
    showServer();
    config.lock(running||busy);
    function preview(){
      const primary=applied!=='DIRECT'&&applied!=='REJECT';
      const count=target==='channels'?channels.size:target==='basic'?2+Number(primary):
        target==='all'?2+channels.size+Number(primary&&!channels.has(applied)):1;
      window.speedHistory.showBudget(budget,config.read(),count);
      action.disabled=busy||stop||!!view.read_only||(!running&&!config.valid())
    }
    config.onchange=preview;
    select.onchange=()=>{target=select.value;preview()};
    select.disabled=running||busy;
    const stop=data?.status==='stopping';
    const action=button(stop?'Остановка…':running?'Остановить измерение':'Измерить скорость',
      ()=>send(running?'stop':'start',running?{run_id:data.run_id}:{route:target,server,limits:config.read()}),busy||stop);
    action.className=running?'danger':'primary';
    controls.append(select,action);preview();
    const status=el('div','dim');
    status.setAttribute('role','status');
    if(issue)status.append(el('span','warn',issue));
    else if(running) {
      const step=data.current;
      const label=el('span');
      if(!stop&&step)label.append(routeLabel(data,step.route,list(data.routes).find(r=>r.route===step.route)?.label),' · '+step.streams+' '+(step.streams===1?'поток':'потока')+' · проход '+step.pass);
      else label.textContent=stop?'Остановка…':'Подключение…';
      label.append(' · '+data.done+' из '+data.total);
      status.append(label);
    }else if(data?.status==='canceled')status.textContent='Измерение остановлено. Завершённые проходы сохранены.';
    else if(data?.status==='error')status.append(el('span','negative',data.error));
    else if(data?.status==='done')status.textContent='Измерение завершено.';
    box.append(title,controls,config.root);
    if(!running)box.append(budget);
    if(status.childNodes.length)box.append(status);
    if(view.pending)box.append(el('p','warn','Измерение использует действующую конфигурацию. Чтобы проверить изменения, сначала примените черновик.'));
    const rows=data?.history_id?[]:list(data?.routes);
    if(rows.length){
      const region=el('div');region.id='diag-speed-panel-results';box.append(region);
    }
    box.append(el('p','hint','Базовая проверка сравнивает сценарий, прямое соединение и основной маршрут. Каналы проверяются по очереди без смены основного маршрута.'),hint);
    host.replaceChildren(box);
    if(rows.length)window.renderRouterMeasurement('diag-speed-panel-results',data);
    if(data?.history_error)box.append(el('div','warn','Не удалось сохранить результат на роутере'));
  }
  function fallback(delay=0){
    clearTimeout(timer);timer=null;
    if(!live()&&visible()&&!busy&&!reading)timer=setTimeout(()=>send('status'),delay);
  }
  async function send(action,args={}){
    const poll=action==='status';
    clearTimeout(timer);timer=null;
    if(busy||poll&&(reading||live()||!visible()))return;
    const id=++serial,before=data;
    reading=poll;
    if(!poll){busy=true;render()}
    try{
      const answer=await window.moduleRun('speed',action,args);
      if(id!==serial)return;
      // A stream update may already include passes completed after start/stop.
      if(before===data||action==='start'&&data?.run_id!==answer.run_id||
         action==='stop'&&data?.run_id===answer.run_id&&data.running)data=answer;
      issue='';
    } catch(e) {
      if(id!==serial||poll&&before!==data)return;
      issue=e.message||'Не удалось получить состояние измерения';
    }finally{
      if(id===serial){
        busy=false;reading=false;render();
        fallback(issue?3000:data?.running?1250:20000);
      }
    }
  }
  window.addEventListener('uvpnc-telemetry',({detail})=>{
    if(!live()){if(!timer)fallback();return}
    clearTimeout(timer);timer=null;
    // Keep the latest full result when switching diagnostic views.
    if(detail?.speed){data=detail.speed;issue='';if(view)render()}
  });
  const render=()=>{window.renderSpeedConsole(view,!!data?.running||busy,()=>{
    paint();
    if(!timer&&!live())fallback()
  });window.speedHistory.watch(data)};
  window.renderSpeed=state=>{view=state;render()};
})();
