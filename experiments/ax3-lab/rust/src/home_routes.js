// The overview only stages selections. The global draft bar owns apply/discard.
(() => {
'use strict';

const join=(...items)=>items.filter(Boolean).map(txt).join(' · ');
const planned=v=>v.planned||v.active;
const channel=v=>v.preferred||v.channel;
const source=s=>s.profile&&!s.builtin&&!s.custom;
const hasProfile=s=>s?.profile&&!s.kind;
const profileRoute=s=>'CHANNEL-'+s.profile;
const names={DIRECT:'Напрямую',TRANSIT:'Через роутер',LOADBALANCE:sharedPoolLabel,REJECT:'Блокировать'};
const title=s=>s.id==='0000000000000000'?'Без сценария':join(s.subscription,label(s));
const nodeRoute=n=>n.channel||'CHANNEL-'+n.name;
const enabledNodes=v=>list(v.nodes).filter(n=>n.enabled&&!n.stale).map(nodeRoute);
const changeKey=v=>JSON.stringify([v.revision,v.active,v.channel,v.planned,v.preferred,
  v.channels,enabledNodes(v),Object.entries(v.automation?.balancers||{}).map(([k,b])=>[k,b.enabled,b.effective?.length])]);

// Only a reciprocal pair describes a switch with a return route. Do not
// reinterpret arbitrary actions from the scheduler as a failover pair.
function transitions(v,scenarios){
  const pairs=[];
  for(const task of Object.values(v.automation?.tasks||{})){
    const steps=list(task.steps);
    const moves=steps.filter(s=>s.template==='failover_transition').map(s=>s.inputs);
    if(moves.length!==2||!steps.some(s=>s.template==='active_scenario'))continue;
    const [out,back]=moves;
    if(!out||!back||out.scenario===back.scenario||out.source_scenario!==back.scenario||
        back.source_scenario!==out.scenario||!scenarios.has(out.scenario)||!scenarios.has(back.scenario))continue;
    // The wizard names the forward step reserve-scenario. For hand-made
    // pairs keep the given order, without inventing primary/reserve roles.
    const standard=steps.some(s=>s.id==='reserve-scenario'&&s.inputs===out)&&
      steps.some(s=>s.id==='primary-scenario'&&s.inputs===back);
    pairs.push({task,standard,moves:[back,out]});
  }
  return pairs
}

function mount(host){
  const field=(name,id)=>{
    const row=el('label','stack'),select=el('select');
    row.style.gap='5px';select.id=id;
    select.style.cssText='width:100%;text-overflow:ellipsis';
    row.append(el('span','hint',name),select);host.append(row);
    return select
  };
  host.style.gap='10px';
  const main=field('Основной маршрут','home-route');
  const scenario=field('Сценарий','home-scenario');
  const note=el('div','hint');
  note.setAttribute('role','status');
  host.append(note);
  let snapshot='',signature='',saving='',error='';
  let choices,profiles,pairs,actions,routeText;

  function status(){
    const stale=apiErrors.has('конфигурация');
    const locked=!!busy||!!saving||!!state.draft||stale||!Number.isInteger(state.revision);
    main.disabled=locked||!main.options.length;
    scenario.disabled=locked||!scenario.options.length;
    main.classList.toggle('is-current',!!main.value&&main.value===state.channel);
    scenario.classList.toggle('is-current',!!scenario.value&&scenario.value===state.active);
    main.title=main.selectedOptions[0]?.textContent||'';
    scenario.title=scenario.selectedOptions[0]?.textContent||'';
    host.setAttribute('aria-busy',String(!!saving));
    const message=saving||error||(stale?'Ожидаем обновления конфигурации.':
      state.draft?'Сначала примените или отмените правки текущего сценария.':'');
    const lines=[];
    if(message)lines.push(message);
    const changed=state.active!==planned(state)||state.channel!==channel(state);
    if(changed&&state.pending)lines.push('В списках показан черновик. Сейчас действует '+routeText(state.channel)+'.');
    for(const {task,standard,moves} of pairs){
      const index=moves.findIndex(m=>m.scenario===planned(state));
      if(index<0)continue;
      lines.push(join(task.name,standard?(index?'Резерв':'Основной'):'Автопереключение',
        task.enabled?'Расписание включено':'Расписание выключено'));
    }
    note.hidden=!lines.length;note.className=error?'negative':'hint';
    note.textContent=lines.join(' ');
  }

  function draw(){
    const v=state;
    const key=changeKey(v);
    if(snapshot!==key){
      snapshot=key;error='';
      choices=new Map(list(v.scenarios).map(s=>[s.id,s]));
      profiles=new Map([...choices.values()].filter(source).map(s=>[profileRoute(s),s]));
      pairs=transitions(v,choices);
      const nodes=new Map(list(v.nodes).map(n=>[nodeRoute(n),join(n.subscription,n.label||n.name)]));
      const targets=new Map(list(v.targets).map(t=>[t.value,t.label]));
      const routes=new Set(list(v.channels));
      for(const path of profiles.keys())routes.add(path);
      routeText=k=>nodes.get(k)||names[k]||v.automation?.balancers?.[k]?.name||
        (profiles.has(k)&&title(profiles.get(k)))||targets.get(k)||txt(k);
      const groups=new Map();
      const add=(name,id,text,disabled=false)=>{
        if(!groups.has(name))groups.set(name,[]);
        groups.get(name).push([id,text,disabled])
      };
      for(const s of choices.values()){
        // Keep the staged scenario visible even when the main route changes.
        if(hasProfile(s)&&profileRoute(s)!==channel(v)&&s.id!==planned(v))continue;
        add(s.builtin?'Встроенные':s.custom?'Мои сценарии':'Профили',s.id,title(s));
      }
      actions=new Map();
      for(const {task,moves,standard} of pairs){
        moves.forEach((move,i)=>{
          const id='transition:'+actions.size;
          actions.set(id,move);
          const available=move.route&&routes.has(move.route);
          add(join('Автопереключение',task.name,!task.enabled&&'Выключено'),id,
            join(standard&&(i?'Резервный':'Основной'),title(choices.get(move.scenario)),routeText(move.route),!available&&'Недоступно'),!available)
        })
      }
      const enabled=new Set(enabledNodes(v));
      const paths=[...new Set(list(v.channels))].filter(k=>{
        if(k==='DIRECT'||k==='TRANSIT'||enabled.has(k))return true;
        const pool=v.automation?.balancers?.[k];
        return pool&&pool.enabled!==false&&(!Array.isArray(pool.effective)||pool.effective.length>0||k===v.channel)
      }).map(k=>[k,routeText(k)]);
      // Polling or unrelated draft changes must not close an open selector.
      const sig=JSON.stringify([paths,[...groups],v.active,v.channel]);
      if(signature!==sig){
        signature=sig;
        const option=(id,name,active,disabled=false)=>{
          const opt=new Option(join(name,id===active&&'Сейчас'),id);
          opt.classList.toggle('is-current',id===active);
          opt.disabled=disabled;return opt
        };
        main.replaceChildren(...paths.map(([id,text])=>option(id,text,v.channel)));
        scenario.replaceChildren(...[...groups].map(([name,items])=>{
          const group=el('optgroup');group.label=name;
          group.append(...items.map(([id,text,disabled])=>option(id,text,v.active,disabled)));
          return group
        }))
      }
    }
    if(!saving){
      if(main.value!==channel(v))main.value=channel(v);
      if(scenario.value!==planned(v))scenario.value=planned(v)
    }
    for(const ctrl of [main,scenario])ctrl.title=ctrl.selectedOptions[0]?.label||'';
    status()
  }

  async function stage(control){
    if(busy||saving||control.disabled||snapshot!==changeKey(state)||apiErrors.has('конфигурация')){
      draw();return
    }
    let name=main.value,key=scenario.value;
    if(control===main){
      key=planned(state);
      const linked=profiles.get(name);
      if(linked&&linked.id!==key&&confirm('Выбрать вместе с маршрутом сценарий «'+title(linked)+'»?\nОтмена сохранит в черновике только смену маршрута.')){
        key=linked.id;
      }
    }else if(actions.has(key)){
      const move=actions.get(key);
      name=move.route;key=move.scenario
    }
    if(!name||!choices.has(key)||name===channel(state)&&key===planned(state)){draw();return}
    error='';saving=key===planned(state)?'Сохраняем в общий черновик…':'Готовим сценарий и загружаем недостающие наборы GeoDAT…';busy='home-routes';
    status();updateDraftBar();
    try{
      // One checked revision for both values, including a scheduled pair.
      if(key!==planned(state))await window.moduleEdit('scenario','select',{key,channel:name});
      else await window.moduleEdit('channel','select',{name});
      if(planned(state)!==key||channel(state)!==name)
        throw new Error('Выбор изменился. Проверьте текущий черновик.')
    }catch(e){
      await refresh(true);
      if(planned(state)!==key||channel(state)!==name)error=e.message||'Не удалось сохранить выбор.'
    }finally{
      saving='';busy='';render()
    }
  }
  main.onchange=()=>stage(main);
  scenario.onchange=()=>stage(scenario);
  return draw
}

window.homeRoutes=function homeRoutes(){
  const host=$('home-routes');
  if(!host)return;
  if(!host._drawRoutes||!host.firstElementChild)host._drawRoutes=mount(host);
  host._drawRoutes()
};
})();
