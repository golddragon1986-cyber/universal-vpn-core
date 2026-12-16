// Applying a limit may restart the server that handles this request.
// Send the mutation once. Only a fresh cgroup reading confirms success.
(()=>{
  const dialog=$('memory-editor'),form=$('memory-form'),fields=$('memory-fields');
  const high=$('memory-high'),max=$('memory-max'),save=$('memory-save');
  const close=$('memory-close'),retry=$('memory-retry'),status=$('memory-status');
  const unconfirmed='Нет подтверждения от RouterOS. Проверьте лимиты после восстановления связи';
  let before=null,wanted=null,working=false,epoch=0;
  function message(value='',kind='dim'){
    status.hidden=!value;status.className=kind;status.textContent=value
  }
  function lock(value){
    working=value;
    form.setAttribute('aria-busy',String(value));
    high.disabled=max.disabled=save.disabled=value;
    close.disabled=!!wanted&&value;
    retry.hidden=true
  }
  function valid(){
    if(!before||working)return false;
    const h=high.valueAsNumber,m=max.valueAsNumber;
    let error='';
    if(![h,m].every(v=>Number.isSafeInteger(v)&&v>=0))error='Укажите целые значения в МиБ. Ноль снимает ограничение';
    else if(m&&h>m)error='Мягкий лимит не может превышать жёсткий';
    else if(m&&m!==before.max&&m<before.current)error='Жёсткий лимит ниже текущего потребления ОЗУ';
    message(error,'negative');
    save.disabled=!!error||h===before.high&&m===before.max;
    return !save.disabled
  }
  async function load(){
    const token=++epoch;
    before=wanted=null;
    lock(true);fields.hidden=true;save.hidden=false;
    message('Проверяем лимиты в RouterOS…');
    try{
      const data=await window.moduleRun('system','memory-read');
      if(token!==epoch)return;
      before=data;
      high.value=data.high;max.value=data.max;
      text('memory-used',fmt(data.current)+' МиБ');
      fields.hidden=false;
      lock(false);valid();high.select()
    }catch(error){
      if(token!==epoch)return;
      lock(false);save.hidden=true;retry.hidden=false;
      message(error.message,'negative')
    }
  }
  async function verify(){
    const token=++epoch,until=Date.now()+75000;
    lock(true);save.hidden=true;
    message('Ждём запуска панели и проверяем действующие лимиты…');
    const bound=v=>v===0?'max':v*1024**2;
    while(token===epoch&&Date.now()<until){
      await new Promise(resolve=>setTimeout(resolve,1500));
      if(token!==epoch)return;
      let current;
      try{current=await request('lab/status')}catch{continue}
      if(token!==epoch)return;
      if(current.status==='ready'&&current.memory?.high===bound(wanted.high)&&current.memory.limit===bound(wanted.max)){
        lab=current;lock(false);dialog.close();toast('Лимиты ОЗУ применены');render();refresh();
        return
      }
    }
    if(token===epoch){
      lock(false);retry.hidden=false;
      message('Не удалось подтвердить лимиты. Проверьте состояние контейнера в RouterOS.','negative')
    }
  }
  $('memory-edit').onclick=()=>{
    if(dialog.open||busy)return;
    dialog.showModal();load()
  };
  form.oninput=valid;
  close.onclick=()=>dialog.close();
  dialog.oncancel=e=>{if(working&&wanted)e.preventDefault()};
  dialog.onclose=()=>{epoch++;before=wanted=null;working=false};
  retry.onclick=()=>wanted?verify():load();
  form.onsubmit=async e=>{
    e.preventDefault();
    if(!valid())return;
    wanted={high:high.valueAsNumber,max:max.valueAsNumber};
    lock(true);message('Передаём лимиты в RouterOS…');
    try{
      await window.moduleRun('system','memory-apply',{
        before:{high:before.high,max:before.max},...wanted,confirm:true
      })
    }catch(error){
      if(!error.unconfirmed&&error.message!==unconfirmed){
        wanted=null;lock(false);save.disabled=true;retry.hidden=false;
        message(error.message,'negative');return
      }
    }
    await verify()
  }
})();
