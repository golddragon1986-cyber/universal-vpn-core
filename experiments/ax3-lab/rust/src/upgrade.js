// The only executable choices are the project's authenticated GitHub
// release, an admin-prepared local build, and the supervisor's rescue slot.
(()=>{
  'use strict';
  const api=(action,args={})=>window.moduleRun('upgrade',action,args);
  const tr=s=>window.uiText?.(s)||s;
  const labels={mihomo:'Mihomo',panel:'Панель'};
  const valid=s=>typeof s==='string'&&/^[a-f0-9]{64}$/.test(s);
  const conflict='Подготовлена другая сборка. Сверьте SHA-256 перед установкой.';
  const issues=(data,key)=>(data?.issues||[]).filter(i=>i.component==='all'||i.component===key);
  const describe=i=>{
    const en=document.documentElement.lang==='en';
    const where=i.scope==='ram'?'RAM':i.scope==='disk'?tr('Диск'):'';
    return [i.code,where,(en&&i.message_en||i.message)+' '+(en&&i.action_en||i.action)].filter(Boolean).join(' · ');
  };
  const stageLabel=s=>[s.scope==='ram'?'RAM':tr('Диск'),valid(s.digest)?'SHA-256 '+s.digest.slice(0,12):tr('Неполный комплект')].join(' · ');
  const changed='Подготовленные файлы изменились. Проверьте состояние ещё раз.';
  async function isolate(row,stage){
    const {component,current}=row;
    const now=await api('status');
    const found=now.items?.find(i=>i.component===component);
    if(now.busy||now.transfer?.running||found?.current!==current||
       !found?.stages?.some(s=>s.scope===stage.scope&&s.token===stage.token))throw Error('CMP_CHANGED · '+tr(changed));
    const warning=tr('Файлы будут перемещены в отдельный каталог на том же носителе. Место не освободится. Установленная версия и резерв останутся без изменений.');
    const detail=[tr('Отложить подготовленные файлы?'),tr(labels[component])+' · '+stageLabel(stage),
      valid(stage.digest)?'SHA-256 '+stage.digest:'',warning,
      stage.scope==='ram'?tr('Файлы в ОЗУ исчезнут при остановке контейнера.'):''];
    if(!confirm(detail.filter(Boolean).join('\n')))return;
    let result;
    try { result=await api('isolate',{confirm:true,component,current,scope:stage.scope,token:stage.token}) }
    catch(e){throw Error(tr(e.message))}
    const status=await api('status').catch(()=>null);
    const check=status?.items?.find(i=>i.component===component);
    const clean=check&&check.current===current&&!check.stages?.length&&
      !issues(status,component).some(i=>i.blocking)&&!status.busy&&!status.transfer?.running;
    return [tr('Файлы отложены.'),result.held,clean?tr('Можно выбрать выпуск заново.'):tr('Повторите проверку перед установкой.')].filter(Boolean).join(' ');
  }
  function staged(digest,tag){
    return {tag:tr('Подготовленная сборка')+' · '+(tag||'SHA-256 '+digest.slice(0,12)),
      id:'stage:'+digest,op:'install',digest};
  }
  function options(key,data){
    const row=data.updater?.items?.find(r=>r.component===key);
    const primary=data.cache?.uvpnc;
    const core=key==='mihomo';
    const entries=[];
    if(valid(row?.next))entries.push({...staged(row.next),ram:!!row.next_ram});
    const builds=core?[primary,...(data.mihomo_builds||[])]:[primary];
    // A cached older release can contain the very same binary as a newer
    // kit. Prefer the newer label unless the administrator chose a tag.
    if(core&&!primary?.selected){
      const rank=r=>Number(r?.version?.replace(/(b|rc)$/,''))||0;
      builds.sort((a,b)=>rank(b)-rank(a))
    }
    const seen=new Set(),tags=new Set();
    for(const release of builds){
      if(!release||!/^v\d{1,4}\.\d{1,6}(?:b|rc)$/.test(release.tag)||release.tag!=='v'+release.version||!valid(release[key]))continue;
      if(core&&(release.patched_core!==true||release.component_updates!==true||!valid(release.manifest)))continue;
      if(seen.has(release[key])||tags.has(release.tag))continue;
      seen.add(release[key]);tags.add(release.tag);
      const same=row?.current===release[key];
      const localPanel=key==='panel'&&valid(row?.current)&&data.installed?.panel===release.version&&!same;
      const tag=key==='panel'?release.version:release.core+' · UvpnC '+release.version;
      if(release.component_updates===false){
        entries.push({tag,source:tr('Только образ'),id:'uvpnc:'+release.tag,release:release.tag});
        return entries
      }
      if(row?.next===release[key]){
        return [{...staged(row.next,tag),release:release.tag,ram:!!row.next_ram,downgrade:release.downgrade===true}];
      }
      const cached=release===primary&&data.cache?.errors?.uvpnc&&!release.selected?' · '+tr('Сохранённые данные'):'';
      entries.push({tag,source:'GitHub'+cached+(release.upx?' · UPX':'')+(same?' · '+tr('Установлено'):''),
        id:'uvpnc:'+release.tag,digest:release[key],op:same||localPanel&&!valid(release.manifest)?null:'github',
        ram:release.sizes?.[key]>data.updater?.disk_budget,release:release.tag,localPanel,
        restoreBase:key==='mihomo'&&data.updater?.fixpack==='0.93b-fix1'&&release.version==='0.93b'&&!same,
        installed:same,manifest:release.manifest,downgrade:release.downgrade===true})
    }
    return entries
  }
  async function change(row,choice,notify){
    const component=row.component;
    if(choice.op==='isolate')return isolate(row,choice.stage);
    if(choice.op==='recheck'){
      const state=await api('status');
      const blockers=issues(state,component).filter(i=>i.blocking);
      if(blockers.length)throw Error(blockers.map(describe).join('\n'));
      return tr('Проверка завершена. Обновлены сведения о файлах.');
    }
    // RouterOS can prepare the same binary while this tab is open. Check
    // the supervisor before the confirmation and never substitute a different build.
    const before=await api('status');
    if(before.busy||before.transfer?.running)throw Error(tr('Дождитесь завершения текущей операции'));
    if(choice.op==='github'){
      const current=before.items?.find(r=>r.component===component);
      if(!current||current.current!==row.current)throw Error(tr('Версия компонента изменилась. Проверьте её ещё раз.'));
      if(valid(current.next)){
        if(current.next!==choice.digest)throw Error(tr(conflict));
        choice={...staged(current.next,choice.tag),ram:!!current.next_ram,downgrade:choice.downgrade,localPanel:choice.localPanel};
      }
    }
    const action=choice.op;
    const restart=action==='restart',rollback=action==='rollback';
    const effect=component==='panel'?'Панель перезапустится.':'Ядро и панель перезапустятся. Соединения VPN прервутся.';
    const prompt=restart?'Перезапустить установленную версию Mihomo':rollback?'Вернуть предыдущую сборку?':
      action==='github'?'Установить обновление из GitHub?':'Установить подготовленную сборку?';
    const text=[tr(choice.downgrade?'Установить компонент из более раннего выпуска?':prompt),restart?'':tr(labels[component])+' · '+(choice.tag||choice.digest.slice(0,12)),tr(effect)];
    if(choice.restoreBase)text.unshift(tr('Вернуть исходное ядро 0.93b? Оно не ведёт статистику по ID правил.'));
    if(choice.downgrade)text.push(tr(component==='mihomo'?'В более раннем ядре могут отсутствовать функции текущей конфигурации.':'Сохраните резервную копию настроек. Старая панель может не поддерживать выбор версий.'));
    if(choice.localPanel)text.unshift(tr('Заменить текущий файл официальной панелью той же версии? Локальные изменения программы будут потеряны.'),
      tr('Текущий SHA-256')+' '+row.current,tr('Официальный SHA-256')+' '+choice.digest);
    if(choice.ram)text.push(tr('Обновление через RAM-диск. При ошибке вернём прежнюю версию. Не выключайте питание. После успеха копия для ручного отката не сохраняется.'));
    if(!confirm(text.filter(Boolean).join('\n')))return;
    notify(tr(action==='github'?'Проверка выпуска GitHub':restart?'Перезапускаем Mihomo…':'Проверяем сборку…'));
    const req=action==='github'?{component,tag:choice.release,current:row.current,digest:choice.digest,
      ...(choice.manifest?{manifest:choice.manifest}:{}),...(choice.downgrade?{downgrade:true}:{}),
      ...(choice.localPanel?{reinstall:true}:{})}:
      restart?{component}:{component,rollback,current:row.current,digest:choice.digest};
    const res=await api(action,req);
    if(restart&&!res.request)throw Error(tr('Не получен номер запроса на перезапуск Mihomo.'));
    const until=Date.now()+(action==='github'?540000:300000);
    while(Date.now()<until){
      await new Promise(resolve=>setTimeout(resolve,1500));
      let data;
      try{data=await api('status')}
      catch(e){
        if(e.status===401&&await window.updateNeedsAccess?.()){
          location.replace('/');
          return;
        }
        continue;
      }
      if(!data)continue;
      const stalled=issues(data,component).find(i=>i.code==='CMP_STALLED');
      if(stalled)throw Error(describe(stalled));
      const j=data.transfer;
      if(action==='github'&&j?.action==='github'&&j.key===res.key&&j.digest===choice.digest){
        if(j.running){
          notify((j.ram?'RAM · ':'')+tr(j.phase)+(j.total?' · '+size(j.bytes)+' / '+size(j.total):''));continue
        }
        if(j.success===false)throw Error(tr(j.phase))
      }
      notify((choice.ram?'RAM · ':'')+tr('Ждём подтверждения запуска…'));
      const r=data.result;
      if(data.busy||r?.component!==component||(before.result_id&&before.result_id===data.result_id))continue;
      if(restart){
        if(r.request!==res.request)continue;
        if(r.result!=='restarted')throw Error(tr('Не удалось перезапустить ядро'));
        return tr('Ядро перезапущено без смены версии')
      }
      if(r.digest!==choice.digest||r.rollback!==rollback)continue;
      const failure=issues(data,component).find(i=>i.scope==='history'&&i.code===r.code);
      if(failure)throw Error(describe(failure));
      if(r.result==='ready'&&data.items.some(x=>x.component===component&&x.current===choice.digest)){
        if(component==='panel')location.reload();
        return tr(rollback?'Прежняя версия восстановлена':'Сборка запущена')
      }
      if(r.result==='recovered')throw Error(tr('При запуске произошла ошибка, предыдущая сборка восстановлена'));
      if(r.result==='restore_failed')throw Error(tr('Автоматическое восстановление не подтверждено. Проверьте контейнер.'));
      if(r.result==='rejected')throw Error(tr('Проверка сборки не пройдена'))
    }
    throw Error('CMP_UNCONFIRMED · '+tr('Панель ещё не подтвердила запуск. Проверьте состояние повторно.'))
  }
  function actions(key,data,choice,host,busy,run){
    const row=data.updater?.items?.find(r=>r.component===key);
    if(!row)return;
    const disabled=busy||!data.updater.supervised||data.updater.busy||!valid(row.current);
    const problems=issues(data.updater,key);
    const blocked=problems.some(i=>i.blocking);
    const add=(label,opt,blocked=false)=>{
      const b=button(tr(label),()=>run(row,opt),disabled||blocked);
      b.dataset.operation=opt.op;
      if(label==='Обновиться')b.classList.add('primary');
      host.append(b)
    };
    if(choice?.release){
      const link=el('a','button',tr('Описание релиза'));
      link.href='https://github.com/golddragon1986-cyber/universal-vpn-core/releases/tag/'+encodeURIComponent(choice.release);
      link.target='_blank';link.rel='noopener noreferrer';
      host.append(link);
      if(choice.localPanel)host.append(el('small','dim',tr('Локальная сборка · номер версии совпадает, SHA-256 отличается.')))
    }
    if(choice?.op==='install')add('Установить',choice,blocked);
    if(choice?.op==='github'){
      add(choice.restoreBase?'Вернуть исходное ядро':choice.localPanel?'Вернуть официальную':choice.downgrade?'Понизить версию':'Обновиться',choice,!!row.next||blocked);
      if(row.next)host.append(el('small','warn',tr(conflict)));
    }
    if(valid(row.previous))add('Вернуть',{op:'rollback',digest:row.previous});
    if(key==='mihomo'&&data.updater.can_restart)add('Перезапустить',{op:'restart'});
    const visible=problems.filter(i=>i.component!=='all'||key==='panel');
    for(const i of visible){
      const note=el('small','warn',describe(i));
      note.style.overflowWrap='anywhere';note.dataset.issue=i.code;
      host.append(note);
    }
    for(const stage of row.stages||[]){
      if(!valid(stage.token))continue;
      const label=tr('Отложить')+' · '+(stage.scope==='ram'?'RAM':tr('Диск'));
      add(label,{op:'isolate',stage});
      host.lastElementChild.title=stageLabel(stage);
    }
    if(visible.length||row.stages?.length){
      const recheck=button(tr('Проверить файлы'),()=>busy?window.refreshComponents?.():run(row,{op:'recheck'}),false);
      recheck.dataset.operation='recheck';host.append(recheck)
    }
  }
  window.nativeComponents={options,actions,change};
  window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
    'Вернуть исходное ядро':'Restore original core',
    'Вернуть исходное ядро 0.93b? Оно не ведёт статистику по ID правил.':'Restore the original 0.93b core? It does not record traffic by rule ID.',
    'Панель':'Panel','Подготовленная сборка':'Prepared build','Локальная сборка':'Local build',
    'Локальная сборка · номер версии совпадает, SHA-256 отличается.':'Local build · same version, different SHA-256.',
    'Вернуть официальную':'Restore official build','Текущий SHA-256':'Current SHA-256','Официальный SHA-256':'Official SHA-256',
    'Заменить текущий файл официальной панелью той же версии? Локальные изменения программы будут потеряны.':'Replace this file with the official panel of the same version? Local program changes will be lost.',
    'Отложить':'Set aside','Проверить файлы':'Recheck files','Диск':'Disk','Неполный комплект':'Incomplete staging files',
    [changed]:'The staged files changed. Check again.',
    'Отложить подготовленные файлы?':'Set the staged files aside?',
    'Файлы будут перемещены в отдельный каталог на том же носителе. Место не освободится. Установленная версия и резерв останутся без изменений.':'Files move to a separate directory on the same volume. This does not free space. The installed version and rollback copy stay unchanged.',
    'Файлы в ОЗУ исчезнут при остановке контейнера.':'Files in RAM are lost when the container stops.',
    'Файлы отложены.':'Files set aside.',
    'Можно выбрать выпуск заново.':'You can select a release again.',
    'Повторите проверку перед установкой.':'Recheck before installation.',
    'Проверка завершена. Обновлены сведения о файлах.':'File status refreshed.',
    'Панель ещё не подтвердила запуск. Проверьте состояние повторно.':'Startup is unconfirmed. Recheck status before continuing.',
    'CMP_HOLD · Не удалось отложить файлы. Проверьте свободное место и права на каталог обновления.':'CMP_HOLD · Could not move files. Check free space and update directory permissions.',
    'CMP_HOLD_PARTIAL · Перенос прерван. Сохраните файлы из каталога held-* и повторите проверку.':'CMP_HOLD_PARTIAL · Move interrupted. Preserve files in held-* and recheck.',
    'CMP_ACCESS · Проверьте права и тип файлов обновления. Ссылки не перемещаются.':'CMP_ACCESS · Check permissions and file type. Links cannot be moved.',
    'CMP_CHANGED · Подготовленные файлы изменились. Проверьте состояние ещё раз.':'CMP_CHANGED · Staged files changed. Check again.',
    'Понизить версию':'Downgrade',
    'Установить компонент из более раннего выпуска?':'Install the component from an earlier release?',
    'Сохраните резервную копию настроек. Старая панель может не поддерживать выбор версий.':'Back up settings first. The older panel may lack the version picker.',
    [conflict]:'A different build is staged. Verify its SHA-256 before installing.',
    'Версия компонента изменилась. Проверьте её ещё раз.':'The installed component has changed. Check its version again.',
    'Для Mihomo доступны совместимые сборки UvpnC с патчем учёта и DNS. Одинаковые файлы показаны один раз.':'Mihomo lists compatible UvpnC builds with the accounting and DNS patch. Identical binaries appear once.',
    'В более раннем ядре могут отсутствовать функции текущей конфигурации.':'An older core may lack features used by the current configuration.',
    'Проверка выпуска GitHub':'Checking GitHub release','Загрузка выпуска с GitHub':'Downloading GitHub release',
    'Проверка конфигурации Mihomo':'Checking the Mihomo configuration',
    'Не подтверждён патч учёта и DNS для Mihomo':'Could not verify the Mihomo accounting and DNS patch',
    'Не удалось запустить проверку сборки Mihomo':'Could not start the Mihomo build check',
    'Сборка Mihomo не прошла проверку действующей конфигурации':'The Mihomo build failed to validate the active configuration',
    'Не удалось завершить проверку конфигурации Mihomo вовремя':'Mihomo configuration check timed out',
    'Только образ':'Image only','Для этого выпуска требуется обновление образа контейнера':'This release requires updating the container image',
    'Установить обновление из GitHub?':'Install the update from GitHub?',
    'Ждём подтверждения запуска…':'Waiting for startup confirmation…',
    'Перезапустить установленную версию Mihomo':'Restart the installed version of Mihomo',
    'Перезапускаем Mihomo…':'Restarting Mihomo…','Не удалось перезапустить ядро':'Core restart failed',
    'Ядро перезапущено без смены версии':'Core restarted without changing the version',
    'Не получен номер запроса на перезапуск Mihomo.':'Core restart did not return a request ID.'
  }))
})();
