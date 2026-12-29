// Public view, local sign-in and administrator-only user management.
// Render data as text. Credentials go only to /api/auth, never to the work queue.
(()=>{
'use strict';
const byId=id=>document.getElementById(id);
const main=byId('access-main');
const admin=byId('security');
const node=(tag,cls,...kids)=>{
  const e=document.createElement(tag);
  if(cls)e.className=cls;
  e.append(...kids);
  return e
};
const btn=(title,fn,cls='')=>{
  const b=node('button',cls,title);b.type='button';b.onclick=fn;return b
};
let english=document.documentElement.lang==='en';
try{english=localStorage.getItem('uvpnc.language')==='en'}catch{}
const t=(ru,en)=>english?en:ru;
const roleTitle=role=>role==='full'?t('Полный доступ','Full access'):t('Только чтение','Read only');
const note=s=>node('p','access-note',s);
const alert=()=>{const p=node('p','access-error');p.setAttribute('role','alert');return p};
const row=(...kids)=>node('div','access-row',...kids);
const title=(...kids)=>node('div','access-title',...kids);
const input=(name,type,autocomplete,required=true)=>{
  const e=document.createElement('input');
  Object.assign(e,{name,type,autocomplete,required,spellcheck:false});
  e.autocapitalize='none';
  return e
};
const label=(caption,control)=>node('label','access-label',caption,control);
const messages={
  'Неверное имя или пароль':'Invalid username or password',
  'Неверный код установки':'Invalid setup code',
  'Это имя уже занято':'Username already taken',
  'Повторите попытку позже':'Please try again later',
  'Пароль должен содержать от 12 до 128 символов':'Use 12 to 128 characters for the password',
  'Укажите новый пароль или измените уровень доступа':'Set a new password or change the access level',
  'Обновите страницу и войдите в панель':'Reload the page and sign in'
};
async function api(op,data){
  const options={cache:'no-store',credentials:'same-origin',redirect:'error'};
  if(data)Object.assign(options,{method:'POST',headers:{'Content-Type':'application/json','X-Uvpnc-Auth':'1'},body:JSON.stringify(data)});
  const res=await fetch('/api/auth/'+op,options);
  const v=await res.json().catch(()=>null);
  if(!res.ok||!v?.ok){
    if(admin&&[401,403].includes(res.status))checkSession();
    const msg=v?.message;
    throw Object.assign(Error((english?messages[msg]:msg)||t('Запрос не выполнен. Повторите попытку.','Request failed. Please try again.')),{status:res.status})
  }
  return v
}
let signedIn='',checking=false;
function leave(){
  try{localStorage.setItem('uvpnc.sessionChanged',String(Date.now()))}catch{}
  location.replace('/')
}
async function logout(){
  try{await api('logout',{});leave()}catch(e){window.alert(e.message)}
}
async function checkSession(){
  if(!signedIn||checking)return;
  checking=true;
  try{
    const v=await api('session');
    if(v.user?.name!==signedIn||v.user?.role!==(admin?'full':'read'))location.replace('/')
  }catch{}finally{checking=false}
}
window.addEventListener('storage',e=>{if(e.key==='uvpnc.sessionChanged')location.reload()});
window.addEventListener('pageshow',e=>{if(e.persisted)location.reload()});
document.addEventListener('visibilitychange',()=>{if(!document.hidden)checkSession()});

function credentials(mode,user){
  const setup=mode==='setup',login=mode==='login',edit=mode==='update';
  const self=edit&&user.name===signedIn;
  const form=node('form','access-form');
  form.method='post';
  const name=input('name','text','username');
  name.maxLength=48;name.pattern='[A-Za-z0-9._\\-]{1,48}';
  name.title=t('Латинские буквы, цифры, точка, дефис или подчёркивание','Letters A-Z, digits, dot, hyphen or underscore');
  if(edit){name.value=user.name;name.readOnly=true}
  const password=input('password','password',login?'current-password':'new-password',!edit);
  const repeat=input('repeat','password','new-password',!edit);
  const code=input('code','text','one-time-code');
  const role=node('select');role.name='role';
  for(const key of ['read','full'])role.add(new Option(roleTitle(key),key));
  if(setup){
    code.maxLength=32;
    const cmd='/container shell [find where name="universal-vpn-core"] cmd="/bin/cat /tmp/uvpnc-setup-code"';
    form.append(note(t('Выполните команду в терминале MikroTik и введите полученный код.','Run this command in the MikroTik terminal and enter the code.')),
      node('code','access-command',cmd),label(t('Код установки','Setup code'),code))
  }
  form.append(label(t('Имя пользователя','Username'),name));
  if(!login&&!setup){
    role.value=user?.role||'read';role.disabled=self;
    form.append(label(t('Уровень доступа','Access level'),role))
  }
  if(!login){password.maxLength=repeat.maxLength=256;password.minLength=12}
  form.append(label(edit?t('Новый пароль','New password'):t('Пароль','Password'),password));
  if(!login){
    password.placeholder=edit&&!self?t('Не менять','Keep current'):t('От 12 до 128 символов','12 to 128 characters');
    form.append(label(t('Повторите пароль','Confirm password'),repeat))
  }
  const msg=alert();
  const submit=node('button','access-primary',setup?t('Создать администратора','Create administrator'):
    login?t('Войти','Sign in'):edit?t('Сохранить','Save'):t('Добавить пользователя','Add user'));
  submit.type='submit';
  form.append(msg,submit);
  form.onsubmit=async e=>{
    e.preventDefault();
    msg.textContent='';
    if(!login&&password.value!==repeat.value){msg.textContent=t('Пароли не совпадают','Passwords do not match');repeat.focus();return}
    const data={name:name.value,password:password.value};
    if(setup)data.code=code.value;
    if(!login&&!setup)data.role=role.value;
    submit.disabled=true;
    try{
      await api(mode,data);
      form.reset();
      if(login||setup){
        try{localStorage.setItem('uvpnc.sessionChanged',String(Date.now()))}catch{}
        // Only the server knows whether this volume still needs the wizard.
        location.replace('/');
      }else{
        form.closest('dialog').close();
        await users(t('Изменения сохранены','Changes saved'))
      }
    }catch(error){msg.textContent=error.message}
    finally{submit.disabled=false}
  };
  return form
}
function dialog(caption,content){
  const d=node('dialog','access-dialog');d.setAttribute('aria-label',caption);d.translate=false;
  const close=btn('×',()=>d.close(),'access-close');close.setAttribute('aria-label',t('Закрыть','Close'));
  d.append(title(node('h2','',caption),close),content);
  document.body.append(d);
  d.onclose=()=>d.remove();
  d.showModal();
  d.querySelector('input:not([readonly])')?.focus()
}
function grid(headers,rows){
  if(!rows.length)return note(t('Нет записей','No entries'));
  const table=node('table','access-table');
  const head=table.createTHead().insertRow();
  for(const s of headers)head.append(node('th','',s));
  const body=table.createTBody();
  for(const values of rows){
    const tr=body.insertRow();
    for(const v of values)tr.insertCell().append(v??'—')
  }
  return node('div','access-scroll',table)
}
async function users(status=''){
  try{
    const data=await api('users');
    const list=data.users.map(u=>{
      const self=u.name===signedIn;
      const edit=btn(self?t('Сменить пароль','Change password'):t('Изменить','Edit'),()=>
        dialog(self?t('Сменить пароль','Change password'):t('Изменить доступ','Edit access'),credentials('update',u)));
      const controls=row(edit);
      if(!self)controls.append(btn(t('Удалить','Delete'),async()=>{
        if(!confirm(t('Удалить пользователя ','Delete user ')+u.name+'?'))return;
        try{await api('delete',{name:u.name});await users(t('Пользователь удалён','User deleted'))}
        catch(e){window.alert(e.message)}
      },'access-danger'));
      return [u.name+(self?t(' (вы)',' (you)'):''),roleTitle(u.role),controls]
    });
    const add=btn(t('Добавить пользователя','Add user'),()=>dialog(t('Новый пользователь','New user'),credentials('create')),'access-primary');
    admin.replaceChildren(node('div','box access-stack',
      title(node('h2','',t('Пользователи панели','Panel users')),add),
      note(t('Полный доступ позволяет изменять настройки и управлять пользователями. Режим чтения открывает обзор сети без паролей и ключей.',
        'Full access allows configuration and account management. Read only shows the network overview without passwords or keys.')),
      grid([t('Имя','Name'),t('Доступ','Access'),t('Действия','Actions')],list),
      note(t('Без входа видны только статистика, сценарий и правила IP-адреса посетителя.','Signed-out visitors can only see statistics, scenario and rules for their own IP.')),
      title(node('span','access-success',status),btn(t('Выйти из панели','Sign out'),logout))));
  }catch(e){admin.replaceChildren(note(e.message),btn(t('Повторить','Retry'),()=>users()))}
}
if(admin){
  window.checkPanelSession=checkSession;
  byId('access-logout').onclick=logout;
  let shown=false;
  window.renderAccess=(s,page)=>{
    if(!s.account)return;
    signedIn=s.account;
    byId('access-logout').hidden=false;
    if(page==='security'&&!shown)users();
    shown=page==='security'
  };
  window.addEventListener('uvpnc:language',e=>{english=e.detail==='en';if(shown)users()});
  return
}

function bytes(value){
  const n=Number(value)||0;
  let k=0;
  while(k<4&&n>=1024**(k+1))k++;
  return (n/1024**k).toLocaleString(english?'en':'ru',{maximumFractionDigits:2})+' '+(english?['B','KiB','MiB','GiB','TiB']:['Б','КиБ','МиБ','ГиБ','ТиБ'])[k]
}
function metric(name,id){
  const v=node('strong','','—');v.id=id;
  return node('div','access-metric',note(name),v)
}
function updateTraffic(traffic){
  byId('access-down').textContent=bytes(traffic.download);
  byId('access-up').textContent=bytes(traffic.upload);
  if(byId('access-live'))byId('access-live').textContent=traffic.connections??'—'
}
function signIn(edit=false){
  const form=credentials('login');
  if(edit)form.prepend(note(t('Для изменения правил войдите с полным доступом.','Sign in with full access to change rules.')));
  dialog(t('Вход в панель','Sign in to panel'),form)
}
function symbol(path){
  const ns='http://www.w3.org/2000/svg',svg=document.createElementNS(ns,'svg'),line=document.createElementNS(ns,'path');
  svg.setAttribute('viewBox','0 0 24 24');svg.setAttribute('aria-hidden','true');
  svg.setAttribute('class','guest-icon');line.setAttribute('d',path);svg.append(line);return svg
}
function guestHome(v){
  const name=v.scenario||t('Без сценария','No scenario');
  const caption=v.mode==='fixed'?t('Текущий маршрут','Current route'):t('Текущий сценарий','Current scenario');
  const current=node('a','guest-scenario',node('div','',note(caption),node('h2','',name)),
    row(t('Правила','Rules'),symbol('M9 5l7 7-7 7')));
  current.href='?tab=rules';
  const down=metric(t('Получено','Received'),'access-down'),up=metric(t('Отправлено','Sent'),'access-up');
  down.prepend(symbol('M12 3v13m-5-5 5 5 5-5M4 17v4h16v-4'));
  up.prepend(symbol('M12 16V3m-5 5 5-5 5 5M4 17v4h16v-4'));
  const refresh=btn(t('Обновить','Refresh'),()=>guestRefresh(refresh),'guest-refresh');
  refresh.prepend(symbol('M20 5v6h-6M4 19v-6h6M5 8a8 8 0 0 1 14 0l1 3M4 13l1 3a8 8 0 0 0 14 0'));
  const traffic=node('div','guest-traffic',title(node('h2','',t('Учёт трафика','Traffic usage')),refresh),
    node('div','access-metrics',down,up));
  const panel=node('section','guest-home',current,traffic);
  main.replaceChildren(error,title(node('h1','',t('Главная','Home')),node('span','guest-ip',t('Ваш IP','Your IP'),' · ',v.ip)),panel);
  updateTraffic(v.traffic);
  document.title=t('Главная','Home')+' · Universal VPN Core'
}
let updating=false;
async function guestRefresh(button){
  if(updating||document.hidden)return;
  updating=true;
  if(button)button.disabled=true;
  try{
    const v=await api('home');
    error.textContent='';
    if(main.querySelector('.guest-scenario h2')?.textContent!==v.scenario||main.dataset.ip!==v.ip||main.dataset.mode!==v.mode){
      main.dataset.ip=v.ip;main.dataset.mode=v.mode;guestHome(v)
    }else updateTraffic(v.traffic)
  }catch{
    error.textContent=t('Не удалось обновить данные.','Could not refresh data.');
    if(!byId('access-down'))main.replaceChildren(error,btn(t('Повторить','Retry'),()=>guestRefresh()))
  }finally{updating=false;if(button)button.disabled=false}
}
const setTitle=id=>({__proto__:null,
  'blocked-from-ru':t('Сайты, заблокированные в России','Sites blocked in Russia'),
  'blocked-for-ru':t('Сайты, ограничивающие доступ из России','Sites restricting access from Russia'),
  'telegram-ip':t('Сети Telegram','Telegram networks'),
  'geoip-ru':t('Сети России','Russian networks')
})[id]||id;
function ruleTitle(condition){
  const [kind,payload]=condition.split(',');
  if(kind==='RULE-SET')return setTitle(payload);
  const labels={
    __proto__:null,'MATCH':t('Маршрут по умолчанию','Default route'),
    'OR':t('Любое из условий','Any condition'),'AND':t('Все условия','All conditions'),'NOT':t('Исключение','Exception'),
    'IP-CIDR':t('Сеть назначения','Destination network'),'IP-CIDR6':t('Сеть IPv6','IPv6 network'),
    'DOMAIN':t('Домен','Domain'),'DOMAIN-SUFFIX':t('Домен и поддомены','Domain and subdomains'),
    'DST-PORT':t('Порт назначения','Destination port'),'PROTOCOL':t('Протокол','Protocol')
  };
  if(['AND','OR','NOT','MATCH'].includes(kind))return labels[kind];
  return labels[kind]&&payload?labels[kind]+' · '+payload:condition
}
function setEntries(key){
  const search=input('query','search','off',false);
  search.placeholder=t('Домен или сеть','Domain or network');
  search.setAttribute('aria-label',search.placeholder);
  search.maxLength=128;
  const submit=node('button','',t('Найти','Search'));submit.type='submit';
  const form=node('form','access-row',search,submit);
  const area=node('div','guest-records');
  const box=node('div','guest-set',node('h3','',t('Записи набора','Set entries')),form,area);
  let busy=false;
  async function load(page,q){
    if(busy)return;
    busy=submit.disabled=true;
    area.replaceChildren(note(t('Загрузка записей…','Loading entries…')));
    try{
      const data=await api('entries?'+new URLSearchParams({set:key,page,q}));
      const total=data.total, start=(page-1)*data.size;
      const prev=btn(t('Назад','Previous'),()=>load(page-1,q));
      const next=btn(t('Далее','Next'),()=>load(page+1,q));
      prev.disabled=page<=1;next.disabled=start+data.rows.length>=total;
      const range=total?(start+1)+'–'+(start+data.rows.length)+t(' из ',' of ')+total:t('Нет записей','No entries');
      area.replaceChildren(total>data.size?title(prev,note(range),next):note(range));
      if(data.rows.length)area.append(node('ul','guest-entries',...data.rows.map(line=>node('li','',line))))
    }catch(e){
      area.replaceChildren(note(e.status===404?t('Содержимое набора недоступно локально.','Set contents are unavailable locally.'):
        t('Не удалось прочитать набор. Повторите попытку.','Could not read the set. Try again.')))
    }finally{busy=submit.disabled=false}
  }
  form.onsubmit=e=>{e.preventDefault();load(1,search.value.trim())};
  load(1,'');
  return box
}
function guestRule(r,index){
  const summary=node('summary','',node('span','guest-number',String(index+1)),
    node('span','guest-predicate',ruleTitle(r.condition)),node('span','guest-target',r.target),
    symbol('M6 9l6 6 6-6'));
  const details=node('details','guest-rule',summary);
  details.addEventListener('toggle',()=>{
    if(!details.open||details.childElementCount>1)return;
    const content=node('div','guest-content',
      title(note(t('Содержимое правила','Rule contents')),btn(t('Изменить','Edit'),()=>signIn(true),'access-link')),
      node('code','guest-condition',r.condition+','+r.target+(r.no_resolve?',no-resolve':'')));
    details.append(content);
    for(const key of r.sets||[]){
      if(r.sets.length===1){content.append(setEntries(key));break}
      const child=node('details','access-details',node('summary','',setTitle(key)));
      child.ontoggle=()=>{if(child.open&&child.childElementCount===1)child.append(setEntries(key))};
      content.append(child)
    }
  });
  return details
}
async function guestRules(){
  const back=node('a','guest-back',symbol('M15 5l-7 7 7 7'),t('Главная','Home'));back.href='/';
  const heading=title(back,btn(t('Изменить правила','Edit rules'),()=>signIn(true)));
  main.replaceChildren(heading,note(t('Загрузка правил…','Loading rules…')));
  try{
    const v=await api('view');
    if(v.network){location.reload();return}
    const search=input('filter','search','off',false);
    search.placeholder=t('Поиск по правилам','Search rules');search.setAttribute('aria-label',search.placeholder);
    const result=node('div','guest-rule-list');
    const render=()=>{
      const q=search.value.trim().toLowerCase();
      const items=[];
      v.rules.forEach((r,i)=>{
        if(!q||[r.condition,r.target,ruleTitle(r.condition)].join(' ').toLowerCase().includes(q))items.push(guestRule(r,i))
      });
      result.replaceChildren(...(items.length?items:[note(t('Правил не найдено','No rules found'))]))
    };
    search.oninput=render;render();
    const name=v.scenario||t('Без сценария','No scenario');
    main.replaceChildren(heading,title(node('h1','',name),node('span','guest-ip',t('Ваш IP','Your IP'),' · ',v.ip)),
      node('section','access-stack',title(node('h2','',t('Действующие правила','Applied rules')+' · '+v.rules.length),search),result));
    document.title=name+' · '+t('Правила','Rules')
  }catch(e){main.replaceChildren(heading,note(e.message),btn(t('Повторить','Retry'),guestRules))}
}
function ruleList(rules){
  const search=input('filter','search','off',false);
  search.placeholder=t('Поиск по правилам','Search rules');
  search.setAttribute('aria-label',search.placeholder);
  const holder=node('div');
  const render=()=>{
    const q=search.value.trim().toLowerCase();
    const rows=rules.map((r,i)=>[i+1,r.condition,r.target]).filter(r=>r.join(' ').toLowerCase().includes(q));
    holder.replaceChildren(grid(['№',t('Условие','Condition'),t('Маршрут','Route')],rows))
  };
  search.oninput=render;render();
  return node('section','access-stack',title(node('h2','',t('Действующие правила','Applied rules')+' · '+rules.length),search),holder)
}
function networkView(v){
  const n=v.network;
  const section=(name,body)=>node('details','access-details',node('summary','',name),body);
  const on=b=>b==null?'—':b?t('Да','Yes'):t('Нет','No');
  const address=ip=>btn(ip,()=>show(ip),'access-link');
  const name=t('Название','Name'),route=t('Маршрут','Route'),active=t('Включено','Enabled');
  const hosts=new Set([...Object.keys(v.traffic.clients),...n.clients.map(c=>c.address).filter(ip=>/^[\d.]+$/.test(ip))]);
  const registrations=[...hosts].sort((a,b)=>a.localeCompare(b,'en',{numeric:true})).map(ip=>{
    const c=v.traffic.clients[ip]||{};
    return [address(ip),bytes(c.download),bytes(c.upload),c.connections??'—']
  });
  const ip=input('ip','text','off');ip.placeholder='192.168.1.10';
  ip.setAttribute('aria-label',t('IP клиента','Client IP'));
  const select=node('form','access-row',ip,node('button','',t('Показать','Show')));
  select.onsubmit=e=>{e.preventDefault();show(ip.value.trim())};
  const base=node('section','access-stack',
    title(node('h2','',t('Обзор сети','Network overview')),select),
    note(['Universal VPN Core '+n.version,n.channel,n.dns.mode&&'DNS '+n.dns.mode,n.dns.upstreams.join(', ')].filter(Boolean).join(' · ')),
    section(t('Статистика клиентов','Client statistics'),grid(['IP',t('Приём','Received'),t('Передача','Sent'),t('Соединения','Connections')],registrations)),
    section(t('Назначения клиентов','Client assignments'),grid([name,'IP',route,active],n.clients.map(c=>[c.name,c.address,c.route,on(c.enabled)]))),
    section(t('Сценарии','Scenarios'),grid([name,t('Основной','Main')],n.scenarios.map(s=>[s.name,on(s.id===n.active)]))),
    section('VPN',grid([name,t('Канал','Channel'),active],n.nodes.map(c=>[c.label||c.name,c.channel,on(c.enabled)]))),
    section(t('Правила','Rules'),grid([name,route,active],n.rules.map(c=>[c.name,c.target,on(c.enabled)]))),
    section(t('Маршруты','Routes'),grid([name,t('Сеть','Network'),route,active],n.routes.map(c=>[c.name,c.network,c.target,on(c.enabled)]))),
    section('GeoDAT',grid([name],n.providers.map(p=>[p]))),
    section(t('Балансировка','Balancing'),grid([name,t('Стратегия','Strategy')],n.balancers.map(b=>[b.name,b.strategy]))),
    section(t('Планировщик','Scheduler'),grid([name,t('Тип','Type'),active],n.tasks.map(c=>[c.name,c.kind,on(c.enabled)]))));
  return base
}
let selected='',sequence=0;
const error=alert();
async function show(ip=''){
  const id=++sequence;
  try{
    const v=await api('view'+(ip?'?ip='+encodeURIComponent(ip):''));
    if(id!==sequence)return;
    if(!!signedIn!==!!v.network){location.reload();return}
    selected=ip;
    const mode={shared:t('Общий сценарий','Shared scenario'),personal:t('Персональный сценарий','Personal scenario'),fixed:t('Фиксированный маршрут','Fixed route')};
    const toolbar=title(node('h1','',v.ip),btn(t('Обновить','Refresh'),()=>show(ip)));
    const block=node('section','access-stack',toolbar,node('div','access-metrics',
      metric(t('Получено','Received'),'access-down'),metric(t('Отправлено','Sent'),'access-up'),metric(t('Соединения','Connections'),'access-live')),
      row(note(mode[v.mode]),node('strong','',v.scenario||'—')));
    error.textContent='';
    main.replaceChildren(error,block);
    updateTraffic(v.traffic);
    if(v.network)main.append(networkView(v));
    main.append(ruleList(v.rules));
    if(ip)window.scrollTo(0,0);
    document.title=v.ip+' · Universal VPN Core'
  }catch(e){
    error.textContent=e.message;
    if(!byId('access-down'))main.replaceChildren(error,btn(t('Повторить','Retry'),()=>show()))
    if(signedIn)checkSession()
  }
}
async function start(){
  document.documentElement.lang=english?'en':'ru';
  const language=byId('access-language');
  language.textContent=english?'RU':'EN';
  language.onclick=()=>{try{localStorage.setItem('uvpnc.language',english?'ru':'en')}catch{}location.reload()};
  try{
    const s=await api('session');
    if(s.setup){
      const heading=s.wizard?t('Быстрая настройка','Quick setup'):t('Безопасность','Security');
      document.title=heading+' · Universal VPN Core';
      const box=node('section','access-stack',note(heading),node('h1','',t('Первый администратор','First administrator')),
        note(s.wizard?t('Задайте локальное имя и пароль для полного доступа к панели.','Set a local username and password for full panel access.'):
          t('Создайте локальную учётную запись для полного доступа. Текущие настройки VPN сохранятся.','Create a local account with full access. Your VPN settings will be preserved.')),credentials('setup'));
      box.id=s.wizard?'quick-setup':'account-setup';main.replaceChildren(box);return
    }
    if(s.user?.role==='full'){location.reload();return}
    signedIn=s.user?.name||'';
    const actions=language.parentElement;
    if(signedIn)actions.prepend(note(signedIn+' · '+roleTitle('read')),btn(t('Выйти','Sign out'),logout));
    else {
      actions.prepend(btn(t('Войти','Sign in'),()=>signIn(),'access-primary'));
      main.className='guest';
      if(new URLSearchParams(location.search).get('tab')==='rules')await guestRules();
      else{
        await guestRefresh();
        setInterval(()=>guestRefresh(),10000);
        document.addEventListener('visibilitychange',()=>guestRefresh())
      }
      return
    }
    await show();
    setInterval(async()=>{
      if(document.hidden||!byId('access-down'))return;
      const id=sequence;
      try{
        const v=await api('stats'+(selected?'?ip='+encodeURIComponent(selected):''));
        if(sequence!==id)return;
        if(!!signedIn!==!!v.traffic.clients){location.reload();return}
        updateTraffic(v.traffic)
      }catch{if(signedIn)checkSession()}
    },10000)
  }catch(e){main.replaceChildren(note(e.message),btn(t('Повторить','Retry'),()=>location.reload()))}
}
start()
})();
