// build.rs prefixes the shared rendering functions from native.html.
// Public frames have a fixed shape and cannot request administrative scopes.
const guest=window.guestAccess;
function rules(){
  const q=$('rule-search').value.trim().toLowerCase(),limit=50;
  window.scenarioRules.renderRules(q,rulePage*limit,limit)
}
$('rule-search').oninput=()=>{rulePage=0;rules()};
for(const [id,delta] of [['prev',-1],['next',1]])$(id).onclick=()=>{
  rulePage+=delta;rules();$('guest-rules').scrollTop=0
};
for(const id of ['guest-rules','scenario-editor']){
  const dialog=$(id);
  dialog.onclick=e=>{if(e.target===dialog)dialog.close()}
}
document.addEventListener('click',e=>{
  if(e.target.matches('dialog.sr-detail'))e.target.close()
});
const enter=()=>guest.signIn();
const login=button('Войти',enter);
login.id='guest-login';
document.querySelector('.toolbar').append(login);
for(const id of ['vpn-count','queue-count']){
  const trigger=$(id);
  trigger.removeAttribute('aria-expanded');trigger.removeAttribute('aria-controls');
  trigger.onclick=enter
}
for(const a of document.querySelectorAll('#overview a[data-page]')){
  a.removeAttribute('data-page');
  a.href='#';a.onclick=e=>{e.preventDefault();enter()}
}
const active=button('—',guest.guestRules);
active.className='editor-link guest-scenario';
active.translate=false;active.setAttribute('aria-haspopup','dialog');
$('active').replaceChildren(active);
const binding=el('small','dim');
binding.id='guest-scope';
$('active-card').querySelector('h2').parentElement.append(binding);
const peerChannel={name:'peer',label:'Мой IP'};
let source=null,prior=null,refreshId=0,reconnect=null;

function renderHealth(){
  const issue=dash.core_online===false;
  $('health').hidden=!issue;
  if(issue)text('health','Проверьте состояние ядра')
}

function showSummary(v){
  const traffic=v.traffic;
  const rx=traffic.download,tx=traffic.upload;
  state.uptime=v.uptime;
  state.nodes=[peerChannel];
  state.subs=v.subs;
  state.settings={mode:v.dns?.scenario};
  state.dns={mode:v.dns?.effective};
  state.network={summary:{fake_default:v.dns?.fake_default}};
  if(stamp('active',[v.ip,v.scenario,v.mode,v.dns,v.fixed_route])){
    binding.replaceChildren(el('span','',v.mode==='personal'?'Персональный':'Общий'),' · ',v.ip);
    active.textContent=v.scenario||'Без сценария';
    const rows=v.dns?.effective?activeDnsRows():[];
    if(v.fixed_route)rows.push(['Фиксированный маршрут',v.fixed_route==='BYPASS'?'В обход ядра':v.fixed_route]);
    info('active-info',rows)
  }
  text('vpn-total',v.vpn_count);
  $('queue-total').textContent=String(v.queue_count||'');
  if(stamp('usage-table',[v.ip,rx,tx,traffic.sampled,traffic.online])){
    table('usage-table',['Ваш IP','Принято','Отправлено','Суммарно'],[[v.ip,size(rx),size(tx),size(rx+tx)]]);
    text('usage-status',traffic.online&&traffic.sampled?'Последний опрос в '+timestamp(traffic.sampled)+'. Суммы сохраняются на диске.':'Нет свежих данных')
  }
  // Estimate only the peer's speed from successive ledger samples. Never
  // request the administrative history of channels or individual connections.
  if(prior&&prior.ip!==v.ip){prior=null;dash.channels=[]}
  if(traffic.online&&traffic.sampled&&traffic.sampled!==prior?.at){
    const dt=traffic.sampled-(prior?.at??0);
    if(prior&&dt>0&&dt<=90&&rx>=prior.rx&&tx>=prior.tx){
      appendSample('channels',[traffic.sampled,{peer:[(rx-prior.rx)*8/dt,(tx-prior.tx)*8/dt]}])
    }
    prior={ip:v.ip,at:traffic.sampled,rx,tx}
  }
  subscriptions();overviewSystem()
}
function drawFrame(frame){
  if(!Number.isFinite(frame.now))return;
  if(frame.now<dash.now-1){dash={};prior=null}
  dash.now=frame.now;
  if(frame.summary)showSummary(frame.summary);
  ingestSamples(frame);
  renderHealth()
}
function stopGuest(){
  source?.close();source=null;
  clearTimeout(reconnect);refreshId++
}
async function startGuest(){
  stopGuest();
  if(document.hidden)return;
  const id=refreshId;
  const retry=()=>{
    if(id!==refreshId)return;
    stopGuest();
    reconnect=setTimeout(startGuest,5000)
  };
  try{
    const v=await guest.api('overview');
    if(id!==refreshId)return;
    $('loading').hidden=true;$('overview').hidden=false;loaded=true;
    drawFrame({summary:v,now:v.now,stats:v.stats});
    if(!window.EventSource){retry();return}
    source=new EventSource('/api/auth/live');
    source.onmessage=e=>{
      if(id===refreshId)drawFrame(JSON.parse(e.data))
    };
    source.onerror=retry
  }catch{
    if(id!==refreshId)return;
    $('health').hidden=false;
    text('health','Не удалось связаться с панелью.');
    retry()
  }
}
window.addEventListener('pagehide',stopGuest);
window.addEventListener('pageshow',e=>{if(e.persisted)startGuest()});
document.addEventListener('visibilitychange',startGuest);
if(new URLSearchParams(location.search).get('tab')==='rules'){
  history.replaceState(null,'','/');
  guest.guestRules()
}
startGuest()
