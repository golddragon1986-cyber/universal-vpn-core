// Send only confirmed policy parameters. Installation is a single mutation,
// followed by read-only checks while Netwatch collects its first samples.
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
 'Загрузить настройки RouterOS и сбросить несохранённые изменения?':'Reload RouterOS settings and discard unsaved changes?','Удалить контроль':'Remove monitor',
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
 'Укажите 1–128 разных частных IPv4-адресов или сетей /24–/32':'Enter 1–128 distinct private IPv4 addresses or /24–/32 networks',
 'Проверьте параметры аварийного режима':'Check the emergency settings',
 'Изменение аварийного режима RouterOS':'Change RouterOS emergency policy',
 'Изменить параметры':'Change settings','Применить изменения':'Apply changes',
 'Изменения вступят в силу сразу. Общий черновик не применяется.':'Changes take effect immediately. The shared draft will stay untouched.',
 'Применить параметры аварийного режима в RouterOS?':'Apply emergency settings to RouterOS?',
 'Параметры аварийного режима сохранены.':'Emergency settings saved.',
 'Дождитесь штатного режима и нажмите «Проверить режим».':'Wait for normal operation and select Check mode.',
 'Контроль уже установлен или есть конфликт. Нажмите «Проверить режим»':'Monitoring is installed or conflicts with existing entries. Select Check mode.',
 'RouterOS не подтвердил установку. Сначала нажмите «Проверить режим»':'RouterOS did not confirm installation. Select Check mode first.',
 'Для установки контроля дождитесь готовности панели, ядра и DNS контейнера':'Wait for the panel, core and container DNS to be ready before installing monitoring',
 'Подтвердите установку контроля в RouterOS':'Confirm installation of RouterOS monitoring',
 'Установка аварийного режима RouterOS':'Install RouterOS emergency monitoring',
 'Установить контроль в RouterOS?':'Install monitoring in RouterOS?',
 'Панель создаст Netwatch и правила аварийного режима в RouterOS. Общий черновик останется без изменений.':'The panel will set up Netwatch and emergency rules on RouterOS. The shared draft will stay untouched.',
 'Устанавливаем контроль в RouterOS…':'Installing monitoring in RouterOS…',
 'Ожидаем первые проверки Netwatch…':'Waiting for the first Netwatch checks…',
 'Контроль установлен. Netwatch работает.':'Monitoring is installed. Netwatch is running.',
 'Готовность контроля не подтверждена. Нажмите «Проверить режим».':'Monitoring readiness could not be confirmed. Select Check mode.',
 'Ручная установка из файла':'Manual installation from file',
 'Если установка из панели недоступна, импортируйте сценарий вручную в RouterOS.':'If installation from the panel is unavailable, import the script manually in RouterOS.',
 'Резервный DNS не вернул реальный IPv4 для example.org':'The fallback DNS server did not return a real IPv4 address for example.org',
 'DNS роутера должен принимать запросы из LAN и работать без контейнера':'Router DNS must accept LAN requests and work independently of the container',
 'Укажите независимый IPv4-адрес резервного DNS или выберите DNS роутера':'Use an independent fallback DNS IPv4 address or select router DNS',
 'Состояние аварийного режима изменилось. Нажмите «Проверить режим»':'Emergency settings changed. Select Check mode.',
 'Проверьте установку и состояние аварийного режима RouterOS':'Check RouterOS emergency mode installation and status',
 'Проверьте списки LAN, WAN и список адресов клиентов':'Check the LAN, WAN and client address lists',
 'Проверьте перехват DNS по TCP и UDP в RouterOS':'Check RouterOS TCP and UDP DNS interception',
 'Сначала защитите IPv6. На роутере есть активный маршрут IPv6 по умолчанию':'Secure IPv6 first. The router has an active IPv6 default route',
 'Для работы контроля включите Fetch в RouterOS':'Enable Fetch in RouterOS for monitoring',
 'Не удалось подтвердить смену DNS. Проверьте цепочку uvpn-guard-dns в RouterOS. Список защиты не менялся':'Could not verify the DNS change. Check uvpn-guard-dns in RouterOS. Client protection was unchanged.',
 'Изменения подтверждены не полностью. Проверьте резервный DNS и список uvpn-guard-lock в RouterOS':'Some changes could not be verified. Check the fallback DNS and uvpn-guard-lock list in RouterOS.',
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
 host.guardRevision={id:v.active,revision:v.revision};
 if(host.hidden||host.childElementCount)return;
 let current=null,version=null,dirty=false;
 const title=el('div','ros-info'),info=el('div','hint'),form=el('div','stack');
 form.id='guard-options';form.hidden=true;
 const controls=el('div','ros-actions');
 const toggle=button('Настроить контроль',()=>{
   form.hidden=!form.hidden;toggle.setAttribute('aria-expanded',String(!form.hidden));
   if(!form.hidden&&!current&&!check.disabled)refresh()
 });
 toggle.id='guard-toggle';toggle.setAttribute('aria-controls',form.id);toggle.setAttribute('aria-expanded','false');
 function populate(r){
   current=r;dirty=false;
   const state={normal:'Штатный режим',emergency:'Аварийный режим',check:'Нужно проверить правила и Netwatch',off:'Контроль не установлен'}[r.state];
   info.className=r.state==='normal'&&r.token?'positive':r.state==='off'?'hint':'warn';
   info.textContent=[tr(state),r.prerequisite&&tr(r.prerequisite),r.mode&&tr(new Map(modes).get(r.mode)),r.mode==='individual'&&r.locks?.join(', '),
     r.dns&&(r.dns==='router'?tr('DNS роутера'):tr('Резервный DNS')+' '+r.dns),
     r.state==='normal'&&tr(r.full?'Полный перехват':'Выборочный перехват'),
     r.prefixes>0&&tr('Известные VPN-сети')+' '+r.prefixes,r.volumes>0&&tr('Пути на диске с UUID')+' '+r.volumes].filter(Boolean).join(' · ');
   const legacy=r.state==='off';
   task.options[0]=new Option(tr(legacy?'Установить контроль':'Изменить параметры'),legacy?'install':'policy');
   task.querySelector('[value=manual]')?.remove();
   if(legacy)task.add(new Option(tr('Ручная установка из файла'),'manual'));
   task.selectedIndex=0;
   mode.value=r.mode||'open';
   locks.value=r.mode==='individual'?r.locks?.join('\n')||'':'';
   server.value=r.dns&&r.dns!=='router'?r.dns:'';
   dns.value=server.value?'custom':'router';
   update()
 }
 async function refresh(){
   if(check.disabled)return;
   if(dirty&&!confirm(tr('Загрузить настройки RouterOS и сбросить несохранённые изменения?')))return;
   busy(true);info.textContent=tr('Проверяем RouterOS…');
   try{
     version=host.guardRevision;
     populate(await window.moduleRun('network','guard_status',{},version))
   }catch(e){current=null;info.className='negative';info.textContent=tr(e.message)}
   finally{busy(false)}
 }
 const check=button('Проверить режим',refresh);
 check.id='guard-status';info.setAttribute('role','status');
 title.append(el('h3','','Аварийный режим'),
   hint(tr('Работает на роутере даже при остановке контейнера. Для IPv4 из списка uvpn-main-lan на интерфейсах LAN.').replace('uvpn-main-lan',v?.veth?.profile?.lan||'uvpn-main-lan')),info);
 controls.append(check,toggle);
 const task=choice('guard-task',[['policy','Изменить параметры'],['usb','Проверить и вернуть путь USB'],['remove','Удалить контроль']]);
 const mode=choice('guard-mode',modes);
 const locks=el('textarea');locks.id='guard-locks';locks.rows=3;locks.placeholder='192.168.88.10\n192.168.88.64/26';
 const dns=choice('guard-dns',[['router','DNS роутера'],['custom','Другой IPv4']]);
 const server=el('input');server.id='guard-server';server.placeholder='IPv4';
 const policy=field('Поведение при отказе',mode),ips=field('Защищённые IPv4 или сети /24–/32',locks);
 const resolverField=field('Резервный DNS',dns),hostField=field('IPv4',server);
 const explanation=el('div','stack guard-notes'),result=el('div','stack');
 result.setAttribute('role','status');
 const ready=r=>r?.state==='normal'&&!!r.token;
 const editable=()=>task.value==='install'?current?.state==='off':task.value==='policy'&&ready(current);
 function busy(value){
    check.disabled=value;
    form.setAttribute('aria-busy',String(value));
    for(const input of [task,mode,locks,dns,server,save])input.disabled=value;
    apply.disabled=value||!editable()
 }
 const update=()=>{
    apply.hidden=task.value!=='policy'&&task.value!=='install';save.hidden=!apply.hidden;
    apply.textContent=tr(task.value==='install'?'Установить контроль':'Применить изменения');
    apply.disabled=check.disabled||!editable();
    const off=task.value==='remove'||task.value==='usb';
    policy.hidden=off;ips.hidden=off||mode.value!=='individual';
    resolverField.hidden=off;
    hostField.hidden=resolverField.hidden||dns.value!=='custom';
    result.replaceChildren();explanation.replaceChildren();
    if(task.value==='usb'){explanation.append(hint('При смене имени USB сначала сравните UUID. Файл напечатает команду подтверждения. Она меняет точку монтирования диска и требует остановленного контейнера.'));return}
    if(off){explanation.append(hint('После удаления восстановится поведение без аварийного режима. Если контейнер уже недоступен, возможен прямой выход или потеря связи.'));return}
    explanation.append(hint('При выборочной маршрутизации новые DNS-запросы получат реальные IP и пойдут по общему маршруту. Старые FakeIP через WAN блокируются.'));
    if(mode.value==='open')explanation.append(hint('В режиме Fail-open весь перехватываемый интернет-трафик пойдёт напрямую через провайдера.'));
    if(task.value==='install')explanation.append(hint('Панель создаст Netwatch и правила аварийного режима в RouterOS. Общий черновик останется без изменений.'));
    if(task.value==='manual')explanation.append(hint('Если установка из панели недоступна, импортируйте сценарий вручную в RouterOS.'));
    explanation.append(hint('Для резервного DNS выберите независимый резолвер. DNS роутера должен принимать запросы из LAN и работать без контейнера.'));
    if(mode.value!=='open')explanation.append(hint('Для защищённых клиентов блокируются известные VPN-сети. При полном перехвате останутся локальные адреса и управление роутером.'));
    if(mode.value==='individual')explanation.append(hint('Остальные клиенты используют общий маршрут. Закрепите IP защищённых устройств в DHCP.'));
    if(task.value==='policy')explanation.append(hint(editable()?'Изменения вступят в силу сразу. Общий черновик не применяется.':'Дождитесь штатного режима и нажмите «Проверить режим».'))
 };
 for(const selector of [task,mode,dns])selector.onchange=update;
 form.addEventListener('input',e=>{if(e.target!==task)dirty=true});
 async function waitForMonitor(status){
    for(const delay of [1000,2000,3000,5000,5000,5000]){
       if(ready(status)||status.prerequisite||!['check','normal'].includes(status.state))break;
       info.textContent=tr('Ожидаем первые проверки Netwatch…');
       await new Promise(resolve=>setTimeout(resolve,delay));
       if(host.hidden||!host.isConnected)break;
       status=await window.moduleRun('network','guard_status',{},version)
    }
    return status
 }
 const apply=writeButton('Применить изменения',async()=>{
    if(!editable()||check.disabled)return;
    const install=task.value==='install';
    result.replaceChildren();
    try{
       const list=mode.value==='individual'?protectedList(locks.value).split(','):[];
       const addr=dns.value==='router'?'router':resolver(server.value);
       const selected=tr(new Map(modes).get(mode.value));
       const target=addr==='router'?tr('DNS роутера'):addr;
       if(!confirm([tr(install?'Установить контроль в RouterOS?':'Применить параметры аварийного режима в RouterOS?'),selected,list.join(', '),target,
          mode.value==='open'&&tr('В режиме Fail-open весь перехватываемый интернет-трафик пойдёт напрямую через провайдера.')].filter(Boolean).join('\n')))return;
       busy(true);
       const args={mode:mode.value,locks:list,dns:addr,confirm:true};
       if(install){
          info.className='hint';
          info.textContent=tr('Устанавливаем контроль в RouterOS…')
       }else args.token=current.token;
       current=null;
       const response=await window.moduleEdit('network',install?'guard_install':'guard_update',args,version);
       populate(install?await waitForMonitor(response):response);
       if(install&&!ready(current))result.append(el('div','warn',tr('Готовность контроля не подтверждена. Нажмите «Проверить режим».')));
       else result.append(el('div','positive',tr(install?'Контроль установлен. Netwatch работает.':'Параметры аварийного режима сохранены.')))
    }catch(e){
       if(install&&!current){
          info.className='warn';
          info.textContent=tr('Готовность контроля не подтверждена. Нажмите «Проверить режим».')
       }
       result.append(el('div','negative',tr(e.message)))
    }
    finally{busy(false)}
 });
 apply.id='guard-apply';apply.className='primary';
 const save=button('Скачать сценарий RouterOS',async()=>{
    save.disabled=true;result.replaceChildren();
    try{
       const op=task.value==='manual'?'install':task.value,selected=mode.value,standalone=op==='remove'||op==='usb';
       if(!standalone&&(task.value!=='manual'||current?.state!=='off'))throw Error(tr('Готовность контроля не подтверждена. Нажмите «Проверить режим».'));
       if(!standalone&&!modes.some(([k])=>k===selected))throw Error(tr('Проверьте параметры аварийного режима'));
       const list=!ips.hidden?protectedList(locks.value):'';
       const addr=hostField.hidden?'router':resolver(server.value);
       const response=await fetch(standalone?'/assets/guard-'+op+'.rsc':'/assets/guard.rsc',{cache:'no-store'});
       if(!response.ok)throw Error(tr('Сценарий не загружен'));
       let source=await response.text();
       if(!source.includes('uvpn-guard/v1')||!source.startsWith('{'))throw Error(tr('Сценарий не загружен'));
       if(!standalone)source=source.replace(':local ugMode "open"',':local ugMode "'+selected+'"')
           .replace(':local ugLocks ""',':local ugLocks "'+list+'"')
           .replace(':local ugDNS "router"',':local ugDNS "'+addr+'"');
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
 form.append(fields,ips,notes,apply,save,result);
 host.append(title,controls,form);update()
}
})();
