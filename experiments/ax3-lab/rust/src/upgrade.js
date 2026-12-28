// The only executable choices are the project's authenticated GitHub
// release, an admin-prepared local build, and the supervisor's rescue slot.
(()=>{
  'use strict';
  const api=(action,args={})=>window.moduleRun('upgrade',action,args);
  const tr=s=>window.uiText?.(s)||s;
  const labels={mihomo:'Mihomo',panel:'Панель'};
  const valid=s=>typeof s==='string'&&/^[a-f0-9]{64}$/.test(s);
  const conflict='Подготовлена другая сборка. Сверьте SHA-256 перед установкой.';
  function staged(digest,tag){
    return {tag:tr('Подготовленная сборка')+' · '+(tag||'SHA-256 '+digest.slice(0,12)),
      id:'stage:'+digest,op:'install',digest};
  }
  function options(key,data){
    const row=data.updater?.items?.find(r=>r.component===key);
    const release=data.cache?.uvpnc;
    const entries=[];
    if(valid(row?.next))entries.push({...staged(row.next),ram:!!row.next_ram});
    if(release&&/^v\d{1,4}\.\d{1,6}b$/.test(release.tag)&&release.tag==='v'+release.version&&valid(release[key])){
      const same=row?.current===release[key];
      const localPanel=key==='panel'&&data.installed?.panel===release.version&&!same;
      const tag=key==='panel'?release.version:release.core+' · UvpnC '+release.version;
      if(release.component_updates===false){
        entries.push({tag,source:tr('Только образ'),id:'uvpnc:'+release.tag,release:release.tag});
        return entries
      }
      if(row?.next===release[key]){
        return [{...staged(row.next,tag),release:release.tag,ram:!!row.next_ram,downgrade:release.downgrade===true}];
      }
      const cached=data.cache?.errors?.uvpnc&&!release.selected?' · '+tr('Сохранённые данные'):'';
      entries.push({tag,source:'GitHub'+cached+(release.upx?' · UPX':'')+(same?' · '+tr('Установлено'):''),
        id:'uvpnc:'+release.tag,digest:release[key],op:same||localPanel?null:'github',
        ram:release.sizes?.[key]>data.updater?.disk_budget,release:release.tag,localPanel,
        manifest:release.manifest,downgrade:release.downgrade===true})
    }
    return entries
  }
  async function change(row,choice,notify){
    const component=row.component;
    // RouterOS can prepare the same binary while this tab is open. Check
    // the supervisor before the confirmation and never substitute a different build.
    if(choice.op==='github'){
      const current=(await api('status')).items?.find(r=>r.component===component);
      if(!current||current.current!==row.current)throw Error(tr('Версия компонента изменилась. Проверьте её ещё раз.'));
      if(valid(current.next)){
        if(current.next!==choice.digest)throw Error(tr(conflict));
        choice={...staged(current.next,choice.tag),ram:!!current.next_ram,downgrade:choice.downgrade};
      }
    }
    const action=choice.op;
    const restart=action==='restart',rollback=action==='rollback';
    const effect=component==='panel'?'Панель перезапустится.':'Ядро и панель перезапустятся. Соединения VPN прервутся.';
    const prompt=restart?'Перезапустить установленную версию Mihomo':rollback?'Вернуть предыдущую сборку?':
      action==='github'?'Установить обновление из GitHub?':'Установить подготовленную сборку?';
    const text=[tr(choice.downgrade?'Установить компонент из более раннего выпуска?':prompt),restart?'':tr(labels[component])+' · '+(choice.tag||choice.digest.slice(0,12)),tr(effect)];
    if(choice.downgrade)text.push(tr('Сохраните резервную копию настроек. Старая панель может не поддерживать выбор версий.'));
    if(choice.ram)text.push(tr('Обновление через RAM-диск. При ошибке вернём прежнюю версию. Не выключайте питание. После успеха копия для ручного отката не сохраняется.'));
    if(!confirm(text.filter(Boolean).join('\n')))return;
    notify(tr(action==='github'?'Проверка выпуска GitHub':restart?'Перезапускаем Mihomo…':'Проверяем сборку…'));
    const req=action==='github'?{component,tag:choice.release,current:row.current,digest:choice.digest,
      ...(choice.manifest?{manifest:choice.manifest}:{}),...(choice.downgrade?{downgrade:true}:{})}:
      restart?{component}:{component,rollback,current:row.current,digest:choice.digest};
    const res=await api(action,req);
    if(restart&&!res.request)throw Error(tr('Не получен номер запроса на перезапуск Mihomo.'));
    for(let i=0;i<(action==='github'?360:200);i++){
      await new Promise(resolve=>setTimeout(resolve,1500));
      const data=await api('status').catch(()=>null);
      if(!data)continue;
      const j=data.transfer;
      if(action==='github'&&j?.action==='github'&&j.key===res.key&&j.digest===choice.digest){
        if(j.running){
          notify((j.ram?'RAM · ':'')+tr(j.phase)+(j.total?' · '+size(j.bytes)+' / '+size(j.total):''));continue
        }
        if(j.success===false)throw Error(tr(j.phase))
      }
      notify((choice.ram?'RAM · ':'')+tr('Ждём подтверждения запуска…'));
      const r=data.result;
      if(data.busy||r?.component!==component)continue;
      if(restart){
        if(r.request!==res.request)continue;
        if(r.result!=='restarted')throw Error(tr('Не удалось перезапустить ядро'));
        return tr('Ядро перезапущено без смены версии')
      }
      if(r.digest!==choice.digest||r.rollback!==rollback)continue;
      if(r.result==='ready'&&data.items.some(x=>x.component===component&&x.current===choice.digest)){
        if(component==='panel')location.reload();
        return tr(rollback?'Прежняя версия восстановлена':'Сборка запущена')
      }
      if(r.result==='recovered')throw Error(tr('При запуске произошла ошибка, предыдущая сборка восстановлена'));
      if(r.result==='restore_failed')throw Error(tr('Автоматическое восстановление не подтверждено. Проверьте контейнер.'));
      if(r.result==='rejected')throw Error(tr('Проверка сборки не пройдена'))
    }
    throw Error(tr('Панель ещё не подтвердила запуск. Проверьте состояние повторно.'))
  }
  function actions(key,data,choice,host,busy,run){
    const row=data.updater?.items?.find(r=>r.component===key);
    if(!row)return;
    const disabled=busy||!data.updater.supervised||data.updater.busy||!valid(row.current);
    const add=(label,opt,blocked=false)=>{
      const b=button(tr(label),()=>run(row,opt),disabled||blocked);
      b.dataset.operation=opt.op;
      host.append(b)
    };
    if(choice?.release){
      const link=el('a','button',tr('Описание релиза'));
      link.href='https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/'+encodeURIComponent(choice.release);
      link.target='_blank';link.rel='noopener noreferrer';
      host.append(link);
      if(choice.localPanel)host.append(el('small','dim',tr('Локальная сборка')))
    }
    if(choice?.op==='install')add('Установить',choice);
    if(choice?.op==='github'){
      add(choice.downgrade?'Понизить версию':'Обновить',choice,!!row.next);
      if(row.next)host.append(el('small','warn',tr(conflict)));
    }
    if(valid(row.previous))add('Вернуть',{op:'rollback',digest:row.previous});
    if(key==='mihomo'&&data.updater.can_restart)add('Перезапустить',{op:'restart'})
  }
  window.nativeComponents={options,actions,change};
  window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
    'Панель':'Panel','Подготовленная сборка':'Prepared build','Локальная сборка':'Local build',
    'Понизить версию':'Downgrade',
    'Установить компонент из более раннего выпуска?':'Install the component from an earlier release?',
    'Сохраните резервную копию настроек. Старая панель может не поддерживать выбор версий.':'Back up settings first. The older panel may lack the version picker.',
    [conflict]:'A different build is staged. Verify its SHA-256 before installing.',
    'Версия компонента изменилась. Проверьте её ещё раз.':'The installed component has changed. Check its version again.',
    'Панель и Mihomo обновляются из выпусков Universal VPN Core. Версии Mihomo из MetaCubeX доступны только для просмотра.':'The panel and Mihomo use Universal VPN Core releases. MetaCubeX versions are listed for reference only.',
    'Проверка выпуска GitHub':'Checking GitHub release','Загрузка выпуска с GitHub':'Downloading GitHub release',
    'Только образ':'Image only','Для этого выпуска требуется обновление образа контейнера':'This release requires updating the container image',
    'Установить обновление из GitHub?':'Install the update from GitHub?',
    'Ждём подтверждения запуска…':'Waiting for startup confirmation…',
    'Перезапустить установленную версию Mihomo':'Restart the installed version of Mihomo',
    'Перезапускаем Mihomo…':'Restarting Mihomo…','Не удалось перезапустить ядро':'Core restart failed',
    'Ядро перезапущено без смены версии':'Core restarted without changing the version',
    'Не получен номер запроса на перезапуск Mihomo.':'Core restart did not return a request ID.'
  }))
})();
