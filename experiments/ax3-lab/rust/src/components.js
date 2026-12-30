// A single component row includes the installed version, all release sources
// and only the operations allowed by the corresponding installer.
(() => {
  'use strict';
  const style=el('style');
  style.textContent=`
    #pkg-list {container-type:inline-size}
    #pkg-list select {width:100%;text-overflow:ellipsis}
    #pkg-list .flex {gap:6px;justify-content:flex-end}
    #pkg-list button {padding-inline:7px;white-space:nowrap}
    @container (min-width:730px) {
      #pkg-list table {table-layout:fixed}
      #pkg-list :is(td,th) {padding:10px 8px}
      #pkg-list th:first-child {width:18%}
      #pkg-list th:nth-child(2) {width:15%}
      #pkg-list th:nth-child(3) {width:22%}
      #pkg-list :is(th,td):first-child {padding-left:14px}
      #pkg-list :is(th,td):last-child {padding-right:14px}
    }
    @container (max-width:729px) {
      #pkg-list table:not(.wide),#pkg-list tbody {display:block;width:100%}
      #pkg-list thead {display:none}
      #pkg-list table:not(.wide) tr {display:grid;grid-template-columns:repeat(2,minmax(0,1fr));align-items:center;gap:8px;padding:12px;border-bottom:1px solid var(--line);border-top:0}
      #pkg-list table:not(.wide) td {display:block;min-width:0;padding:0;border:0}
      #pkg-list table:not(.wide) td:before {display:none}
      #pkg-list td:nth-child(2) {text-align:right}
      #pkg-list td:nth-child(n+3) {grid-column:1/-1}
    }
    @container (max-width:335px) {
      #pkg-list button {padding-inline:4px;font-size:12px}
      #pkg-list .flex {gap:4px}
    }
  `;
  document.head.append(style);
  const labels={panel:'Панель',uvpnc:'Universal VPN Core',mihomo:'Mihomo',xray:'Xray','sing-box':'sing-box',openvpn:'OpenVPN CLI',
    'wireguard-tools-wg':'WireGuard tools',busybox:'BusyBox','apk-tools':'Alpine APK',
    'ca-certificates':'Сертификаты CA','iptables-legacy':'iptables legacy',
    musl:'musl libc',libssl3:'OpenSSL TLS',libcrypto3:'OpenSSL Crypto',python3:'Python 3'};
  const repos={mihomo:'MetaCubeX/mihomo',xray:'XTLS/Xray-core','sing-box':'SagerNet/sing-box'};
  const optional=['openvpn','wireguard-tools-wg','sing-box','xray'];
  const transfer=el('div','hint');
  transfer.hidden=true;transfer.setAttribute('role','status');
  const selected=new Map(),api=(action,args={})=>window.moduleRun('system',action,args);
  const visible=()=>$('packages')&&!$('packages').closest('[hidden]')&&!document.hidden;
  const live=()=>window.telemetryLive?.()===true;
  const note=text=>el('div','hint',text);
  const tr=text=>window.uiText?.(text)||text;
  let latest,reported,serial=0,reading=false,sending='',timer,patched=false,readError='',localVersion='',release;
  const stable=tag=>typeof tag==='string'&&/^v?\d{1,5}\.\d{1,5}(?:\.\d{1,5})?$/.test(tag);
  const tagNumber=tag=>String(tag).replace(/^v/,'').split('.').map(Number);
  function newer(a,b){
    if(!stable(a)||!stable(b))return false;
    const x=tagNumber(a),y=tagNumber(b);
    for(let i=0;i<3;i++)if((x[i]||0)!==(y[i]||0))return (x[i]||0)>(y[i]||0);
    return false;
  }
  // Compare Alpine's dotted numeric releases and their package revisions
  // separately. Do not guess the order of unknown upstream suffixes.
  function newerApk(a,b){
    const parse=v=>/^(.+)-r(\d+)$/.exec(v);
    const x=parse(a),y=parse(b);
    if(!x||!y)return false;
    if(x[1]===y[1])return Number(x[2])>Number(y[2]);
    if(![x,y].every(v=>/^\d+(?:\.\d+)*$/.test(v[1])))return false;
    const left=x[1].split('.').map(Number),right=y[1].split('.').map(Number);
    for(let i=0;i<Math.max(left.length,right.length);i++){
      const difference=(left[i]||0)-(right[i]||0);
      if(difference)return difference>0
    }
    return false
  }
  function versionLabel(installed,target,compare){
    if(!installed)return 'Установить';
    if(installed===target)return 'Переустановить';
    if(compare(target,installed))return 'Обновиться';
    return compare(installed,target)?'Понизить версию':'Изменить версию'
  }
  function fallback(ms=0){
    clearTimeout(timer);timer=null;
    if(!live()&&visible()&&!reading&&!sending)timer=setTimeout(()=>{timer=null;if(!live())read()},ms);
  }
  async function read(){
    if(!visible()||reading||sending)return;
    clearTimeout(timer);timer=null;
    const ticket=++serial,before=reported;
    let reread=false;
    reading=true;
    try{
      const data=await api('components');
      if(!data.github)data.github=await window.moduleRun('components','status');
      try{data.updater=await window.moduleRun('upgrade','status')}
      catch(e){data.updaterError=e.message}
      if(ticket!==serial)return;
      if(before!==reported){
        // A terminal frame may arrive while the catalogue is still in flight.
        const job=data.github.job;
        reread=!reported.running&&(job?.running||job?.key!==reported.key);
        data.github.job=reported;
      }
      latest=data;readError='';
    }catch(e){if(ticket===serial)readError=e.message}
    finally{
      if(ticket===serial){
        reading=false;
        if(reread)read();
        else{paint(true);fallback(readError?5000:latest?.github?.job?.running?1400:15000)}
      }
    }
  }
  window.addEventListener('uvpnc-telemetry',({detail})=>{
    if(!live()){if(!timer)fallback();return}
    clearTimeout(timer);timer=null;
    const job=detail?.component;
    if(!job||!visible())return;
    reported=job;
    if(!latest)return;
    const previous=latest.github.job;
    latest.github.job=job;
    if(!job.running&&(previous?.running||previous?.key!==job.key))read();
    else paint();
  });
  async function run(action,key,version){
    if(sending||latest?.github?.job?.running)return;
    const apk=action.startsWith('apk-'),op=apk?action.slice(4):action;
    const target=[labels[key]||key,version,apk?'Alpine':'GitHub'].filter(Boolean).join(' · ');
    const prompts={install:'Установить выбранную версию?',delete:'Удалить компонент?',
      restart:'Перезапустить активный клиент?',rollback:'Вернуть предыдущую версию?'};
    if(prompts[op]&&!confirm(tr(prompts[op])+'\n'+target))return;
    clearTimeout(timer);timer=null;
    ++serial;reading=false;sending=action;paint();
    const before=reported;
    try{
      if(action==='versions')await api('versions');
      else if(apk){
        const result=await api('package',{name:key,operation:op,version:version||''});
        if(result?.ram_update)toast(tr('Пакет проверен и установлен через RAM-диск'));
      }
      else{
        const result=await window.moduleRun('components',op,{component:key,...(version?{version}:{})});
        if(before===reported||reported.key!==result.job.key)latest.github.job=result.job;
      }
    }catch(err){toast(err.message,true)}
    finally{
      sending='';
      if(!live()||!latest.github.job?.running||apk||action==='versions')await read();
      paint();
    }
  }
  async function nativeChange(row,choice){
    if(sending||latest?.github?.job?.running||latest?.updater?.busy)return;
    ++serial;reading=false;sending='native';clearTimeout(timer);timer=null;
    transfer.hidden=true;
    try{
      const result=await window.nativeComponents.change(row,choice,message=>{
        transfer.hidden=false;transfer.className='hint';transfer.textContent=message;
        paint()
      });
      if(result){transfer.hidden=false;transfer.className='positive';transfer.textContent=result}
    }catch(err){
      transfer.hidden=false;transfer.className='negative';transfer.textContent=err.message
    }finally{
      sending='';await read();paint()
    }
  }
  function releases(key,repo,cache,local){
    // Official core archives lack the required patch. Only the supervised,
    // hash-pinned updater below can replace Mihomo or the running panel.
    const checked=key==='mihomo'?[]:list(repo.entries),entries=new Map(checked.map(e=>[e.version,e]));
    const all=[...new Set([...list(repo.tags),...list(cache.releases?.[key]),...entries.keys()].filter(stable))];
    const rows=all.map(tag=>({tag,id:'git:'+tag,entry:entries.get(tag),source:'GitHub'}));
    if(local&&(key==='mihomo'||!entries.has(local)))rows.unshift({id:'local:'+local,tag:local,source:'Установленная сборка',installed:true});
    if(key!=='mihomo')for(const tag of new Set(list(cache.apk?.[key])))rows.push({id:'apk:'+tag,tag,source:'Alpine',apk:true});
    return rows;
  }
  function makeRow(key,data,cache,busy,details){
    const github=data.github||{},core=key==='mihomo',native=core||key==='panel',side=native?null:github.clients?.[key];
    const name=labels[key]||key,repo=(core?github.mihomo:side)||{};
    const apk=data.installed?.[key],external=side?.present&&!side?.installed;
    const local=native?apk||(core?localVersion:''):side?.installed;
    const version=local||(external?'Внешняя установка':apk)||(core?'Версия неизвестна':'Не установлен');
    const title=el('div'),current=el('div','',version);
    if(key==='panel'&&data.updater?.fixpack==='0.93b-fix1')current.append(el('small','positive','Fix 1'));
    title.append(el('strong','',name));
    if(key==='panel')title.append(el('small','dim','Universal VPN Core'));
    else if(core)title.append(el('small',patched?'positive':'dim',patched?'Патч учёта и DNS':'В составе образа'));
    else if(side?.present)title.append(el('small','',external?'Внешняя установка':'GitHub'));
    else if(apk)title.append(el('small','','Alpine'));
    if(side?.present&&apk)current.append(el('small','','Alpine · '+apk));
    const choices=key==='panel'?[]:releases(key,repo,cache,local);
    if(native)choices.unshift(...window.nativeComponents.options(key,data));
    const picker=el('select');picker.setAttribute('aria-label',name+' · '+tr('Доступные версии'));
    picker.dataset.component=key;
    for(const r of choices){
      const selectedLocal=r.entry&&r.entry===repo.entries[0]&&repo.local;
      const label=[r.tag,r.source,selectedLocal?'локально':''].filter(Boolean).join(' · ');
      picker.add(new Option(label,r.id));
    }
    const saved=choices.find(r=>r.id===selected.get(key));
    const apkUpdate=apk&&!side?.present&&choices.filter(r=>r.apk&&newerApk(r.tag,apk))
      .reduce((best,r)=>!best||newerApk(r.tag,best.tag)?r:best,null);
    const preferred=choices.find(r=>r.op||r.release)||choices.find(r=>r.entry&&newer(r.tag,local))||apkUpdate||
      choices.find(r=>r.installed||r.tag===local)||choices.find(r=>r.apk&&r.tag===apk)||
      choices.find(r=>r.entry)||choices[0];
    if(choices.length)picker.value=(saved||preferred).id;
    else picker.add(new Option(cache.checked?'Нет версий':'Проверьте доступные версии',''));
    picker.disabled=busy||!choices.length;
    const actions=el('div','flex wrap'),description=el('div','hint'),extra=el('details');
    if(side){
      extra.open=!!document.querySelector('#release-components [data-details="'+key+'"][open]');
      extra.dataset.details=key;
      extra.append(el('summary','',name+' · SHA-256'),description);details.append(extra)
    }
    function redraw(){
      const choice=choices.find(r=>r.id===picker.value);
      actions.replaceChildren();
      if(side){
        const e=choice?.entry;
        extra.hidden=!e;
        description.textContent=e?[e.asset,size(e.size),'SHA-256 '+e.sha256].join(' · '):'';
      }
      const add=(label,action,version,disabled=false)=>{
        const b=button(tr(label),()=>run(action,key,version),busy||disabled);
        if(label==='Обновиться')b.classList.add('primary');
        if(action.endsWith('delete'))b.className='negative';
        actions.append(b);
      };
      if(choice?.apk){
        const label=versionLabel(apk,choice.tag,newerApk);
        add(label,'apk-install',choice.tag,!data.apk);
        if(optional.includes(key)&&apk)add('Удалить','apk-delete',apk,!data.apk);
      }else if(choice?.entry){
        const label=versionLabel(local,choice.tag,newer);
        add(label,'install',choice.tag,external||!github.supported);
      }else if(choice&&repos[key]&&stable(choice.tag)){
        const link=el('a','button','Описание релиза');
        link.href='https://github.com/'+repos[key]+'/releases/tag/'+encodeURIComponent(choice.tag);
        link.target='_blank';link.rel='noopener noreferrer';
        if(!core&&!choice.installed)actions.append(note('Только просмотр'));
        actions.append(link);
      }else if(!choice&&!native)actions.append(note(data.apk?'Нет списка версий':'APK отсутствует'));
      if(native)window.nativeComponents.actions(key,data,choice,actions,busy||!!readError,nativeChange);
      if(side&&(local||apk||external)){
        if(local&&side.previous&&!choice?.apk){
          add(tr('Вернуть')+' '+side.previous,'rollback',side.previous,!github.supported);
          actions.lastElementChild.title=tr(side.offline?'Откат из локальной копии с проверкой SHA-256':'Откат из проверенного архива релиза');
        }
        add('Перезапустить','restart',undefined,!github.supported);
        if(local&&!choice?.apk)add('Удалить','delete',undefined,!github.supported)
      }
    }
    picker.onchange=()=>{selected.set(key,picker.value);redraw()};redraw();
    return {row:[title,current,picker,actions],count:choices.filter(r=>!r.installed).length};
  }
  const status=el('div');
  status.setAttribute('role','status');
  function retryMessage(){
    const error=el('div','flex wrap warn',readError);
    error.append(button('Обновить',read));return error;
  }
  function paint(polled=false){
    if(!visible())return;
    if(!latest){
      $('packages').replaceChildren(readError?retryMessage():note('Получение версий…'));return;
    }
    const host=$('packages'),data=release===undefined?latest:{...latest,cache:{...latest.cache,uvpnc:release}},cache=data.cache||{},github=data.github||{},job=github.job||{};
    const busy=!!(sending||job.running||data.updater?.busy);
    // Phase and byte counters change frequently. Only the status text needs
    // updating, not every release selector or the supervisor status request.
    status.hidden=!job.phase||job.action==='github'&&sending==='native';
    status.className=job.running?'hint':job.success===false?'negative':'positive';
    const progress=job.total&&job.running?' · '+size(job.bytes)+' / '+size(job.total):'';
    status.textContent=(job.component?labels[job.component]+' · ':'')+tr(job.phase||'')+progress+
      (job.recovered?' · '+tr('Автоматический откат выполнен'):'');
    const changed=stamp(host.id,[{...data,github:{...github,job:!!job.running}},sending,patched,localVersion,readError,release?.tag]);
    if(!changed)return;
    const noteBox=el('div','box stack'),grid=el('div','box list'),top=el('div','spread'),wrapper=el('div','box stack');
    grid.id='pkg-list';
    const keys=[...new Set(['panel','mihomo',...optional,...list(data.names)])];
    const rows=keys.map(key=>makeRow(key,data,cache,busy,noteBox));
    const total=rows.reduce((n,r)=>n+r.count,0);
    const refresh=button(sending==='versions'?'Проверка каталогов…':'Проверить доступные версии',()=>run('versions'),busy);
    refresh.className='primary';
    const summary=el('div','flex wrap');
    summary.append(note('Панель · '+(data.installed?.panel||'Rust')),note(github.platform||'Linux'));
    if(cache.checked)summary.append(note('Проверено · '+new Date(cache.checked*1000).toLocaleString('ru-RU')),note('Версий · '+total));
    else summary.append(note('Каталог ещё не загружен'));
    top.append(summary,refresh);$('component-catalog').replaceChildren(top);
    if(readError)wrapper.append(retryMessage());
    if(data.updaterError)wrapper.append(el('div','warn',data.updaterError));
    const issues={...cache.errors};
    for(const [key,row] of Object.entries(github.clients||{}))if(row.error)issues[key]=row.error;
    if(github.mihomo?.error)issues.mihomo=github.mihomo.error;
    for(const [key,msg] of Object.entries(issues)){
      const when=cache.verified_at?.[key],source=labels[key]||({apk:'Alpine',github:'GitHub'})[key]||key;
      const warning=el('div','warn',source+' · '+tr(msg));
      if(key==='apk'&&data.updater?.items?.some(r=>r.component==='panel'&&r.next)){
        warning.append(note(tr('Можно установить подготовленную сборку панели без обновления пакетов Alpine.')));
      }
      if(when&&(key!=='uvpnc'||cache.uvpnc))warning.append(note(tr('Сохранённые данные')+' · '+new Date(when*1000).toLocaleString('ru-RU')));
      wrapper.append(warning)
    }
    if(!github.supported)wrapper.append(note('Установка доступна в образах Linux ARMv7, ARM64, x86 и x86-64.'));
    wrapper.append(status,transfer);
    wrapper.className='stack';host.replaceChildren(wrapper,grid);
    table(grid.id,['Компонент','Текущая версия','Доступные версии','Управление'],rows.map(r=>r.row));
    const why='Панель и Mihomo обновляются из выпусков Universal VPN Core. Версии Mihomo из MetaCubeX доступны только для просмотра.';
    noteBox.prepend(note('Если для двух версий не хватает места, обновление выполняется в ОЗУ с автоматическим откатом при ошибке. Не отключайте питание.'),note(why),note('Для установки из GitHub нужен архив для этой архитектуры с опубликованной суммой SHA-256.'));
    $('release-components').replaceChildren(noteBox)
  }
  window.refreshComponents=read;
  // Keep the explicit selection across telemetry and catalog refreshes.
  // null means a selection is pending or failed. Never substitute latest.
  window.useRelease=item=>{
    release=item;
    for(const key of ['panel','mihomo'])selected.delete(key);
    paint();
  };
  window.renderReleases=(v,changed)=>{
    if(!visible())return;
    patched=v?.traffic?.source==='core';
    localVersion=dash?.system?.core||'';
    paint();
    if(changed||!latest&&!readError)read();
    else if(!timer&&!live())fallback();
  };
  window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
    'Можно установить подготовленную сборку панели без обновления пакетов Alpine.':'You can install the prepared panel build without updating Alpine packages.',
    'Превышено время ожидания APK':'APK request timed out',
    'Версий':'Versions','Проверка каталогов…':'Checking catalogs…','Версия неизвестна':'Unknown version',
    'Патч учёта и DNS':'Metering and DNS patch','Установленная сборка':'Installed build',
    'Официальные версии Mihomo доступны для просмотра. В них нет патча для точного учёта трафика и персонального DNS.':'Official Mihomo versions are listed for reference. They lack the patch for precise traffic metering and individual DNS.',
    'Mihomo входит в образ. Официальные версии доступны для просмотра.':'Mihomo is part of the image. Official versions are listed for reference.',
    'Для установки из GitHub нужен архив для этой архитектуры с опубликованной суммой SHA-256.':'Installation from GitHub requires an archive for this architecture with a published SHA-256 checksum.',
    'Проверьте доступные версии':'Check available versions','Нет версий':'No versions','Сохранённые данные':'Cached data',
    'Текущая версия':'Current version','Доступные версии':'Available versions','Описание релиза':'Release notes',
    'Обновиться':'Update','Изменить версию':'Change version','Установить выбранную версию?':'Install the selected version?',
    'Удалить компонент?':'Remove this component?','Перезапустить активный клиент?':'Restart the active client?',
    'Вернуть предыдущую версию?':'Revert to the previous version?','Только просмотр':'Read only',
    'Автоматический откат выполнен':'Automatic rollback complete',
    'Откат из локальной копии с проверкой SHA-256':'Rollback from the local SHA-256 checked copy',
    'Откат из проверенного архива релиза':'Rollback from the verified release archive',
    'Сертификаты CA':'CA certificates','Получение версий…':'Loading versions…'
  }));
})();
