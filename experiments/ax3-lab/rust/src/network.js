// Network policies are part of the panel draft. Only diagnostics use the live core.
(()=>{
'use strict';
const byId=id=>document.getElementById(id);
const define=(tag,cls,...children)=>{const n=el(tag,cls);n.append(...children);return n};
const note=message=>el('div','hint',message);
const line=(...children)=>define('div','flex wrap',...children);
const spread=(...children)=>define('div','spread',...children);
const stack=(...children)=>define('div','stack',...children);
const block=(...children)=>define('div','box list stack',...children);
const uid=()=>Array.from(crypto.getRandomValues(new Uint8Array(12)),v=>v.toString(16).padStart(2,'0')).join('');
const copy=x=>JSON.parse(JSON.stringify(x));
const split=s=>s.split(/[,\s]+/).filter(Boolean);
const asOption=([value,label])=>new Option(routeOptionText(value,label),value);
function select(entries,value){
  const n=el('select');n.append(...entries.map(asOption));
  if(value!==undefined && value!==null){
    if(!entries.some(([k])=>k===String(value)))n.append(new Option(String(value)+' · недоступно',String(value)));
    n.value=String(value)
  }
  return n
}
function input(value='',placeholder='',type='text'){
  const n=el('input');n.type=type;n.value=value;n.placeholder=placeholder;n.autocomplete='off';return n
}
function area(value,rows=4){
  const n=el('textarea');n.value=value;n.rows=rows;n.spellcheck=false;
  n.style.cssText='width:100%;border-radius:8px;resize:vertical;color:var(--ink);background:#121b29;border:1px solid #3b4a60;padding:10px;font:13px/1.6 monospace';
  return n
}
function field(name,n,wide=false){
  return define('label',wide?'form-field full':'form-field',el('span','hint',name),n)
}
function grid(...children){
  return define('div','form-grid',...children)
}
function changeAction(...args){return writeControl(action(...args))}
function action(label,fn,disabled=false){
  const b=button(label,async()=>{
    b.disabled=true;
    try{await fn(b)}catch(e){toast(e.message,true)}
    finally{b.disabled=disabled}
  },disabled);
  return b
}
function primary(label,fn){const b=action(label,fn);b.classList.add('primary');return writeControl(b)}
function modal(title){
  const dialog=el('dialog'),heading=el('h2','',title);
  heading.id='network-title-'+uid();dialog.setAttribute('aria-labelledby',heading.id);
  dialog.style.setProperty('--dialog-width','780px');
  const content=stack(),error=el('div','negative'),buttons=line();
  error.setAttribute('role','alert');error.hidden=true;
  const close=()=>dialog.close();
  const fail=e=>{error.hidden=false;error.textContent=e.message;error.scrollIntoView({block:'nearest'})};
  const guard=fn=>async()=>{error.hidden=true;try{await fn()}catch(e){fail(e)}};
  const save=(label,fn)=>buttons.append(primary(label,guard(async()=>{await fn();close()})),button('Отмена',close));
  const open=()=>{document.body.append(dialog);dialog.showModal()};
  dialog.append(define('div','stack dialog-card',heading,content,error,buttons));
  dialog.addEventListener('close',()=>dialog.remove(),{once:true});
  return {dialog,heading,content,buttons,guard,close,save,open}
}
const names={
  routes:['Ручные маршруты IPv4','Маршрут','Добавить маршрут'],
  clients:['Политики клиентов','Клиент','Добавить клиента'],
  rules:['Правила сервисов','Правило','Добавить правило'],
  groups:['DNS-группы','DNS-группа','Добавить DNS-группу'],
  hosts:['Локальные DNS-записи','DNS-запись','Добавить запись'],
  zones:['Локальные зоны RouterOS','Зона','Добавить зону']
};
const generalHelp={
  routes:'Меньшая метрика имеет приоритет. При равной метрике выбирается более узкая сеть, затем первое правило. У сетей из правил сервисов метрика 100.',
  clients:'Первым применяется самый конкретный адрес клиента. Политика «По правилам» исключает устройство из более широкой политики. Аренды DHCP можно закреплять, откреплять, включать и отключать в отдельном блоке.',
  groups:'Без доменов группа работает как общая. При отсутствии включённых общих групп используются серверы сценария. Для FakeIP учитывается первая подходящая группа.',
  hosts:'Статические записи Mihomo возвращают реальные IP-адреса. После применения можно очистить кеш и проверить результат.'
};
// Older saved views can still contain the original internal target labels.
const targetLabel=(id,label)=>({TRANSIT:'Через роутер',DIRECT:'Напрямую',LOADBALANCE:sharedPoolLabel,
  SELECTOR:'Основной маршрут',REJECT:'Заблокировать'}[id]||label||id);
const assignableNode=n=>n?.enabled===true&&!n.stale&&!n.personal_only;
function clientChoices(s,nodes=new Map(list(s.nodes).map(n=>[n.name,n]))){
  const bypass=s.router_configured?'В обход ядра через RouterOS':'Напрямую через ядро · обход по RSC';
  const options=list(s.network?.targets).filter(({value})=>{
    if(!value||value==='SELECTOR')return false;
    if(value.startsWith('CHANNEL-'))return assignableNode(nodes.get(value.slice(8)));
    return !isBalancerRoute(value)||s.automation?.balancers?.[value]?.enabled!==false
  }).map(t=>[t.value,targetLabel(t.value,t.label)]);
  return [['RULES','Общий сценарий'],['BYPASS',bypass],...options]
}
// A personal scenario is a client policy, never a proxy target. Keep the
// picker local to client forms and serialize only after both choices are valid.
const personalKey=value=>/^SCENARIO:([0-9a-f]{16})(?::(.+))?$/.exec(value);
function personalRoutes(s,check){
  const nodes=new Map(list(s.nodes).map(n=>[n.name,n]));
  const choices=clientChoices(s,nodes);
  const usesProfile=row=>row?.profile&&!row.builtin&&!row.kind;
  const known=new Map(list(s.scenarios).filter(row=>
    /^[0-9a-f]{16}$/.test(row.id)&&row.id!=='0000000000000000'
  ).map(row=>[row.id,row]));
  const scenarios=new Map([...known].filter(([,row])=>row.enabled!==false&&!row.stale&&
    (!usesProfile(row)||assignableNode(nodes.get(row.profile)))));
  const channels=new Map(choices.filter(([value])=>!['RULES','BYPASS','REJECT','PASS'].includes(value)));
  const title=row=>row?[!row.builtin&&row.subscription,row.name].filter(Boolean).join(' · '):'Сценарий недоступен';
  const inherited=row=>usesProfile(row)?'Канал профиля':'Основной маршрут';
  function summary(value){
    const match=personalKey(value);
    if(!match)return null;
    const [,id,channel]=match,row=known.get(id);
    return [title(row),channel?channels.get(channel)||'Канал недоступен':inherited(row)]
  }
  const label=value=>summary(value)?.join(' · ');
  const main=s.preferred||s.channel;
  const routeLabels=new Map(choices);
  const channelLabel=key=>channels.get(key)||routeLabels.get(key)||
    nodes.get(key?.replace(/^CHANNEL-/,''))?.label||'Канал недоступен';
  const profiles=new Map([...scenarios.values()].filter(usesProfile).map(row=>['CHANNEL-'+row.profile,row]));
  // One policy is stored per client. Resolve the implicit route for the
  // profile picker and filters without converting inheritance into a pin.
  function assignment(value,applied=false){
    const match=personalKey(value),row=known.get(match?.[1]);
    const own=usesProfile(row)&&!match?.[2];
    const key=match?match[2]||(own?'CHANNEL-'+row.profile:'SELECTOR'):value;
    const inherited=key==='RULES'||key==='SELECTOR';
    const channel=inherited?(applied?s.channel:main):key;
    const scenario=match?.[1]||(value==='RULES'?'RULES':'NONE');
    return {channel,inherited,scenario,route:match?match[2]||'SELECTOR':value,
      routeLabel:channelLabel(channel),scenarioLabel:match?title(row):value==='RULES'?'Общий сценарий':'Без сценария'}
  }
  function highlight(control,key){
    const option=[...control.options].find(opt=>opt.value===key);
    if(!option)return;
    option.classList.add('is-current');
    if(option.translate===false){
      option.translate=true;
      option.dataset.clientName='';
    }
    option.textContent+=' · Сейчас';
    control.classList.toggle('is-current',control.value===key)
  }
  function fields(match){
    const [,id='',channel='SELECTOR']=match||[];
    const scenario=select([['','Выберите сценарий'],...[...scenarios].map(([key,row])=>[key,title(row)])]);
    const transport=select([['SELECTOR',''],...channels]);
    scenario.className='cp-scenario';transport.className='cp-channel';
    scenario.options[0].disabled=true;
    for(const opt of scenario.options)if(opt.value&&!scenarios.get(opt.value).builtin)opt.translate=false;
    for(const opt of transport.options)if(opt.value.startsWith('CHANNEL-'))opt.translate=false;
    function restore(input,value,message){
      if(![...input.options].some(o=>o.value===value)){
        const missing=new Option(message,value);missing.disabled=true;input.add(missing)
      }
      input.value=value
    }
    restore(scenario,id,'Сценарий недоступен');
    restore(transport,channel,'Канал недоступен');
    const capture=note('При сохранении закрепится текущий основной маршрут. Его последующая смена не затронет этих клиентов.');
    capture.classList.add('full');
    const update=()=>{
      const row=scenarios.get(scenario.value);
      transport.options[0].textContent=inherited(row);
      transport.disabled=!row;
      capture.hidden=!row||usesProfile(row)||transport.value!=='SELECTOR';
      scenario.title=scenario.selectedOptions[0]?.textContent||'';
      transport.title=transport.selectedOptions[0]?.textContent||''
    };
    scenario.onchange=transport.onchange=update;update();
    const root=grid(field('Сценарий клиента',scenario),field('Канал сценария',transport));
    root.classList.add('cp-personal-fields');
    const hint=note('Действуют правила и DNS выбранного сценария. Ручные правила применяются только при явном выборе этого клиента.');
    hint.classList.add('full');root.append(hint,capture);
    function read(){
      if(!scenarios.has(scenario.value))throw Error('Выберите сценарий');
      if(transport.value!=='SELECTOR'&&!channels.has(transport.value))throw Error('Выберите доступный канал');
      return 'SCENARIO:'+scenario.value+(transport.value==='SELECTOR'?'':':'+transport.value)
    }
    return {root,read}
  }
  function editor(route,form){
    const current=personalKey(route.value);
    if(!current&&!routeLabels.has(route.value)){
      const old=route.selectedOptions[0];
      old.textContent=route.value==='SELECTOR'?'Прежнее назначение':'Канал недоступен';
      old.disabled=old.hidden=true
    }
    if(!scenarios.size&&!current)return ()=>route.value;
    if(current)route.selectedOptions[0].remove();
    route.add(new Option('Персональный сценарий','SCENARIO'),1);
    if(current)route.value='SCENARIO';
    const widget=fields(current);
    form.append(widget.root);
    const update=()=>{widget.root.hidden=route.value!=='SCENARIO'};
    route.addEventListener('change',update);update();
    return ()=>route.value==='SCENARIO'?widget.read():route.value
  }
  // The two table controls project one stored policy. Never publish an
  // intermediate client row when switching the channel of a scenario.
  function controls(value,address,save,applied){
    const current=personalKey(value),id=current?.[1],row=scenarios.get(id);
    const selected=assignment(value),live=applied&&assignment(applied,true);
    const scenario=select([['RULES','Общий сценарий']]);
    for(const [key,item] of scenarios){
      if(key!==id&&item.profile&&!item.kind&&'CHANNEL-'+item.profile!==selected.channel)continue;
      if(!current&&['BYPASS','REJECT'].includes(value))continue;
      const option=new Option(item.name,key);
      option.translate=!!item.builtin;
      option.title=title(item);
      scenario.add(option)
    }
    if(current&&!row){
      const missing=new Option(known.get(id)?.name||'Сценарий недоступен',id);
      missing.disabled=missing.hidden=true;scenario.add(missing)
    }
    if(!current&&value!=='RULES'){
      const none=new Option('Без сценария','');
      none.disabled=true;scenario.add(none)
    }
    scenario.value=id??(value==='RULES'?'RULES':'');
    scenario.setAttribute('aria-label','Сценарий клиента '+address);
    scenario.title=scenario.selectedOptions[0].textContent;
    scenario.onchange=()=>{
      const next=scenario.value;
      if(next==='RULES')return save('RULES');
      const pin=current?.[2]||value;
      const keep=!usesProfile(scenarios.get(next))&&channels.has(pin);
      return save('SCENARIO:'+next+(keep?':'+pin:''))
    };
    let route;
    if(current){
      const own=usesProfile(row);
      const key=current[2]||'SELECTOR';
      const choices=[...channels];
      if(row&&(own||key==='SELECTOR'))choices.unshift(['SELECTOR',own?
        channels.get('CHANNEL-'+row.profile)||nodes.get(row.profile)?.label||'Канал профиля':'Основной маршрут']);
      route=select(choices,key);
      if(!choices.some(([v])=>v===key)){
        route.selectedOptions[0].textContent=selected.routeLabel;
        route.selectedOptions[0].disabled=route.selectedOptions[0].hidden=true
      }
      route.onchange=()=>save('SCENARIO:'+id+(route.value==='SELECTOR'?'':':'+route.value))
    }else{
      route=select([['RULES',value==='RULES'?'Основной маршрут':'По правилам сценария']]);
      const fixed=el('optgroup'),pools=el('optgroup');
      fixed.label=window.uiText('Фиксированный маршрут');
      pools.label=window.uiText('Балансировщики');
      for(const entry of choices){
        if(entry[0]==='RULES')continue;
        (isBalancerRoute(entry[0])?pools:fixed).append(asOption(entry))
      }
      if(fixed.children.length)route.append(fixed);
      if(pools.children.length)route.append(pools);
      if(!routeLabels.has(value)){
        const missing=new Option(value==='SELECTOR'?'Прежнее назначение':selected.routeLabel,value);
        missing.disabled=missing.hidden=true;route.add(missing)
      }
      route.value=value;
      route.onchange=()=>save(route.value)
    }
    // An enabled profile can supply its own scenario without a fixed target.
    const group=el('optgroup'),available=new Set([...route.options].map(opt=>opt.value));
    group.label=window.uiText('Профили');
    for(const [channel,item] of profiles){
      if(channel===selected.channel||available.has(channel))continue;
      const option=new Option(title(item),'SCENARIO:'+item.id);
      option.translate=false;group.append(option)
    }
    if(group.children.length){
      const change=route.onchange;
      route.append(group);
      route.onchange=()=>personalKey(route.value)?save(route.value):change()
    }
    route.setAttribute('aria-label','Маршрут клиента '+address);
    for(const opt of route.options)if(opt.value.startsWith('CHANNEL-'))opt.translate=false;
    const followsMain=value==='RULES'||value==='SELECTOR'||(current&&!current[2]&&row&&!usesProfile(row));
    route.title=route.selectedOptions[0].textContent;
    if(followsMain&&main&&main!=='SELECTOR')route.title+=' · '+channelLabel(main);
    if(value==='RULES'){
      const shared=list(s.scenarios).find(sc=>sc.id===(s.planned||s.active));
      if(shared)scenario.title+=' · '+shared.name
    }
    if(live){
      // SELECTOR can represent the main channel or a profile's own
      // channel. Only mark an inherited choice if it still resolves alike.
      if(live.route!=='SELECTOR'&&live.route!=='RULES'||live.channel===selected.channel)
        highlight(route,live.route);
      if(live.channel!==selected.channel)route.title+='\nСейчас · '+live.routeLabel;
      if(live.scenario!=='RULES'||!s.planned||s.planned===s.active)
        highlight(scenario,live.scenario==='NONE'?'':live.scenario)
    }
    return {route,scenario}
  }
  return {editor,label,summary,controls,assignment,choices}
}
window.clientPolicyLabel=(s,key)=>personalKey(key)?personalRoutes(s).label(key):clientChoices(s).find(([k])=>k===key)?.[1]||key;
const modes=[['parallel','Параллельно'],['serial','Последовательно']];
function validateSerialGroup(group){
  const addresses=list(group.addresses);
  if(!group.enabled||group.mode!=='serial'||addresses.length<2)return;
  if(group.route!=='DIRECT')throw Error('Для последовательного опроса нескольких DNS выберите прямой маршрут (DIRECT)');
  if(addresses.some(a=>/^tls:\/\//i.test(a)))throw Error('Для DoT выберите параллельный режим или отдельную DNS-группу');
  if(addresses.some(a=>/^(system$|system:|rcode:|quic:)|#h3(?:=true)?$/i.test(a)))throw Error('Для последовательного опроса укажите адреса UDP, TCP или DoH.');
}
const fakeModes=[['inherit','Наследовать'],['true','FakeIP'],['false','RealIP']];
const baseRow=(kind)=>({id:uid(),name:'',enabled:true,...({
  routes:{target:'SELECTOR',network:'',metric:100,export:false},
  clients:{address:'',list:'',route:'RULES'},
  rules:{target:'SELECTOR',condition:{kind:'DOMAIN-SUFFIX',value:''}},
  groups:{route:'DIRECT',addresses:[],mode:'parallel',fake_ip:null,zones:[]},
  hosts:{addresses:[]},zones:{}
})[kind]});
const ruleTypes=[
  ['DOMAIN','Домен целиком'],['DOMAIN-SUFFIX','Домен с поддоменами'],['DOMAIN-KEYWORD','Часть домена'],['DOMAIN-REGEX','Регулярное выражение'],
  ['DOMAIN-WILDCARD','Маска домена'],['IP-SUFFIX','Суффикс IP назначения'],['SRC-IP-SUFFIX','Суффикс IP источника'],
  ['DSCP','Метка DSCP'],['IN-PORT','Входящий порт'],['IN-NAME','Имя входа'],['IN-USER','Пользователь входа'],['IN-TYPE','Тип входа'],
  ['REMATCH-NAME','Имя повторного сопоставления'],['UID','UID процесса'],['PROCESS-NAME','Имя процесса'],['PROCESS-PATH','Путь процесса'],
  ['PROCESS-NAME-REGEX','Имя процесса · RegExp'],['PROCESS-PATH-REGEX','Путь процесса · RegExp'],
  ['PROCESS-NAME-WILDCARD','Маска имени процесса'],['PROCESS-PATH-WILDCARD','Маска пути процесса'],
  ['RULE-SET','Набор правил'],['IP-CIDR','Сеть назначения IPv4 или IPv6'],['IP-CIDR6','Сеть назначения IPv6 · IP-CIDR6'],['SRC-IP-CIDR','Сеть источника IPv4'],
  ['NETWORK','Транспорт'],['DST-PORT','Порт назначения'],['SRC-PORT','Порт источника'],['PROTOCOL','Протокол'],
  ['GEOIP','GeoIP назначения'],['SRC-GEOIP','GeoIP источника'],['GEOSITE','GeoSite'],['AND','И · все условия'],['OR','ИЛИ · любое'],['NOT','НЕ · исключить']
];
const logical=k=>['AND','OR','NOT'].includes(k);
const shortCondition=c=>logical(c.kind)?c.kind+' ('+list(c.children).map(shortCondition).join(', ')+')':c.kind+' '+(c.value||'')+(c.no_resolve?' · без DNS':'');
// The same tree is owned by the service and scenario editors. The compact
// views are projections only. Opening, expanding and closing never rewrite it.
const conditionLists=new Set(['DOMAIN-WILDCARD','IP-SUFFIX','SRC-IP-SUFFIX','DOMAIN','DOMAIN-SUFFIX','DOMAIN-KEYWORD','IP-CIDR','IP-CIDR6','SRC-IP-CIDR','GEOSITE','GEOIP','SRC-GEOIP']);
const conditionDNS=new Set(['IP-SUFFIX','IP-CIDR','IP-CIDR6','GEOIP','RULE-SET']);
const hints={'DOMAIN-WILDCARD':'*.example.org','IP-SUFFIX':'192.0.2.1/8','SRC-IP-SUFFIX':'192.0.2.1/8',DSCP:'0/8-12/46','IN-TYPE':'HTTP/SOCKS5','IN-PORT':'7890',UID:'1000-1005','IP-CIDR':'192.0.2.0/24','IP-CIDR6':'2001:db8::/32','SRC-IP-CIDR':'10.0.0.35/32','SRC-PORT':'1024-65535','DST-PORT':'80, 443, 8000-8100',GEOSITE:'youtube',GEOIP:'ru','SRC-GEOIP':'ru','DOMAIN-REGEX':'^cdn[0-9]+[.]example[.]org$'};
function uniformList(c){
  const first=c.children?.[0];
  return c.kind==='OR'&&conditionLists.has(first?.kind)&&c.children.every(child=>
    child.kind===first.kind&&!child.children?.length&&typeof child.value==='string'&&
    !!child.no_resolve===!!first.no_resolve);
}
function conditionEditor(c,providers=[],level=0){
  const expanded=new WeakSet(),lists=new WeakSet();
  const labels={'RULE-SET':'Набор GeoSite / GeoIP','GEOSITE':'Категория GeoSite.dat','GEOIP':'Категория GeoIP.dat',
    'SRC-GEOIP':'Источник · GeoIP.dat','SRC-IP-CIDR':'Сеть источника','IP-CIDR':'Сеть назначения','IP-CIDR6':'IPv6 назначения',
    'AND':'Все условия (И)','OR':'Любое условие (ИЛИ)','NOT':'Исключение (НЕ)'};
  const fixed={NETWORK:[['tcp','TCP'],['udp','UDP']],PROTOCOL:[['bittorrent','BitTorrent']]};
  const blank=()=>({kind:'DOMAIN-SUFFIX',value:''});
  const address=x=>conditionLists.has(x.kind)||['DOMAIN-REGEX','RULE-SET'].includes(x.kind)||uniformList(x);
  const height=x=>logical(x.kind)?1+Math.max(0,...x.children.map(height)):0;
  const entries=list(providers).map(v=>Array.isArray(v)?v:[v,v]);
  const captions=new Map();
  for(const [,title] of entries)captions.set(title,(captions.get(title)||0)+1);
  function providerPicker(id){
    const choices=select([['','Выберите набор']]);
    const sections=new Map();
    for(const [key,title] of entries){
      const section=/^(GeoSite|GeoIP) · /.exec(title)?.[1]||'Другие наборы';
      if(!sections.has(section)){
        const group=el('optgroup');group.label=section;choices.append(group);sections.set(section,group)
      }
      const option=new Option(captions.get(title)>1?title+' · '+key:title,key);
      option.title=key;sections.get(section).append(option)
    }
    if(id&&!entries.some(([key])=>key===id))choices.add(new Option(id+' · недоступно',id));
    choices.value=id;choices.title=id;
    return choices
  }
  function qualified(node){
    if(node.kind!=='AND')return false;
    const rest=node.children.filter(x=>!address(x));
    return rest.length+1===node.children.length&&new Set(rest.map(x=>x.kind)).size===rest.length&&
      rest.every(x=>!x.no_resolve&&(x.kind==='DST-PORT'||(x.kind==='NETWORK'&&['tcp','udp'].includes(x.value))))
  }
  function portInput(initial,change){
    const ports=input((initial||'').replaceAll('/',', '),'Все порты');
    ports.className='condition-ports';ports.title=hints['DST-PORT'];
    ports.oninput=ports.onchange=()=>{
      const value=ports.value.replace(/\s*-\s*/g,'-').split(/[/,;\s]+/).filter(Boolean).join('/');
      const valid=!value||value.split('/').every(part=>{
        const m=/^(\d{1,5})(?:-(\d{1,5}))?$/.exec(part);
        return m&&+m[1]>0&&+m[1]<=+(m[2]??m[1])&&+(m[2]??m[1])<=65535
      });
      ports.setCustomValidity(valid?'':'Укажите порты от 1 до 65535. Диапазон задаётся через дефис.');
      change(value)
    };
    return ports
  }
  function draw(node,depth){
    if(depth>12||!node||typeof node.kind!=='string')throw new Error('Проверьте вложенные условия');
    const box=stack();box.classList.add('condition-ui');
    const update=next=>{
      delete node.children;delete node.no_resolve;delete node.value;
      Object.assign(node,next)
    };
    function repaint(selector){
      paint();
      if(selector)box.querySelector(selector)?.focus();
      box.dispatchEvent(new Event('input',{bubbles:true}))
    }
    function wrap(kind,child){
      update({kind,children:kind==='NOT'?[copy(node)]:[copy(node),child||blank()]});
      expanded.add(node);lists.delete(node);repaint('.condition-child:last-child .condition-kind')
    }
    function group(){
      const isNot=node.kind==='NOT';
      const header=line(),children=stack(),actions=line();
      header.classList.add('condition-header');children.classList.add('condition-children');actions.classList.add('condition-actions');
      box.classList.add('condition-group');box.append(header,children,actions);
      if(isNot){
        header.append(el('strong','',labels.NOT),button('Снять исключение',()=>{update(node.children[0]);expanded.delete(node);repaint('.condition-kind')}))
      }else{
        const type=select([['AND',labels.AND],['OR',labels.OR]],node.kind);
        type.className='condition-kind';type.setAttribute('aria-label','Условия группы');
        type.onchange=()=>{node.kind=type.value;expanded.add(node);repaint('.condition-kind')};
        header.append(type,note(node.kind==='AND'?'Должны совпасть все условия.':'Достаточно одного совпадения.'));
        const add=child=>{
          expanded.add(node);node.children.push(child);repaint('.condition-child:last-child .condition-kind')
        };
        actions.append(button('Добавить условие',()=>add(blank()),node.children.length>=127));
        if(depth<11)actions.append(button('Добавить группу',()=>{
          const child={kind:node.kind==='AND'?'OR':'AND',children:[blank(),blank()]};expanded.add(child);add(child)
        },node.children.length>=127));
        if(depth+height(node)<12)actions.append(button('Исключить группу',()=>wrap('NOT')));
        const collapse=button('Списком',()=>{expanded.delete(node);repaint('.condition-value')});
        collapse.dataset.viewOnly='1';
        header.append(collapse);
        const refresh=()=>{
          const bulk=uniformList(node);
          collapse.hidden=!bulk&&!qualified(node);
          collapse.textContent=bulk?'Списком':'В одну строку'
        };
        children.onchange=children.oninput=refresh;refresh()
      }
      node.children.forEach((v,i)=>{
        const child=draw(v,depth+1);
        child.classList.add('condition-branch');
        if(isNot){children.append(child);return}
        const remove=button('×',()=>{
          node.children.splice(i,1);
          if(node.children.length===1){update(node.children[0]);expanded.delete(node)}
          repaint('.condition-kind')
        });
        remove.className='condition-remove';remove.title='Удалить условие';
        remove.setAttribute('aria-label',remove.title+' '+(i+1));
        children.append(define('div','condition-child',child,remove))
      })
    }
    function paint(){
      box.replaceChildren();box.classList.remove('condition-group');
      if(logical(node.kind)&&(expanded.has(node)||!(uniformList(node)||qualified(node))))return group();
      // Keep every original filter in position. Only user edits modify the copy.
      const parts=copy(node.kind==='AND'?node.children:[node]);
      const index=node.kind==='AND'?parts.findIndex(address):0;
      const base=parts[index],bulk=uniformList(base)||lists.has(node);
      const values=uniformList(base)?base.children:[base];
      const first=values[0],k=first.kind;
      const canFilter=address(base)&&depth+(bulk?2:1)<=12;
      const canList=conditionLists.has(k)&&depth+(parts.length>1?2:1)<=12;
      const canGroup=k!=='PROTOCOL'&&depth+height(node)<12;
      const fields=el('div','condition-fields'),actions=line(),help=line();
      actions.classList.add('condition-actions');help.classList.add('condition-help');
      box.append(fields);
      const commit=()=>{
        parts[index]=values.length===1?values[0]:{kind:'OR',children:values};
        const active=parts.filter((p,i)=>i===index||p.value);
        update(active.length===1?active[0]:{kind:'AND',children:active})
      };
      const detail=button('Подробно',()=>{lists.delete(node);expanded.add(node);repaint('.condition-kind')});
      detail.dataset.viewOnly='1';
      const filter=(kind,value)=>{
        const part=parts.find(x=>x.kind===kind);
        if(part)part.value=value;else if(value)parts.push({kind,value});
        commit();detail.hidden=!bulk&&node.kind!=='AND'
      };
      const types=ruleTypes.filter(([kind])=>{
        if(logical(kind))return canGroup;
        if(kind==='PROTOCOL'&&depth)return false;
        if(bulk&&!conditionLists.has(kind))return false;
        return parts.length===1||address({kind})
      }).map(([kind,label])=>[kind,labels[kind]||label]);
      const type=select(types,k);type.className='condition-kind';type.title=new Map(ruleTypes).get(k)||k;
      type.onchange=()=>{
        const kind=type.value;
        if(logical(kind))return wrap(kind);
        for(const entry of values){
          entry.kind=kind;
          if(fixed[kind]||fixed[k]||k==='RULE-SET'||kind==='RULE-SET')entry.value=fixed[kind]?.[0][0]||'';
          if(!conditionDNS.has(kind))delete entry.no_resolve
        }
        commit();repaint('.condition-value')
      };
      fields.append(field('Условие',type));
      if(k==='UID'||k.startsWith('PROCESS-'))help.append(note('Mihomo определяет процессы внутри контейнера. Приложения на устройствах локальной сети ему недоступны.'));
      const placeholder=hints[k]||'example.org';
      const lines=value=>value.split(/\r?\n/).map(x=>x.trim()).filter(Boolean);
      function fromLines(items){
        const next=(items.length?items:['']).map((value,i)=>({...(values[i]||values[0]),value}));
        values.splice(0,values.length,...next);commit()
      }
      if(bulk){
        const text=area(values.map(item=>item.value).join('\n'),Math.min(9,Math.max(3,values.length)));
        text.className='condition-value condition-list';text.spellcheck=false;text.placeholder=placeholder;
        const counter=el('span','condition-count');
        const count=()=>{counter.textContent=String(values.filter(v=>v.value).length)};
        text.oninput=text.onchange=()=>{fromLines(lines(text.value));count()};
        count();
        const caption=field('Любое из значений · по одному в строке',text);
        caption.firstChild.append(counter);box.append(caption);
        actions.append(button('Добавить строку',()=>{
          if(text.value&&!text.value.endsWith('\n'))text.value+='\n';
          text.focus();text.setSelectionRange(text.value.length,text.value.length);text.scrollTop=text.scrollHeight
        }))
      }else{
        const set=value=>{first.value=value;commit()};
        let value;
        if(k==='SRC-PORT'||k==='DST-PORT')value=portInput(first.value,set);
        else{
          value=k==='RULE-SET'?providerPicker(first.value||''):fixed[k]?select(fixed[k],first.value):input(first.value||'',placeholder);
          value.oninput=value.onchange=()=>{set(value.value.trim());if(k==='RULE-SET')value.title=value.value}
        }
        value.classList.add('condition-value');value.spellcheck=false;
        fields.append(field('Значение',value));
        if(canList){
          const showList=()=>{lists.add(node);repaint('.condition-list')};
          const asList=button('Списком',showList);asList.dataset.viewOnly='1';actions.append(asList);
          value.onpaste=e=>{
            const text=e.clipboardData?.getData('text/plain');
            if(!text||!text.includes('\n'))return;
            e.preventDefault();
            fromLines(lines(value.value.slice(0,value.selectionStart)+text+value.value.slice(value.selectionEnd)));
            showList()
          }
        }
      }
      if(canFilter){
        fields.classList.add('condition-qualified');
        const transport=select([['','Любой'],...fixed.NETWORK],parts.find(x=>x.kind==='NETWORK')?.value||'');
        transport.className='condition-protocol';transport.onchange=()=>filter('NETWORK',transport.value);
        const ports=portInput(parts.find(x=>x.kind==='DST-PORT')?.value,v=>filter('DST-PORT',v));
        fields.append(field('Протокол',transport),field('Порты',ports))
      }
      if(conditionDNS.has(k)||first.no_resolve){
        const check=input('','','checkbox');check.checked=!!first.no_resolve;
        check.onchange=()=>{values.forEach(v=>{v.no_resolve=check.checked});commit()};
        const control=define('label','condition-dns',check,el('span','','Без DNS'));
        control.title='Не выполнять DNS-запрос';fields.append(control)
      }
      if(['GEOSITE','GEOIP','SRC-GEOIP'].includes(k))help.append(note(k==='GEOSITE'?'Источник GeoDAT · GeoSite.dat':'Источник GeoDAT · GeoIP.dat'));
      detail.hidden=!bulk&&node.kind!=='AND';
      if(canFilter||bulk||node.kind==='AND')actions.append(detail);
      if(canGroup){
        if(depth===level)actions.append(button('Добавить условие',()=>wrap('AND')),button('Добавить группу',()=>wrap('OR')));
        actions.append(button('Исключить',()=>wrap('NOT')))
      }
      if(help.childElementCount)box.append(help);
      if(actions.querySelector('button:not([hidden])')||canFilter)box.append(actions)
    }
    paint();return box
  }
  return draw(c,level)
}
// Search individual leaves, including exclusions. This is not a packet match.
function conditionMatches(c,query){
  if(typeof query!=='string')return false;
  const q=query.trim().toLowerCase();
  if(!q||q.length>254)return false;
  const v6=q.includes(':'),bits=v6?128:32;
  function address(raw){
    if(!v6){
      if(!/^(?:0|[1-9]\d{0,2})(?:\.(?:0|[1-9]\d{0,2})){3}$/.test(raw))return null;
      const bytes=raw.split('.').map(Number);
      return bytes.some(n=>n>255)?null:BigInt(bytes.reduce((n,b)=>n*256+b,0))
    }
    if(!raw.includes(':')||raw.length>45||!/^[a-f\d:.]+$/i.test(raw))return null;
    // The browser validates and canonicalizes IPv6, including embedded IPv4.
    let host;
    try{host=new URL('http://['+raw+']/').hostname.slice(1,-1)}catch{return null}
    const [left,right=[]]=host.split('::').map(part=>part?part.split(':'):[]);
    const words=left.concat(Array(8-left.length-right.length).fill('0'),right);
    return BigInt('0x'+words.map(word=>word.padStart(4,'0')).join(''))
  }
  function domain(raw){
    if(!raw||raw.length>254||!/^[a-z\d.\-\u0080-\uffff]+$/i.test(raw))return '';
    let host=raw.toLowerCase();
    if(/[^\x00-\x7f]|xn--/.test(host)){
      try{host=new URL('http://'+host+'/').hostname}catch{return ''}
    }
    host=host.replace(/\.$/,'');
    if(host.length>253||/^[\d.]+$/.test(host))return '';
    return host.split('.').every(s=>/^[a-z\d](?:[a-z\d-]{0,61}[a-z\d])?$/.test(s))?host:''
  }
  const ip=address(q),name=ip===null?domain(q):'';
  if(ip===null&&!name)return false;
  function visit(node){
    if(!node)return false;
    const k=node.kind;
    if(logical(k))return Array.isArray(node.children)&&node.children.some(visit);
    if(typeof node.value!=='string')return false;
    const value=node.value.trim().toLowerCase();
    if(!value)return false;
    if(ip!==null){
      if(k!=='IP-CIDR'&&k!=='SRC-IP-CIDR'&&!(v6&&k==='IP-CIDR6'))return false;
      const [raw,prefix=String(bits),...extra]=value.split('/');
      if(extra.length||!/^(?:0|[1-9]\d{0,2})$/.test(prefix)||Number(prefix)>bits)return false;
      const network=address(raw),shift=BigInt(bits-Number(prefix));
      return network!==null&&(network>>shift)===(ip>>shift)
    }
    if(k==='DOMAIN-KEYWORD'||k==='KEYWORD')return name.includes(value)||q.includes(value);
    if(k==='DOMAIN')return name===domain(value);
    if(k!=='DOMAIN-SUFFIX'&&k!=='DOMAIN-SUFFIX-ONLY')return false;
    const suffix=domain(value);
    return !!suffix&&((k==='DOMAIN-SUFFIX'&&name===suffix)||name.endsWith('.'+suffix))
  }
  return visit(c)
}
window.conditionUI={conditionEditor,ruleTypes,modal,field,grid,select,conditionMatches,uid};
window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
  'Общие':'Shared','Добавить локальную группу':'Add local group','Только чтение':'Read only',
  'Поиск по локальным группам':'Search local groups','Поиск по локальным группам DNS':'Search local DNS groups',
  'Серверы DNS самого роутера. Для локальных зон панель обращается к RouterOS.':'Router DNS servers. Local zones are resolved by RouterOS.',
  'При совпадении зон группа выше DNS RouterOS имеет приоритет. Группы без доменов не заменяют локальные зоны.':'A group above RouterOS DNS takes priority for matching zones. Groups without domains do not override local zones.',
  'Сеть назначения IPv4 или IPv6':'IPv4 or IPv6 destination network','Сеть источника IPv4 или IPv6':'IPv4 or IPv6 source network',
  'Любое из значений · по одному в строке':'Match any value · one per line','Подробно':'Details',
  'Сеть назначения':'Destination network','IPv6 назначения':'Destination IPv6','Сеть источника':'Source network',
  'Набор GeoSite / GeoIP':'GeoSite / GeoIP set','Категория GeoSite.dat':'GeoSite.dat category',
  'Категория GeoIP.dat':'GeoIP.dat category','Источник · GeoIP.dat':'Source · GeoIP.dat',
  'Все условия (И)':'Match all (AND)','Любое условие (ИЛИ)':'Match any (OR)','Исключение (НЕ)':'Exclude (NOT)',
  'Другие наборы':'Other rule sets','Условия группы':'Group logic','Снять исключение':'Remove exclusion',
  'Должны совпасть все условия.':'All conditions must match.','Достаточно одного совпадения.':'One match is enough.',
  'Добавить условие':'Add condition','Добавить группу':'Add group','Исключить группу':'Exclude group',
  'В одну строку':'Compact view','Списком':'As list','Добавить строку':'Add line','Исключить':'Exclude',
  'Без DNS':'No DNS','Порты':'Ports','Все порты':'All ports','Любой':'Any',
  'Источник GeoDAT · GeoSite.dat':'GeoDAT source · GeoSite.dat','Источник GeoDAT · GeoIP.dat':'GeoDAT source · GeoIP.dat'
}));

// Compare half-open intervals so /0 and the end of IPv4 work without
// signed bitwise arithmetic. An address inside a CIDR is a valid query.
function routeRange(raw){
  const match=/^(\d{1,3}(?:\.\d{1,3}){3})(?:\/(\d{1,2}))?$/.exec(raw);
  if(!match)return null;
  const bytes=match[1].split('.').map(Number),bits=Number(match[2]??32);
  if(bits>32||bytes.some(x=>x>255))return null;
  const width=2**(32-bits),lo=Math.floor(bytes.reduce((n,x)=>n*256+x,0)/width)*width;
  return [lo,lo+width]
}
function overlapsRoute(range,value){
  const other=routeRange(value);
  return !!other&&other[0]<range[1]&&range[0]<other[1]
}
const networkStyle=document.createElement('style');
networkStyle.textContent=`
#network-observed-routes-table .stack{gap:4px}
@media(min-width:521px){
  #network-observed-routes-table :is(td,th){padding:10px}
  #network-observed-routes-table :is(th,td:nth-child(4),td:nth-child(5)){white-space:nowrap}
  #network-observed-routes-table td:nth-child(3){min-width:124px}
}
#scenario-dns .dns-scope-group{gap:6px;border-top:1px solid var(--line);padding-top:12px;overflow-wrap:anywhere}
.dns-table-panel{container-type:inline-size}
.dns-table-panel>summary{cursor:pointer;font-size:16px;font-weight:650}
.dns-table-panel>.stack{margin-top:16px}
.dns-servers-table{width:100%;table-layout:auto;font-size:13px;font-variant-numeric:tabular-nums}
.dns-servers-table :is(td,th){padding:9px 7px;min-width:0;vertical-align:middle;line-height:1.5;overflow-wrap:anywhere}
.dns-servers-table th{white-space:nowrap}
.dns-servers-table :is(td,th):first-child{min-width:0;text-align:center}
.dns-servers-table :where(tbody+tbody tr:first-child) td{border-top:1px solid var(--line)}
.dns-servers-table td:nth-child(3){width:23%}
.dns-servers-table td:is(:nth-child(2),:nth-child(4),:nth-child(5)){max-width:185px}
.dns-servers-table td:nth-child(6){max-width:120px}
.dns-servers-table .dns-order{display:flex;align-items:center;justify-content:center;gap:4px}
.dns-servers-table .dns-order button{min-width:28px;padding:3px}
.dns-servers-table button{white-space:nowrap;font-size:13px;padding:6px 8px;min-width:0}
.dns-servers-table button.link{padding:0;border:0;background:none;min-height:0;white-space:normal;text-align:left;overflow-wrap:anywhere;line-height:1.5}
.dns-servers-table .dns-addresses{margin:0;padding:0;list-style:none}
.dns-servers-table .dns-addresses>li+li{margin-top:4px}
.dns-servers-table .hint:empty,.dns-servers-table tbody:empty{display:none}
@container (max-width:820px){
  .dns-servers-table,.dns-servers-table :is(tbody,tr){display:block;width:100%}
  .dns-servers-table thead{display:none}
  .dns-servers-table tr{padding:8px 0;border-top:1px solid var(--line)}
  .dns-servers-table tbody tr td:nth-child(n){display:grid;grid-template-columns:30% minmax(0,1fr);align-items:center;gap:10px;width:auto;max-width:none;min-width:0;padding:4px 0;border:0;text-align:left;justify-items:start}
  .dns-servers-table td::before{content:attr(data-label);font-size:12px;color:var(--muted)}
  .dns-servers-table td>*{max-width:100%;min-width:0}
}
.dns-workspace{container-type:inline-size;padding-block:0;min-width:0}
.dns-toolbar{display:flex;align-items:center;gap:8px;flex-wrap:wrap;padding:14px 0}
.dns-toolbar button{min-width:0;font-size:13px;padding:7px 11px;gap:8px}
.dns-toolbar svg{width:17px;height:17px;flex:none;color:#a6c5ff}
.dns-toolbar .dns-check{margin-inline-start:auto}
.dns-tool-count{display:inline-grid;place-items:center;min-width:21px;padding-inline:5px;height:20px;border-radius:6px;color:#c5dafa;background:#132035;font-variant-numeric:tabular-nums}
.dns-workspace>details{border-top:1px solid var(--line);min-width:0}
.dns-workspace>details>summary{display:flex;align-items:center;font-size:16px;font-weight:650;gap:11px;list-style:none;padding:15px 2px;cursor:pointer}
.dns-workspace>details>summary::-webkit-details-marker{display:none}
.dns-workspace>details>summary::before{content:"";width:7px;height:7px;margin:0 3px;border:solid #a6c5ff;border-width:0 2px 2px 0;transform:rotate(-45deg)}
.dns-workspace>details[open]>summary::before{transform:translateY(-2px) rotate(45deg)}
.dns-workspace>details>summary:hover{color:#a6c5ff}
.dns-workspace>details>summary:focus-visible{outline:2px solid var(--blue);outline-offset:-2px;border-radius:6px}
.dns-workspace>details>.stack{margin:0;padding:0 0 16px}
.dns-workspace .hint:empty,.dns-tool-dialog .hint:empty{display:none}
.dns-tool-dialog{--dialog-width:1040px;--dialog-padding:18px}
.dns-tool-dialog .dns-heading{position:sticky;top:0;z-index:2;background:var(--surface);padding:10px 0;gap:10px;border-bottom:1px solid var(--line);flex-wrap:nowrap}
.dns-tool-dialog>.dialog-card{padding-top:6px}
.dns-tool-dialog .dns-heading button{flex:none;padding:4px 10px;min-height:32px}
.dns-tool-dialog .dns-heading h2{overflow-wrap:anywhere}
.dns-tool-dialog .dns-window-content>.flex:first-child{justify-content:flex-start}
.dns-tool-dialog .dns-window-content>.spread:has(>input[hidden]){display:none}
.dns-tool-dialog .table{min-width:0}
.dns-tool-dialog :is(.table,.form-field){max-width:100%}
.dns-tool-dialog .hint{overflow-wrap:anywhere}
.dns-tool-dialog .dns-error{color:#ffa197;overflow-wrap:anywhere}
@container (max-width:665px){
  .dns-toolbar{display:grid;grid-template-columns:repeat(2,minmax(0,1fr))}
  .dns-toolbar .dns-check{margin:0;grid-column:1/-1}
  .dns-toolbar>small{grid-column:1/-1}
}
@container (max-width:470px){
  .dns-toolbar{grid-template-columns:minmax(0,1fr)}
  .dns-toolbar button{justify-content:flex-start}
  .dns-toolbar .dns-tool-count{margin-left:auto}
}
@media(max-width:620px){
  .dns-tool-dialog{--dialog-padding:12px}
  .dns-tool-dialog .flex{justify-content:flex-start}
  .dns-tool-dialog .dns-zone-tools button{white-space:normal}
}
.dns-zone-tools button{white-space:nowrap}
.cp-personal-fields[hidden]{display:none}
.cp-personal-fields select{width:100%;min-width:0;text-overflow:ellipsis}
#network-effective-routes td:last-child{white-space:nowrap}
`;
document.head.append(networkStyle);
const domainPages={};
let routerRead;
const dnsClients={'':'*','wizard-':'*'};
// A missing membership list is the pre-participant shared policy.
const ruleMembers=row=>row.members===undefined?['*']:list(row.members);
function participants(s){
  const options=new Map([['*','Общее']]);
  for(const client of list(s.network?.clients)){
    const match=personalKey(client.route);
    if(!match)continue;
    const label=[client.address,client.name&&client.name!==client.address&&client.name,client.enabled===false&&'Отключено'].filter(Boolean).join(' · ');
    options.set(client.id,label);
  }
  return options;
}
function memberPicker(s,row){
  const choices=participants(s),picked=new Set(ruleMembers(row));
  const root=el('div','rule-members'),hint=el('small','hint');
  const search=input('','Имя или адрес'),tags=el('div','rm-values');
  const toggle=el('button','rm-toggle');toggle.type='button';toggle.tabIndex=-1;
  toggle.onclick=()=>{const show=listbox.hidden;search.focus();show?open():close()};
  toggle.setAttribute('aria-label','Показать участников');
  const label=el('label','hint','Участники'),listbox=el('div','rm-list');
  const id='participants-'+uid();
  label.htmlFor=search.id=id;listbox.id=id+'-list';hint.id=id+'-hint';
  listbox.hidden=true;
  listbox.setAttribute('role','listbox');listbox.setAttribute('aria-label','Участники');
  listbox.setAttribute('aria-multiselectable','true');
  search.setAttribute('role','combobox');search.setAttribute('aria-autocomplete','list');
  search.setAttribute('aria-controls',listbox.id);search.setAttribute('aria-describedby',hint.id);
  search.setAttribute('aria-expanded','false');
  const control=define('div','rm-control',tags,toggle);
  root.append(label,define('div','rm-wrap',control,listbox),hint);
  let matches=[],at=-1;
  function close(){
    listbox.hidden=true;listbox.replaceChildren();search.value='';
    search.setAttribute('aria-expanded','false');search.removeAttribute('aria-activedescendant');
  }
  function focusOption(index){
    listbox.children[at]?.classList.remove('rm-current');
    at=matches.length?(index+matches.length)%matches.length:-1;
    const option=listbox.children[at];
    if(!option){search.removeAttribute('aria-activedescendant');return}
    option.classList.add('rm-current');search.setAttribute('aria-activedescendant',option.id);
    option.scrollIntoView({block:'nearest'});
  }
  function choose(key){
    picked.has(key)?picked.delete(key):picked.add(key);
    search.value='';render();search.focus();
    if(!listbox.hidden)open([...choices.keys()].indexOf(key));
  }
  function open(index=0){
    const query=search.value.toLowerCase().trim().split(/\s+/);
    matches=[...choices].filter(([key,name])=>query.every(q=>name.toLowerCase().includes(q)||
      key==='*'&&'shared'.includes(q)));
    listbox.replaceChildren();
    const rows=document.createDocumentFragment();
    for(const [i,[key,name]] of matches.entries()){
      const option=el('div','rm-option',name);
      option.id=id+'-'+i;option.setAttribute('role','option');
      option.setAttribute('aria-selected',String(picked.has(key)));
      if(key!=='*')option.translate=false;
      option.onclick=()=>choose(key);
      rows.append(option);
    }
    if(!matches.length)rows.append(el('div','hint','Нет подходящих участников'));
    listbox.append(rows);listbox.hidden=false;
    search.setAttribute('aria-expanded','true');focusOption(index);
  }
  function render(){
    for(const token of tags.querySelectorAll('.rm-chip'))token.remove();
    const tokens=document.createDocumentFragment();
    for(const key of picked){
      const name=choices.get(key)||'Клиент недоступен';
      const remove=button('×',()=>choose(key));
      remove.dataset.member=key;remove.title='Убрать · '+name;remove.setAttribute('aria-label',remove.title);
      const text=el('span','',name);
      if(key!=='*')text.translate=false;
      tokens.append(define('span','rm-chip',text,remove));
    }
    tags.prepend(tokens);
    hint.classList.toggle('negative',!picked.size);
    search.setAttribute('aria-invalid',String(!picked.size));
    hint.textContent=!picked.size?'Выберите хотя бы одного участника.':picked.size>1?
      'Изменения этого правила действуют для всех выбранных участников.':
      picked.has('*')?'Общее правило действует для клиентов с общим сценарием.':
      'Правило проверяется перед правилами персонального сценария.';
    root.dispatchEvent(new Event('memberschange'));
  }
  tags.append(search);
  tags.onclick=e=>{if(!e.target.closest('button')){search.focus();open()}};
  label.onclick=()=>{search.focus();open()};
  toggle.onmousedown=e=>e.preventDefault();
  listbox.onmousedown=e=>e.preventDefault();
  root.onfocusout=e=>{if(!root.contains(e.relatedTarget))close()};
  search.oninput=()=>open();
  search.onkeydown=e=>{
    if(e.isComposing)return;
    if(e.key==='Escape'&&!listbox.hidden){e.preventDefault();e.stopPropagation();close()}
    else if(e.key==='ArrowDown'||e.key==='ArrowUp'){
      e.preventDefault();const step=e.key==='ArrowDown'?1:-1;
      if(listbox.hidden)open(step===1?0:-1);else focusOption(at+step);
    }else if(e.key==='Enter'){
      e.preventDefault();
      if(listbox.hidden)open();else if(matches[at])choose(matches[at][0]);
    }else if(e.key==='Backspace'&&!search.value&&picked.size&&!e.repeat){
      e.preventDefault();choose([...picked].at(-1));
    }else if(e.key==='Tab')close();
  };
  render();
  return {root,common:()=>picked.has('*'),personal:()=>picked.size>Number(picked.has('*')),read(){
    if(!picked.size)throw Error('Выберите хотя бы одного участника правила');
    if([...picked].some(id=>!choices.has(id)))throw Error('Проверьте участников правила');
    return picked.size===1&&picked.has('*')?{}:{members:[...picked]};
  }};
}
// A client assignment is the only scenario selector on Rules and DNS.
// Resolve by ID, including the planned shared scenario, even for equal names.
function clientScope(s,member){
  const row=member==='*'?null:list(s.network?.clients).find(c=>c.id===member);
  const assigned=personalKey(row?.route)?.[1];
  const key=assigned||s.planned||s.active;
  const item=list(s.scenarios).find(i=>i.id===key);
  return {client:assigned?member:'*',key,item}
}
function showScenario(out,s,{client,key,item}){
  const title=item?[item.subscription,item.name||key].filter(Boolean).join(' · '):'Сценарий недоступен';
  const label=el('span','',title);
  if(item)label.translate=false;
  out.dataset.scenario=key||'';
  out.title=title;
  out.replaceChildren(label);
  if(client==='*'&&item)out.append(' · ',el('span','',key===s.active?'Действует':'Черновик'))
}
window.ruleMembers={list:ruleMembers,choices:participants,scope:clientScope,showScenario};
function createContext(s,prefix='',serviceOnly=false,sceneOnly=false,scope=null){
  const net=s.network,targets=list(net.targets).map(x=>[x.value,targetLabel(x.value,x.label)]);
  const ip=s.veth?.ip||'—',gateway=s.veth?.gateway||'—';
  const help={...generalHelp,zones:'Включённые зоны используют реальные IP. Правки сохраняются в черновике панели, записи роутера не меняются. · DNS RouterOS · '+gateway};
  const clientRange=()=>note('Указывайте адреса LAN вне служебной подсети VETH · '+(s.veth?.network||'—'));
  const personal=personalRoutes(s,check);
  const connected=!!s.router_configured,clientOptions=personal.choices;
  const serviceTargets=[...targets.filter(([v])=>v!=='PASS'),['PASS','Продолжить проверку (PASS)']];
  if(scope?.id){
    const option=serviceTargets.find(([v])=>v==='SELECTOR');
    if(option)option[1]='Маршрут клиента';
  }
  const options=kind=>kind==='rules'?serviceTargets:kind==='clients'?clientOptions:
    kind==='groups'?targets.filter(([v])=>v!=='REJECT'):targets;
  const label=(v,kind)=>kind==='clients'&&personalKey(v)?personal.label(v):
    (kind==='clients'?clientOptions:targets).find(([k])=>k===v)?.[1]||targetLabel(v);
  // Only the scenario name identifies an editor. The following channel
  // belongs to the client assignment and may point to a different profile.
  function policyCell(value){
    const match=personalKey(value);
    if(!match)return label(value,'clients');
    const [name,channel]=personal.summary(value);
    return define('span','',window.editorLinks?.scenario(match[1],name)??name,' · ',channel)
  }
  function clientHint(route){
    const hint=note('');
    const update=()=>{
      if(route.value==='SCENARIO'){
        hint.textContent='При выборе общего сценария персональное назначение будет снято.';
      }else if(route.value==='RULES'){
        hint.textContent='Исключение из более широкой политики. Для этого адреса действует общий сценарий.';
      }else if(!connected){
        hint.textContent='Без подключения к RouterOS политика действует только для трафика, уже поступившего в Mihomo.'+
          (route.value==='BYPASS'?' До импорта RSC действует DIRECT через ядро.':'');
      }else if(route.value==='BYPASS'){
        hint.textContent='RouterOS отправит трафик через WAN без участия Mihomo и не будет перенаправлять DNS этого клиента в контейнер.';
      }else{
        hint.textContent='RouterOS направит трафик и DNS клиента (TCP и UDP, порт 53) в контейнер.'+
          (route.value==='DIRECT'?' Mihomo выпустит трафик напрямую без VPN.':'');
      }
    };
    route.addEventListener('change',update);update();return hint
  }
  const version={id:s.active,revision:s.revision};
  const edit=(kind,action,args)=>window.moduleEdit('network',action,{kind,...args},version);
  const run=(action,args={})=>window.moduleRun('network',action,args);
  function check(){
    // Each tab retains its own DOM and handlers while hidden.
    if(stale(version)||s.veth?.cidr!==state.veth?.cidr||s.veth?.gateway!==state.veth?.gateway||
       !!s.router_configured!==!!state.router_configured)
      throw new Error('За время редактирования настройки изменились. Откройте запись заново.')
  }
  function listSelector(ctx,value){
    return select([['','Локально, без записи в список'],...ctx.lists.map(k=>[k,k])],value||'');
  }
  let routeMember='*';
  function editor(kind,existing,clientContext,duplicate=false){
    const row=existing?copy(existing):baseRow(kind);
    const newRule=kind==='rules'&&!list(net.rules).some(r=>r.id===row.id);
    if(newRule&&!existing&&scope?.id)row.members=[scope.id];
    if(kind==='routes'&&!existing&&routeMember!=='*')row.members=[routeMember];
    const scoped=kind==='groups'&&clientContext?.scenario;
    if(scoped&&!existing)row.route='INHERIT';
    if(kind==='clients'&&clientContext&&!existing)row.list=clientContext.group;
    const dialog=modal(scoped?'DNS-группа сценария':existing?names[kind][1]:names[kind][2]);
    dialog.dialog.dataset.editor='';
    const fields=stack(),source=area('',18),tabs=el('div','segments');
    source.style.minHeight='min(66dvh, 480px)';source.setAttribute('aria-label','Полный JSON записи');source.hidden=true;
    let readFields;
    function build(data,fromJson=false){
      const name=input(data.name),enabled=select([['1','Включено'],['0','Отключено']],data.enabled?'1':'0');
      const form=kind==='clients'?grid():grid(field(kind==='hosts'?'Домен':kind==='zones'?'Домен или суффикс':'Название',name),field('Состояние',enabled));
      if(kind==='rules'){name.maxLength=100;name.placeholder='Например, видеосервисы';form.querySelector('span').textContent='Название правила'}
      fields.replaceChildren(form);
      let extra=()=>({});
      if(['routes','rules','clients','groups'].includes(kind)){
        const route=select(scoped?clientContext.choices:options(kind),data.target??data.route);
        if(kind==='routes'){
          const network=input(data.network,'9.9.9.0/24'),metric=input(data.metric,'','number');
          metric.min='1';metric.max='254';
          form.append(field('IPv4 или сеть CIDR',network),field('Метрика · от 1 до 254',metric),field('Маршрут',route,true));
          const publish=select([['no','Только внутри Mihomo'],['yes','Mihomo и RouterOS']],data.export?'yes':'no');
          const members=memberPicker(s,data);
          const sync=()=>{publish.disabled=!members.common();if(publish.disabled)publish.value='no'};
          members.root.addEventListener('memberschange',sync);sync();
          form.append(field('Применение',publish,true));fields.append(members.root,note('Экспорт в RouterOS доступен для общих маршрутов. Для персональных назначений применяется таблица клиента.'));
          extra=()=>({...members.read(),network:network.value.trim(),metric:Number(metric.value),target:route.value,export:publish.value==='yes'})
        }else if(kind==='clients'){
          const address=input(data.address,'10.0.0.35 или 10.0.0.10-10.0.0.20'),group=clientContext?listSelector(clientContext,data.list):input(data.list||'');
          if(existing&&clientContext)group.disabled=true;
          form.append(field('Частный IPv4-адрес, сеть или диапазон LAN',address,true),field('Название списка',group),field('Состояние',enabled),field('Политика',route,true));
          const readRoute=personal.editor(route,form);
          fields.append(clientHint(route),clientRange());
          extra=()=>({address:address.value.trim(),list:group.value.trim(),route:readRoute()})
        }else if(kind==='rules'){
          // A clone or JSON record without dns_answer deliberately inherits.
          const members=memberPicker(s,data);
          const defaults=newRule&&!duplicate&&!fromJson&&s.selective_dns?{preferred:s.preferred,domains:net.domain_providers}:null;
          const labels=scope?.data?.rule_labels||{};
          const providers=new Set([...list(net.providers),...list(scope?.data?.providers)]);
          const ui=window.ruleForm.attach({...data,scenarioMode:(s.draft||s.settings)?.mode,members},
            [...providers].map(k=>[k,labels[k]||s.rule_labels?.[k]||k]),route,false,defaults);
          fields.append(members.root,ui.root);
          extra=()=>({...members.read(),...ui.read()})
        }else{
          const mode=select(modes,data.mode),fake=select(fakeModes,String(data.fake_ip??'inherit'));
          const addresses=area(list(data.addresses).join('\n'),3),zones=area(list(data.zones).join('\n'),3);
          addresses.placeholder='1.1.1.1\nhttps://dns.google/dns-query';zones.placeholder='example.org\nfull:cdn.example.org';
          form.append(field('Серверы · по одному в строке',addresses,true),grid(field('Порядок опроса',mode),field('Маршрут',route),
            field('Ответы',fake)),field('Домены · пусто для общей группы',zones,true));
          fields.append(note('Для UDP и TCP укажите публичный IPv4 или IPv6. Пример с портом — [2606:4700:4700::1111]:53. Поддерживаются tls://, quic://, https://сервер/путь и суффикс #h3 для HTTPS. Адреса видны в панели, не добавляйте ключи. Для system выберите DIRECT. Для блокировки укажите rcode://name_error отдельно и задайте домены. Последовательный опрос нескольких серверов работает напрямую для UDP, TCP и DoH. Укажите по одной зоне в строке. Допустимы full:имя, geosite:тег и rule-set:имя. Несколько тегов одного типа можно разделить запятыми.'));
          extra=()=>({route:route.value,mode:mode.value,addresses:split(addresses.value),zones:zones.value.split(/\r?\n/).flatMap(line=>/^(geosite|rule-set):/i.test(line.trim())?[line.trim()]:split(line)),fake_ip:fake.value==='inherit'?null:fake.value==='true'})
        }
      }else if(kind==='zones'){
        const scope=select([['suffix','Домен и поддомены'],['exact','Только это имя']],data.subdomains===false?'exact':'suffix');
        form.append(field('Область действия',scope,true));
        if(data.original)fields.append(note('Исходная запись · '+data.original));
        extra=()=>({name:name.value.trim().replace(/\.+$/,'').toLowerCase(),subdomains:scope.value==='suffix',...(data.original?{original:data.original}:{})})
      }else if(kind==='hosts'){
        const addresses=area(list(data.addresses).join('\n'),3);form.append(field('IPv4 и IPv6 · по одному в строке',addresses,true));
        extra=()=>({addresses:split(addresses.value)})
      }
      if(kind!=='rules')fields.append(note(scoped?'Пустой список доменов задаёт серверы по умолчанию. Сначала разместите группы с доменами. Для последовательного опроса укажите серверы UDP, TCP или DoH в порядке приоритета и выберите прямой маршрут (DIRECT).':help[kind]));
      readFields=()=>({id:row.id,name:name.value.trim(),enabled:enabled.value==='1',...extra()})
    }
    function parse(){
      const parsed=JSON.parse(source.value);
      if(!parsed || Array.isArray(parsed)||typeof parsed!=='object'||parsed.id!==row.id)throw new Error('Сохраните исходный идентификатор записи');
      return parsed
    }
    let originalJson;
    function toggle(raw){
      if(raw===!source.hidden)return;
      if(raw){
        originalJson=JSON.stringify(readFields(),null,2);
        source.value=originalJson;
      }else if(kind!=='rules'||source.value!==originalJson)build(parse(),true);
      fields.hidden=raw;source.hidden=!raw;
      parameters.setAttribute('aria-pressed',String(!raw));json.setAttribute('aria-pressed',String(raw))
    }
    const parameters=button('Параметры',dialog.guard(()=>toggle(false))),json=button('JSON',dialog.guard(()=>toggle(true)));
    parameters.setAttribute('aria-pressed','true');json.setAttribute('aria-pressed','false');
    tabs.append(parameters,json);build(row);dialog.content.append(tabs,fields,source);
    dialog.save(scoped&&clientContext.inside?'Сохранить в сценарии':'Сохранить в черновик',async()=>{
      if(scoped)clientContext.valid();else check();
      const record=source.hidden?readFields():parse();
      if(kind==='groups')validateSerialGroup(record);
      if(clientContext)await clientContext.save(record);
      else await edit(kind,'upsert',{row:record,...(newRule&&record.dns_answer==null?{inherit_dns:true}:{})});
    });
    if(kind==='groups'&&!scoped&&existing&&!duplicate){
      const clone=writeButton('Копия',dialog.guard(()=>{
        check();
        const value=source.hidden?readFields():parse();
        editor('groups',{...value,id:uid(),enabled:false},null,true);
        dialog.close();
      }));
      dialog.buttons.prepend(clone);
    }
    if(kind==='rules'){
      const clone=existing&&!duplicate&&list(net.rules).some(v=>v.id===row.id)?()=>{
        check();
        const value=source.hidden?readFields():parse();
        const next={...value,...window.ruleForm.identity(value.name||row.name)};
        editor('rules',next,null,true);
        dialog.close();
      }:null;
      if(duplicate)dialog.heading.textContent='Создать копию правила';
      window.ruleForm.prepareDialog(dialog,clone);
    }
    dialog.open();return dialog.dialog
  }

  function bulk(kind,ctx){
    const dialog=modal('Добавить несколько записей'),route=select(options(kind),kind==='clients'?'RULES':'SELECTOR');
    const text=area('',12),metric=input(100,'','number');
    text.placeholder=kind==='clients'?'10.0.0.35\n10.0.0.40-10.0.0.49':'9.9.9.9 Сервис\n8.8.4.0/24';
    const form=grid(field('Маршрут',route));if(kind==='routes')form.append(field('Метрика',metric));
    const group=ctx&&listSelector(ctx,ctx.group);
    if(group)form.append(field('Список RouterOS',group));
    const readRoute=kind==='clients'?personal.editor(route,form):null;
    dialog.content.append(form);
    if(kind==='routes')dialog.content.append(note('Участники · '+participants(s).get(routeMember)));
    if(kind==='clients')dialog.content.append(clientHint(route),clientRange());
    dialog.content.append(field(kind==='clients'?'По одному адресу или сети в строке.':'По одному адресу или сети в строке. Название после пробела.',text));
    dialog.save('Добавить в черновик',async()=>{
      check();
      const items=text.value.split('\n').map(l=>l.trim()).filter(Boolean).map(l=>{
        const [addr,...words]=l.split(/\s+/);
        return {...baseRow(kind),name:words.join(' '),...(kind==='clients'?{address:addr,route:readRoute()}:{network:addr,metric:Number(metric.value),target:route.value,...(routeMember==='*'?{}:{members:[routeMember]})})}
      });
      if(!items.length)throw new Error('Вставьте адреса');
      if(ctx)await ctx.batch(items.map(r=>({...r,list:group.value})));
      else await edit(kind,'replace',{rows:[...list(net[kind]),...items]})
    });dialog.open()
  }
  function remove(kind,row){
    const dialog=modal('Удалить запись?');
    const title=row.name||row.address||row.network;
    const record=kind==='rules'?window.editorLinks?.rule(row.id,title):kind==='routes'?window.editorLinks?.route(row.id,title):null;
    dialog.content.append(define('div','',record??title),note('Изменение попадёт в общий черновик.'));
    if(['rules','routes'].includes(kind)&&ruleMembers(row).length>1)dialog.content.append(el('div','sr-warning','Запись будет удалена у всех выбранных участников.'));
    dialog.save('Удалить',async()=>{check();await edit(kind,'remove',{key:row.id})});dialog.open()
  }
  // The selected client's scenario owns the mode and its DNS groups.
  function dnsScenario(host,numberRows){
    const params=byId(prefix+'dns-params');
    const binding=clientScope(s,dnsClients[prefix]);
    const {client,key,item}=binding,personal=client!=='*';
    dnsClients[prefix]=client;
    const who=select([...participants(s)].map(([id,t])=>[id,id==='*'?'Общие':t]),client);
    who.id=prefix+'dns-client';
    who.onchange=()=>{
      dnsClients[prefix]=who.value;
      const root=byId(prefix+'dns-extra');root._network=null;
      window.renderNetwork(state,'dns',prefix?root:null);
    };
    const scenario=el('output','scenario-value');scenario.id=prefix+'dns-scenario';
    scenario.setAttribute('for',who.id);
    showScenario(scenario,s,binding);
    const mode=el('output','scenario-value','—');mode.id=prefix+'dns-mode-select';
    mode.setAttribute('for',who.id);
    const status=note(''),edit=button('Редактировать сценарий',()=>openSettings(item));
    const controls=define('div','dns-choices',field('DNS для',who),field('Сценарий',scenario),field('Режим DNS',mode),edit);
    params.replaceChildren(controls,status);
    async function load(){
      const immediate=!window.inFirstSetup?.()&&window.subscriptionScenario?.(s,key);
      const valid=()=>params.isConnected&&params.contains(scenario)&&s.revision===state.revision&&client===dnsClients[prefix];
      edit.disabled=true;
      status.textContent='Загружаем DNS сценария…';host.hidden=true;host.replaceChildren();numberRows();
      try{
        if(!item)throw Error('Сценарий недоступен');
        const ctx=personal?await window.moduleRun('scenario','inspect',{key,client}):s;
        if(!valid())return;
        const data=ctx.draft||ctx.settings;
        if(!data)throw Error('Не удалось получить параметры сценария.');
        mode.textContent=({'redir-host':'RealIP (redir-host)','fake-ip':'FakeIP'})[data.mode]||'—';
        mode.title=mode.textContent;
        scenarioGroups(host,ctx,data,key);numberRows();
        edit.disabled=host.hidden=false;
        status.textContent=immediate?'Настройки DNS подписки применяются сразу через очередь. Выбранный сценарий не меняется.':
          key===s.active?'Показаны настройки действующего сценария с учётом черновика.':
          'Показаны настройки сценария из черновика.';
        if(personal)status.textContent='DNS выбранного клиента. Изменения настроек затронут всех участников сценария.'+
          (ctx.client_effective===false?' Назначение отключено или полностью перекрыто.':'');
        const missing=list(ctx.scenario_geo).filter(r=>r.used&&r.preset&&!r.available);
        if(missing.length)status.textContent+=' Перед включением загрузите GeoDAT в редакторе сценария · '+missing.map(r=>r.key).join(', ');
      }catch(e){if(valid())status.textContent=e.message}
    }
    load();
  }
  const dnsColumns=['Порядок','Название','Адреса','Сценарий','Маршрут','FakeIP','Состояние','Действия'];
  function groupLine(origin,values){
    const tr=el('tr',origin);
    values.forEach((v,i)=>{
      const cell=define('td','',v);
      cell.dataset.label=dnsColumns[i];
      tr.append(cell)
    });
    return tr
  }
  function dnsLink(name,click){
    const link=button(name,click);
    link.className='link';
    link.setAttribute('aria-haspopup','dialog');
    return link
  }
  const dnsAddresses=addresses=>define('ul','dns-addresses',...addresses.map(a=>el('li','',a)));
  const dnsZones=(group,labels)=>list(group.zones).map(z=>z.startsWith('rule-set:')?(labels?.[z.slice(9)]||z):z);
  function groupCells(origin,g,{name,scenario,route,inherit,status,order=[],actions='—',labels}){
    const hosts=dnsAddresses(g.addresses);
    hosts.title=[g.mode==='parallel'?'Параллельно':'Последовательно',
      ...dnsZones(g,labels)].join(' · ');
    const fake=g.fake_ip==null?(inherit||'Наследовать'):g.fake_ip?'Включено':'Отключено';
    return groupLine(origin,[define('div','dns-order',el('span','dns-position'),...order),name,hosts,scenario,route,fake,status,actions])
  }
  function dnsRow(group,header,route,labels,origin){
    const description=[group.mode==='parallel'?'Параллельно':'Последовательно',route,
      group.fake_ip==null?'Ответ по сценарию':group.fake_ip?'FakeIP':'RealIP'].join(' · ');
    const zones=dnsZones(group,labels);
    const match=zones.length>3?define('details','',el('summary','hint','Домены и наборы · '+zones.length),note(zones.join(', '))):
      note(zones.join(', ')||'Все домены');
    const row=stack(header,define('div','dns-scope-address',el('b','',group.addresses.join(', ')),note(description)),match);
    row.classList.add(origin);return row
  }
  function scenarioGroups(host,ctx,data,key,inside=false){
    const scope=ctx.dns_scope||{},doc=data.legacy?.document;
    const saved=doc?.dns_groups||doc?.profile?.dns?.groups;
    const inherited=copy(list(scope.groups));
    const defaults=inherited.find(g=>!g.zones.length);
    if(list(data.upstreams).length){
      if(defaults&&JSON.stringify(defaults.addresses)!==JSON.stringify(data.upstreams)){
        defaults.addresses=data.upstreams;defaults.route='INHERIT'
      }else if(!defaults)inherited.push({id:'default',name:'Основная группа',route:'INHERIT',mode:'parallel',enabled:true,addresses:data.upstreams,zones:[],fake_ip:null})
    }
    const original=inherited;
    let reset=false,custom=data.dns_groups!=null,rows=copy(custom?data.dns_groups:list(saved).length?saved:original);
    const item=list(s.scenarios).find(i=>i.id===key);
    const choices=new Map([['INHERIT','Без привязки к каналу'],['DIRECT','Напрямую'],['SELECTOR','Основной маршрут']]);
    for(const t of list(ctx.targets))if(t.value!=='REJECT')choices.set(t.value,targetLabel(t.value,t.label));
    if(!inside)for(const [v,title] of targets)if(v!=='REJECT')choices.set(v,title);
    if(item?.profile&&!item.kind)choices.set('CHANNEL-'+item.profile,item.name||'Профиль подписки');
    for(const g of original)if(!choices.has(g.route))choices.set(g.route,g.route);
    if(!inside){
      let opening=false;
      async function open(id){
        const scenario=byId('scenario-editor');
        if(opening||scenario.open)return;
        opening=true;
        try{
          if(s.revision!==state.revision)throw Error('Список сценариев изменился. Обновите страницу.');
          await openSettings(item);
          if(id!=null&&scenario.open&&draftEdit.key===key&&!stale(draftEdit))window.scenarioDNS.openGroup(id)
        }catch(e){toast(e.message,true)}
        finally{opening=false}
      }
      const linked=!!item;
      const scenario=()=>item?window.editorLinks?.scenario(item.id,item.name)??dnsLink(item.name,()=>open()):'—';
      host.replaceChildren(...rows.map(g=>{
        const name=linked?dnsLink(g.name,()=>open(g.id)):el('strong','',g.name);
        if(linked)name.title='Открыть DNS-группу в редакторе сценария';
        const namedProfile=item?.profile&&!item.kind&&g.route==='CHANNEL-'+item.profile&&item.name;
        return groupCells('dns-scope-group',g,{name,scenario:scenario(),route:namedProfile?scenario():choices.get(g.route)||g.route,
          inherit:g.fake_ip==null&&linked?scenario():null,labels:ctx.rule_labels,
          status:el('span',g.enabled?'positive':'dim',g.enabled?'Включено':'Отключено')})
      }));
      if(!rows.length){
        const cell=el('td','hint','Используется DNS профиля.');cell.colSpan=dnsColumns.length;
        host.append(define('tr','',cell))
      }
      return
    }
    function payload(settings,next,modified){
      const params={...settings};
      if(modified)params.dns_groups=copy(next);else delete params.dns_groups;
      if(params.legacy?.document && (modified||custom||reset)){
        params.legacy=copy(params.legacy);
        const doc=params.legacy.document;
        if(doc.profile)doc.profile.dns={...doc.profile.dns,groups:copy(next)};
        else doc.dns_groups=copy(next);
      }
      return params
    }
    const valid=()=>{
      if(!byId('scenario-editor').open||stale(draftEdit))throw Error('Сценарий изменился. Откройте настройки заново.')
    };
    async function save(next,modified=true){
      valid();
      if(modified&&!next.some(g=>g.enabled))throw Error('Включите хотя бы одну группу DNS.');
      if(modified)next.forEach(validateSerialGroup);
      rows=next;custom=modified;reset=!modified;render();
    }
    const links=new Map();
    function editGroup(group){
      const dialog=editor('groups',group,{
        scenario:true,inside,choices:[...choices],valid,
        save:record=>{
          if(!record.name||!list(record.addresses).length||!Array.isArray(record.zones))throw Error('Задайте название, серверы и список доменов.');
          const next=rows.slice(),index=next.findIndex(g=>g.id===record.id);
          if(index>=0)next[index]=record;else next.splice(record.zones.length?0:next.length,0,record);
          return save(next)
        }
      });
      // Saving replaces the scenario rows, including the original focus target.
      if(group)dialog.addEventListener('close',()=>{
        if(byId('scenario-editor').open)links.get(group.id)?.title.focus()
      },{once:true})
    }
    function confirm(row){
      const box=modal(row?'Удалить группу DNS?':'Вернуть исходные группы DNS?');
      box.content.append(note(row?row.name:'Изменения списка групп для этого сценария будут отменены.'));
      box.save(row?'Удалить':'Вернуть',()=>row?save(rows.filter(g=>g!==row)):save(copy(original),false));
      box.open()
    }
    function render(){
      const top=line();
      if(custom&&original.length)top.append(writeButton('Сбросить группы',()=>confirm()));
      if(!scope.oversized)top.append(primary('Добавить группу сценария',()=>editGroup()));
      const heading=el('h3','','DNS-группы сценария · '+rows.length);
      const noteText=[item?.name,'Изменения сохранятся вместе со сценарием.',
        scope.retained?'Служебные и закрытые адреса остаются в профиле.':'',
        scope.oversized?'Слишком много групп DNS для ручной замены.':''].filter(Boolean).join(' · ');
      host.replaceChildren(spread(heading,top),note(noteText));
      if(!rows.length)host.append(note('Используется DNS профиля.'));
      links.clear();
      rows.forEach((g,i)=>{
        const title=button(g.name,()=>editGroup(g));title.classList.add('link');
        links.set(g.id,{title,group:g});
        const status=changeAction(g.enabled?'Включено':'Отключено',()=>save(rows.map((other,j)=>i===j?{...other,enabled:!g.enabled}:other)));
        status.classList.add(g.enabled?'positive':'dim');status.setAttribute('aria-pressed',String(g.enabled));
        const move=(delta,text)=>{
          const b=changeAction(text,()=>{const next=rows.slice();next.splice(i,1);next.splice(i+delta,0,g);return save(next)},!rows[i+delta]);
          b.setAttribute('aria-label',(delta<0?'Поднять ':'Опустить ')+g.name);return b
        };
        const actions=line(status,button('Изменить',()=>editGroup(g)),
          writeButton('Копия',()=>editGroup({...g,id:uid(),name:(g.name+' · копия').slice(0,100),enabled:false})),
          writeButton('Удалить',()=>confirm(g)));
        const tools=line(...(rows.length>1?[move(-1,'↑'),move(1,'↓')]:[]),title);
        host.append(dnsRow(g,spread(tools,actions),choices.get(g.route)||g.route,ctx.rule_labels,'dns-scope-group'))
      });
      byId('upstreams').closest('label').hidden=rows.length>0;
    }
    render();
    return {
      read:settings=>payload(settings,rows,custom),
      openGroup(id){
        const target=links.get(id);
        if(!target)throw Error('DNS-группа изменилась. Выберите группу в сценарии.');
        target.title.focus();
        editGroup(target.group)
      }
    }
  }
  if(sceneOnly)return scenarioGroups;
  function openExisting(kind,id){
    const row=id&&list(net[kind]).find(r=>r.id===id);
    if(!row)return false;
    check();
    editor(kind,row);
    return true
  }
  if(serviceOnly)return {
    create:()=>editor('rules'),
    edit:r=>editor('rules',r),
    openRule:id=>openExisting('rules',id),
    openRoute:id=>openExisting('routes',id),
    copy(tree,target,name){
      const ids=new Set([...list(net.providers),...list(scope?.data?.providers)]);
      const missing=c=>c.children?c.children.some(missing):c.kind==='RULE-SET'&&!ids.has(c.value);
      if(missing(tree))return toast('В действующем сценарии нет этого набора. Сделайте копию внутри исходного сценария.',true);
      const available=targets.some(([v])=>v===target);
      const copy={...baseRow('rules'),enabled:false,name:name.slice(0,100),condition:tree,target:available?target:'SELECTOR'};
      if(scope?.id)copy.members=[scope.id];
      editor('rules',copy);
      if(!available)toast('Группа принадлежит профилю. Для отключённой копии выбран основной маршрут.',true);
    },
    row(row,i,visible){

      const op=(caption,key,disabled=false)=>changeAction(caption,()=>{check();return edit('rules',key,{key:row.id})},disabled);
      const status=op(row.enabled?'Включено':'Отключено','toggle');
      status.classList.add(row.enabled?'positive':'dim');
      status.setAttribute('aria-pressed',String(row.enabled));
      const rank=visible.indexOf(i);
      const swap=(icon,other)=>changeAction(icon,()=>{
        check();
        const rows=net.rules.slice();
        [rows[i],rows[other]]=[rows[other],rows[i]];
        return edit('rules','replace',{rows});
      },other===undefined);
      const order=line(swap('↑',visible[rank-1]),swap('↓',visible[rank+1]));
      order.children[0].setAttribute('aria-label','Поднять запись '+(i+1));
      order.children[1].setAttribute('aria-label','Опустить запись '+(i+1));
      order.className='sr-move';
      const discard=button('×',()=>remove('rules',row));
      discard.className='sr-delete';discard.title='Удалить';
      discard.setAttribute('aria-label','Удалить правило · '+row.name);
      status.classList.add('sr-toggle');
      const target=select(serviceTargets,row.target);
      target.setAttribute('aria-label','Группа · '+row.name);
      target.onchange=async()=>{
        target.disabled=true;
        try{check();await edit('rules','upsert',{row:{...row,target:target.value}})}
        catch(e){target.value=row.target;toast(e.message,true)}
        finally{target.disabled=false}
      };
      const meter=note('');
      const uid=window.ruleIdentity?.uidFor(s,'rule',null,i);
      if(uid)window.ruleIdentity.bindMeter(meter,uid);
      else{meter.dataset.traffic='rules';meter.dataset.key=row.condition.kind}
      const capable=window.ruleForm.flags(row.condition,row.target,new Map(Object.entries(s.rule_labels||{}))).export;
      const router=(capable||row.export)&&ruleMembers(row).includes('*')?action(row.export?'Да':'Нет',()=>{
        check();return edit('rules','upsert',{row:{...row,export:!row.export}})
      }):note('—');
      if(router.tagName==='BUTTON'){
        router.setAttribute('aria-pressed',String(!!row.export));
        router.textContent='RouterOS · '+router.textContent;router.classList.add('link');
        router.title=(row.export?'Отключить передачу в RouterOS':'Передать сети в RouterOS')+' · '+row.name;
        router.classList.toggle('positive',!!row.export);
      }
      return {order,status,target,discard,meter,router}
    }
  };
  const headers={
    routes:['Сеть назначения','Метрика','Маршрут'],clients:['Клиент','Адрес или диапазон','Политика'],
    hosts:['Домен','Адреса'],zones:['Домен','Резолвер'],rules:['Правило','Условие','Маршрут']
  };
  function cells(kind,row,removed=false){
    const two=(top,bottom)=>bottom?define('div','',el('b','',top),note(bottom)):top;
    switch(kind){
      case 'routes':{
        const detail=note('');
        if(row.name)detail.append(removed?row.name:window.editorLinks?.route(row.id,row.name)??row.name,' · ');
        detail.append(row.export?'RouterOS':'Mihomo');
        return [define('div','',el('b','',row.network),detail),row.metric,label(row.target)]
      }
      case 'clients':return [two(row.name||row.address,row.list),row.address,policyCell(row.route)];
      case 'rules':return [window.editorLinks?.rule(row.id,row.name)??row.name,shortCondition(row.condition),label(row.target)];
      case 'hosts':return [row.name,row.addresses.join(', ')];
      case 'zones':return [row.name,'RouterOS · '+gateway]
    }
  }
  function dnsMember(){
    return clientScope(s,dnsClients[prefix]).client
  }
  function dnsGroups(){
    const scope=el('tbody'),above=el('tbody'),local=el('tbody'),router=el('tbody'),rows=list(net.groups);
    const split=net.router_dns_position??0;
    scope.id=prefix+'dns-scenario-groups';local.id=prefix+'network-table-groups';
    router.id=prefix+'dns-router-group';
    const table=define('table','wide dns-servers-table',
      define('thead','',define('tr','',...dnsColumns.map(c=>el('th','',c)))),scope,above,router,local);
    table.setAttribute('aria-label','DNS-группы');
    const actions=line(primary('Добавить локальную группу',()=>editor('groups')));
    const content=stack(table,note('При совпадении зон группа выше DNS RouterOS имеет приоритет. Группы без доменов не заменяют локальные зоны.'),actions);
    const section=define('details','dns-table-panel',el('summary','','DNS-группы'),content);
    section.id=prefix+'dns-groups';
    section.open=byId(section.id)?.open??true;

    // Move local rows across this boundary without copying the router's
    // addresses into the draft. A late RouterOS refresh only changes its cell.
    const upstream=el('div'),message=note(connected?'Читаем DNS RouterOS…':'RouterOS не подключён.');
    message.setAttribute('role','status');
    const routerName=el('strong','','DNS RouterOS');
    routerName.title='Серверы DNS самого роутера. Для локальных зон панель обращается к RouterOS.';
    const routerOrder=el('span','dns-position');
    router.append(groupLine('dns-router-group',[routerOrder,routerName,define('div','',upstream,message),
      '—','Через роутер','Отключено',note('Только чтение'),'—']));
    function updateRouter(data,error){
      if(!data){
        message.textContent=error||'Не удалось получить DNS RouterOS.';
        if(upstream.textContent)message.textContent+=' Показаны последние полученные данные.';
        return
      }
      const servers=list(data.servers);
      upstream.replaceChildren(dnsAddresses(data.doh_host?['DoH · '+data.doh_host]:servers));
      upstream.title=data.doh_host&&servers.length?'Адреса для разрешения имени DoH · '+servers.join(', '):'';
      message.textContent=upstream.textContent?'':'Нет подходящих серверов DNS RouterOS.';
    }
    const filter=input('','Поиск по локальным группам','search');
    filter.setAttribute('aria-label','Поиск по локальным группам');
    if(rows.length>=7)content.prepend(filter);
    function numberRows(){
      const count=scope.querySelectorAll('.dns-position');
      count.forEach((v,i)=>v.textContent=i+1);
      routerOrder.textContent=count.length+split+1;
      for(const row of table.querySelectorAll('tr.dns-local-group')){
        const position=row.querySelector('.dns-position');
        if(position)position.textContent=count.length+1+Number(row.dataset.index)
      }
    }
    function draw(){
      const q=filter.value.trim().toLowerCase();
      above.replaceChildren();local.replaceChildren();
      rows.forEach((g,i)=>{
        if(q&&![g.name,...g.addresses,...g.zones,label(g.route)].join(' ').toLowerCase().includes(q))return;
        const op=(caption,key,disabled=false)=>changeAction(caption,()=>{check();return edit('groups',key,{key:g.id})},disabled);
        const index=i<split?i:i+1;
        const up=op('↑','up',index===0),down=op('↓','down',index===rows.length);
        up.setAttribute('aria-label','Поднять '+g.name);down.setAttribute('aria-label','Опустить '+g.name);
        const status=op(g.enabled?'Включено':'Отключено','toggle');
        status.classList.add(g.enabled?'positive':'dim');status.setAttribute('aria-pressed',String(g.enabled));
        const discard=writeButton('Удалить',()=>remove('groups',g));discard.className='negative';
        const row=groupCells('dns-local-group',g,{order:[up,down],name:dnsLink(g.name,()=>editor('groups',g)),
          scenario:'Общие',route:label(g.route),status,actions:discard});
        row.dataset.index=index;
        (i<split?above:local).append(row)
      });
      if(q&&!above.childElementCount&&!local.childElementCount){
        const cell=el('td','hint','Совпадений нет');cell.colSpan=dnsColumns.length;
        local.append(define('tr','',cell))
      }
      numberRows()
    }
    filter.oninput=draw;draw();
    if(dnsMember()!=='*')router.hidden=above.hidden=local.hidden=actions.hidden=filter.hidden=true;
    dnsScenario(scope,numberRows);
    return {section,updateRouter,actions}
  }
  // Keep the host dialog mounted when a nested editor commits a draft.
  // Only its contents need to be rebound to the new revision.
  const dnsDialogs=new Map();
  function dnsTool(id,title,tools,...body){
    const key=prefix+'dns-'+id;
    const dialog=byId(key)||el('dialog','dns-tool-dialog');
    dialog.id=key;title.id=key+'-title';
    dialog.setAttribute('aria-labelledby',title.id);
    const label=title.textContent.split(' · ')[0];
    const trigger=button(label,()=>{
      dialog.showModal();
      dialog.scrollTop=0;
      if(id==='diagnostics')dialog.querySelector('input')?.focus({preventScroll:true});
    });
    trigger.id=key+'-open';
    trigger.setAttribute('aria-haspopup','dialog');
    trigger.setAttribute('aria-controls',key);
    const paths={
      hosts:'M5 5h14v5H5z M5 14h14v5H5z M8 7.5h.1 M8 16.5h.1',
      zones:'M9 3h6v5H9z M3 16h6v5H3z M15 16h6v5h-6z M12 8v4 M6 16v-4h12v4',
      diagnostics:'M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0z M15 15l6 6 M7 10l2 2 4-4'
    };
    const ns='http://www.w3.org/2000/svg',icon=document.createElementNS(ns,'svg'),path=document.createElementNS(ns,'path');
    icon.setAttribute('aria-hidden','true');icon.setAttribute('viewBox','0 0 24 24');
    path.setAttribute('d',paths[id]);path.setAttribute('stroke','currentColor');path.setAttribute('fill','none');
    path.setAttribute('stroke-width','1.75');path.setAttribute('stroke-linecap','round');path.setAttribute('stroke-linejoin','round');
    icon.append(path);trigger.prepend(icon);
    if(id==='diagnostics')trigger.classList.add('dns-check');
    else trigger.append(el('span','dns-tool-count',title.textContent.split(' · ')[1]||'0'));
    const close=button('Закрыть',()=>dialog.close());
    const head=spread(title,close);head.classList.add('dns-heading');
    const content=stack(tools,...body);content.classList.add('dns-window-content');
    dialog.replaceChildren(define('div','dialog-card stack',head,content));
    dialog.onclose=()=>{if(trigger.isConnected&&!trigger.closest('[hidden]'))trigger.focus({preventScroll:true})};
    dnsDialogs.set(key,dialog);
    return trigger
  }
  function dnsWorkspace(root,page){
    const groups=dnsGroups(),domains=domainList(page);
    const test=diagnostics(groups.actions);
    const tools=el('div','dns-toolbar');
    const fill=[];
    if(dnsMember()==='*'){
      const [hosts,fillHosts]=collection('hosts'),[zones,fillZones]=zoneTable(groups.updateRouter);
      tools.append(hosts,zones);
      fill.push(fillHosts,fillZones)
    }else{
      tools.append(el('small','hint',participants(s).get(dnsMember())))
    }
    tools.append(test);
    const card=define('div','box dns-workspace',tools,groups.section,domains);card.id=prefix+'dns-workspace';
    const old=root.querySelector('.dns-workspace');
    if(old)old.replaceWith(card);else root.prepend(card);
    for(const dialog of root.querySelectorAll('dialog.dns-tool-dialog')){
      if(!dnsDialogs.has(dialog.id)){if(dialog.open)dialog.close();dialog.remove()}
    }
    for(const dialog of dnsDialogs.values())if(!dialog.isConnected)root.append(dialog);
    for(const populate of fill)populate();
  }
  function zoneTable(updateRouter){
    const id=prefix+'network-table-zones',host=el('div'),title=el('h2','','Локальные зоны RouterOS'),status=note(''),tools=line();
    const filter=input('','Домен, тип или адрес','search'),pager=line(),info=note('');
    host.id=id;status.setAttribute('role','status');filter.setAttribute('aria-label','Поиск локальных зон RouterOS');
    tools.classList.add('dns-zone-tools');
    const section=dnsTool('zones',title,tools,note(help.zones),status,spread(filter,pager),host);
    const key=row=>(row.subdomains===false?'':'+.')+row.name.toLowerCase();
    const inherited=new Set(list(net.inherited_zones)),manual=list(net.zones);
    const custom=new Map(manual.map(r=>[key(r),r])),overridden=new Set(manual.map(r=>r.original).filter(Boolean));
    const make=k=>({id:uid(),name:k.replace(/^\+\./,''),subdomains:k.startsWith('+.'),enabled:true,original:k});
    let records=[],at=0;
    const prev=button('Назад',()=>{at--;draw()}),next=button('Далее',()=>{at++;draw()});
    pager.append(prev,info,next);
    const add=primary('Добавить зону',()=>editor('zones'));
    const refresh=action('Обновить из RouterOS',read,!s.router_configured);
    function draw(){
      const live=new Map(),keys=new Set([...custom.keys(),...[...inherited].filter(k=>!overridden.has(k))]);
      for(const row of records){
        const k=key(row);
        if(!live.has(k))live.set(k,[]);
        live.get(k).push(row);
        if(!overridden.has(k))keys.add(k)
      }
      const pending=[...keys].filter(k=>!custom.has(k)&&!inherited.has(k)&&live.get(k)?.some(r=>r.supported&&r.enabled));
      tools.replaceChildren(refresh,add);
      if(pending.length)tools.append(changeAction('В черновик · '+pending.length,()=>{
        check();return edit('zones','replace',{rows:[...manual,...pending.map(make)]})
      },manual.length+pending.length>256));
      title.textContent='Локальные зоны RouterOS · '+keys.size;
      section.querySelector('.dns-tool-count').textContent=String(keys.size);
      const q=filter.value.toLowerCase().trim();
      const matches=[...keys].sort().filter(k=>!q||k.includes(q)||JSON.stringify(live.get(k)||[]).toLowerCase().includes(q));
      const size=40,count=Math.max(1,Math.ceil(matches.length/size));at=Math.max(0,Math.min(at,count-1));
      prev.disabled=!at;next.disabled=at+1===count;info.textContent=(at+1)+' / '+count+' · '+matches.length;
      pager.hidden=filter.hidden=keys.size<7&&!q;
      const rows=matches.slice(at*size,at*size+size).map(k=>{
        const local=custom.get(k),saved=!!local||inherited.has(k),row=local||make(k);
        const remote=live.get(row.original||k)||[],description=stack(),actions=line();
        const source=local?(inherited.has(row.original||k)?'Из сценария · изменено':row.original?'Из RouterOS · в панели':'Вручную'):inherited.has(k)?'Из сценария':'RouterOS';
        description.append(el('span','',source));
        for(const r of remote)description.append(note([r.type,r.value,...list(r.upstreams),!r.enabled&&'Отключено в RouterOS',!r.supported&&'Не поддерживается'].filter(Boolean).join(' · ')));
        const save=entry=>{check();return edit('zones','upsert',{row:entry})};
        let state=note('Не используется');
        if(saved){
          state=changeAction(row.enabled?'Включено':'Отключено',()=>save({...row,enabled:!row.enabled}));
          state.classList.add(row.enabled?'positive':'dim');state.setAttribute('aria-pressed',String(row.enabled))
        }else if(pending.includes(k))state=changeAction('В черновик',()=>save(row));
        if(saved||pending.includes(k))actions.append(button('Изменить',()=>editor('zones',row)));
        if(local){
          if(inherited.has(row.original||k))actions.append(changeAction('Сбросить',()=>{check();return edit('zones','remove',{key:row.id})}));
          else actions.append(writeButton('Удалить',()=>remove('zones',row)))
        }
        return [row.name,row.subdomains===false?'Точное имя':'С поддоменами',description,state,actions]
      });
      table(id,['Домен','Область','Источник и значение','В панели','Действия'],rows,q?'Совпадений нет':'Нет локальных зон')
    }
    async function read(){
      if(!s.router_configured){status.textContent='Чтение DNS-записей недоступно без подключения к RouterOS.';return}
      refresh.disabled=true;status.textContent='Читаем DNS-записи RouterOS…';
      try{
        // Revisions can repaint while a previous RouterOS request is still in flight.
        routerRead??=run('router_zones').finally(()=>{routerRead=null});
        const result=await routerRead;
        if(!host.isConnected)return;
        updateRouter(result.router_dns);
        records=list(result.rows);status.textContent='RouterOS · '+new Date().toLocaleTimeString()+' · записей '+records.length;
        draw()
      }catch(e){if(host.isConnected){status.textContent='Не удалось обновить записи RouterOS. '+e.message;updateRouter(null,status.textContent)}}
      finally{refresh.disabled=false}
    }
    filter.oninput=()=>{at=0;draw()};
    return [section,()=>{draw();read()}]
  }
  function manualEntries(rows){
    const baseline=s.pending&&Array.isArray(s.applied_routes)?s.applied_routes:rows;
    const ids=new Set(rows.map(r=>r.id)),before=new Map(),deleted=new Map();
    let anchor='',rank=0;
    for(const old of baseline){
      if(ids.has(old.id)){
        before.set(old.id,{old,rank:rank++});
        anchor=old.id;
      }else{
        if(!deleted.has(anchor))deleted.set(anchor,[]);
        deleted.get(anchor).push([old,-1,'removed',old]);
      }
    }
    const output=[...(deleted.get('')||[])];
    rank=0;
    rows.forEach((row,i)=>{
      const previous=before.get(row.id),old=previous?.old;
      // Adding or removing another route does not count as reordering this one.
      const moved=old&&previous.rank!==rank++;
      const changed=old&&(['network','name','metric','target','enabled'].some(k=>row[k]!==old[k])||!!row.export!==!!old.export||JSON.stringify(ruleMembers(row))!==JSON.stringify(ruleMembers(old)));
      output.push([row,i,!old?'added':changed?'changed':moved?'moved':'',old]);
      output.push(...(deleted.get(row.id)||[]))
    });
    return output
  }
  function collection(kind,prefs={}){
    const rows=list(net[kind]),tools=line(),name=el('h2','',names[kind][0]+' · '+rows.length);
    const manual=kind==='routes',entries=manual?manualEntries(rows).filter(([r,,,old])=>ruleMembers(r).includes(routeMember)||old&&ruleMembers(old).includes(routeMember)):rows.map((r,i)=>[r,i,'']);
    if(manual)name.textContent=names.routes[0]+' · '+entries.length;
    const filter=input(prefs.query||'','Поиск','search'),pager=spread(),host=el('div'),id=prefix+'network-table-'+kind;
    host.id=id;filter.setAttribute('aria-label','Поиск в таблице '+names[kind][0]);
    if(['routes','clients'].includes(kind))tools.append(writeButton('Списком',()=>bulk(kind)));
    tools.append(primary(names[kind][2],()=>editor(kind)));
    if(manual)tools.hidden=true;
    const body=[...(help[kind]?[note(help[kind])]:[]),pager,host];
    const section=kind==='hosts'?dnsTool(kind,name,tools,...body):block(spread(name,tools),...body);
    let at=prefs.at||0;
    filter.oninput=()=>{at=0;fill()};
    const total=note(''),prev=button('Назад',()=>{at--;fill()}),next=button('Далее',()=>{at++;fill()});
    const nav=line(prev,total,next);pager.append(filter,nav);pager.hidden=rows.length<7&&kind!=='routes';
    const state=select([['','Все состояния'],['enabled','Включено'],['disabled','Отключено']]);
    const destination=select([['','Все назначения'],['local','Только Mihomo'],['export','С экспортом в RouterOS']]);
    const titles={added:'Добавлен',changed:'Изменён',moved:'Изменён порядок',removed:'Будет удалён'};
    if(manual){
      const counts={pending:0,added:0,changed:0,removed:0};
      for(const [,,change] of entries)if(change){counts.pending++;counts[change==='moved'?'changed':change]++}
      state.append(...[['pending','Все изменения'],['added','Добавленные'],['changed','Изменённые'],['removed','К удалению']].map(asOption));
      state.value=prefs.state&&counts[prefs.state]!==0?prefs.state:'';
      destination.value=prefs.destination||'';
      state.onchange=destination.onchange=filter.oninput;
      const reset=button('Сбросить поиск',()=>{filter.value=state.value=destination.value='';filter.oninput()});
      pager.className='stack';pager.replaceChildren(grid(field('IP, сеть или название',filter),field('Состояние',state),field('Применение',destination)),spread(reset,nav));
      if(counts.pending){
        const summary=el('div','warn',['В черновике','добавлено '+counts.added,'изменено '+counts.changed,'к удалению '+counts.removed].join(' · '));
        summary.setAttribute('role','status');pager.before(summary)
      }
    }
    const fill=()=>{
      const q=filter.value.trim().toLowerCase();
      const range=kind==='routes'&&routeRange(q);
      const filtered=entries.filter(([r,,change,old])=>{
        if(manual){
          if(destination.value&&!!r.export!==(destination.value==='export'))return false;
          if(state.value==='enabled'||state.value==='disabled'){
            if(change==='removed'||r.enabled!==(state.value==='enabled'))return false
          }else if(state.value==='pending'?!change:state.value&&state.value!==(change==='moved'?'changed':change))return false;
          const matches=item=>range?overlapsRoute(range,item.network):
            [item.network,item.name,item.target,label(item.target)].join(' ').toLowerCase().includes(q);
          return matches(r)||!!old&&matches(old)
        }
        return !q||JSON.stringify(r).toLowerCase().includes(q)||String(label(r.target||r.route,kind)||'').toLowerCase().includes(q)
      });
      const size=40,count=Math.max(1,Math.ceil(filtered.length/size));at=Math.max(0,Math.min(at,count-1));
      prev.disabled=!at;next.disabled=at+1===count;total.textContent=(at+1)+' / '+count+' · '+filtered.length;
      if(manual)Object.assign(prefs,{query:filter.value,state:state.value,destination:destination.value,at});
      const visible=filtered.slice(at*size,at*size+size);
      const positions=manual?entries.map(v=>v[1]).filter(j=>j>=0):[];
      const lines=visible.map(([row,i,change,old])=>{
        const op=(label,key,disabled=false)=>changeAction(label,()=>{check();return edit(kind,key,{key:row.id})},disabled);
        if(change==='removed'){
          return ['—',...cells(kind,row,true),el('strong','warn',titles.removed),op('Вернуть','reset')]
        }
        let status=op(row.enabled?'Включено':'Отключено','toggle');
        status.classList.add(row.enabled?'positive':'dim');
        const actions=line(button('Изменить',()=>editor(kind,row)),writeButton('Копия',()=>editor(kind,{...row,id:uid(),enabled:false})),
          writeButton('Удалить',()=>remove(kind,row)));
        actions.style.gap='5px';
        if(change){
          let info=el('strong','warn',titles[change]);
          if(old){
            actions.append(op('Отменить правку','reset'));
            if(change==='changed'){
              const original=[old.network,old.name,label(old.target), 'метрика '+old.metric,
                old.export?'Mihomo и RouterOS':'Mihomo',old.enabled?'Включено':'Отключено'].filter(Boolean).join(' · ');
              info=define('details','',el('summary','warn',titles.changed),note('Было · '+original))
            }
          }
          status=stack(status,info);status.style.gap='4px'
        }
        let order=i+1;
        if(!['clients','hosts','zones'].includes(kind)){
          const swap=(icon,other)=>changeAction(icon,()=>{
            check();const next=rows.slice();[next[i],next[other]]=[next[other],next[i]];
            return edit('routes','replace',{rows:next})
          },other===undefined);
          const pos=positions.indexOf(i);
          const up=manual?swap('↑',positions[pos-1]):op('↑','up',i===0),down=manual?swap('↓',positions[pos+1]):op('↓','down',i===rows.length-1);
          up.setAttribute('aria-label','Поднять запись '+(i+1));down.setAttribute('aria-label','Опустить запись '+(i+1));
          order=line(String(manual?pos+1:order),up,down);order.style.gap='4px'
        }
        const fields=cells(kind,row);
        if(['clients','routes','rules'].includes(kind)){
          const meter=el('div','hint');
          meter.dataset.traffic=kind;meter.dataset.key=kind==='clients'?row.address:kind==='rules'?row.condition.kind:row.target;
          if(kind==='rules'||kind==='routes')window.ruleIdentity?.bindMeter(meter,
            window.ruleIdentity.uidFor(s,kind==='rules'?'rule':'route',null,i));
          fields[0]=define('div','',fields[0],meter)
        }
        return [order,...fields,status,actions]
      });
      table(id,['№',...headers[kind],'Состояние','Действия'],lines,q||state.value||destination.value?'Совпадений нет':'Нет пользовательских записей');
      if(manual)host.querySelectorAll('tbody tr').forEach((tr,i)=>{
        const [row,,change]=visible[i];
        tr.dataset.routeId=row.id;
        if(change){
          tr.dataset.routeChange=change;
          tr.cells[0].style.boxShadow='inset 3px 0 var(--amber, #e1aa50)'
        }
      })
    };
    return [section,fill]
  }
  function routeBrowser(){
    const filter=input('','IPv4, сеть CIDR, название или маршрут','search');
    filter.maxLength=128;
    const source=select([['','Все источники']]),status=note(''),warning=el('div','negative');
    const host=el('div'),id=prefix+'network-effective-routes';host.id=id;
    status.setAttribute('role','status');warning.setAttribute('role','alert');
    const prev=button('Назад',()=>load(at-1)),next=button('Далее',()=>load(at+1));
    const page=input(1,'','number');page.min='1';page.style.width='6em';page.setAttribute('aria-label','Страница маршрутов');
    const pages=note(''),nav=line(prev,page,pages,next);
    const add=primary(names.routes[2],()=>editor('routes'));
    const audience=routeMember;
    const ingress=audience!=='*'?note('Показана персональная таблица. Общие правила и маршруты не применяются.'):s.capture_error?el('div','negative','Перехват LAN · '+s.capture_error)
      :s.published_scenario_capture?note('Перехват LAN включён. Маршрут для клиентов по сценарию в отдельной таблице RouterOS · 0.0.0.0/0 → '+ip)
      :net.scenario_capture&&!s.pending?el('div','warning',s.router_configured?'Ожидается подтверждение перехвата LAN от RouterOS.':'Для автоматического перехвата LAN настройте подключение к RouterOS.')
      :note('Общий перехват LAN выключен. Для передачи трафика в контейнер нужны отдельные маршруты или политики клиентов.');
    const section=block(spread(el('h2','','Маршруты внутри контейнера'),line(writeButton('Списком',()=>bulk('routes')),add)),
      note(s.pending?'Показан черновик. Изменения вступят в силу после применения.':'Показаны IPv4-сети в порядке обработки ядром.'),
      ingress,
      note('Экспорт отмечается в редакторе правила или ручного маршрута. В таблице показаны настройки экспорта. Действующие записи проверяйте на вкладке RouterOS.'),
      grid(field('Поиск по маршрутам',filter),field('Источник',source)),spread(line(status,button('Сбросить поиск',()=>{filter.value='';source.value='';load()})),nav),warning,host,
      note('Одинаковые сети показаны по первому совпадению. Поиск по IP и CIDR учитывает пересечение сетей. Условия по портам, протоколам и доменам доступны в редакторе сценария.'));
    let at=1,ticket=0,timer;
    function sourceLink(row,scenario){
      const [kind,key]=row.key.split(':');
      if(kind!=='scenario'){
        const item=list(net[kind]).find(r=>r.id===key);
        if(!item)return row.source;
        const action=kind==='rules'?'rule':'route';
        return window.editorLinks?.[action](key,row.source)??button(row.source,()=>editor(kind,item))
      }
      const id=scenario||s.planned||s.active;
      if(row.rule_uid&&s.rule_book?.[row.rule_uid]?.scenario===id)
        return window.editorLinks?.scenarioRule(id,{rule_uid:row.rule_uid,scenario_id:id},row.source)??row.source;
      if(audience!=='*')return window.editorLinks?.scenario(id,row.source)??row.source;
      // The server keys this row by the zero-based position in view.rules.
      // System prefix and client dispatch entries have no editable rule.
      const index=Number(key),rule=list(s.rules)[index];
      if(!rule||index<Number(net.route_start||0)+list(net.route_owners).length)
        return window.editorLinks?.scenario(id,row.source)??button(row.source,()=>openSettings());
      const ref={index:index+1,kind:rule.type,payload:rule.payload,target:rule.target,table:''};
      return window.editorLinks?.scenarioRule(id,ref,row.source)??button(row.source,()=>openSettings())
    }
    function render(data){
      const selected=source.value,options=[['','Все источники'],...list(data.sources)];
      source.replaceChildren(...options.map(asOption));source.value=selected;
      at=data.page;
      const count=Math.max(1,Math.ceil(data.count/data.size)),issues=list(data.warnings);
      status.textContent=(issues.length?'Найдено в доступных наборах':'Найдено')+' · '+data.count;
      warning.hidden=!issues.length;warning.textContent=issues.join(' · ');
      page.value=at;page.max=count;pages.textContent='из '+count;
      nav.hidden=count<=1;prev.disabled=at<=1;next.disabled=at>=count;
      const rows=list(data.rows).map(row=>{
        const item=sourceLink(row,data.scenario_id);
        const metric=row.metric??'По порядку';
        const exported=el('span',row.router_metric!=null?'positive':'dim',row.router_metric!=null?'Да · '+row.router_metric:'Нет');
        exported.title=row.router_metric!=null?'Метрика RouterOS · '+row.router_metric:'Для этой сети отдельный экспорт не задан';
        const title=data.scenario||'Текущий сценарий';
        const scenario=window.editorLinks?.scenario(data.scenario_id||s.planned||s.active,title)??button(title,()=>openSettings());
        const destination=el('span','',routeCaption(row.target,row.pool||label(row.target)));destination.title=routeCaption(row.target);
        return [row.order,el('b','',row.network),scenario,item,destination,metric,exported]
      });
      table(id,['№ правила','Сеть','Сценарий','Источник / название','Маршрут','Метрика','Экспорт'],rows,'Нет маршрутов по заданному запросу')
    }
    async function load(n=1){
      clearTimeout(timer);
      const seq=++ticket;
      prev.disabled=next.disabled=true;status.textContent='Читаем сети…';warning.hidden=true;
      try{
        const data=await run('routes_page',{client:audience,page:n,query:filter.value.trim(),source:source.value});
        if(ticket!==seq||!section.isConnected)return;
        if(data.page>1&&!data.rows.length)return load(Math.max(1,Math.ceil(data.count/data.size)));
        render(data)
      }catch(e){
        if(ticket!==seq||!section.isConnected)return;
        host.replaceChildren();nav.hidden=true;status.textContent='';warning.hidden=false;warning.textContent=e.message
      }
    }
    source.onchange=()=>load();
    filter.oninput=()=>{ticket++;clearTimeout(timer);timer=setTimeout(()=>load(),300)};
    filter.onkeydown=e=>{if(e.key==='Enter')load()};
    page.onchange=()=>load(Math.max(1,Math.min(Number(page.max),Math.trunc(page.valueAsNumber)||1)));
    page.onkeydown=e=>{if(e.key==='Enter')page.blur()};
    return [section,load]
  }
  function findClient(){
    const ip=input('','10.0.0.35'),output=el('div');output.id=prefix+'network-match-client';
    const test=action('Проверить',async()=>{
      const {client:c}=await run('lookup',{address:ip.value.trim()});
      output.replaceChildren(c?define('div','hint',c.name||c.address,' · ',c.address,' · ',policyCell(c.route)):note('Действуют правила сценария'))
    });
    ip.onkeydown=e=>{if(e.key==='Enter')test.click()};
    return block(el('h2','','Политика по адресу клиента'),line(field('IPv4-адрес',ip),test),output)
  }
  const verbs={pin:'Закрепить',unpin:'Открепить',disable:'Отключить',enable:'Включить'};
  function routePanels(root){
    const choices=participants(s);
    routeMember=choices.has(root._routeMember)?root._routeMember:'*';
    const picker=select([...choices].map(([id,title])=>[id,id==='*'?'Общие':title]),routeMember);
    picker.setAttribute('aria-label','Маршруты для');picker.id='route-client';
    const tabs=el('div','segments'),toolbar=spread(tabs,picker),area=stack();
    toolbar.classList.add('route-toolbar');
    const stacked=stack(toolbar,area);
    const show=i=>{
      root._routeTab=i;picker.hidden=!!i;
      [...tabs.children].forEach((b,j)=>b.setAttribute('aria-pressed',String(i===j)));
      if(i){
        const live=observed();
        area.replaceChildren(live,changes(false),note('Здесь показаны действующие маршруты RouterOS для всего контейнера.'));
        live.querySelector('button').click();return
      }
      const [compiled,load]=routeBrowser();
      const prefs=(root._manualFilters??=new Map());
      if(!prefs.has(routeMember))prefs.set(routeMember,{});
      const [manual,fill]=collection('routes',prefs.get(routeMember));
      const manage=el('details','route-manual');
      const count=manualEntries(list(net.routes)).filter(([r,,,old])=>ruleMembers(r).includes(routeMember)||old&&ruleMembers(old).includes(routeMember)).length;
      manage.append(el('summary','','Управление ручными маршрутами · '+count),manual);
      manage.hidden=!count;
      manage.open=!!root._manageRoutes;
      manage.ontoggle=()=>{if(manage.isConnected){root._manageRoutes=manage.open;if(manage.open)fill()}};
      area.replaceChildren(compiled,manage);
      load();if(manage.open)fill()
    };
    tabs.append(button('В контейнере',()=>show(0)));
    if(connected)tabs.append(button('RouterOS',()=>show(1)));
    picker.onchange=()=>{root._routeMember=routeMember=picker.value;show(0)};
    root.replaceChildren(stacked);
    show(connected&&root._routeTab===1?1:0)
  }
  function routerTable(output,routes){
    const filter=input('','Сеть, таблица, название или комментарий','search');
    const mode=select([['','Все состояния'],['up','Активные'],['down','Неактивные']]);
    const origin=select([['','Все источники'],['local','Ручные'],['rules','Правила'],['protected','Защищённые'],['system','Остальные']]);
    const host=el('div');host.id=output.id+'-table';
    const total=note(''),prev=button('Назад',()=>{at--;paint()}),next=button('Далее',()=>{at++;paint()});
    const lookup=new Map(),manual=new Map();
    // RouterOS still contains the applied rows. Link to the current draft by
    // ID, even after a rename, prefix change, disabled export or deletion.
    for(const [row,,change,old] of manualEntries(list(net.routes))){
      if(old?.export&&old.enabled)manual.set(old.network.includes('/')?old.network:old.network+'/32',{row,change,old})
    }
    function indexRule(c,row){
      if(c.kind==='OR')for(const sub of c.children)indexRule(sub,row);
      if(c.kind==='IP-CIDR'&&!c.value.includes(':'))lookup.set(c.value.includes('/')?c.value:c.value+'/32',row);
    }
    for(const row of net.rules)if(row.export&&row.enabled)indexRule(row.condition,row);
    const all=list(routes).map(r=>{
      const managed=r.managed_export||r.comment==='uvpn-main: native route';
      const entry=managed&&manual.get(r.network);
      const item=managed?(entry?.row||lookup.get(r.network)):null;
      const clients=list(r.scope?.clients);
      const source=item?((entry?.old||item).name||'Вручную'):r.network==='198.18.0.0/16'?'FakeIP · защищён':
        r.scenario_export?'Маршрут сценария':
        r.scope?.general?(clients.length?'Общий сценарий и отдельные клиенты':'Общий сценарий LAN'):
        clients.length?'Только отдельные клиенты':
        r.network==='0.0.0.0/0'?'Перехват трафика · защищён':'RouterOS';
      const kind=item?.condition?'rules':item?'local':source==='RouterOS'?'system':'protected';
      return {r,source,item,kind,change:entry?.change,key:[r.network,r.table,r.comment,source,item?.name,...clients].join(' ').toLowerCase()}
    });
    let at=0;
    function paint(){
      const q=filter.value.trim().toLowerCase();
      const range=routeRange(q);
      const found=all.filter(({r,key,kind})=>(!mode.value||r.active===(mode.value==='up'))&&
        (!origin.value||origin.value===kind)&&(range?overlapsRoute(range,r.network):key.includes(q)));
      const size=50,pages=Math.max(1,Math.ceil(found.length/size));
      at=Math.min(pages-1,Math.max(0,at));prev.disabled=!at;next.disabled=at+1===pages;
      total.textContent='Найдено · '+found.length+' из '+all.length+' · '+(at+1)+' / '+pages;
      const rows=found.slice(at*size,at*size+size).map(({r,source,item,change})=>{
        let origin=source,status=r.active?'Активен':'Неактивен';
        const clients=list(r.scope?.clients);
        if(clients.length){
          const names=note(clients.join(', '));
          origin=stack(el('span','',source),clients.length<=3?names:
            define('details','',el('summary','hint','Клиенты · '+clients.length),names))
        }
        if(change==='removed'){
          origin=line(source,changeAction('Вернуть',()=>{check();return edit('routes','reset',{key:item.id})}));
          status=stack(status,el('strong','warn','Будет удалён'))
        }else if(item){
          origin=button(source,()=>editor(item.condition?'rules':'routes',item));
          if(change)status=stack(status,el('strong','warn','Изменён в черновике'))
        }
        return [r.network,origin,r.table,r.distance,status,r.comment]
      });
      table(host.id,['Сеть','Источник / название','Таблица','Метрика','Статус','Комментарий'],rows,'Нет маршрутов по заданному запросу')
    }
    filter.oninput=mode.onchange=origin.onchange=()=>{at=0;paint()};
    output.replaceChildren(stack(grid(field('Поиск',filter),field('Состояние',mode),field('Источник',origin)),spread(total,line(prev,next)),host));paint()
  }
  function observed(){
    const output=el('div');output.id=prefix+'network-observed-routes';
    const load=action('Обновить',async()=>{
      const {routes}=await window.moduleRun('router','inspect',{});
      if(output.isConnected)routerTable(output,routes)
    });
    return block(spread(el('h2','','Маршруты RouterOS через контейнер'),load),output)
  }
  function changes(clients){
    const output=el('div');output.id=prefix+'network-diff-'+(clients?'clients':'routes');
    const preview=action('Сравнить с RouterOS',async()=>{
      output.replaceChildren(note('Сверяем действующие правила и черновик…'));
      let result;
      try{result=await run('router_diff')}catch(e){output.replaceChildren();throw e}
      if(!output.isConnected)return;
      table(output.id,['Объект','Адрес','Действие','Было','Будет'],list(result.changes).map(r=>[r.what,r.key,r.action,r.from,r.to]),'Изменений в RouterOS нет')
    });
    return block(spread(el('h2','','Изменения в RouterOS'),preview),
      note('Сравнение не меняет настройки роутера. При применении общего черновика панель повторно проверит правила.'),output)
  }
  function policyExport(){
    const choices=list(net.clients).filter(c=>c.enabled&&c.route!=='RULES');
    const summary=note(s.pending?'Для подготовки файлов сначала примените или отмените общий черновик.':
      choices.length?'Скачайте файлы настройки и отката для ручного импорта на роутере без подключения к панели.':
      'Здесь можно подготовить скрипты после включения индивидуальной политики клиента.');
    function open(){
      check();
      const dlg=modal('Экспорт политик клиентов RouterOS'),picked=new Set(),boxes=stack(),result=stack();
      const download=(file,data)=>{
        const url=URL.createObjectURL(new Blob([data],{type:'text/plain;charset=utf-8'}));
        const link=el('a');link.href=url;link.download=file;document.body.append(link);link.click();link.remove();
        setTimeout(()=>URL.revokeObjectURL(url),2000)
      };
      const checkbox=(name,change)=>{
        const box=input('','','checkbox');
        box.style.cssText='width:18px;min-width:18px;height:18px';
        box.onchange=()=>{result.replaceChildren();change(box.checked)};
        return define('label','flex',box,el('span','',name))
      };
      let dns=false;
      for(const row of choices){
        const separate=!!personalKey(row.route);
        const destination=row.route==='BYPASS'?'В обход ядра · маршрутизация RouterOS':
          separate?'Через контейнер':'Через контейнер · '+label(row.route,'clients');
        const choice=checkbox([row.name,row.address,destination].filter(Boolean).join(' · '),
          enabled=>enabled?picked.add(row.id):picked.delete(row.id));
        // Keep the editor control outside the label so it cannot change the selection.
        boxes.append(separate?line(choice,' · ',policyCell(row.route)):choice)
      }
      boxes.style.cssText='gap:12px;padding:4px';
      const override=checkbox('Перенаправлять DNS выбранных клиентов в контейнер · '+ip+':53',b=>dns=b);
      const preview=primary('Подготовить файлы',dlg.guard(async()=>{
        check();
        const keys=Array.from(picked);
        const capture=dns;
        if(!keys.length)throw new Error('Отметьте хотя бы одного клиента');
        const output=await run('client_rsc',{keys,dns:capture});
        check();
        if(capture!==dns||keys.length!==picked.size||!keys.every(k=>picked.has(k)))throw new Error('Выбор изменился. Подготовьте файлы повторно.');
        const display=area('',12);display.readOnly=true;
        const kind=select([['install','Подключение'],['rollback','Откат']]);
        kind.onchange=()=>{display.value=output[kind.value]};kind.onchange();
        const file='uvpn-clients-'+output.id;
        const networks=el('details');
        networks.append(el('summary','','Адресов в плане · '+output.addresses+' · подсетей · '+output.networks.length));
        for(const row of output.networks)networks.append(note(row.source+' · '+(row.bypass?'RouterOS':ip)));
        result.replaceChildren(networks,field('Просмотр скрипта',kind),display,
          line(button('Скачать откат',()=>download(file+'-rollback.rsc',output.rollback)),
            button('Скачать подключение',()=>download(file+'.rsc',output.install))),
          note('До ручного импорта сохраните оба файла. Откат удаляет только записи с меткой этого плана. Изменения в панели не обновляют правила из файла автоматически.'))
      }));
      dlg.content.append(note('Только IPv4 в LAN. Более точные правила остаются исключениями. В план войдут только отмеченные адреса и сети.'),
        boxes,override,note('Скрипт прервётся при активном FastTrack или конфликте с правилами маршрутизации. При выборе DNS он проверит действующий перехват на порту 53. Перед импортом проверьте настройки в безопасном режиме RouterOS.'),
        line(preview),result);
      dlg.buttons.append(button('Закрыть',dlg.close));dlg.open()
    }
    return block(spread(el('h2','','Ручной экспорт политик RouterOS'),changeAction('Подготовить RSC',open,!!s.pending||!choices.length)),summary)
  }
  function domainList(page){
    const {client,key}=clientScope(s,dnsClients[prefix]);
    const shared=client==='*',editable=shared&&key===(s.planned||s.active);
    const previous=domainPages[prefix+page];
    const prefs=previous?.client===client&&previous.key===key?previous:
      (domainPages[prefix+page]={client,key,opened:!!previous?.opened,query:'',origin:'all',status:'all',page:0});
    const destination=prefix+'network-domains-'+page;
    const output=el('div'),count=note(''),statusText=note(''),navigation=line(),summary=el('summary','', 'Список доменов');
    output.id=destination;
    const labels={all:'Все источники',source:'Из наборов',service:'Из правил',...(shared?{local:'Локальные',deleted:'Удалённые'}:{})};
    const origin=select(Object.entries(labels),prefs.origin);
    const status=select([['all','Все состояния'],['enabled','Включено'],['disabled','Отключено']],prefs.status);
    const search=input(prefs.query,'example.org','search');
    const submit=action('Найти',()=>load(0));
    const bottom=line(),footer=spread(action('Найти',()=>load(0)),bottom);
    footer.hidden=true;
    const details=define('details','dns-domain-panel',summary);
    details.id=prefix+'dns-domains';
    let response=null,pending=false;
    const update=async(op,args={})=>{
      check();if(!editable)throw Error('Для изменений откройте правило или сценарий');
      statusText.textContent='Подготовка набора правил…';
      try{await window.moduleEdit('network','domain_'+op,args)}
      finally{statusText.textContent=''}
    };
    function confirmChange(title,body,op,args={}){
      const dialog=modal(title);dialog.content.append(note(body));
      dialog.save('Сохранить в черновик',()=>update(op,args));dialog.open()
    }
    function add(){
      const dialog=modal('Добавить локальные домены'),value=area('',8);
      value.placeholder='example.org\nexample.net';
      dialog.content.append(field('По одному домену в строке или через точку с запятой',value),note('Правило учитывает поддомены. Исключения для добавленных имён будут сняты.'));
      dialog.save('Сохранить в черновик',()=>update('add',{domain:value.value}));dialog.open()
    }
    function filters(){
      if(!response)return;
      const dialog=modal('Фильтры отображения доменов'),text=area(response.filters||'',5);
      text.placeholder='*.example.org; re:^cdn[0-9]+[.]example[.]net$';text.maxLength=1500;
      dialog.content.append(field('Исключить совпадения · до 30 фильтров через точку с запятой',text),
        note('Маски * и ? и выражения с префиксом re: скрывают совпадения в списке. Правила маршрутизации остаются прежними.'));
      dialog.save('Сохранить в черновик',()=>update('filters',{filters:text.value}));dialog.open()
    }
    async function load(at=0,refresh=false){
      if(pending)return;
      pending=true;reload.disabled=true;
      statusText.textContent=refresh?'Читаем правила и локальные наборы…':'Получаем список…';
      Object.assign(prefs,{query:search.value.trim(),origin:origin.value,status:status.value,page:at});
      try{
        const result=await run('domains',{key,client,query:prefs.query,origin:prefs.origin,status:prefs.status,page:at,refresh});
        if(!details.isConnected)return;
        if(!result.rows.length&&at>0){pending=false;return load(0)}
        response=result;
        count.textContent='Всего '+result.total+' · из наборов '+result.source+' · из правил '+result.direct+
          (shared?' · локальных '+result.local+' · отфильтровано '+result.filtered:'');
        const messages=[];
        if(result.truncated)messages.push('Показана часть списка из-за ограничения памяти.');
        if(result.unavailable?.length)messages.push('Не удалось прочитать · '+result.unavailable.join(', '));
        statusText.classList.toggle('warn',!!messages.length);
        statusText.textContent=messages.join(' ')||(refresh?'Список обновлён из правил и локальных наборов.':'');
        const rows=list(result.rows).map(row=>{
          const actions=line(),ref=window.ruleIdentity?.ruleRef(s,row.rule_uid);
          const title=row.from_set?row.service:ref?.name||labels[row.origin];
          const links=window.editorLinks;
          let source=title;
          if(ref?.kind==='rule')source=links?.rule(ref.id,title)||title;
          else if(ref?.kind==='scenarioRule')source=links?.scenarioRule(ref.id,{rule_uid:row.rule_uid,scenario_id:ref.id},title)||title;
          else if(!ref&&row.rule_uid&&row.origin!=='local')source=links?.scenario(key,title)||title;
          const mode=select([['inherit','Как в сценарии'],['FakeIP','FakeIP'],['RealIP','RealIP'],['NODOMAIN','NXDOMAIN']],row.mode);
          writeControl(mode);mode.setAttribute('aria-label','Ответ DNS для '+row.domain);
          mode.onchange=async()=>{mode.disabled=true;try{await update('dns',{domain:row.domain,mode:mode.value})}
            catch(e){mode.value=row.mode;toast(e.message,true)}finally{mode.disabled=false}};
          if(editable&&row.valid&&row.editable){
            actions.append(changeAction(row.enabled?'Исключить':row.origin==='deleted'?'Вернуть':'Включить',
              ()=>update(row.enabled?'disable':'enable',{domain:row.domain,from_set:row.from_set})));
            if(row.origin!=='deleted')actions.append(writeButton('Удалить',()=>confirmChange('Удалить домен?',row.domain,'delete',{domain:row.domain,from_set:row.from_set})))
          }
          if(row.valid&&key===(shared?s.active:personalKey(s.network.clients.find(v=>v.id===client)?.route)?.[1])&&(!s.pending||shared)){
            actions.append(changeAction('Проверить',async()=>{
              const answer=await run('dns',{domain:row.domain,type:'A',...(shared?{server:'listener'}:{server:'client',client})});
              statusText.textContent=row.domain+' · '+(answer.answers.join(', ')||'DNS-код '+answer.status)+' · '+answer.ms+' мс'
            }));
          }
          return [row.domain,source,row.pattern?'Шаблон':row.enabled?'Включено':'Отключено',
            editable&&row.valid?mode:row.mode==='inherit'?'Как в сценарии':row.mode,actions]
        });
        table(destination,['Домен','Источник','Статус','Ответ DNS','Действия'],rows,'Нет подходящих доменов');
        const pages=Math.max(1,Math.ceil(result.found/25));
        for(const bar of [navigation,bottom]){
          const go=async n=>{await load(n);if(bar===bottom)navigation.scrollIntoView({block:'center'})};
          bar.replaceChildren(action('Назад',()=>go(at-1),at===0),note((at+1)+' / '+pages+' · найдено '+result.found),
            action('Далее',()=>go(at+1),at+1>=pages));
        }
        footer.hidden=pages<=1;
        configure.disabled=false;
      }catch(e){
        response=null;configure.disabled=true;count.textContent='';output.replaceChildren();
        navigation.replaceChildren();footer.hidden=true;statusText.textContent=e.message
      }finally{pending=false;reload.disabled=false}
    }
    const configure=button('Фильтры',filters,true);
    const reload=button('Обновить',()=>load(0,true));reload.className='primary';
    const tools=line(reload);
    if(editable)tools.append(writeButton('Добавить домены',add),configure);
    if(editable&&net.domains)tools.append(writeButton('Вернуть настройки профиля',()=>confirmChange('Отменить изменения списка?',
      'Будут сброшены локальные дополнения, исключения и DNS-ответы этого редактора.','reset')));
    const context=note('Правила и локальные наборы · '+(shared?'Общие':participants(s).get(client))+' · '+
      (list(s.scenarios).find(i=>i.id===key)?.name||key)+(s.pending?' · Черновик':''));
    search.onkeydown=e=>{if(e.key==='Enter')submit.click()};
    origin.onchange=status.onchange=()=>load(0);
    const content=stack(spread(context,tools),count,grid(field('Домен или часть имени',search),field('Источник',origin),field('Состояние',status)),spread(submit,navigation),statusText,output,footer);
    details.append(content);
    details.ontoggle=()=>{prefs.opened=details.open;if(details.open&&!response)load(prefs.page)};
    details.open=prefs.opened;
    return details
  }
  function diagnostics(groupActions){
    const client=dnsMember();
    const addresses=client!=='*'?[['client',participants(s).get(client)]]:[['core','Mihomo · API'],['listener','Mihomo · DNS'],['router','RouterOS']];
    const groups=new Map();
    if(client==='*')net.groups.forEach((g,i)=>{
      if(g.route!=='DIRECT')return;
      g.addresses.forEach((a,j)=>{
        if(/^(tls:|quic:|system|rcode:)|#h3(?:=true)?$/i.test(a))return;
        const key='dns-'+i+'-'+j;addresses.push([key,g.name+' · '+a]);groups.set(key,{server:g.id,index:j})
      })
    });
    const domain=input('','example.org'),kind=select([['A','A · IPv4'],['AAAA','AAAA · IPv6']]);
    const output=el('div');output.id=prefix+'network-dns-results';
    const test=changeAction('Проверить DNS',async()=>{
      const name=domain.value.trim(),type=kind.value;
      if(!name){domain.focus();output.replaceChildren(el('div','dns-error','Введите доменное имя.'));return}
      const items=addresses.map(([,label])=>[name,label,'Проверяем…','—','—','—']);
      const show=()=>{if(output.isConnected)table(output.id,['Домен','Источник','Статус','Адреса','Режим','Время'],items)};
      show();
      let next=0;
      async function worker(){
        while(next<addresses.length&&output.isConnected){
          const index=next++,[server,label]=addresses[index];
          try{
            const data=await run('dns',{domain:name,type,...(groups.get(server)||{server}),...(client!=='*'?{client}:{})});
            const status={0:'NOERROR',1:'FORMERR',2:'SERVFAIL',3:'NXDOMAIN',5:'REFUSED'}[data.status]||String(data.status);
            const answers=list(data.answers);
            items[index]=[name,label,status,answers.join(', ')||'Нет адресов',answers.length?(data.fake_ip?'FakeIP':'RealIP'):'—',data.ms+' мс'];
          }catch(e){items[index]=[name,label,'Ошибка',e.message,'—','—']}
          show();
        }
      }
      await Promise.all(Array.from({length:Math.min(4,addresses.length)},worker));
    });
    const counts=el('div','hint');
    const showCache=async()=>{
      const snapshot=await run('cache');
      counts.textContent='Последовательные DNS-группы · '+snapshot.entries+' / '+snapshot.limit+' записей · '+
        size(snapshot.bytes)+' / '+size(snapshot.max_bytes)+' · до '+snapshot.max_ttl+' с · из кеша '+snapshot.hits+' · обращений к серверам '+snapshot.misses
    };
    const stats=action('Состояние кеша групп',showCache);
    const clear=changeAction('Очистить кеш DNS',async()=>{await run('flush');await showCache();toast('Кеш DNS ядра и групп очищен')});
    if(!window.inFirstSetup?.())groupActions.append(clear);
    domain.onkeydown=e=>{if(e.key==='Enter')test.click()};
    if(client!=='*')return dnsTool('diagnostics',el('h2','','Проверка DNS'),note('Проверяется действующий DNS выбранного клиента без учёта черновика.'),
      grid(field('Домен',domain),field('Тип записи',kind)),line(test),output);
    return dnsTool('diagnostics',el('h2','','Проверка DNS'),line(stats),counts,note('Запрос отправляется сразу во все доступные источники по действующей конфигурации. Ответ клиенту с учётом FakeIP показан в строке Mihomo · DNS.'),
      grid(field('Домен',domain),field('Тип записи',kind)),line(test),output)
  }
  return (page,root)=>{
    if(page==='rules'&&!prefix){root.replaceChildren();return}
    if(page==='routes')return routePanels(root);
    if(page==='clients')return window.renderClientPage(root,{
      s,embedded:!!prefix,choices:clientOptions,personal,policyCell,edit,run,editor,bulk,meters:clientsInRange(s.traffic),
      find:findClient,changes:()=>changes(true),policyExport
    });
    if(page==='dns')return dnsWorkspace(root,page);
    const [rules,fill]=collection('rules');
    root.replaceChildren(stack(rules));fill()
  }
}
// Totals for an address range describe all matching clients, even if a more
// specific policy currently overrides one address. Never sum policy rows.
function clientsInRange(traffic){
  const ip=value=>{
    const bytes=value.trim().split('.');
    return bytes.length===4&&bytes.every(x=>/^\d{1,3}$/.test(x)&&Number(x)<256)
      ?bytes.reduce((n,x)=>n*256+Number(x),0):NaN
  };
  const clients=traffic?.clients||{},live=traffic?.live||{};
  let samples=null;
  return key=>{
    if(!/[-\/]/.test(key))return clients[key]&&{...clients[key],active:live[key]||0};
    if(!samples){
      samples=Array.from(new Set([...Object.keys(clients),...Object.keys(live)]),name=>
        [ip(name),clients[name]||{},live[name]||0])
    }
    const [a,b]=key.split(/[-\/]/),start=ip(a),end=key.includes('/')?start+2**(32-Number(b)):ip(b)+1;
    let download=0,upload=0,active=0,matched=false;
    for(const [address,row,count] of samples)if(address>=start&&address<end){
      matched=true;download+=row.download||0;upload+=row.upload||0;active+=count
    }
    return matched&&{download,upload,active,range:true}
  }
}
window.scenarioDNS={
  fill(ctx,data,version){
    const host=byId('scenario-dns');host.classList.add('stack');
    Object.assign(this,createContext(state,'',false,true)(host,ctx,data,version.key,true))
  }
};
window.serviceRuleActions=(s,scope)=>createContext(s,'',true,false,scope);
window.renderNetwork=(s,page,embedded=null)=>{
  if(!['routes','clients','rules','dns'].includes(page) || !s.network)return;
  const root=embedded||byId(page==='dns'||page==='rules'?page+'-extra':page);
  if(!root)return;
  const key=JSON.stringify([s.active,page==='dns'&&[s.planned,s.draft?.mode,s.settings?.mode,s.pending],s.network,s.veth?.cidr,s.veth?.gateway,s.revision,!!s.router_configured,(page==='clients'||page==='routes')&&!!s.pending]);
  if(page==='clients'||root._network!==key){createContext(s,embedded?'wizard-':'')(page,root);root._network=key}
  if(page==='clients')return; // Counters also update on client-side filter and page changes.
  const meters=page==='rules'&&!embedded?byId('rule-table'):root;
  for(const node of meters.querySelectorAll('[data-traffic]')){
    const {traffic,key}=node.dataset,stats=s.traffic?.[traffic]?.[key];
    const label=traffic==='routes'?'По каналу · ':traffic==='rules'?'По типу · ':stats?.range?'По диапазону · ':'';
    node.textContent=stats?label+'↓ '+size(stats.download)+' / ↑ '+size(stats.upload):''
  }
};
})();
