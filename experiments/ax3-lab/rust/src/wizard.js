// First run keeps one server-side draft until the final review.
(()=>{
'use strict';
const pages=['RouterOS','VPN','Основной маршрут','Сценарии','DNS','Клиенты','Проверка и применение'];
const make=(tag,cls,...kids)=>{const e=el(tag,cls);e.append(...kids);return e};
const line=(...kids)=>make('div','flex wrap',...kids);
const spread=(...kids)=>make('div','spread',...kids);
const stack=(...kids)=>make('div','stack',...kids);
const panel=(...kids)=>make('div','box list stack',...kids);
const hint=v=>el('div','hint',v);
const heading=v=>el('h2','',v);
const field=(label,control)=>make('label','form-field',hint(label),control);
function pick(rows,value){
  const c=el('select');c.append(...rows.map(([key,name])=>new Option(name,key)));if(value!=null)c.value=value;return c
}
const mutate=(...args)=>writeControl(act(...args));
function act(text,fn,disabled=false,main=false){
  const ctl=button(text,async()=>{
    if(ctl.disabled)return;
    ctl.disabled=true;const original=ctl.textContent;ctl.textContent='Подождите…';
    try{await fn(ctl)}catch(error){toast(error.message,true)}
    finally{ctl.disabled=disabled;if(ctl.textContent==='Подождите…')ctl.textContent=original}
  },disabled);
  if(main)ctl.classList.add('primary');return ctl
}
const run=(module,action,args={})=>window.moduleRun(module,action,args);
async function save(module,action,args){
  const out=await window.moduleEdit(module,action,args);
  toast(out.message||(out.applied?'Изменения применены':'Изменения в черновике'))
}
const number=v=>v==null||v===''||!Number.isFinite(Number(v))?null:Number(v);
const bytes=v=>size(number(v));
const unit=(v,suffix)=>number(v)===null?'—':fmt(Number(v))+suffix;
const caption=item=>item?.name||item?.label||item?.id||'Сценарий';
const nodeLabel=n=>[n.subscription,n.label||n.name].filter(Boolean).join(' · ');
const channels=v=>{
  const names=new Map(list(v.nodes).map(r=>[r.channel||'CHANNEL-'+r.name,nodeLabel(r)]));
  const options=list(v.channels).map(k=>[k,routeCaption(k,names.get(k)||list(v.targets).find(t=>t.value===k)?.label||
    ({TRANSIT:'Через роутер',DIRECT:'Напрямую',REJECT:'Заблокировать'}[k]||k))]);
  for(const entry of list(v.scenarios).filter(i=>!i.custom&&!i.builtin&&i.profile)){
    if(!options.some(([k])=>k==='CHANNEL-'+entry.profile))options.push(['profile:'+entry.id,caption(entry)+' · вместе со сценарием'])
  }
  return options
};
const planned=v=>list(v.scenarios).find(i=>i.id===(v.planned||v.active));
const plannedLink=v=>{
  const scene=planned(v),name=caption(scene);
  return scene&&window.editorLinks?window.editorLinks.scenario(scene.id,name):name
};
const selected=v=>channels(v).find(([k])=>k===v.preferred)?.[1]||v.preferred||'—';
const host=()=>$('wizard');
const tableBox=id=>{const box=el('div');box.id='wizard-'+id;return box};
const fresh=()=>latest||{};
const stateKey=v=>JSON.stringify([v.revision,v.active,v.planned,v.pending,v.quick_setup_id,v.channel,v.router_configured,v.published_scenario_capture,v.veth,!!waiting]);
const stateStore='uvpn-lab-wizard-step',installStore='uvpnc-wizard-installation';
let step=0;
try{const saved=Number(sessionStorage.getItem(stateStore));if(Number.isInteger(saved)&&saved>=0&&saved<pages.length)step=saved}catch{}
let latest=null,router=null,report=null,last='',forced='',deferred=false,device='',vpnStep=null;
// Both the wizard and Core settings open the same editor. Keep the token in
// memory only. Once a change is submitted we only read status, never retry it.
const vethStore='uvpnc.veth-change';
let waiting=null,pollVeth,posting=false;
try{
  const saved=JSON.parse(sessionStorage.getItem(vethStore));
  if(saved&&typeof saved.id==='string'&&Number.isFinite(saved.since))waiting=saved
}catch{}
function track(change){
  waiting=change;
  try{
    if(change)sessionStorage.setItem(vethStore,JSON.stringify(change));
    else sessionStorage.removeItem(vethStore)
  }catch{}
}
function vethNotice(message,kind='warn',action){
  const host=$('veth-progress');
  if(!stamp('veth-progress',[message,kind,!!action]))return;
  host.hidden=!message;
  if(!message)return;
  host.replaceChildren(el('span',kind,message));
  if(action)host.append(action)
}
function followVeth(disconnected=false){
  clearTimeout(pollVeth);
  if(waiting?.manual&&!disconnected){
    const id=waiting.id;
    const cancel=writeButton('Отменить заявку',async()=>{
      if(!waiting||waiting.id!==id)return;
      cancel.disabled=true;
      try{
        await run('system','veth-cancel',{id});
        clearTimeout(pollVeth);track(null);vethNotice('');await refresh(true)
      }catch{cancel.disabled=false;refresh(true)}
    });
    vethNotice('Подтвердите в терминале RouterOS командой /system script run uvpn-main-veth-change','warn',cancel);
    pollVeth=setTimeout(()=>refresh(true),4000);
    return
  }
  const retry=Date.now()-waiting.since>120000;
  vethNotice(retry?'Изменения пока не подтверждены. Проверьте доступность панели.':
    disconnected?'Ожидаем восстановления связи с панелью…':'Меняем настройки контейнера. Ожидаем подтверждения от RouterOS…',
    'warn',retry?button('Проверить повторно',()=>refresh(true)):null);
  if(!posting)pollVeth=setTimeout(()=>refresh(true),retry?15000:2500)
}
window.observeVeth=v=>{
  if(posting)return;
  const change=v?.change,id=change?.id;
  if(!waiting&&change?.state==='pending')track({id:id||'',manual:!!change.manual,since:Date.now()});
  if(!waiting)return;
  if(!v)return followVeth(true);
  // A stale status response must not complete a new request. An interrupted
  // POST has no id; wait for a new server-side operation before accepting it.
  const matches=id&&(waiting.id?waiting.id===id:id!==waiting.before);
  if(matches&&change.state==='pending'&&(!waiting.id||!!waiting.manual!==!!change.manual))track({...waiting,id,manual:!!change.manual});
  if(matches&&['applied','failed'].includes(change.state)){
    clearTimeout(pollVeth);
    const failed=change.state==='failed',message=waiting.profile?(failed?'Не удалось изменить настройки контейнера.':'Настройки контейнера изменены.'):(failed?'Не удалось изменить сеть VETH.':'Сеть VETH изменена.');
    const same=(!waiting.cidr||waiting.cidr===v.cidr&&waiting.gateway===v.gateway)&&(!waiting.profile||sameProfile(waiting.profile,v.profile));
    const mismatch=waiting.profile?'Проверьте текущие настройки контейнера.':'Адрес VETH отличается от выбранного.';
    track(null);
    const detail=failed&&change.message?' · '+change.message:'';
    vethNotice((same||failed?message:mismatch)+detail+' · '+v.cidr,
      failed?'negative':same?'positive':'warn',button('Закрыть',()=>vethNotice('')));
    router=report=null;
    return
  }
  if(change?.state!=='pending'&&Date.now()-waiting.since>120000){
    clearTimeout(pollVeth);track(null);
    vethNotice('Нет подтверждения изменения. Проверьте текущий адрес VETH.'+' · '+v.cidr,
      'warn',button('Закрыть',()=>vethNotice('')));
    return
  }
  followVeth()
};
if(waiting)followVeth(true);

function validateVeth(cidr,gateway){
  function ipv4(text){
    const parts=text.split('.');
    if(parts.length!==4||!parts.every(p=>/^(0|[1-9]\d{0,2})$/.test(p)&&+p<=255))return null;
    return parts.reduce((address,octet)=>address*256+Number(octet),0)
  }
  const [ip,prefix]=cidr.split('/');
  const address=ipv4(ip),mask=Number(prefix);
  if(address===null||!/^[^/]+\/(?:[89]|[12]\d|30)$/.test(cidr))return 'Укажите IPv4-адрес контейнера с маской от /8 до /30.';
  const width=2**(32-mask),first=address-address%width,last=first+width-1;
  if(![['10.0.0.0',8],['172.16.0.0',12],['192.168.0.0',16]].some(([start,bits])=>
    mask>=bits&&first>=ipv4(start)&&last<ipv4(start)+2**(32-bits)))return 'Вся подсеть должна быть внутри 10.0.0.0/8, 172.16.0.0/12 или 192.168.0.0/16.';
  if(address===first||address===last)return 'Адрес сети и широковещательный адрес нельзя назначить контейнеру.';
  if(gateway){
    const gw=ipv4(gateway);
    if(gw===null||gw<=first||gw>=last)return 'Укажите адрес узла из той же подсети для шлюза.';
    if(gw===address)return 'Адрес контейнера и шлюз должны различаться.'
  }
}
const profileFields=[
  ['container','Имя контейнера','universal-vpn-core'],['user','Пользователь REST','uvpn-main-panel'],
  ['veth','Интерфейс VETH','uvpn-main-veth'],['bridge','Мост контейнера','uvpn-main-br'],
  ['mount','Список монтирования','uvpn-main'],['env','Список переменных','uvpn-main'],
  ['lan','Список адресов клиентов LAN','uvpn-main-lan']
];
const sameProfile=(a,b)=>profileFields.every(([key])=>a?.[key]===b?.[key]);
window.profileFieldLabel=key=>profileFields.find(row=>row[0]===key)?.[1]||key;
window.trackProfileRepair=result=>{
  track({id:result.id,manual:!!result.manual,profile:state.veth?.profile,since:Date.now()});
  followVeth();render()
};
function profileUpdate(dialog,current){
  const t=(ru,en)=>window.panelI18n?.language==='en'?en:ru;
  const area=make('section','box stack profile-update');
  area.dataset.write='';
  const message=hint('');
  message.setAttribute('role','status');
  const controls=line(),details=stack();
  area.append(el('h3','',t('Компоненты RouterOS','RouterOS components')),message,details,controls);
  let timer=0,active=false,generation=0,command='',since=0;
  const schedule=()=>{clearTimeout(timer);if(dialog.open&&Date.now()-since<300000)timer=setTimeout(()=>read(),4000)};
  const refresh=()=>act(t('Проверить состояние','Check status'),()=>read());
  function showCommand(text){
    const code=el('textarea','');code.className='profile-terminal';code.rows=5;code.readOnly=true;
    code.setAttribute('aria-label',t('Команда для WinBox','WinBox command'));
    code.spellcheck=false;code.value=text;code.style.cssText='width:100%;font:13px/1.45 monospace;overflow-wrap:anywhere;resize:vertical';
    const result=hint('');
    const copy=act(t('Копировать команду','Copy command'),async()=>{
      code.focus();code.select();let ok=false;
      try{await navigator.clipboard.writeText(text);ok=true}catch{try{ok=document.execCommand('copy')}catch{}}
      result.textContent=ok?t('Скопировано. Вставьте в терминал WinBox и нажмите Enter.','Copied. Paste into the WinBox terminal and press Enter.'):t('Команда выделена. Скопируйте её вручную.','The command is selected. Copy it manually.')
    });
    details.replaceChildren(code,line(copy),result);
  }
  function draw(data){
    if(!dialog.open)return;
    clearTimeout(timer);
    const phase=data.phase;
    if(phase==='ready'||phase==='running')current.profile_pending=true;
    if(phase!=='ready'||data.command!==command){details.replaceChildren();command=''}
    controls.replaceChildren();
    if(phase==='ready'||phase==='running'){
      const manual=phase==='ready'&&data.command;
      message.textContent=manual?t('Файлы проверены. Для подтверждения откройте WinBox → Терминал и выполните команду один раз. Контейнер перезапустится.','Files verified. Run this command once in WinBox → Terminal to approve the change. The container will restart.'):
        t('Ожидаем подтверждения запуска панели и подключения к RouterOS. Не выключайте питание.','Waiting for the panel to start and reconnect to RouterOS. Keep power connected.');
      if(manual&&command!==data.command){command=data.command;showCommand(command)}
      controls.append(refresh());schedule();return
    }
    if(phase==='ok'){
      message.textContent=t('Профиль включён. Откройте настройки контейнера заново, чтобы изменить имена.','Profile enabled. Reopen container settings to edit the names.');
      controls.append(act(t('Обновить страницу','Reload page'),()=>location.reload()));return
    }
    if(phase==='manual'){
      message.textContent=t('Не удалось подтвердить восстановление. Проверьте журнал RouterOS. Резервная копия находится в ','Recovery unconfirmed. Check the RouterOS log. Backup directory is ')+data.dir;
      controls.append(refresh());return
    }
    if(phase==='preview'){
      message.textContent=t('Проверена установка ','Verified installation ')+data.version+t('. Сохраним прежний обработчик и скрипты, обновим их и перезапустим контейнер. VPN временно отключится. При ошибке запуска RouterOS попытается вернуть прежние файлы.','. The previous worker and scripts will be backed up. The container will restart and VPN connections will briefly drop. RouterOS will attempt to restore the previous files on a startup failure.');
      details.append(hint(data.manual?t('Потребуется одна команда подтверждения в WinBox. Пароль в панели вводить не нужно.','One WinBox confirmation command is required. No router password is needed here.'):t('Права RouterOS позволяют выполнить обновление из панели.','RouterOS permissions allow an update from this panel.')));
      controls.append(act(data.manual?t('Подготовить команду','Prepare command'):t('Обновить и перезапустить','Update and restart'),()=>read('profile-prepare',{confirm:true,token:data.token}),false,true));return
    }
    message.textContent=phase?.startsWith('restored-')?t('Обновление не удалось. Прежние компоненты восстановлены. Проверьте журнал RouterOS.','Update failed. Previous components restored. Check the RouterOS log.'):
      t('Для изменения имён обновите обработчик на роутере. Проверка не меняет настройки.','Update the router worker to enable renaming. The check is read-only.');
    controls.append(act(t('Обновить компоненты RouterOS','Update RouterOS components'),()=>read('profile-check')))
  }
  async function read(action='profile-result',args={}){
    if(active||!dialog.open)return;
    active=true;const id=++generation;
    if(action!=='profile-result'||!since)since=Date.now();
    clearTimeout(timer);
    if(action!=='profile-result')message.textContent=t('Проверяем файлы RouterOS…','Checking RouterOS files…');
    try{
      const data=await run('system',action,args);
      if(id===generation)draw(data)
    }catch(e){
      if(!dialog.open)return;
      message.textContent=e.unconfirmed?t('Связь прервалась. Проверяем результат без повторного запуска…','Connection interrupted. Checking status without replaying the request…'):e.message;
      if(action==='profile-result'||action==='profile-prepare'){controls.replaceChildren(refresh());schedule()}
    }finally{active=false}
  }
  dialog.addEventListener('close',()=>{clearTimeout(timer);generation++},{once:true});
  draw({phase:'idle'});
  if(current.profile_pending)read();
  return area
}
function editVeth(current){
  if(waiting||!current?.managed)return;
  const custom=!!current.profile_managed&&!!current.profile;
  const caption=current.profile?'Настройки контейнера':'Изменить сеть VETH';
  const review=custom?'Проверить и настроить':'Проверить сеть';
  const confirm=custom?'Применить и перезапустить':'Подтвердить смену сети';
  const dialog=el('dialog'),title=heading(caption);
  dialog.id='veth-editor';title.id='veth-title';dialog.setAttribute('aria-labelledby',title.id);
  const ip=el('input'),gw=el('input');
  ip.value=current.cidr;ip.name='cidr';ip.maxLength=18;ip.required=true;ip.autofocus=true;
  gw.value=current.gateway;gw.name='gateway';gw.maxLength=15;gw.placeholder='Автоматически';
  for(const n of [ip,gw]){n.autocomplete='off';n.spellcheck=false}
  const fields=stack(make('div','form-grid',field('IPv4 контейнера / маска',ip),field('Шлюз RouterOS (IPv4)',gw)),
    hint('Укажите частную подсеть с маской от /8 до /30. Оставьте шлюз пустым для автоматического выбора.'));
  const names=new Map();
  if(current.profile){
    const grid=el('div','form-grid');
    for(const [key,label,initial] of profileFields){
      const input=el('input');input.name=key;input.placeholder=initial;input.value=current.profile[key]||initial;
      input.maxLength=31;input.autocomplete='off';input.spellcheck=false;input.readOnly=!custom;
      names.set(key,input);grid.append(field(label,input))
    }
    const note=custom?'Начните с латинской буквы. Допустимы цифры, точка, дефис и подчёркивание. Пустое поле вернёт стандартное имя.':'Для переименования нужен обработчик профиля установки на RouterOS';
    fields.append(make('section','stack profile-names',el('h3','','Имена в RouterOS'),grid,hint(note)))
  }
  const preview=make('div','stack veth-preview'),error=el('div','negative');
  error.setAttribute('role','alert');error.hidden=preview.hidden=true;
  const stop=button('Отмена',()=>dialog.close()),back=button('Назад',()=>reset());
  const check=button(review),apply=button(confirm,()=>submit());
  check.type='submit';check.className=apply.className='primary';back.hidden=apply.hidden=true;
  const actions=make('div','flex wrap veth-actions',stop,back,check,apply);
  const form=make('form','stack dialog-card',title,fields,preview,error,actions);
  let checked=null,working=false;
  function lock(value){
    working=value;
    for(const n of [ip,gw,check,apply,back,...names.values()])n.disabled=value;
    stop.disabled=posting;
    form.setAttribute('aria-busy',String(value))
  }
  function reset(message){
    checked=null;fields.hidden=check.hidden=false;preview.hidden=back.hidden=apply.hidden=true;
    title.textContent=caption;
    error.hidden=!message;error.textContent=message||'';
    ip.focus()
  }
  function changed(){
    const active=state.veth;
    return waiting||!active?.managed||active.cidr!==current.cidr||active.gateway!==current.gateway||!sameProfile(active.profile,current.profile)
  }
  form.onsubmit=async e=>{
    e.preventDefault();
    if(working||checked)return;
    const cidr=ip.value.trim(),gateway=gw.value.trim();
    const problem=validateVeth(cidr,gateway);
    if(problem)return reset(problem);
    if(changed())return reset('Параметры VETH изменились. Откройте редактор заново.');
    const profile={};
    if(custom){
      for(const [key,,initial] of profileFields){
        const input=names.get(key);profile[key]=input.value.trim()||initial;
        if(!/^[A-Za-z][A-Za-z0-9._-]{0,30}$/.test(profile[key])){
          reset('Проверьте имена объектов в профиле установки');input.focus();return
        }
      }
      if(profile.veth===profile.bridge){reset('Имена VETH и моста должны различаться.');names.get('bridge').focus();return}
    }
    const rename=custom&&!sameProfile(profile,current.profile);
    if(!rename&&cidr===current.cidr&&gateway===current.gateway)return reset(custom?'Настройки не изменились.':'Укажите другой адрес или шлюз.');
    const extra=rename?{profile}:{};
    lock(true);error.hidden=true;check.textContent=custom?'Проверяем настройки…':'Проверяем сеть…';
    try{
      const data=await run('system','veth-check',{cidr,gateway,...extra});
      if(!dialog.open)return;
      const {target,token}=data;
      if(!token||!target?.gateway||!target.cidr||changed()||data.current?.cidr!==current.cidr||data.current.gateway!==current.gateway||rename&&(!sameProfile(data.before_profile,current.profile)||!sameProfile(data.profile,profile)))
        throw Error('Параметры VETH изменились. Откройте редактор заново.');
      checked={cidr:target.cidr,gateway:target.gateway,token,...extra};
      const changes=[];
      const pair=(label,from,to)=>{if(from!==to)changes.push(spread(hint(label),el('b','',from+' → '+to)))};
      pair('IPv4 контейнера / маска',current.cidr,target.cidr);
      pair('Шлюз RouterOS (IPv4)',current.gateway,target.gateway);
      pair('Подсеть VETH',current.network,target.network);
      if(rename)for(const [key,label] of profileFields)pair(label,current.profile[key],profile[key]);
      preview.replaceChildren(...changes,
        el('div','warn',data.manual?'Планировщик RouterOS отключён. Для перезапуска потребуется подтверждение в терминале роутера. Панель и VPN будут временно недоступны.':'Изменения вступят в силу сразу. Во время перезапуска контейнера панель и VPN будут временно недоступны.'));
      title.textContent=custom?'Проверьте изменения':'Подтвердите смену сети VETH';
      fields.hidden=check.hidden=true;preview.hidden=back.hidden=apply.hidden=false;
    }catch(err){reset(err.message)}
    finally{lock(false);check.textContent=review;if(dialog.open)(checked?back:ip).focus()}
  };
  async function submit(){
    if(!checked||working)return;
    if(changed())return reset('Параметры VETH изменились. Откройте редактор заново.');
    const {cidr,gateway}=checked;
    posting=true;lock(true);apply.textContent='Применяем…';
    track({id:'',cidr,gateway,profile:checked.profile,before:state.veth.change?.id||'',since:Date.now()});
    try{
      const result=await run('system','veth-apply',checked);
      if(result.id)track({...waiting,id:result.id,manual:!!result.manual})
    }catch(err){
      if(!err.unconfirmed){track(null);reset(err.message);return}
    }finally{
      posting=false;lock(false);apply.textContent=confirm
    }
    dialog.close();followVeth();render()
  }
  dialog.oncancel=e=>{if(posting)e.preventDefault()};
  dialog.onclose=()=>dialog.remove();
  dialog.append(form);document.body.append(dialog);dialog.showModal();
  if(current.profile&&!custom)fields.prepend(profileUpdate(dialog,current))
}
window.renderVethCard=(host,v)=>{
  if(!host)return;
  const key=JSON.stringify([v,!!waiting]);
  if(host._veth===key)return;
  host._veth=key;
  const core=host.id==='core-veth',label=el(core?'h3':'h2','',v?.profile?'Контейнер и сеть':'Сеть контейнера VETH');
  const cell=(key,value)=>make('div','',hint(key),el('b','',value||'—'));
  const info=make('div','veth-info',cell('IPv4 контейнера / маска',v?.cidr),
    cell('Шлюз RouterOS (IPv4)',v?.gateway),cell('Подсеть VETH',v?.network));
  const head=core?make('div','ros-info',label,info):spread(label);
  host.replaceChildren(head);
  if(v?.managed&&!window.inFirstSetup?.())(core?host:head).append(writeButton(v?.profile?'Настройки контейнера':'Изменить сеть',()=>editVeth(v),!!waiting));
  if(!core)host.append(info);
  const notes=core?head:host;
  if(!v?.managed)notes.append(hint('В этой установке панель не управляет сетью VETH. Доступен только просмотр.'));
  if(v?.change?.state==='failed'&&!waiting)notes.append(el('div','negative',v.change.message||'Не удалось изменить сеть VETH.'))
};
function navigate(index){
  step=Math.min(pages.length-1,Math.max(0,index));
  if(step===0)router=null;
  try{sessionStorage.setItem(stateStore,String(step))}catch{}
  paint(true);
  host().scrollIntoView({block:'start'});
}
function navButtons(next){
  const box=line();
  if(step>0)box.append(button('Назад',()=>navigate(step-1)));
  if(step<6)box.append(act('Далее',async()=>{
    const activeStep=step;
    if(next&&!window.readerMode?.active)await next();
    if(step===activeStep)navigate(activeStep+1)
  },false,true));
  return box
}
function card(title,next,...kids){
  return panel(spread(heading(title),navButtons(next)),...kids)
}
let inspection;
async function inspect(){
  if(inspection)return inspection;
  inspection=run('router','inspect').then(value=>{router=value;return value}).finally(()=>{inspection=null});
  return inspection
}
function topology(v){
  const checks=tableBox('resources'),detail=tableBox('topology'),advice=tableBox('capacity');
  const reload=act('Проверить RouterOS',check);
  const intro=hint(v.router_configured?'Подключение настроено. Проверка читает параметры роутера и состояние маршрутов.':'Параметры подключения RouterOS ещё не настроены. Остальные шаги мастера доступны.');
  const service=make('div','box stack');
  window.renderVethCard(service,v.veth);
  const resources=make('details','box stack',el('summary','', 'Параметры RouterOS'),intro,checks);
  const note=make('div','wizard-reboot-note',
    el('strong','warn','После установки рекомендуем один раз перезагрузить роутер.'),' ',
    el('span','','Так кеш установки не будет завышать оценку ОЗУ. Дождитесь запуска контейнера и нажмите «Проверить RouterOS».'));
  note.setAttribute('role','note');
  const result=stack(panel(spread(heading('Ресурсы и подключение'),line(reload,navButtons())),note,advice),resources,service,panel(heading('Путь трафика'),detail));
  async function check(){
    reload.disabled=true;
    advice.replaceChildren(hint('Проверяем параметры RouterOS…'));
    checks.replaceChildren();
    try{
      await inspect();
      if(result.isConnected)draw()
    }catch(error){
      router=null;
      advice.replaceChildren(el('div','warn',error.message||'Не удалось прочитать параметры RouterOS'));
    }finally{reload.disabled=false}
  }
  function draw(){
    const system=typeof dash==='object'?dash.system||{}:{};
    const points=[
      ['Устройство настройки',v.peer||'Адрес не определён'],
      ['Панель',location.host],
      ['RouterOS REST',(v.veth?.gateway||'—')+' · HTTPS 8443'],
      ['Контейнер',(v.veth?.ip||'—')+' · DNS 53'],
      ['Ядро',system.core||'Mihomo'],
      ['Сценарий в черновике',plannedLink(v)],
      ['Выход',selected(v)]
    ];
    table(detail.id,['Участок','Значение'],points);
    if(!router){
      if(v.router_configured)check();
      else advice.replaceChildren(intro.cloneNode(true));
      return
    }
    const r=router,install=r.installation||system;
    window.renderCapacity(advice,{...r,installation:install},v);
    table(checks.id,['Ресурс','Значение'],[
      ['Плата и архитектура',[r.model,r.architecture].filter(Boolean).join(' · ')],['RouterOS',r.version],
      ['Ядра · текущая частота · загрузка',[unit(r.cores,''),unit(r.cpu_mhz,' МГц'),unit(r.cpu_load,' %')].join(' · ')],
      ['ОЗУ роутера · свободно / всего',bytes(r.free_memory)+' / '+bytes(r.total_memory)],
      ['Диск роутера · свободно / всего',bytes(r.free_disk)+' / '+bytes(r.total_disk)],
      ['Хранилище данных · свободно / всего',bytes(install.storage_free)+' / '+bytes(install.storage_total)],
      ['Маршруты через контейнер',list(r.routes).length],
      ['Активный маршрут FakeIP',list(r.routes).some(item=>item.active&&item.network==='198.18.0.0/16')?'Есть':'Не найден']
    ]);
  };
  return [result,draw]
}
// Keep the panel instances when navigating away so that filters, expanded
// profiles and selected rows survive both step changes and status refreshes.
function vpn(v){
  if(!vpnStep){
    const keys=['subscriptions','connections','balancers'];
    const sectionNames=['Подписки','Соединения','Балансировщики'];
    const view=new URL(location.href).searchParams.get('view');
    const storage='uvpn-lab-wizard-vpn';
    let opened=[keys.includes(view)?view:keys[0]];
    try{
      const saved=JSON.parse(sessionStorage.getItem(storage));
      if(Array.isArray(saved)&&(!keys.includes(view)||saved.includes(view)))opened=saved
    }catch{}
    const controls=navButtons(),next=controls.lastElementChild;
    const sections=keys.map((key,i)=>{
      const fold=make('details','box',el('summary','',sectionNames[i]));
      fold.dataset.vpnSection=key;fold.open=opened.includes(key);
      return fold
    });
    const panel=stack(spread(heading('VPN и подписки'),controls),...sections);
    const busy=new Set();
    function sync(){
      next.hidden=fresh().quick_setup_id?!list(fresh().nodes).some(n=>n.enabled):!list(fresh().health_nodes).length||dash.core_online===false;
      next.disabled=busy.size>0;
      sections.forEach(section=>{section.inert=busy.size>0&&!busy.has(section)})
    }
    const renderers=sections.map((section,i)=>{
      const key=keys[i];
      if(key==='balancers'){
        const host=stack();section.append(host);
        return state=>window.renderWizardBalancers(state,host)
      }
      const manager=window.createWizardVPN(key,loading=>{
        if(loading)busy.add(section);else busy.delete(section);
        sync()
      });
      section.append(manager.root);
      return manager.render
    });
    sections.forEach((section,i)=>{
      section.ontoggle=()=>{
        try{sessionStorage.setItem(storage,JSON.stringify(sections.filter(d=>d.open).map(d=>d.dataset.vpnSection)))}catch{}
        if(section.open&&section.isConnected)renderers[i](fresh())
      }
    });
    vpnStep={panel,refresh(state){
      sync();
      sections.forEach((section,i)=>{if(section.open||busy.has(section))renderers[i](state)})
    }}
  }
  return [vpnStep.panel,()=>vpnStep.refresh(v)]
}
async function locked(task){
  if(host().inert)return;
  host().inert=true;
  try{await task()}finally{host().inert=false}
}
function selectOnChange(v,control,saveChoice){
  if(!v.quick_setup_id)return;
  control.onchange=()=>locked(async()=>{
    try{await saveChoice()}
    catch(e){paint(true);toast(e.message,true)}
  })
}
async function choose(v,id,keep){
  if(!id){deferred=true;return}
  deferred=false;
  const previous=forced||(v.quick_setup_id&&list(v.changes?.sections).includes('main_channel')?v.preferred:'');
  if((v.planned||v.active)!==id){
    const args={key:id,keep_channel:!!keep};
    if(v.quick_setup_id&&keep&&previous&&previous===v.preferred&&!previous.startsWith('CHANNEL-profile-'))args.channel=previous;
    await save('scenario','select',args)
  }
  if(!v.quick_setup_id && keep && previous && fresh().preferred!==previous && list(fresh().channels).includes(previous)){
    await save('channel','select',{name:previous})
  }else if(!keep)forced=''
}
function route(v){
  const c=writeControl(pick(channels(v),v.preferred));
  const status=hint('');
  const describe=()=>{
    const item=list(v.nodes).find(n=>c.value===(n.channel||'CHANNEL-'+n.name));
    status.textContent=c.value.startsWith('profile:')?'При выборе канала его сценарий будет предложен на следующем шаге.':
      item?.profile?'В этом соединении есть сценарий. Его можно изменить на следующем шаге.':
      'Выбранный канал используется для правил с основным маршрутом.'
  };
  c.onchange=describe;describe();
  const next=async()=>{
    if(!c.value)throw new Error('Укажите основной маршрут');
    if(c.value.startsWith('profile:'))await choose(v,c.value.slice(8),false);
    else{
      if(v.preferred!==c.value)await save('channel','select',{name:c.value});
      forced=c.value.startsWith('CHANNEL-profile-')?'':c.value
    }
  };
  selectOnChange(v,c,next);
  return [card('Основной маршрут',v.quick_setup_id?null:next,field('Канал или балансировщик',c),status,
    ...(v.quick_setup_id?[]:[line(mutate('Сохранить выбор',next))]))]
}

let preparingScenario='';
function scenario(v){
  const entries=list(v.scenarios);
  const options=entries.map(r=>[r.id,[r.builtin?'Встроенный':r.custom?'Мой сценарий':r.subscription||'Подписка',caption(r)].join(' · ')]);
  const blank=entries.find(r=>r.id==='0000000000000000');
  if(blank)options.find(([key])=>key===blank.id)[1]='Базовый сценарий';
  if(!v.quick_setup_id)options.push(['','Настроить позже']);
  const c=writeControl(pick(options,preparingScenario||(deferred?'':v.planned||v.active)));
  const note=hint(''),tools=line();
  const status=()=>{
    const r=entries.find(x=>x.id===c.value);
    note.textContent=!r?'Сохраним текущие настройки маршрутизации. Вы сможете настроить сценарий в панели.':
      ({all:'Внешние запросы идут через основной маршрут.',blocked:'Заблокированные ресурсы через VPN, остальное напрямую.',
        'outside-ru':'Российские сети и домены напрямую, остальное через основной маршрут.',whitelist:'Исключения из белых списков идут напрямую.'}[r.kind]||
        'Правила, балансировщик и DNS берутся из выбранного профиля.');
    tools.replaceChildren();
    if(['outside-ru','whitelist','blocked'].includes(r?.kind)){
      const ready=r.kind==='blocked'&&v.network?.blocked_ready;
      if(r.kind==='blocked')note.textContent+=ready?' Наборы доменов и сети Telegram готовы.':' Сначала загрузите два списка доменов и сети Telegram.';
      tools.append(mutate(ready?'Обновить GeoDAT':'Подготовить GeoDAT',async()=>{
        preparingScenario=r.id;
        try{await save('geo','preset',{key:r.kind})}finally{preparingScenario=''}
      }))
    }
    if(r&&(v.planned||v.active)===r.id)tools.append(button('Параметры и JSON',()=>openSettings()));
    if(window.wizardFailover)tools.append(mutate('Автопереключение',()=>window.wizardFailover(fresh())))
  };
  c.onchange=status;status();
  const next=()=>choose(v,c.value,true);
  selectOnChange(v,c,next);
  return [card('Сценарии маршрутизации',v.quick_setup_id?null:next,field('Сценарий',c),note,tools,
    ...(v.quick_setup_id?[]:[line(mutate('Сохранить выбор',next))]),hint('Сценарий и канал можно менять независимо, если новый профиль содержит выбранный канал.'))]
}
function network(v,page){
  const n=v.network||{},dns=page==='dns';
  const title=dns?'Группы и режим DNS':'Устройства и политики';
  const extra=stack();
  const box=card(title,null);
  if(dns){
    const settings=v.draft||v.settings;
    const mode=writeControl(pick([['fake-ip','FakeIP'],['redir-host','RealIP']],settings?.mode));
    const storeMode=async()=>{
      const out=await request('native/draft',{id:v.active,revision:v.revision,settings:{...settings,mode:mode.value}});
      await refresh(true);toast(out.message||(out.applied?'Изменения применены':'Режим DNS сохранён в черновике'))
    };
    if(!settings)mode.disabled=true;
    selectOnChange(v,mode,storeMode);
    const saveMode=v.quick_setup_id?[]:[mutate(window.subscriptionScenario?.(v,v.planned||v.active)?'Применить режим':'Сохранить режим',storeMode,!settings)];
    box.append(spread(field('Режим DNS сценария',mode),line(...saveMode,button('Параметры и JSON',()=>openSettings()))),
      hint('Серверы сценария · '+(list(v.dns?.upstreams).join(', ')||'Определяются профилем')),
      hint('Режим DNS · '+(v.dns?.mode==='fake-ip'?'FakeIP':'RealIP')+' · политик '+(n.summary?.policies||0)))
  }else{
    const peer=v.peer,valid=peer&&/^\d{1,3}(?:\.\d{1,3}){3}$/.test(peer);
    const existing=list(n.clients).find(r=>r.address===peer);
    const status=hint(existing?'Политика уже есть в списке.':'Можно добавить это устройство и выбрать для него политику в списке клиентов.');
    const check=act('Проверить политику',async()=>{
      const answer=await run('network','lookup',{address:peer});
      const c=answer.client;
      status.textContent=c?[c.address,c.name||'',window.clientPolicyLabel(v,c.route)].filter(Boolean).join(' · '):
        'Отдельной политики нет. Используются правила сценария.'
    },!valid);
    const add=mutate('Добавить это устройство',()=>save('network','upsert',{kind:'clients',row:{id:'wizard-'+peer.replaceAll('.','-'),name:'Устройство настройки',address:peer,route:'RULES',list:'',enabled:true}}),!valid||!!existing);
    box.append(spread(el('b','',peer||'Адрес устройства не определён'),line(check,add)),status)
  }
  return [stack(box,extra),()=>window.renderNetwork?.(v,page,extra)]
}
const verificationHint='Тестовое ядро проверит маршрут этого устройства к speed.cloudflare.com по черновику и загрузит 1024 байта по HTTPS. Рабочая сеть не изменится.';
async function checkDevice(v,out){
  out.textContent='Проверяем черновик в отдельном ядре Mihomo…';
  try{
    const r=await window.moduleRun('network','setup_probe',{}, {id:v.active,revision:v.revision});
    if(r.revision!==v.revision||r.bytes!==1024)throw Error('Не удалось подтвердить результат проверки');
    const scene=list(v.scenarios).find(i=>i.id===r.scenario);
    const hops=list(r.path?.chains).slice().reverse().join(' → ');
    device=[r.peer,window.clientPolicyLabel?.(v,r.policy)||r.policy,scene&&caption(scene),r.path?.rule,hops,
      'HTTPS 200',r.bytes+' Б',r.ms+' мс'].filter(Boolean).join(' · ')
  }catch(error){device='Ошибка проверки · '+error.message}
  if(stateKey(v)===stateKey(fresh()))out.textContent=device;
  else device=''
}
async function finish(v){
  let allow=false;
  if(v.pending){
    let capture=v.network?.scenario_capture;
    if(Array.isArray(v.network?.check_ipv4)){
      try{capture=(await run('scenario','capture')).scenario_capture}catch{capture=undefined}
    }
    allow=capture!==false;
    if(allow&&!confirm(window.uiText('Весь интернет-трафик LAN может пройти через контейнер. Завершить настройку?')))return
  }
  if(stateKey(v)!==stateKey(fresh()))throw Error('Черновик изменился. Проверьте его перед продолжением.');
  try{
    const out=await request('native/apply',{id:v.active,revision:v.revision,allow_capture:allow,finish_setup:v.quick_setup_id});
    if(out.setup_finished===true)window.leaveSetup();
    toast(out.message||'Настройка завершена')
  }finally{await refresh(true)}
}
let checkingReport='';
async function refreshReport(v){
  const key=stateKey(v);
  if(checkingReport===key)return;
  checkingReport=key;
  const result={key:stateKey(v),errors:[]};
  const fetchPart=async(key,task)=>{
    try{result[key]=await task()}catch(e){result.errors.push(e.message)}
  };
  if(v.quick_setup_id)await fetchPart('review',()=>run('network','setup_review'));
  await fetchPart('router',inspect);
  if(result.router)await fetchPart('diff',()=>run('network','router_diff'));
  if(!v.quick_setup_id)await fetchPart('sets',()=>run('network','rule_counts'));
  await fetchPart('domains',()=>run('network','domains',{page:0}));
  if(checkingReport===key)checkingReport='';
  if(result.key===stateKey(fresh())){report=result;if(step===6)paint(true)}
}
window.leaveSetup=()=>{
  step=0;last='';report=null;vpnStep=null;router=null;
  try{
    sessionStorage.removeItem(stateStore);
    sessionStorage.removeItem(installStore);
    sessionStorage.removeItem('uvpn-lab-wizard-vpn')
  }catch{}
  state.quick_setup_id=null;state.quick_setup_pending=false;device='';forced='';deferred=false;
  if(page==='quick-setup'){
    history.replaceState(null,'','?tab=overview');
    window.route()
  }
};
async function leave(v,action){
  if(v.quick_setup_id&&action==='later')await request('native/quick-setup',{
    id:v.active,revision:v.revision,installation:v.quick_setup_id,action
  });
  window.leaveSetup()
}
function summary(v){
  const box=tableBox('report'),changes=tableBox('edits'),output=hint(device||verificationHint);
  output.id='setup-result';output.setAttribute('role','status');
  const reportNow=report?.key===stateKey(v)?report:null;
  const refresh=act('Обновить отчёт',()=>locked(()=>refreshReport(v)));
  const ready=!v.quick_setup_id||reportNow?.review?.revision===v.revision;
  const buttons=line(refresh,mutate('Проверить это устройство',()=>locked(()=>checkDevice(v,output)),!ready),
    writeButton('Отменить черновик',()=>askDraft('discard'),!v.pending),
    v.quick_setup_id?mutate('Завершить настройку',()=>locked(()=>finish(v)),!ready,true):
      v.pending?mutate('Применить конфигурацию',()=>askDraft('apply'),false,true):
        mutate('Завершить настройку',()=>leave(v,'finish'),false,true));
  const result=card('Проверка и применение',null,buttons,output,box,changes);
  if(!reportNow)result.append(hint(v.quick_setup_id?'Проверяем итоговую конфигурацию…':'Обновите отчёт для сравнения с RouterOS и проверки действующих наборов правил.'));
  else if(reportNow.errors.length)result.append(el('div','warn',Array.from(new Set(reportNow.errors)).join(' · ')));
  result.append(hint('Доменов в наборе и записей в кеше может быть разное количество. Кеш заполняется при фактических запросах.'));
  const draw=()=>{
    const net=v.network||{},stat=net.summary||{},rows=list(net.routes),rules=list(v.rules),providers=list(v.geodata);
    const diff=reportNow?.diff,sets=reportNow?.sets?.counts,domains=reportNow?.domains;
    const edits=list(diff?.changes),manual=edits.filter(r=>r.what==='Маршрут');
    const cnt=t=>manual.filter(r=>r.action===t).length;
    const cache=reportNow?.router||router;
    const fake=list(stat.fake_sets),known=fake.filter(k=>Number.isFinite(sets?.[k]));
    const domainsCount=known.reduce((sum,key)=>sum+sets[key],0);
    const finite=fake.length&&known.length===fake.length?fmt(domainsCount)+' · наборов '+known.length:fake.length?'Наборов '+fake.length+' · требуется отчёт':'Нет наборов с явным FakeIP';
    const items=[
      ['Состояние',v.quick_setup_id?(ready?'Конфигурация проверена':'Ожидает проверки'):v.pending?'Общий черновик':'Изменения применены'],
      ['Сценарий',plannedLink(v)],
      ['Основной маршрут',selected(v)],
      ['Подписки / соединения / включено',[list(v.subs).length,list(v.nodes).length,list(v.nodes).filter(n=>n.enabled).length].join(' / ')],
      ['Правила ядра / наборы',(reportNow?.review?.rules??rules.length)+' / '+(reportNow?.review?.sets??providers.length)],
      ['Ручные маршруты в черновике',rows.length+' · включено '+rows.filter(r=>r.enabled).length],
      ['Из них для RouterOS',rows.filter(r=>r.enabled&&r.export).length],
      ['Действующие маршруты через контейнер',cache?list(cache.routes).length:'Нет данных'],
      ['Ожидают применения в RouterOS',diff?edits.length+' · маршруты +'+cnt('Добавить')+' / изменить '+cnt('Изменить')+' / удалить '+cnt('Удалить'):'Сравнение не выполнено'],
      ['DNS · режим и серверы',(v.dns?.mode==='fake-ip'?'FakeIP':'RealIP')+' · серверов '+(stat.upstreams||0)+' · политик '+(stat.policies||0)],
      ['FakeIP сценария',v.dns?.mode!=='fake-ip'?'Используется RealIP':stat.fake_default?'По умолчанию для всех доменов, кроме исключений':'Явных доменных условий '+(stat.fake_names||0)],
      ...(v.quick_setup_id?[]:[['Доменные правила FakeIP в активном ядре',v.dns?.mode==='fake-ip'?finite:'Используется RealIP']]),
      ['Список доменов',domains?domains.total+' · включено '+domains.enabled:'Нет данных'],
      ['Кеш DNS RouterOS · занято / лимит',cache?.cache_used!=null&&cache?.cache_limit!=null?cache.cache_used+' / '+cache.cache_limit+' КиБ':'Нет данных'],
      ['Политики клиентов / действия DHCP',list(net.clients).length+' / '+list(net.dhcp).length],
      ['Применение политик клиентов',v.router_configured?'Mihomo и RouterOS через REST':'Только Mihomo · RSC для ручного импорта'],
      ['Устройство настройки',v.peer||'Адрес не определён']
    ];
    table(box.id,['Параметр','Значение'],items);
    if(edits.length)table(changes.id,['RouterOS','Адрес','Операция','Было','Будет'],edits.map(i=>[i.what,i.key,i.action,i.from,i.to]))
  };
  return [result,draw]
}
function paint(force=false){
  const v=fresh(),root=host();
  if(!root||!v.active)return;
  const key=stateKey(v)+':'+step;
  if(step===1&&vpnStep&&root.contains(vpnStep.panel)&&!force){
    vpnStep.refresh(v);last=key;return
  }
  if(key===last&&!force)return;
  const tabs=line(...pages.map((title,i)=>{
    const buttonForStep=button(title,()=>navigate(i));
    if(i===step){buttonForStep.classList.add('primary');buttonForStep.setAttribute('aria-current','step')}
    return buttonForStep
  }));
  tabs.setAttribute('aria-label','Этапы настройки');tabs.setAttribute('role','group');
  const [content,draw]=[topology,vpn,route,scenario,v=>network(v,'dns'),v=>network(v,'clients'),summary][step](v);
  const opened=new Set();
  if(step!==1&&!(vpnStep&&root.contains(vpnStep.panel))){
    for(const d of root.querySelectorAll('details[open]'))opened.add(d.querySelector('summary')?.textContent)
  }
  const progress=line(hint('Шаг '+(step+1)+' из '+pages.length));
  if(v.quick_setup_id)progress.append(mutate('Настроить позже',()=>locked(()=>leave(v,'later'))));
  root.replaceChildren(spread(heading('Быстрая настройка'),progress),tabs,
    ...(v.quick_setup_id?[hint('Изменения сохраняются в черновике. На последнем шаге нажмите «Завершить настройку», чтобы применить их вместе.')]:[]),content);
  draw?.();
  if(opened.size)for(const d of root.querySelectorAll('details'))if(opened.has(d.querySelector('summary')?.textContent))d.open=true;
  last=key;
  if(step===6&&v.quick_setup_id&&report?.key!==stateKey(v))void refreshReport(v)
}
window.renderWizard=(v,entered=false)=>{
  if(v.quick_setup_id&&latest?.quick_setup_id!==v.quick_setup_id){
    try{
      if(sessionStorage.getItem(installStore)!==v.quick_setup_id){
        step=0;
        sessionStorage.removeItem(stateStore);
        sessionStorage.removeItem('uvpn-lab-wizard-vpn');
        sessionStorage.setItem(installStore,v.quick_setup_id);
      }
    }catch{step=0}
  }
  if(entered||latest&&(latest.router_configured!==v.router_configured||latest.veth?.cidr!==v.veth?.cidr))router=null;
  if(latest&&stateKey(latest)!==stateKey(v))device='';
  latest=v;paint(entered&&step===0)
};
if(typeof page!=='undefined'&&page==='quick-setup'&&typeof state!=='undefined')window.renderWizard(state);
})();
