// The browser selects an already staged build by digest. Paths and executable
// bytes never cross this interface.
(()=>{
  const names={panel:'Панель Rust',mihomo:'Mihomo · учёт трафика и DNS'};
  const api=(action,args={})=>window.moduleRun('upgrade',action,args);
  const el=(tag,caption,cls='')=>{
    const node=document.createElement(tag);node.textContent=caption;node.className=cls;return node;
  };
  const tr=text=>window.uiText?.(text)||text;
  let working=false,sequence=0,restartButton,available=false;
  // This action always targets the running binary, regardless of the version picker.
  function syncRestart(){
    if(restartButton)restartButton.disabled=working||!available||restartButton.blocked;
  }
  window.mihomoRestartButton=(host,busy)=>{
    const btn=el('button',tr('Перезапустить'));
    btn.title=tr('Перезапустить установленную версию Mihomo');
    btn.blocked=!!busy;
    btn.onclick=()=>{if(!btn.disabled&&btn===restartButton)change(host,{component:'mihomo'},'restart')};
    restartButton=btn;syncRestart();
    return btn;
  };
  async function change(host,row,action){
    const restart=action==='restart',rollback=action==='rollback';
    const component=row.component,digest=rollback?row.previous:row.next;
    const prompt=rollback?'Вернуть предыдущую сборку?':'Установить подготовленную сборку?';
    const effect=component==='panel'?'Панель перезапустится.':'Ядро и панель перезапустятся. Соединения VPN прервутся.';
    const question=restart?tr('Перезапустить Mihomo без смены версии? Соединения VPN прервутся на несколько секунд.'):
      [prompt,names[component],effect,'SHA-256 '+digest].join('\n');
    if(working||!confirm(question))return;
    sequence++;working=true;available=false;syncRestart();
    const note=el('p',restart?'Перезапускаем Mihomo…':'Проверяем сборку…','hint');
    note.setAttribute('role','status');
    host.replaceChildren(note);
    try{
      const response=await api(action,restart?{component}:{component,rollback,current:row.current,digest});
      if(restart){
        if(!response?.request)throw Error('Не получен номер запроса на перезапуск Mihomo.');
        note.textContent='Ждём подтверждения запуска Mihomo…';
      }else note.textContent='Ждём запуска и проверки. При ошибке вернётся предыдущая сборка.';
      for(let i=0;i<80;i++){
        await new Promise(resolve=>setTimeout(resolve,1500));
        const data=await api('status').catch(()=>null);
        const result=data?.result;
        if(!data||data.busy||result?.component!==component)continue;
        if(restart?result.request===response.request&&['restarted','failed'].includes(result.result):result.digest===digest){
          if(data.result.result==='ready'&&component==='panel'){location.reload();return}
          paint(host,data,false);
          window.refreshComponents?.();return;
        }
      }
      throw Error('Панель ещё не подтвердила запуск. Проверьте состояние повторно.');
    }catch(error){
      note.textContent=error.message;note.className='negative';
      const retry=el('button','Проверить состояние');
      retry.onclick=()=>window.renderUpgrades(host,null,false);
      host.append(retry);
    }finally{working=false;syncRestart()}
  }
  function paint(host,data,busy){
    available=data.supervised===true&&data.can_restart===true&&!data.busy;
    syncRestart();
    const loaded=el('button','Проверить сборки');
    loaded.onclick=()=>window.renderUpgrades(host,null,busy);
    const top=el('div','','spread wrap');
    top.append(el('h3','Локальные обновления'),loaded);
    host.replaceChildren(top);
    if(!data.supervised)host.append(el('small','Для установки нужен образ с контролем запуска.'));
    if(data.busy)host.append(el('p','Идёт проверка запуска…','hint'));
    else if(data.result){
      const {component,result}=data.result;
      const status={restarted:'Ядро перезапущено без смены версии',failed:'Не удалось перезапустить ядро',ready:'Сборка запущена',recovered:'При запуске произошла ошибка, предыдущая сборка восстановлена',rejected:'Проверка сборки не пройдена'};
      host.append(el('small',names[component]+' · '+(status[result]||result),['ready','restarted'].includes(result)?'positive':'negative'));
    }
    for(const row of data.items||[]){
      const group=el('div','','spread wrap'),container=el('div','','flex wrap');
      group.append(el('strong',names[row.component]),container);
      if(row.current){
        const label=el('small','SHA-256 '+row.current.slice(0,12));
        label.title=row.current;container.append(label);
      }
      for(const field of ['next','previous']){
        if(!row[field])continue;
        const btn=el('button',(field==='next'?'Установить ':'Вернуть ')+row[field].slice(0,10));
        btn.title='SHA-256 '+row[field];btn.disabled=busy||data.busy||!data.supervised||!row.current;
        btn.onclick=()=>change(host,row,field==='previous'?'rollback':'install');
        container.append(btn);
      }
      if(!row.next&&!row.previous)container.append(el('small','Других сборок нет'));
      host.append(group);
    }
    host.append(el('small','Администратор размещает проверенные файлы в /usr/local/lib/uvpnc-updates. Для отката интернет не требуется.'));
  }
  window.renderUpgrades=async(host,_data,busy)=>{
    if(working)return;
    const version=++sequence;
    try{const data=await api('status');if(version===sequence)paint(host,data,busy)}
    catch(e){
      if(version!==sequence)return;
      available=false;syncRestart();
      host.replaceChildren(el('small',e.message,'negative'));
    }
  };
  window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
    'Перезапустить установленную версию Mihomo':'Restart the installed version of Mihomo',
    'Перезапустить Mihomo без смены версии? Соединения VPN прервутся на несколько секунд.':'Restart Mihomo without changing the version? VPN connections will be interrupted for a few seconds.',
    'Перезапускаем Mihomo…':'Restarting Mihomo…',
    'Ждём подтверждения запуска Mihomo…':'Waiting for Mihomo to start…',
    'Ядро перезапущено без смены версии':'Core restarted without changing the version',
    'Не удалось перезапустить ядро':'Could not restart the core',
    'Не получен номер запроса на перезапуск Mihomo.':'No request ID was returned for the Mihomo restart.'
  }));
})();
