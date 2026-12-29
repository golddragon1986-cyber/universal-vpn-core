// The form and JSON tab share one draft. Only the public scenario document is editable.
(()=>{
'use strict';
const host=$('scenario-editor'),area=$('json-pane'),tools=$('json-tools');
const pick=el('input'),check=el('input'),label=el('label','flex'),status=el('small','dim');
pick.type='file';pick.accept='.json,application/json';pick.hidden=true;
check.type='checkbox';check.id='json-import';label.append(check,'Импортировать, сохранив имя и ID сценария');
status.setAttribute('role','status');status.id='json-result';
let current;
const api=(session,args={})=>window.moduleRun('scenario','legacy',{key:session.version.key,settings:session.settings,...args});
function verify(version){
 if(!host.open||version!==draftEdit||stale(version))throw Error('Сценарий изменился. Откройте редактор заново.');
}
function clear(){
 editorError();area.removeAttribute('aria-invalid');status.textContent='';
}
async function run(action){
 if(host.inert||busy||!host.open)return false;
 const version=draftEdit;
 try{
  verify(version);host.inert=true;clear();
  await action(version);return true;
 }catch(e){
  if(host.open&&draftEdit===version){
   if(!area.hidden)area.setAttribute('aria-invalid','true');
   editorError(e instanceof SyntaxError?'Ошибка синтаксиса JSON. Проверьте кавычки, запятые и скобки.':e.message);
  }
  return false;
 }finally{if(draftEdit===version)host.inert=false}
}
$('json-view').onclick=()=>{
 if(!area.hidden)return;
 if(window.readerMode?.active){
  const settings=draftEdit.ruleSettings||{};
  area.value=JSON.stringify(settings.legacy?.document||{...settings,routing:settings.routing||draftEdit.source},null,2);
  settingsView(true);tools.hidden=true;area.scrollTop=0;return
 }
 return run(async version=>{
  const session={version,settings:checkedSettings(readSettings(),true)};
  const result=await api(session);
  verify(version);
  session.source=JSON.stringify(result.document,null,2);current=session;
  area.value=session.source;check.checked=false;settingsView(true);area.scrollTop=0;
 })
};
function toForm(validateOnly=false){
 if(window.readerMode?.active){settingsView(false);return Promise.resolve(true)}
 return run(async version=>{
  if(version!==current?.version)throw Error('Откройте сценарий заново.');
  if(validateOnly||check.checked||area.value!==current.source){
   const out=await api(current,{document:JSON.parse(area.value),import:check.checked});
   verify(version);
   const updated=checkedSettings(out.settings,true);
   if(validateOnly){status.textContent='Проверка пройдена. Изменения ещё не сохранены.';return}
   delete version.generated;
   fillSettings(updated);
  }
  settingsView(false);current=null;
 })
}
$('options-view').onclick=()=>{if(!area.hidden)return toForm()};
window.scenarioJSON={toForm};
area.oninput=check.onchange=clear;
pick.onchange=async()=>{
 const file=pick.files[0];pick.value='';
 if(!file)return;
 await run(async version=>{
  if(file.size>2*1024*1024)throw Error('Файл должен быть не больше 2 МиБ');
  const source=(await file.text()).replace(/^\uFEFF/,'');JSON.parse(source);
  verify(version);area.value=source;check.checked=true;
  status.textContent='Файл открыт. Проверьте правила перед сохранением.';
 })
};
tools.append(button('Из файла',()=>pick.click()),button('Скачать',()=>{
 const link=el('a');link.download='scenario-0.7.3.json';
 const url=URL.createObjectURL(new Blob([area.value],{type:'application/json'}));link.href=url;link.click();setTimeout(()=>URL.revokeObjectURL(url),2000)
}),button('Проверить',()=>toForm(true)),label,pick,status);
host.addEventListener('close',()=>{current=null;area.value='';host.inert=false});
})();
