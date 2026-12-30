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
const passwordRule=t('Пароль должен содержать от 8 до 16 символов, заглавную и строчную буквы и цифру.','Use 8 to 16 characters, including an uppercase letter, a lowercase letter and a digit.');
const validPassword=s=>[...s].length>=8&&[...s].length<=16&&/\p{Uppercase}/u.test(s)&&/\p{Lowercase}/u.test(s)&&/[0-9]/.test(s);
const messages={
  'Неверное имя или пароль':'Invalid username or password',
  'Неверный код установки':'Invalid setup code',
  'Это имя уже занято':'Username already taken',
  'Повторите попытку позже':'Please try again later',
  'Пароль должен содержать от 8 до 16 символов, заглавную и строчную буквы и цифру.':passwordRule,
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
// All three views put their session action immediately after the language switch.
function accountButton(name=''){
  const language=byId('language-toggle');
  const action=btn('',name?logout:()=>signIn());
  if(name){
    action.id='access-logout';
    const user=node('span','',name);
    user.id='access-user';user.translate=false;
    const separator=node('span','access-separator','·');separator.setAttribute('aria-hidden','true');
    action.append(user,separator,node('span','','Выйти'));
    action.title=name
  }else{
    action.id='guest-login';
    action.textContent='Войти'
  }
  language.after(action)
}
async function checkSession(){
  if(!signedIn||checking||window.containerRestartWaiting)return;
  checking=true;
  try{
    const v=await api('session');
    if(v.user?.name!==signedIn||v.user?.role!==(window.readerMode?.active?'read':'full'))location.replace('/')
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
  form.append(label(edit?t('Новый пароль','New password'):t('Пароль','Password'),password));
  if(!login){
    password.placeholder=edit&&!self?t('Не менять','Keep current'):t('От 8 до 16 символов','8 to 16 characters');
    const hint=note(passwordRule);
    hint.id='access-password-rule';
    password.setAttribute('aria-describedby',hint.id);
    form.append(hint);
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
    if(!login&&password.value&&!validPassword(password.value)){msg.textContent=passwordRule;password.focus();return}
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
  d.querySelector('input:not([readonly])')?.focus();
  return d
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
    const read=window.readerMode?.active;
    const list=data.users.map(u=>{
      const self=u.name===signedIn;
      if(read)return [u.name+(self?t(' (вы)',' (you)'):''),roleTitle(u.role)];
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
      title(node('h2','',t('Пользователи панели','Panel users')),...(read?[]:[add])),
      note(t('Полный доступ позволяет изменять настройки и управлять пользователями. При доступе только для чтения открыты все разделы, пароли и ключи скрыты.',
        'Full access allows configuration and account management. Read-only users can view all sections. Passwords and keys are hidden.')),
      grid([t('Имя','Name'),t('Доступ','Access'),...(read?[]:[t('Действия','Actions')])],list),
      note(t('Без входа видны общие показатели системы и подписок. Учёт трафика, сценарий и правила относятся к IP посетителя.','Guests see aggregate system and subscription statistics. Traffic accounting, scenario and rules are scoped to their IP.')),
      node('span','access-success',status)));
  }catch(e){admin.replaceChildren(note(e.message),btn(t('Повторить','Retry'),()=>users()))}
}
if(admin){
  window.checkPanelSession=checkSession;
  let shown=false;
  window.renderAccess=(s,page)=>{
    if(!s.account)return;
    signedIn=s.account;
    if(!byId('access-logout'))accountButton(signedIn);
    else if(byId('access-user').textContent!==signedIn)location.reload();
    if(page==='security'&&!shown)users();
    shown=page==='security'
  };
  window.addEventListener('uvpnc:language',e=>{english=e.detail==='en';if(shown)users()});
  return
}

function signIn(edit=false){
  const form=credentials('login');
  if(edit)form.prepend(note(t('Для изменения правил войдите с полным доступом.','Sign in with full access to change rules.')));
  dialog(t('Вход в панель','Sign in to panel'),form)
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
// The same rules page and condition editor run in the guest document.
// Keep rendering controls (search, disclosure and simple/tree) interactive.
function protectForm(root){
  const guard=e=>{
    const field=e.target.closest('button,input,textarea,select');
    if(!field||field.matches('[data-view-only],.sr-link,input[type=search]')||field.closest('.guest-set'))return;
    if(e.type==='keydown'){
      if(e.key==='Escape'||e.key==='Tab'||e.ctrlKey||e.metaKey||e.altKey||field.tagName==='BUTTON')return;
      if(field.matches('input:not([type=checkbox]),textarea')&&e.key.length!==1&&!['Enter','Backspace','Delete'].includes(e.key))return
    }
    if(e.type==='pointerdown'&&!field.matches('select'))return;
    if(e.type==='click'&&field.matches('input:not([type=checkbox]),textarea')&&field.selectionStart!==field.selectionEnd)return;
    e.preventDefault();e.stopImmediatePropagation();
    if(field.matches('select'))field.value=field.dataset.original;
    if(!document.querySelector('dialog.access-dialog[open]'))signIn(true)
  };
  function lock(){
    for(const n of root.querySelectorAll('input:not([type=search],[type=checkbox]),textarea'))n.readOnly=true;
    for(const n of root.querySelectorAll('select:not([data-view-only])')){
      if(n.dataset.original===undefined)n.dataset.original=n.value;
      n.setAttribute('aria-readonly','true')
    }
  }
  lock();
  const observer=new MutationObserver(lock);
  observer.observe(root,{childList:true,subtree:true});
  const popup=root.closest('dialog');
  if(popup?.id!=='scenario-editor')popup?.addEventListener('close',()=>observer.disconnect(),{once:true});
  for(const name of ['pointerdown','click','keydown','beforeinput','input','change','paste','drop','cut'])
    root.addEventListener(name,guard,true)
}
function attachEntries(host,sets,labels){
  for(const key of sets){
    const details=node('details','guest-set-details',node('summary','',t('Записи набора','Set entries')+' · '+(labels.get(key)||key)));
    details.ontoggle=()=>{
      if(details.open&&details.childElementCount===1)details.append(setEntries(key))
    };
    host.append(details)
  }
}
let guestSerial=0;
async function guestRules(){
  const popup=byId('guest-rules'),status=byId('guest-rule-status');
  if(popup.open)return;
  const serial=++guestSerial;
  const close=popup.querySelector('.guest-close');
  close.onclick=()=>popup.close();
  byId('rules').hidden=true;
  status.hidden=false;status.textContent=t('Загрузка правил…','Loading rules…');
  popup.showModal();
  popup.scrollTop=0;
  try{
    const v=await api('view');
    if(!popup.open||serial!==guestSerial)return;
    if(v.network){location.reload();return}
    window.scenarioRules.showScoped(v);
    status.hidden=true;byId('rules').hidden=false
  }catch(e){
    if(serial!==guestSerial)return;
    status.replaceChildren(note(e.message),btn(t('Повторить','Retry'),()=>{popup.close();guestRules()}))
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
    location.reload()
  }catch(e){main.replaceChildren(note(e.message),btn(t('Повторить','Retry'),()=>location.reload()))}
}
if(byId('guest-home')){
  english=window.panelI18n.language==='en';
  accountButton();
  window.addEventListener('uvpnc:language',e=>{english=e.detail==='en'});
  window.guestAccess={api,signIn,guestRules,attachEntries,protectForm}
}else start()
})();
