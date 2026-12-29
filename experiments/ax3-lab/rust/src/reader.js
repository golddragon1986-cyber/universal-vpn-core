// Read-only sessions use the very same sections and view models. The HTTP
// listener independently checks each operation, including direct API calls.
(()=>{
'use strict';
let active=false,actions=null;
const controls=[
  '[data-write]','#home-route','#home-scenario','#draft-apply','#draft-save','#draft-discard',
  '#draft-submit','#apply','#router-repair','#memory-save','#dns-mode-select',
  '#release-list','#release-more','#release-target','#image-check','#image-archive','#update-archive',
  '#component-catalog button.primary','#pkg-list button','#release-components button[data-operation]',
  '#backup input','#backup button','#backup select','#backup textarea',
  '#diag-speed-panel button:not([data-view-only])','#diag-speed-panel select','.health-row','.scenario-choice',
  '#sr-add','#sr-reset','#sr-new','#sr-add-service','.sr-delete','.sr-toggle','.sr-move button',
  '.sr-line>select','.sr-preview button.link','#sr-default','#extra-rules button','#add-rule',
  '#source-reset','#sr-geo button','#scenario-dns button:not([data-view-only])',
  '.cp-header-tools button','.cp-matrix select','.cp-matrix input','.cp-actions button','.dl-actions button:not([data-action=show])',
  '.v-toggle','.v-test','.v-bulk button','.v-entry input[type=checkbox]','.v-warp-actions button','.v-subline button','.v-group-pick input',
  '.v-dlg button[type=submit]','.v-dlg .v-buttons button.negative',
  '.au-foot button.primary','.au-body button:not([data-view-only])',
  '#templates button','#geodata .negative','#core-log [data-preferences] :is(button,select)',
  '#geodata>details:not(#geo-catalog) :is(input,textarea,select,button)','#geo-builtins button',
  '#components button[data-operation]:not([data-operation=recheck])',
  '.rule-dialog .rule-footer button:not(:last-child)','.condition-ui button:not([data-view-only])',
  '.rule-port-actions button','.rule-port-row button','.rm-toggle','.rm-remove',
  'dialog[data-editor] button.primary','#veth-editor button[type=submit]','.v-buttons .primary',
  'dialog:not(.dns-tool-dialog):not([data-browser]) :is(input:not([type=search]),textarea,select):not([data-view-only])'
].join(',');
function lock(control){
  if(control.hasAttribute('data-view-only'))return;
  if(!control.hasAttribute('data-locked'))control.setAttribute('data-locked','');
  if(control.matches('textarea,input:not([type=checkbox],[type=radio],[type=file],[type=range],[type=submit],[type=button])')){
    if(!control.readOnly)control.readOnly=true
  }else if(!control.disabled)control.disabled=true
}
function visit(root){
  if(root.nodeType!==1)return;
  if(root.matches(controls))lock(root);
  for(const control of root.querySelectorAll(controls))lock(control)
}
const observer=new MutationObserver(changes=>{
  for(const record of changes){
    if(record.type==='attributes'){
      if(record.target.matches(controls))lock(record.target)
    }else{
      for(const child of record.addedNodes)if(child.isConnected)visit(child)
    }
  }
});
function configure(value){
  if(active||value.read_only!==true)return;
  active=true;actions=value.read_actions||{};
  document.documentElement.dataset.readOnly='';
  $('reader-notice').hidden=false;
  visit(document.body);
  observer.observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:['disabled','readonly','data-write']});
  // Editors re-render as live data arrives. Stop events even during the
  // microtask between a new control appearing and the observer disabling it.
  function prevent(e){
    if(!e.target.closest(controls))return;
    if(e.type==='click'&&e.target.matches('input[readonly],textarea[readonly]'))return;
    e.preventDefault();e.stopImmediatePropagation()
  }
  for(const event of ['click','change','beforeinput','drop','paste'])document.addEventListener(event,prevent,true);
  document.addEventListener('submit',e=>{
    if(e.target.matches('dialog form,#backup form')){
      e.preventDefault();e.stopImmediatePropagation()
    }
  },true)
}
function blocked(path,data){
  if(!active)return false;
  return path!=='native/run'||!Object.hasOwn(actions,data.module)||!actions[data.module].includes(data.action)
}
window.readerMode={configure,blocked,get active(){return active}};
})();
