// The generated file is imported by a RouterOS administrator. The panel
// cannot grant itself script permissions or schedule an arbitrary command.
(()=>{
'use strict';
const modes=[['open','Fail-open · Общий маршрут'],['closed','Fail-closed · Защита от прямого выхода'],['individual','Индивидуально по IP']];
const copy={
 'Полный перехват':'Full capture','Выборочный перехват':'Selective capture',
 'Пути на диске с UUID':'Paths bound by filesystem UUID','Известные VPN-сети':'Known VPN networks',
 'Для резервного DNS выберите независимый резолвер. DNS роутера должен принимать запросы из LAN и работать без контейнера.':'Choose an independent fallback resolver. Router DNS must accept LAN queries and work without the container.',
 'Проверить и вернуть путь USB':'Check and restore the USB mount path',
 'При смене имени USB сначала сравните UUID. Файл напечатает команду подтверждения. Она меняет точку монтирования диска и требует остановленного контейнера.':'If the USB name changes, verify the UUID first. The file prints a confirmation command. It changes the drive mount point and requires the container to be stopped.',
 'Работает на роутере даже при остановке контейнера. Для IPv4 из списка uvpn-main-lan на интерфейсах LAN.':'Runs on the router even if the container stops. Covers IPv4 clients in uvpn-main-lan on LAN interfaces.',
 'В режиме Fail-open весь перехватываемый интернет-трафик пойдёт напрямую через провайдера.':'In fail-open mode, all captured internet traffic goes directly to your ISP.',
 'Проверить режим':'Check mode','Проверяем RouterOS…':'Checking RouterOS…',
 'Настроить контроль':'Configure monitoring','Действие':'Action','Установить контроль':'Install monitor',
 'Сменить режим':'Change mode','Удалить контроль':'Remove monitor',
 'Поведение при отказе':'On failure','Fail-open · Общий маршрут':'Fail-open · Main routing table',
 'Fail-closed · Защита от прямого выхода':'Fail-closed · Block direct WAN access',
 'Индивидуально по IP':'Per client IP','Защищённые IPv4 или сети /24–/32':'Protected IPv4 addresses or /24–/32 prefixes',
 'Резервный DNS':'Fallback DNS','DNS роутера':'Router DNS','Другой IPv4':'Another IPv4 address',
 'При выборочной маршрутизации новые DNS-запросы получат реальные IP и пойдут по общему маршруту. Старые FakeIP через WAN блокируются.':'With selective routing, new DNS queries get real IPs and traffic follows the main route. Stale FakeIPs cannot exit via WAN.',
 'Для защищённых клиентов блокируются известные VPN-сети. При полном перехвате останутся локальные адреса и управление роутером.':'Known VPN destinations are blocked for protected clients. With full capture, only LAN and router management remain available during an outage.',
 'Остальные клиенты используют общий маршрут. Закрепите IP защищённых устройств в DHCP.':'Other clients use the main route. Reserve protected addresses in DHCP.',
 'Скачать сценарий RouterOS':'Download RouterOS script',
 'Файл не применён. Загрузите его в Files и выполните в терминале MikroTik':'File not applied. Upload to Files and run in the MikroTik terminal',
 'Заранее сохраните файл удаления на компьютере. Снимите контроль перед переносом VETH или удалением контейнера.':'Save the removal script locally in advance. Remove monitoring before moving the VETH or removing the container.',
 'Штатный режим':'Normal routing','Аварийный режим':'Emergency routing','Контроль не установлен':'Monitor not installed',
 'Нужно проверить правила и Netwatch':'Check rules and Netwatch','Сценарий не загружен':'Script download failed',
 'Укажите частные IPv4 или сети /24–/32, до 128 записей.':'Enter up to 128 private IPv4 addresses or /24–/32 prefixes.',
 'Нужен IPv4 независимого DNS-сервера.':'Enter an independent DNS server IPv4.',
 'Изменится только политика. Резервный DNS останется прежним.':'Only the policy will change. Fallback DNS stays the same.',
 'После удаления восстановится поведение без аварийного режима. Если контейнер уже недоступен, возможен прямой выход или потеря связи.':'Removing monitoring restores the previous behavior. If the container is down this may allow direct traffic or interrupt connectivity.',
 'Необходимы обновлённая панель с поддержкой контроля и RouterOS с Netwatch и Fetch.':'Requires a guard-aware panel and RouterOS with Netwatch and Fetch.'
};
window.panelI18n?.add(copy);
const tr=t=>window.uiText?.(t)??t;
function ip(value){
 const octets=value.split('.');
 if(octets.length!==4||octets.some(x=>!/^(0|[1-9]\d{0,2})$/.test(x)||+x>255))return null;
 return octets.map(Number)
}
function protectedList(text){
 const bad=()=>{throw Error(tr('Укажите частные IPv4 или сети /24–/32, до 128 записей.'))};
 const entries=new Set();
 for(const entry of text.trim().split(/[\s,;]+/)){
   const [host,bits,...extra]=entry.split('/'),o=ip(host);
   if(!o||extra.length||bits!==undefined&&!/^(2[4-9]|3[012])$/.test(bits))bad();
   const [a,b,,d]=o;
   if(!(a===10||a===172&&b>=16&&b<=31||a===192&&b===168)||d%2**(32-Number(bits??32)))bad();
   entries.add(bits==='32'?host:entry)
 }
 if(!entries.size||entries.size>128)bad();
 return [...entries].join(',')
}
function resolver(text){
 const o=ip(text.trim());
 if(!o||o[0]===0||o[0]>=224||o[0]===127||o[0]===198&&[18,19].includes(o[1]))
    throw Error(tr('Нужен IPv4 независимого DNS-сервера.'));
 return o.join('.')
}
function field(name,input){
 const wrap=el('label','form-field');wrap.append(el('span','',name),input);return wrap
}
function choice(id,values){
 const s=el('select');s.id=id;
 for(const [key,name] of values)s.add(new Option(tr(name),key));
 return s
}
const hint=t=>el('small','hint',t);
window.renderRouterGuard=v=>{
 const host=$('router-guard');
 if(!host)return;
 host.hidden=!!v.read_only||!v.router_configured;
 if(host.hidden||host.childElementCount)return;
 const title=el('div','ros-info'),info=el('div','hint'),form=el('div','stack');
 form.id='guard-options';form.hidden=true;
 const controls=el('div','ros-actions');
 const toggle=button('Настроить контроль',()=>{
   form.hidden=!form.hidden;toggle.setAttribute('aria-expanded',String(!form.hidden))
 });
 toggle.id='guard-toggle';toggle.setAttribute('aria-controls',form.id);toggle.setAttribute('aria-expanded','false');
 const check=button('Проверить режим',async()=>{
   check.disabled=true;info.textContent=tr('Проверяем RouterOS…');
   try{
     const r=await window.moduleRun('network','guard_status',{});
     const state={normal:'Штатный режим',emergency:'Аварийный режим',check:'Нужно проверить правила и Netwatch',off:'Контроль не установлен'}[r.state];
     info.className=r.state==='normal'?'positive':r.state==='off'?'hint':'warn';
     info.textContent=[tr(state),r.mode&&tr(new Map(modes).get(r.mode)),r.mode==='individual'&&r.locks?.join(', '),
       r.state==='normal'&&tr(r.full?'Полный перехват':'Выборочный перехват'),
       r.prefixes>0&&tr('Известные VPN-сети')+' '+r.prefixes,r.volumes>0&&tr('Пути на диске с UUID')+' '+r.volumes].filter(Boolean).join(' · ');
     if(form.hidden&&r.mode&&r.state!=='check'){
       task.value='policy';mode.value=r.mode;
       locks.value=r.mode==='individual'?r.locks.join('\n'):'';
       update()
     }
   }catch(e){info.className='negative';info.textContent=e.message}
   finally{check.disabled=false}
 });
 check.id='guard-status';info.setAttribute('role','status');
 title.append(el('h3','','Аварийный режим'),
   hint('Работает на роутере даже при остановке контейнера. Для IPv4 из списка uvpn-main-lan на интерфейсах LAN.'),info);
 controls.append(check,toggle);
 const task=choice('guard-task',[['install','Установить контроль'],['policy','Сменить режим'],['usb','Проверить и вернуть путь USB'],['remove','Удалить контроль']]);
 const mode=choice('guard-mode',modes);
 const locks=el('textarea');locks.id='guard-locks';locks.rows=3;locks.placeholder='192.168.88.10\n192.168.88.64/26';
 const dns=choice('guard-dns',[['router','DNS роутера'],['custom','Другой IPv4']]);
 const server=el('input');server.id='guard-server';server.placeholder='IPv4';
 const policy=field('Поведение при отказе',mode),ips=field('Защищённые IPv4 или сети /24–/32',locks);
 const resolverField=field('Резервный DNS',dns),hostField=field('IPv4',server);
 const explanation=el('div','stack guard-notes'),result=el('div','stack');
 result.setAttribute('role','status');
 const update=()=>{
    const off=task.value==='remove'||task.value==='usb';
    policy.hidden=off;ips.hidden=off||mode.value!=='individual';
    resolverField.hidden=task.value!=='install';
    hostField.hidden=resolverField.hidden||dns.value!=='custom';
    result.replaceChildren();explanation.replaceChildren();
    if(task.value==='usb'){explanation.append(hint('При смене имени USB сначала сравните UUID. Файл напечатает команду подтверждения. Она меняет точку монтирования диска и требует остановленного контейнера.'));return}
    if(off){explanation.append(hint('После удаления восстановится поведение без аварийного режима. Если контейнер уже недоступен, возможен прямой выход или потеря связи.'));return}
    explanation.append(hint('При выборочной маршрутизации новые DNS-запросы получат реальные IP и пойдут по общему маршруту. Старые FakeIP через WAN блокируются.'));
    if(mode.value==='open')explanation.append(hint('В режиме Fail-open весь перехватываемый интернет-трафик пойдёт напрямую через провайдера.'));
    if(task.value==='install')explanation.append(hint('Для резервного DNS выберите независимый резолвер. DNS роутера должен принимать запросы из LAN и работать без контейнера.'));
    if(mode.value!=='open')explanation.append(hint('Для защищённых клиентов блокируются известные VPN-сети. При полном перехвате останутся локальные адреса и управление роутером.'));
    if(mode.value==='individual')explanation.append(hint('Остальные клиенты используют общий маршрут. Закрепите IP защищённых устройств в DHCP.'));
    if(task.value==='policy')explanation.append(hint('Изменится только политика. Резервный DNS останется прежним.'))
 };
 for(const selector of [task,mode,dns])selector.onchange=update;
 const save=button('Скачать сценарий RouterOS',async()=>{
    save.disabled=true;result.replaceChildren();
    try{
       const op=task.value,selected=mode.value,standalone=op==='remove'||op==='usb';
       if(!modes.some(([k])=>k===selected)||!['install','policy','usb','remove'].includes(op))throw Error('RouterOS');
       const list=!ips.hidden?protectedList(locks.value):'';
       const addr=hostField.hidden?'router':resolver(server.value);
       const response=await fetch(standalone?'/assets/guard-'+op+'.rsc':'/assets/guard.rsc',{cache:'no-store'});
       if(!response.ok)throw Error(tr('Сценарий не загружен'));
       let source=await response.text();
       if(!source.includes('uvpn-guard/v1')||!source.startsWith('{'))throw Error(tr('Сценарий не загружен'));
       if(!standalone)source=source.replace(':local ugMode "open"',':local ugMode "'+selected+'"')
           .replace(':local ugLocks ""',':local ugLocks "'+list+'"')
           .replace(':local ugDNS "router"',':local ugDNS "'+addr+'"')
           .replace(':local ugPolicyOnly false',':local ugPolicyOnly '+String(op==='policy'));
       const file='uvpn-guard-'+(standalone?op:op+'-'+selected)+'.rsc';
       const a=el('a'),url=URL.createObjectURL(new Blob([source],{type:'text/plain'}));
       a.href=url;a.download=file;a.click();setTimeout(()=>URL.revokeObjectURL(url),1200);
       result.append(hint('Файл не применён. Загрузите его в Files и выполните в терминале MikroTik'),el('code','','/import file-name='+file));
    }catch(e){result.append(el('div','negative',e.message))}
    finally{save.disabled=false}
 });
 save.id='guard-download';save.className='primary';
 const fields=el('div','guard-fields');
 fields.append(field('Действие',task),policy,resolverField,hostField);
 const notes=el('div','stack guard-notes');
 notes.append(explanation,
   hint('Необходимы обновлённая панель с поддержкой контроля и RouterOS с Netwatch и Fetch.'),
   hint('Заранее сохраните файл удаления на компьютере. Снимите контроль перед переносом VETH или удалением контейнера.'));
 form.append(fields,ips,notes,save,result);
 host.append(title,controls,form);update()
}
})();
