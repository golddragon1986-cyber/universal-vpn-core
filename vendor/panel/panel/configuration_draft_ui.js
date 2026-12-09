(()=>{
const initial=document.getElementById('configuration-state');
const readOnly=document.documentElement.hasAttribute('data-panel-preview');
let state=initial?JSON.parse(initial.textContent):{pending:false,revision:0};
let chain=Promise.resolve(),timer=null,busy=false,applying=false,scenarioBusy=false,error='',orderBefore=null;
let creatingScenario=false;
const edits=new Map();
const previewRoutes=new Map();
let previewApplied=false;
const isScenarioDeletion=action=>['scenario_delete','scenario_failover_delete'].includes(action);
const isDraft=action=>isScenarioDeletion(action)||['routing_save','dns_save','scenario_save','scenario_create','scenario_clone','scenario_dns_save','scenario_dns_reset','domain_dns','filter_save','clear_auto_domains','add','enable','disable','delete','route_apply','client_apply'].includes(action)||(
 action?.startsWith('scenario_geodata_') ||
 action?.startsWith('service_')&&!['service_refresh_geodata','service_update_source'].includes(action));
function controls(){
 const apply=document.getElementById('configuration-apply'),cancel=document.getElementById('configuration-cancel'),message=document.getElementById('configuration-message');
 const bar=document.getElementById('configuration-bar');
 if(readOnly){
  const pending=[...previewRoutes].some(([select,value])=>select.value!==value);
  if(bar)bar.hidden=!(pending||previewApplied);
  if(apply){apply.disabled=!pending;apply.hidden=previewApplied;}
  if(cancel){cancel.disabled=!pending;cancel.hidden=previewApplied;}
  if(message)message.textContent=pending?'Есть неприменённые изменения в предпросмотре.':previewApplied?'Применено только в предпросмотре.':'';
  return;
 }
 const pending=state.pending||edits.size>0;
 if(apply)apply.disabled=applying||busy||scenarioBusy||!pending;
 if(cancel)cancel.disabled=applying||busy||scenarioBusy||!pending;
 if(bar)bar.hidden=!(pending||busy||applying||scenarioBusy||error);
 if(message)message.textContent=error?window.uiText?.(error)||error:applying?'Применение конфигурации…':scenarioBusy?'Подготавливаем сценарий…':busy?'Сохранение черновика…':pending?'Есть неприменённые изменения':'';
 const scenarioMessage=document.getElementById('scenario-save-message');
 if(scenarioMessage){
  scenarioMessage.hidden=!error;
  scenarioMessage.textContent=error?(window.uiText?.(error)||error):'';
 }
}
async function post(path,data){
 const response=await fetch(path,{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:data});
 const result=await response.json();if(!response.ok||!result.ok)throw Error(result.message||'Не удалось сохранить изменения');return result;
}
function stage(data){
 const task=async()=>{
  busy=true;controls();
  try{
   if(data.get('action')==='service_reorder'&&orderBefore)data.set('order_before',orderBefore);
   state=await post('/api/configuration/stage',data);
   if(data.get('action')==='service_reorder')orderBefore=data.get('order');
   error='';
   document.dispatchEvent(new CustomEvent('configuration-draft-changed',{detail:{status:state,action:data.get('action')}}));
   return state;
  }catch(e){error=e.message;throw e;}
  finally{busy=false;controls();}
 };
 const next=chain.then(task,task);chain=next.catch(()=>{});return next;
}
async function flush(){
 clearTimeout(timer);timer=null;
 const pending=[...edits];edits.clear();
 for(const [key,payload] of pending){
  try{await stage(payload);}catch(e){if(!edits.has(key))edits.set(key,payload);controls();throw e;}
 }
 await chain;
 if(edits.size&&error)throw Error(error);
}
window.configurationDraft={
 set(key,payload){if(readOnly)return;edits.set(key,new URLSearchParams(payload));error='';controls();clearTimeout(timer);timer=setTimeout(()=>flush().catch(()=>{}),300);},
 flush,
 updateStatus(status){state=status;controls();},
 applyFailed(message){applying=false;error=message||'';controls();},
 preparingScenario(on){scenarioBusy=on;if(on)error='';controls();}
};
document.addEventListener('submit',async event=>{
 const form=event.target;if(event.defaultPrevented||form.method?.toLowerCase()!=='post')return;
 const data=new URLSearchParams(new FormData(form,event.submitter));
 if(!isDraft(data.get('action')))return;
 event.preventDefault();event.stopImmediatePropagation();
 if(readOnly)return;
 if(creatingScenario)return;
 if(form.dataset.saving==='1')return;
 const newScenario=document.querySelector('#scenario-settings-form input[name="action"][value="scenario_create"]')?.form;
 const createsScenario=newScenario&&(form===newScenario||data.get('scenario')==='new'||data.get('owner_scenario')==='new');
 const ruleSave=['service_save','service_geodata_import'].includes(data.get('action'));
 const ruleEditor=form.closest('.rule-editor-dialog');
 const scenarioRules=form.closest('#scenario-rule-results');
 const scenarioSource=form.closest('#scenario-geodata-sources');
 const scenarioDeletion=isScenarioDeletion(data.get('action'));
 const scenarioSave=scenarioDeletion||['scenario_save','scenario_create','scenario_clone'].includes(data.get('action'));
 const wizardDomain=Boolean(form.closest('#quick-dns'));
 const button=ruleSave||wizardDomain||scenarioRules||scenarioSource||scenarioSave?event.submitter:null;
 let status;
 if(ruleSave||wizardDomain||scenarioSource||scenarioSave){
  form.dataset.saving='1';
  if(button)button.disabled=true;
  status=form.querySelector('[data-import-status]');
  if(!status){
   status=document.createElement('p');
   status.dataset.importStatus='';
   status.setAttribute('role','status');
   if(wizardDomain && form.closest('#domain-list-content'))form.closest('#domain-list-content').before(status);
   else form.append(status);
  }
  status.textContent=scenarioDeletion?'Удаляем…':'Сохранение черновика…';
 }
 if(scenarioRules){
  if(scenarioRules.getAttribute('aria-busy')==='true')return;
  scenarioRules.setAttribute('aria-busy','true');
  if(button)button.disabled=true;
 }
 if(createsScenario){
  creatingScenario=true;
  if(form!==newScenario){
   const settings=new FormData(newScenario);
   data.set('new_scenario_name',settings.get('name'));
   data.set('new_scenario_fallback',settings.get('fallback'));
  }
 }
 error='';
 try{
  await flush();
  const result=await stage(data);
  if(scenarioDeletion){
   if(window.parent===window)location.replace('/?tab=scenarios');
  }else if(result.created_scenario){
   const url=new URL(location.href);
   url.searchParams.set('edit',result.created_scenario);
   location.replace(url.href);
  }else if(wizardDomain){
   status.textContent='Сохранено в черновик.';
   document.dispatchEvent(new Event('wizard-domains-staged'));
  }
  else if(ruleEditor?.dataset.returnUrl)location.replace(ruleEditor.dataset.returnUrl);
  else if(ruleEditor)ruleEditor.close('saved');
  else if(scenarioRules&&window.refreshScenarioRules){
   try{await window.refreshScenarioRules(scenarioRules,data.get('action')==='service_delete');}
   catch{location.reload();}
  }
  else location.reload();
 }
 catch(e){
  if(status)status.textContent=window.uiText?.(e.message)||e.message;
  controls();
 }finally{
  if(createsScenario)creatingScenario=false;
  if(ruleSave||wizardDomain||scenarioSource||scenarioSave)delete form.dataset.saving;
  if(scenarioRules)scenarioRules.removeAttribute('aria-busy');
  if(button)button.disabled=false;
 }
});
document.addEventListener('click',async event=>{
 const link=event.target.closest('a[href]');
 if(!link||event.defaultPrevented||event.ctrlKey||event.metaKey||event.shiftKey||event.button!==0)return;
 const url=new URL(link.href,location.href);
 if(url.origin!==location.origin||url.pathname!=='/'||(!edits.size&&!busy))return;
 event.preventDefault();
 try{await flush();location.href=link.href;}catch(e){controls();}
});
document.addEventListener('DOMContentLoaded',()=>{
 const style=document.createElement('style');style.textContent='[hidden]{display:none!important} #dns-dirty{display:none}';document.head.append(style);
 const scenario=document.querySelector('[data-scenario-picker] select[name="scenario"]');
 if(readOnly){
  for(const select of [scenario, document.querySelector('#dashboard #main_proxy')].filter(Boolean)){
   previewRoutes.set(select,select.value);
   select.addEventListener('change',()=>{previewApplied=false;controls();});
  }
 }else if(scenario){
  scenario.addEventListener('change',async()=>{
   if(scenario.hasAttribute('data-scenario-submit-pending'))return;
   scenario.setAttribute('data-scenario-submit-pending','');
   try{await flush();scenario.form.requestSubmit();}
   catch{
    const original=[...scenario.options].find(option=>option.defaultSelected);
    if(original){
     scenario.value=original.value;
     scenario.title=original.label;
    }
   }finally{scenario.removeAttribute('data-scenario-submit-pending');}
  });
 }
 const routing=document.querySelector('form.routing-controls');
 if(routing){
  routing.elements.main_proxy.addEventListener('change',()=>window.configurationDraft.set('routing',new URLSearchParams(new FormData(routing))));
  const toggle=routing.querySelector('button[name=services_enabled]');
  toggle?.addEventListener('click',event=>{
   event.preventDefault();const on=toggle.value==='1';routing.querySelector('input[name=services_enabled]').value=on?'1':'0';
   toggle.value=on?'0':'1';toggle.textContent=on?'Включено':'Отключено';toggle.classList.toggle('service-on',on);toggle.classList.toggle('service-off',!on);
   window.configurationDraft.set('routing',new URLSearchParams(new FormData(routing)));
  });
 }
 const apply=document.getElementById('configuration-apply');
 if(apply&&previewRoutes.size)apply.textContent='Применить в предпросмотре';
 apply?.addEventListener('click',async()=>{
  if(readOnly){
   for(const select of previewRoutes.keys()){
    previewRoutes.set(select,select.value);
    for(const option of select.options)option.classList.toggle('current-route',option.selected);
    if(select.id==='main_proxy'&&window.activeRouteStates)window.activeRouteStates.mainRoute=select.value;
   }
   previewApplied=true;document.dispatchEvent(new Event('configuration-preview-applied'));controls();return;
  }
  try{
   await flush();if(!state.pending||applying)return;
   applying=true;controls();
   const form=document.createElement('form');form.method='post';form.action='/action';
   for(const [name,value] of Object.entries({action:'configuration_apply',revision:String(state.revision)})){
    const input=document.createElement('input');input.type='hidden';input.name=name;input.value=value;form.append(input);
   }
   document.body.append(form);form.requestSubmit();
  }catch(e){controls();}
 });
 document.getElementById('configuration-cancel')?.addEventListener('click',async()=>{
  if(readOnly){
   previewApplied=false;
   for(const [select,value] of previewRoutes){
    if(select.value===value)continue;
    select.value=value;
    select.dispatchEvent(new Event('change',{bubbles:true}));
   }
   controls();return;
  }
  clearTimeout(timer);edits.clear();await chain;
  try{await post('/api/configuration/discard',new URLSearchParams({discard:'1'}));sessionStorage.removeItem('uvpnc-manual-route-draft-v1');location.reload();}catch(e){error=e.message;controls();}
 });
 controls();
});
})();
