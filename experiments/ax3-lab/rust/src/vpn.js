// Native VPN: credentials are requested only after opening the editor.
(() => {
'use strict';
const css=el('style');
css.textContent=[
  ':is(#vpn-extra,.vpn-panel) .box{padding:var(--inset)}:is(#vpn-extra,.vpn-panel) .stack{gap:12px}',
  '.v-profile{border-top:1px solid var(--line)}.v-profile>.v-row{cursor:pointer}.v-link[aria-expanded]::before{content:"▸";margin-right:7px;color:var(--muted)}.v-link[aria-expanded=true]::before{content:"▾"}',
  '.v-members{margin:0 12px 12px 24px;padding:8px 12px;background:var(--alt);border:1px solid var(--line);border-radius:8px}.v-members .v-row{padding:7px 0}.v-members>.hint{display:block;margin:0 6px 6px}',
  '.v-sub{border:1px solid var(--line);border-radius:11px;background:var(--surface)}',
  '.v-sub>summary{cursor:pointer;list-style:none;padding:13px 15px;display:flex;align-items:center;gap:12px;flex-wrap:wrap}',
  '.v-sub>summary::-webkit-details-marker{display:none}.v-sub>summary::before{content:"▸";color:var(--muted)}.v-sub[open]>summary::before{content:"▾"}',
  '.v-sub[open]>summary{background:var(--alt);border-radius:10px 10px 0 0}.v-sub summary:hover{background:var(--raised);border-radius:10px}',
  '.v-sub summary>div:first-of-type{flex:1 1 190px}.v-sub small,.v-link small,.v-identity small{display:block;color:var(--muted);font-weight:400;margin-top:3px}',
  '.v-row{display:flex;gap:12px;align-items:center;padding:11px 15px;border-top:1px solid var(--line);min-width:0;flex-wrap:wrap}',
  '.v-row.v-picked{background:#193151}.v-row:first-child{border-top:0}.v-row>input{flex:none}.v-row>.v-link{flex:1 1 205px}',
  '.v-link{border:0;background:transparent;display:block;text-align:left;padding:2px 6px;min-width:0;overflow-wrap:anywhere}',
  '.v-link:hover:enabled{color:var(--blue)}.v-row .flex,.v-sub .flex{gap:6px}',
  '.v-flag-source{display:inline-block;color:var(--muted);font-size:12px;font-weight:400;line-height:1.4}.v-link .v-flag-source{margin-inline-start:8px}',
  ':is(#vpn-extra,.vpn-panel) button:not(.v-link){font-size:var(--control-size);min-height:var(--control-height);padding:6px 10px}',
  '.v-row .v-test,.v-row .v-toggle{min-width:104px}.v-row .v-toggle.positive{background:#193e37;border-color:#255346}',
  '.v-search{display:grid;gap:9px}',
  '.v-tools{display:flex;flex-wrap:wrap;gap:7px;align-items:center}.v-tools .v-bulk{display:flex;align-items:stretch;gap:7px;flex-basis:100%}.v-tools .hint{margin:0}:is(#vpn-extra,.vpn-panel) .v-tools button{padding-inline:10px;font-size:var(--control-size)}',
  '@media(max-width:850px){:is(#vpn-extra,.vpn-panel) .v-tools{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));align-items:stretch}:is(#vpn-extra,.vpn-panel) .v-tools button{padding:7px 5px;line-height:1.25;white-space:normal;overflow-wrap:anywhere}:is(#vpn-extra,.vpn-panel) .v-tools>button:first-child:nth-last-of-type(3){grid-column:1/-1}:is(#vpn-extra,.vpn-panel) .v-tools .v-bulk{grid-column:1/-1;display:grid;grid-template-columns:repeat(3,minmax(0,1fr))}}',
  '.v-dlg{--dialog-width:805px;--dialog-padding:var(--inset)}',
  '.v-small{--dialog-width:560px}.v-dlg form{display:grid;gap:15px;grid-template-columns:minmax(0,1fr)}',
  '.v-dependencies{margin:0;padding-left:18px;overflow-wrap:anywhere;line-height:1.55}.v-dlg .v-group{min-width:0}',
  '.v-dlg .flex{flex-wrap:wrap}.v-dlg .segments{align-self:start}.v-dlg label.flex{display:grid;grid-template-columns:21px minmax(0,1fr);align-items:center;min-height:var(--control-height)}',
  '.v-field{display:flex;flex-direction:column;justify-content:end;gap:6px;font-size:var(--control-size);min-width:0}.v-field>span{color:var(--muted)}',
  '.v-field input,.v-field select,.v-field textarea{width:100%;font-size:var(--control-size)}.v-wide,.v-grid>.v-field:has(textarea){grid-column:1/-1}',
  ':is(#vpn-extra,.vpn-panel) input[type=checkbox],.v-dlg input[type=checkbox]{width:17px;height:17px;margin:2px;min-height:0;cursor:pointer;accent-color:var(--blue);flex:none}',
  '.v-dlg textarea{display:block;width:100%;resize:vertical;min-height:76px;border:1px solid var(--control-border);padding:10px 12px;color:var(--ink);background:var(--input-bg);border-radius:8px;font:var(--control-size)/1.5 ui-monospace,Consolas,monospace}',
  '.v-dlg textarea:focus{outline:2px solid var(--blue)}.v-dlg textarea.v-source{min-height:36vh}.v-dlg textarea.v-json{min-height:min(66dvh,480px);white-space:pre-wrap;overflow-wrap:anywhere}',
  '.v-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;align-items:end}.v-group{border:1px solid var(--line);border-radius:9px;padding:13px;min-width:0;margin:0}',
  '.v-group legend{padding:0 6px;color:#c5d7f0;font-weight:650;font-size:13px}.v-dlg .v-buttons{position:sticky;bottom:0;padding:10px 0;background:var(--surface);border-top:1px solid var(--line);display:flex;gap:9px;justify-content:flex-end;align-items:center;flex-wrap:wrap}',
  '.v-dlg .v-buttons .negative{margin-right:auto}.v-dlg .v-buttons .v-error{width:100%;font-size:13px;white-space:pre-line;overflow-wrap:anywhere;line-height:1.45}.v-dlg .v-error:empty{display:none}',
  ':is(#vpn-extra,.vpn-panel) .v-search{grid-template-columns:repeat(4,minmax(0,1fr));align-items:end}:is(#vpn-extra,.vpn-panel) .v-search select{white-space:nowrap;text-overflow:ellipsis}',
  ':is(#vpn-extra,.vpn-panel) .v-heading{align-items:center;gap:12px;flex-wrap:wrap}:is(#vpn-extra,.vpn-panel) .v-heading .flex{gap:7px;flex-wrap:wrap}:is(#vpn-extra,.vpn-panel) .v-heading input{max-width:100%;width:210px}',
  ':is(#vpn-extra,.vpn-panel) .v-index{gap:0;min-width:0;background:var(--surface);border:1px solid var(--line);border-radius:13px;overflow:hidden}',
  ':is(#vpn-extra,.vpn-panel) .v-sub{border:0;border-bottom:1px solid var(--line);border-radius:0}:is(#vpn-extra,.vpn-panel) .v-sub:last-child{border-bottom:0}:is(#vpn-extra,.vpn-panel) .v-sub>summary{border-radius:0;gap:9px;padding:12px}',
  '.v-sub>summary .v-title{display:flex;flex-wrap:wrap;align-items:baseline;gap:3px 7px;min-width:0}.v-sub .v-title small{margin:0}.v-sub .v-title .v-quota{flex:1 0 100%;font-size:12px}',
  '.v-sub .v-heading-name,.v-title b{overflow-wrap:anywhere;min-width:0}.v-sub .v-subtools{justify-content:flex-end;align-items:center;gap:6px}',
  ':is(#vpn-extra,.vpn-panel) .v-subline{padding:7px 12px;background:var(--bg);align-items:center;flex-wrap:wrap;gap:5px 10px}.v-subline small{margin:0}.v-subline .flex{flex-wrap:wrap}',
  ':is(#vpn-extra,.vpn-panel) .v-group-pick{display:flex;gap:7px;align-items:center;color:var(--muted);font-size:12px;cursor:pointer}',
  ':is(#vpn-extra,.vpn-panel) .v-entry{display:grid;grid-template-columns:21px 29px minmax(0,1fr) clamp(140px,16vw,188px) 106px 106px;align-items:center;gap:8px;min-width:0;padding:8px 12px}',
  ':is(#vpn-extra,.vpn-panel) .v-entry:hover{background:#1d293b}:is(#vpn-extra,.vpn-panel) .v-entry.v-picked{background:#193151}:is(#vpn-extra,.vpn-panel) .v-identity{min-width:0;overflow-wrap:anywhere}:is(#vpn-extra,.vpn-panel) .v-identity .v-link{width:fit-content;min-height:0;padding:0;color:var(--ink);border-radius:3px}',
  ':is(#vpn-extra,.vpn-panel) .v-entry .v-link:hover:enabled,.v-dlg a{color:#8fbbff;text-decoration:underline}:is(#vpn-extra,.vpn-panel) .v-identity small{line-height:1.45}',
  ':is(#vpn-extra,.vpn-panel) .v-identity small.warn{color:var(--amber,#ffc876)}:is(#vpn-extra,.vpn-panel) .v-flag{text-align:center;line-height:1;font-size:12px;color:#afc7f5;font-weight:650}:is(#vpn-extra,.vpn-panel) .v-flag img{display:block;width:24px;height:18px;border-radius:2px;outline:1px solid #526078;outline-offset:-1px}',
  ':is(#vpn-extra,.vpn-panel) .v-entry .v-expand{padding:2px;border:0;background:transparent;min-width:0;color:var(--muted)}.v-expand[aria-expanded=true]{transform:rotate(90deg)}',
  ':is(#vpn-extra,.vpn-panel) .v-entry .v-traffic{justify-self:end;text-align:right;font-size:12px;font-variant-numeric:tabular-nums;line-height:1.5;margin:0;padding:0 6px;max-width:24ch}',
  ':is(#vpn-extra,.vpn-panel) .v-entry :is(.v-test,.v-toggle){width:100%;min-width:0;padding:6px}:is(#vpn-extra,.vpn-panel) .v-entry .v-test.positive{border-color:#217354}:is(#vpn-extra,.vpn-panel) .v-entry .v-toggle.positive{background:#165938;border-color:#1a7146;color:#effff5}',
  ':is(#vpn-extra,.vpn-panel) .v-members .v-row{display:grid;grid-template-columns:29px minmax(0,1fr) minmax(112px,20%) 106px;padding:7px 0;gap:8px}:is(#vpn-extra,.vpn-panel) .v-members .v-row .v-link{padding-inline:0}:is(#vpn-extra,.vpn-panel) .v-members .v-row small{margin:0}.v-members .v-test{width:100%}',
  '.v-dlg .v-sub>summary{padding:10px 12px;font-weight:650}.v-dlg .v-inside{padding:12px;display:grid;gap:10px;overflow-wrap:anywhere}.v-dlg .v-inside a{width:fit-content}.v-dlg .v-inside label{font-size:14px;gap:7px}.v-dlg .v-preview{white-space:pre-wrap;word-break:break-word;margin:0;font:13px/1.5 Consolas,monospace}.v-dlg .v-row{padding:9px 12px}',
  '.v-info{display:grid;gap:5px}.v-info .hint{font-size:12px}.v-dlg .v-sub small{margin-top:0}',
  `
  .v-index>.v-warp-heading{padding:10px 15px;background:var(--alt);line-height:1.5}
  .v-index>.v-warp-heading:not(:first-child){border-top:1px solid var(--line)}
  .v-warp-report{padding:11px var(--inset);background:var(--surface);border:1px solid var(--line);border-radius:13px;overflow-wrap:anywhere}
  .v-warp-report strong{color:var(--green)}
  .v-warp-report small{display:block;margin-top:3px}
  .v-warp-actions{justify-content:flex-end;border-top:1px solid var(--line);padding-top:8px;margin-top:3px}
  :is(#vpn-extra,.vpn-panel) :is(input:not([type=checkbox]),select),.v-dlg :is(input:not([type=checkbox]),select){
    height:var(--control-height);min-height:var(--control-height);padding-block:6px;text-overflow:ellipsis
  }
  .v-dlg button:not(.v-link){min-height:var(--control-height);padding-block:6px}
  :is(#vpn-extra,.vpn-panel) .segments,.v-dlg .segments{padding:3px;box-sizing:border-box}
  :is(#vpn-extra,.vpn-panel) .segments button:not(.v-link),.v-dlg .segments button:not(.v-link){min-height:var(--tab-height);padding-block:4px}
  :is(#vpn-extra,.vpn-panel) .v-entry .v-expand{min-height:24px}
  :is(#vpn-extra,.vpn-panel) .v-entry .v-flag,:is(#vpn-extra,.vpn-panel) .v-members .v-flag{justify-self:center}
  :is(#vpn-extra,.vpn-panel) .v-subline button{padding-inline:9px;min-height:var(--control-height)}
  .v-dlg .v-buttons button{font-size:var(--control-size);padding-inline:10px}
  .v-dlg .v-inside .spread>div{flex:1 1 11rem}
  .v-dlg .v-inside .spread>button{flex:0 1 150px}
  @media(max-width:760px){
    :is(#vpn-extra,.vpn-panel) .v-sub .v-subtools{flex-basis:100%;display:grid;grid-template-columns:repeat(3,minmax(0,1fr));align-items:stretch}
    :is(#vpn-extra,.vpn-panel) .v-sub .v-subtools button,:is(#vpn-extra,.vpn-panel) .v-subline button{padding-inline:5px}
    :is(#vpn-extra,.vpn-panel) .v-subline .flex{flex:1 0 100%;display:grid;grid-auto-flow:column;grid-auto-columns:minmax(0,1fr);align-items:stretch}
  }
  @media(max-width:500px){
    :is(#vpn-extra,.vpn-panel) .v-sub .v-subtools{grid-template-columns:repeat(2,minmax(0,1fr))}
    :is(#vpn-extra,.vpn-panel) .v-tools .v-bulk,:is(#vpn-extra,.vpn-panel) .v-subline .flex{grid-template-columns:repeat(2,minmax(0,1fr));grid-auto-flow:row}
    :is(#vpn-extra,.vpn-panel) .v-subtools button:last-child,:is(#vpn-extra,.vpn-panel) .v-tools .v-bulk button:last-child,:is(#vpn-extra,.vpn-panel) .v-subline .flex button:last-child{grid-column:1/-1}
    .v-dlg .v-buttons{gap:6px}
    .v-dlg .v-buttons button{font-size:12px;padding-inline:6px}
  }
  `,
  '@media(max-width:970px){:is(#vpn-extra,.vpn-panel) .v-sub .v-subtools{justify-content:flex-start}:is(#vpn-extra,.vpn-panel) .v-entry{grid-template-columns:19px 25px minmax(0,1fr) 100px 100px}:is(#vpn-extra,.vpn-panel) .v-entry .v-traffic{grid-column:3/6;grid-row:2;justify-self:start;text-align:left;max-width:none;padding:0}}',
  '@media(max-width:760px){:is(#vpn-extra,.vpn-panel) .v-search{grid-template-columns:repeat(2,minmax(0,1fr))}:is(#vpn-extra,.vpn-panel) .v-heading .flex{width:100%}:is(#vpn-extra,.vpn-panel) .v-heading input{flex:1 1 145px}:is(#vpn-extra,.vpn-panel) .v-tools>.hint{flex:1 1 70%}}',
  '@media(max-width:600px){:is(#vpn-extra,.vpn-panel) .v-entry{grid-template-columns:18px 24px minmax(0,1fr) minmax(0,1fr);padding:10px;gap:5px 8px}:is(#vpn-extra,.vpn-panel) .v-entry .v-identity{grid-column:3/5}:is(#vpn-extra,.vpn-panel) .v-entry .v-traffic{grid-column:3/5}:is(#vpn-extra,.vpn-panel) .v-entry .v-test{grid-column:3;grid-row:3}:is(#vpn-extra,.vpn-panel) .v-entry .v-toggle{grid-column:4;grid-row:3}:is(#vpn-extra,.vpn-panel) .v-members{margin:0 8px 10px 17px;padding:5px 9px}:is(#vpn-extra,.vpn-panel) .v-members .v-row{grid-template-columns:24px minmax(0,1fr) 98px}:is(#vpn-extra,.vpn-panel) .v-members .v-row>.v-link{grid-column:2/4}:is(#vpn-extra,.vpn-panel) .v-members .v-row>small{grid-column:2}:is(#vpn-extra,.vpn-panel) .v-sub .v-subtools{flex-basis:100%}:is(#vpn-extra,.vpn-panel) .v-heading .segments{width:100%}:is(#vpn-extra,.vpn-panel) .v-heading .segments button{flex:1}}',
  '@media(max-width:850px){.v-search{grid-template-columns:repeat(2,minmax(0,1fr))}.v-row{padding:10px}.v-row .flex{margin-left:auto}}',
  '@media(max-width:560px){.v-grid{grid-template-columns:minmax(0,1fr)}.v-dlg{--dialog-padding:13px}.v-sub>summary{padding:12px 10px;gap:8px}.v-row{gap:7px}.v-row>.v-link{flex-basis:80%}.v-row .v-test,.v-row .v-toggle{min-width:87px}}'
].join('\n');
document.head.append(css);

const profileCache=new Map(),liveLatency=new Map(),wizardLatency=new Map();
let wizardRevision='';
let profileScope='';
// Shared by the two disclosures. This response contains only public member
// labels and metadata. The connection editor requests its own record on click.
function profileInfo(snapshot,name){
  const key=JSON.stringify([snapshot.revision,snapshot.active]);
  if(key!==profileScope){profileScope=key;profileCache.clear()}
  if(!profileCache.has(name)){
    const request=window.moduleRun('vpn','profile',{name}).catch(error=>{
      if(profileCache.get(name)===request)profileCache.delete(name);
      throw error
    });
    profileCache.set(name,request)
  }
  return profileCache.get(name)
}
// All three views use the same editors and cached public data. Each view
// owns its filters and bulk selection, including when both wizard folds are open.
function createPanel(section='',onBusy=null){
let data={},initialized=false,latest='',task=null,visible=[],stopping=false,checking=false;
const latency=section?wizardLatency:liveLatency;
const running=new Set(),probeLimit=10;
const root=section?el('div','vpn-panel stack'):$('vpn-extra');
const profileOpen=new Set(),marks=new Set(),expanded=new Set();
const clientLabels={'mihomo':'Mihomo','sing-box':'sing-box','xray':'Xray'};
const row=(cls,...parts)=>{const div=el('div',cls);div.append(...parts);return div};
const act=(msg,fn,cls='',off=false)=>{
  const b=button(msg,e=>{
    e.preventDefault();e.stopPropagation();
    Promise.resolve().then(()=>fn(e)).catch(err=>toast(err.message,true))
  },off);b.className=cls;return b
};
const field=(name,item,wide=false)=>{
  const l=el('label','v-field'+(wide?' v-wide':'')); l.append(el('span','',name),item);return l
};
const input=(value='',type='text',placeholder='')=>{
  const c=el('input');c.type=type;c.value=String(value??'');c.placeholder=placeholder;c.autocomplete='off';c.spellcheck=false;return c
};
const box=(checked=false,title='')=>{
  const c=input('','checkbox');c.checked=checked;c.setAttribute('aria-label',title);return c
};
function selector(items,selected='',aria=''){
  const c=el('select');c.setAttribute('aria-label',aria||'Значение');
  items.forEach(([k,name])=>c.add(new Option(routeOptionText(k,name),String(k??''))));
  c.value=String(selected??'');if(c.selectedIndex<0)c.selectedIndex=0;
  return c
}
function checkbox(label,c){const l=el('label','flex');l.append(c,el('span','',label));return l}
const nodes=()=>list(data.nodes),subs=()=>list(data.subs);
const tab=()=>section?section==='connections':new URL(location.href).searchParams.get('view')==='connections';
function selectTab(flat){
  const u=new URL(location.href);u.searchParams.set('view',flat?'connections':'subscriptions');history.replaceState(null,'',u);
  marks.clear();filters(flat);resetFilters()
}
const probeKey=n=>n.member?JSON.stringify([n.name,n.member]):n.name;
const scenarioFor=n=>list(data.scenarios).find(s=>s.id===n.scenario_id)||
  list(data.scenarios).find(s=>s.profile===n.name&&!s.kind&&!s.custom);
const search=input('','search','Найти соединение');
search.setAttribute('aria-label','Поиск соединения');
const clientFilter=selector([['','Все клиенты'],...Object.entries(clientLabels)],'','Клиент');
const group=selector([],'','Подписка'),kind=selector([],'','Тип соединения');
const flag=selector([['','Все статусы'],['yes','Включены'],['no','Отключены'],['changed','Локальные правки'],['conflict','Конфликт с провайдером'],['stale','Нет в источнике'],['up','Доступны'],['down','Недоступны']], '', 'Статус');
const top=row('spread v-heading'),items=row('stack v-index'),tools=row('v-tools'),summary=row('v-info');
const flash=el('div','warning');flash.hidden=true;flash.setAttribute('role','status');
const bar=row('box stack',row('v-search',field('Подписка',group),field('Тип соединения',kind),field('Клиент',clientFilter),field('Статус',flag)),tools);
const mutate=(...args)=>writeControl(act(...args));
const bulkMenu=(name,fn,cls='')=>act(name,fn,cls,!marks.size||!!task||checking);
let total=0,done=0,passed=0,failures=0;
const progress=()=> 'Проверено '+done+' из '+total+' · доступно '+passed+(failures?' · ошибок проверки '+failures:'');
const filtered=()=>!!(search.value.trim()||clientFilter.value||kind.value||flag.value||group.value&&!tab());
const openDuringFilter=new Set();
function resetFilters(){
  search.value=clientFilter.value=kind.value=flag.value='';group.value=tab()?'-':'';
  openDuringFilter.clear();draw()
}
function visibleChecks(entries,select=false){
  return entries.filter(n=>!select||!n.profile)
}
function updateTools(){
  const ordinary=visible.filter(n=>!n.profile);
  const selected=ordinary.filter(n=>marks.has(n.name));
  if(checking){
    const status=el('span','hint',progress());status.setAttribute('role','status');
    tools.replaceChildren(status,act(stopping?'Останавливаем…':'Остановить',()=>{stopping=true;updateTools()},'',stopping));
    return
  }
  const chosen=()=>batchNames(selected,n=>marks.has(n.name));
  const check=mutate('Проверить и выбрать доступные',()=>checks(ordinary,true),'primary',!ordinary.length||!!task);
  tools.replaceChildren(check,
      mutate('Выбрать неактивные',()=>{marks.clear();ordinary.filter(n=>!n.enabled).forEach(n=>marks.add(n.name));draw()},'',!ordinary.length||!!task),
      act('Совместимость и клиент',()=>compatibility(selected.length?selected:visible),'',!visible.length||!!task));
  if(filtered()||tab()&&group.value!=='-')tools.append(act('Сбросить фильтры',resetFilters));
  if(selected.length)tools.append(row('v-bulk',
      bulkMenu('Включить выбранные',()=>save('set_enabled',{names:chosen(),enabled:true})),
      bulkMenu('Отключить выбранные',()=>save('set_enabled',{names:chosen(),enabled:false})),
      bulkMenu('Удалить выбранные',()=>remove({names:chosen()},'Удалить выбранные соединения ('+selected.length+')?'),'negative')))
}
function showResult(c,name){
  const d=latency.get(name);
  c.textContent=running.has(name)?'Проверяем…':d===false?'Нет ответа':typeof d==='string'?'Ошибка':d?d+' мс':'Проверить';
  c.className='v-test'+(d===false||typeof d==='string'?' negative':d?' positive':'');
  if(!c.disabled||d!==undefined)c.title=typeof d==='string'?d:c.dataset.hint||'Проверить соединение'
}
function probeButton(n){
  const key=probeKey(n);
  const test=act('',()=>checks([n]),'',!!task||checking);
  if(n.profile&&!n.member&&(section||!n.enabled))test.dataset.hint='Проверить первый сервер профиля без переключения сценария. Для проверки других серверов раскройте профиль.';
  test.dataset.name=key;showResult(test,key);
  return test
}
async function checks(entries,select=false){
  if(task||checking)return;
  const targets=visibleChecks(entries,select);
  if(!targets.length)return;
  const revision=data.revision,version={id:data.active,revision},installation=data.quick_setup_id;
  const current=()=>revision===data.revision&&version.id===data.active&&installation===data.quick_setup_id;
  if(select)marks.clear();
  checking=true;stopping=false;total=targets.length;done=passed=failures=0;draw();
  let next=0,issue='';
  function record(node,out){
    const key=probeKey(node);
    if(Number.isFinite(out?.delay_ms)&&out.delay_ms>0){
      latency.set(key,out.delay_ms);passed++;
      if(!section&&!node.member)window.recordDelay?.(node.name,out.delay_ms);
      if(select)marks.add(node.name);
      return
    }
    const message=out?.message||'Сервер не ответил';
    const offline=message==='Сервер не ответил'||message==='Истекло время проверки сервера';
    latency.set(key,offline?false:message);
    if(!offline)failures++;else if(!section&&!node.member)window.recordDelay?.(node.name,-1);
    if(total===1)toast(message,true)
  }
  async function worker(){
    while(!stopping&&current()&&next<targets.length){
      const batch=targets.slice(next,next+(section?probeLimit:1));
      next+=batch.length;
      const keys=new Set(batch.map(probeKey));
      for(const key of keys)running.add(key);
      const paint=()=>items.querySelectorAll('.v-test').forEach(b=>{if(keys.has(b.dataset.name))showResult(b,b.dataset.name)});
      paint();
      try{
        const probes=batch.map(({name,member})=>({name,member}));
        if(section){
          const out=await window.moduleRun('network','setup_connections',{installation,targets:probes},version);
          if(!current())break;
          if(out.revision!==revision||!Array.isArray(out.results)||out.results.length!==batch.length)
            throw Error('Не удалось подтвердить результат проверки');
          batch.forEach((node,i)=>record(node,out.results[i]))
        }else{
          const out=await window.moduleRun('vpn','probe',probes[0]);
          if(current())record(batch[0],out)
        }
      }catch(e){
        if(!current())break;
        if(section){issue=e.message||'Ошибка проверки';stopping=true}
        for(const node of batch)record(node,{message:e.message||'Ошибка проверки'})
      }finally{
        for(const key of keys)running.delete(key);
        if(current()){done+=batch.length;paint();updateTools()}
      }
    }
  }
  try{
    await Promise.all(Array.from({length:section?1:Math.min(probeLimit,total)},worker));
    if(!current())toast('Конфигурация изменилась. Откройте редактор заново.',true);
    else if(total>1)toast(issue||((done<total?'Остановлено · ':'')+progress()),!!issue)
  }finally{checking=false;running.clear();draw()}
}
let lastReport=null;
const confirmChange=message=>confirm(window.uiText?.(message)??message);
const assigned=(n,snapshot=data)=>!!n.assigned||list(snapshot.assigned_channels).includes(n.name);
function confirmDisable(snapshot,args,active=false){
  if(list(snapshot.nodes).some(n=>assigned(n,snapshot)&&(n.name===args.name||args.names?.includes(n.name)||
    !n.profile&&args.subscription&&n.subscription_id===args.subscription))){
    toast('Канал назначен клиенту. Сначала измените назначение в разделе «Клиенты»',true);return false
  }
  const channel=snapshot.preferred||snapshot.channel;
  const primary=list(snapshot.nodes).some(n=>(n.channel||'CHANNEL-'+n.name)===channel&&
    (args.name?n.name===args.name:!n.profile&&(args.subscription?n.subscription_id===args.subscription:args.names?.includes(n.name))));
  const message=window.inFirstSetup?.()?'Отключить выбранные соединения в черновике мастера?':primary?'Основным маршрутом станет DIRECT. Сценарий будет отключён. Изменения применятся сразу. Продолжить?':
    active?'Сценарий будет отключён. Основной маршрут сохранится. Изменения применятся сразу. Продолжить?':
    'Отключить выбранные соединения? Изменения применятся сразу.';
  if(!confirmChange(message))return false;
  if(primary||active)args.detach=true;
  return true
}
async function applyVPN(action,args){
  const out=await window.moduleEdit('vpn',action,args);
  if(['delete','refresh','subscription','connection','assign_client','reset','import'].includes(action))latency.clear();
  if(out?.message||out?.applied)toast(out.message||'Изменения применены');
  return out
}
async function save(action,args){
  if(task||checking)throw new Error('Дождитесь завершения операции');
  if(action==='set_enabled'&&!args.enabled&&!confirmDisable(data,args))return;
  lastReport=null;
  task=action;draw();
  try{
    const out=await applyVPN(action,args);
    if(out?.report)lastReport={revision:data.revision,report:out.report};
    if(action==='delete'||action==='set_enabled')marks.clear();
  }finally{task=null;draw()}
}
async function remove(args,prompt,parent){
  const revision=data.revision;
  const report=await window.moduleRun('vpn','delete_preview',args);
  if(revision!==data.revision||parent&&!parent.open)throw Error('Список изменился. Откройте редактор заново.');
  const form=dialog(args.subscription?'Удаление подписки':'Удаление соединений',true);
  const links=list(report.references),blocked=list(report.blocked),choices=list(report.choices);
  form.content.append(el('strong','',prompt));
  if(args.subscription){
    const counts=row('flex wrap hint');
    const items=[['Соединения',report.count],['Сценарии',report.scenarios],['Балансировщики',report.balancers]];
    if(report.tasks)items.push(['Задачи',report.tasks]);
    for(const [label,total] of items){
      counts.append(row('flex',el('span','',label),el('b','',String(total??0))));
    }
    form.content.append(counts);
  }
  const section=(title,rows,cls)=>{
    const part=row('stack v-group',el('strong',cls,title+' · '+rows.length));
    const list=el('ul','v-dependencies');
    for(const text of rows)list.append(el('li','',text));
    part.append(list);
    form.content.append(part)
  };
  if(links.length)section('Привязки к удаляемым каналам',links,'');
  if(blocked.length)section('Сначала измените эти настройки',blocked,'warn');
  const stop=blocked.length||links.length&&!choices.length;
  if(stop){
    if(!blocked.length)form.content.append(el('div','warn','Нет доступного маршрута для переноса. Сначала добавьте соединение или измените привязки.'));
    form.submit.hidden=true;
    form.submit.disabled=true;
    form.show(()=>{throw Error('Удаление недоступно')});
    return
  }
  const route=selector([['','Выберите маршрут'],...choices.map(r=>[r.value,r.label])],'','Перенести привязки на');
  if(links.length){
    route.required=true;
    form.content.append(field('Перенести привязки на',route));
  }
  form.content.append(el('small','hint',window.inFirstSetup?.()?'Удаление вступит в силу после завершения настройки.':links.length?'Панель сразу перенесёт привязки и удалит соединения одной операцией.':'Панель сразу выполнит удаление через очередь.'));
  form.submit.className='negative';
  form.submit.textContent=links.length?'Перенести и удалить':'Удалить';
  if(parent)form.d.addEventListener('close',()=>{if(form.d.returnValue==='saved'&&parent.open)parent.close()},{once:true});
  form.show(()=>{
    if(links.length&&!route.value)throw Error('Выберите маршрут для переноса');
    return ['delete',links.length?{...args,destination:route.value}:args]
  })
}
function countryCode(n){
  if(/^[a-z]{2}(?:-[a-z]{3})?$/i.test(n.country||''))return n.country.toUpperCase();
  const pair=(n.label||'').match(/[\u{1F1E6}-\u{1F1FF}]{2}/u)?.[0];
  return pair?[...pair].map(c=>String.fromCharCode(c.codePointAt(0)-0x1F1E6+65)).join(''):''
}
function flagIcon(n){
  const code=countryCode(n);
  const icon=el('span','v-flag');
  if(!code){
    icon.title='Страна не указана';
    icon.innerHTML='<svg role="img" aria-label="Сервер" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="3" y="3" width="18" height="7" rx="2"/><rect x="3" y="14" width="18" height="7" rx="2"/><path d="M7 6.5h1M7 17.5h1"/></svg>';
    return icon
  }
  const image=el('img');
  image.alt=code;image.width=24;image.height=18;image.loading='lazy';
  image.onerror=()=>icon.replaceChildren(code);
  image.src='/assets/vpn-flags/'+code.toLowerCase()+'.png';
  icon.title=code;icon.append(image);
  return icon
}
function memberFlag(member){
  const icon=flagIcon({...member,label:member.tag});
  const source=member.country&&member.country_group?el('span','v-flag-source','Из группы'):null;
  if(source)icon.title=source.title=member.country+' · '+member.country_group;
  return {icon,source}
}
const nodeLabel=n=>String(n.label||n.name).replace(/^[\u{1F1E6}-\u{1F1FF}]{2}\s*/u,'')||n.label;
const protocol=n=>n.protocol||'Без типа';
const tech=n=>[n.protocol,n.transport?.toUpperCase(),n.security].filter(Boolean).join(' · ');
function item(n){
  const selected=marks.has(n.name),disabled=!!task||checking;
  const marked=box(selected,'Выбрать '+n.label);
  marked.disabled=disabled;
  const scenario=n.profile?scenarioFor(n):null;
  const detail=[n.profile?(n.is_balanced?'Балансировка':'Профиль'):'',tech(n),clientLabels[n.client||'mihomo'],tab()?n.subscription:'',n.modified?'Локальные правки':'',n.conflict?'Конфликт с провайдером':'',n.stale?'Нет в источнике':''].filter(Boolean).join(' · ');
  const name=act(nodeLabel(n),()=>!n.profile?editor(n):scenario?openSettings(scenario):toggle(),'v-link',disabled);
  const identity=row('v-identity',name,el('small',n.stale||n.conflict?'warn':'',detail));
  name.title=n.profile?(scenario?'Редактировать сценарий':'Показать состав'):'Редактировать соединение';
  const meter=el('small','v-traffic');meter.dataset.name=n.name;
  const expand=n.profile?act('▸',toggle,'v-expand',disabled):marked;
  const active=n.profile&&(n.active_profile??(scenario?.id===(data.planned||data.active)&&!!scenario));
  const enabled=n.profile?active||n.independent:n.enabled;
  const primary=(data.preferred||data.channel)===(n.channel||'CHANNEL-'+n.name);
  const state=act(enabled?'Отключить':'Включить',()=>{
    const args=n.profile?{name:n.name}:{names:[n.name]};
    if(n.profile&&enabled&&!confirmDisable(data,args,active))return;
    return save(n.profile?'profile_channel':'set_enabled',{...args,enabled:!enabled})
  },'v-toggle'+(enabled?' positive':''),disabled);
  if(n.profile)state.title=enabled?(primary?'Отключить сценарий и перейти на DIRECT':active?'Отключить сценарий':'Отключить отдельный канал'):
    'Сделать доступным для выбора маршрута, сети и клиента без смены сценария';
  if(assigned(n)){
    state.disabled=true;state.textContent='У клиентов';state.classList.add('positive');
    state.title='Канал назначен клиенту. Сначала измените назначение в разделе «Клиенты»';
  }
  const r=row('v-row v-entry'+(selected?' v-picked':''),expand,flagIcon(n),identity,meter,probeButton(n),state);
  marked.onchange=()=>{
    marked.checked?marks.add(n.name):marks.delete(n.name);r.classList.toggle('v-picked',marked.checked);
    updateTools();syncGroupMarks()
  };
  if(!n.profile)return r;
  const members=el('div','v-members'),outer=row('v-profile',r,members);
  expand.setAttribute('aria-label','Состав профиля '+nodeLabel(n));
  function open(){
    expand.setAttribute('aria-expanded',String(profileOpen.has(n.name)));
    members.hidden=!profileOpen.has(n.name);
    if(members.hidden)return;
    const revision=data.revision;
    members.replaceChildren(el('small','hint','Загрузка состава…'));
    profileInfo(data,n.name).then(result=>{
      if(!outer.isConnected||members.hidden||revision!==data.revision)return;
      const rows=list(result.members).map(m=>{
        const meta=[tech(m),!m.in_pool?'Вне отбора':'',m.fallback?'Резерв':'',m.modified?'Локальные правки':'',m.conflict?'Конфликт с провайдером':''].filter(Boolean).join(' · ');
        const entry={...n,member:m.tag,label:m.tag,modified:m.modified};
        const link=act(m.tag,()=>editor(entry),'v-link',!m.editable||!!task||checking);
        const {icon,source}=memberFlag(m);
        if(source)link.append(source);
        link.append(el('small',m.conflict?'warn':'',meta));
        const pool=active?data.pool:data.pool?.channels?.[n.scenario_id];
        const selected=n.enabled&&list(pool?.selected).includes(m.tag);
        return row('v-row',icon,link,el('small',selected?'positive':'hint',selected?'В пуле':!m.editable?'Цепочка провайдера':''),probeButton(entry))
      });
      if(n.warp)rows.push(row('flex wrap v-warp-actions',act('Удалить сценарий WARP',()=>remove({names:[n.name]},'Удалить сценарий WARP вместе с его соединениями и правилами?'),'negative',!!task||checking)));
      members.replaceChildren(...rows)
    }).catch(e=>{
      members.replaceChildren(el('small','negative',e.message||'Не удалось получить состав профиля'))
    })
  }
  function toggle(){profileOpen.has(n.name)?profileOpen.delete(n.name):profileOpen.add(n.name);open()}
  r.onclick=e=>{if(!e.target.closest('button,input,select,a,textarea,label')&&!task&&!checking)toggle()};
  open();
  return outer
}
function when(ts,dateOnly=false){
  const date=new Date(ts*1000);
  return ts&&Number.isFinite(date.getTime())?date.toLocaleString('ru-RU',{dateStyle:'short',timeStyle:dateOnly?undefined:'short',timeZone:'Europe/Moscow'}):''
}
function quota(sub){
  const used=sub.used_bytes,limit=sub.total_bytes;
  const summary=[],details=[];
  if(used!=null){
    if(limit>0)summary.push('Осталось '+size(Math.max(0,limit-used))+' из '+size(limit));
    else summary.push('Использовано '+size(used)+(limit===0?' · без лимита':''));
    details.push('Использовано '+size(used)+(limit?' из '+size(limit):''))
  }else if(limit!=null)summary.push(limit?'Лимит '+size(limit):'Без лимита трафика');
  if(sub.download!=null||sub.upload!=null)details.push('↓ '+size(sub.download)+' / ↑ '+size(sub.upload));
  if(sub.expire===0)summary.push('Без срока действия');
  else if(sub.expire&&when(sub.expire))summary.push((sub.expire*1000<Date.now()?'Истёк ':'До ')+when(sub.expire,true));
  if(sub.expire&&when(sub.expire))details.push('Срок до '+when(sub.expire)+' МСК');
  if(sub.updated)details.push('Список обновлён '+when(sub.updated)+' МСК');
  if(sub.usage_updated)details.push('Трафик обновлён '+when(sub.usage_updated)+' МСК');
  return {label:summary.join(' · ')||'Провайдер не сообщил лимит и срок',info:details.join(' · '),
    expired:sub.expire>0&&sub.expire*1000<Date.now()||limit>0&&used>=limit}
}
function syncGroupMarks(){
  for(const node of items.querySelectorAll('input[data-sub-pick]')){
    const names=visible.filter(n=>!n.profile&&n.subscription_id===node.dataset.subPick);
    const count=names.filter(n=>marks.has(n.name)).length;
    node.checked=count>0&&count===names.length;node.indeterminate=count>0&&count<names.length
  }
}
function subscription(sub,members){
  const details=el('details','v-sub'),head=el('summary'),title=row('v-title');
  const filtering=filtered();
  details.open=filtering?!openDuringFilter.has(sub.id):expanded.has(sub.id);
  details.ontoggle=()=>{
    if(!details.isConnected)return;
    if(filtering)details.open?openDuringFilter.delete(sub.id):openDuringFilter.add(sub.id);
    else details.open?expanded.add(sub.id):expanded.delete(sub.id)
  };
  const count=members.length===sub.count?sub.count:members.length+' из '+sub.count;
  const meta=[clientLabels[sub.client||'mihomo'],'Happ + HWID',sub.balance_paused?'Автобалансировка приостановлена':sub.automation?.enabled?'Автобалансировка':''].filter(Boolean).join(' · ');
  const info=quota(sub),usage=el('small','v-quota'+(info.expired?' negative':''),info.label);usage.title=info.info;
  title.append(el('b',sub.enabled?'positive':'',sub.name+' ('+count+')'),el('small','',meta),usage);
  const loading=!!task||checking;
  const eligible=visibleChecks(members);
  const probe=mutate('Проверка серверов',()=>checks(members),'',loading||!eligible.length);
  probe.title='Будет проверено '+eligible.length+' из '+members.length+' показанных соединений без смены сценария. До '+probeLimit+' одновременно, таймаут 5 с';
  const refresh=mutate('Обновить',()=>save('refresh',{subscription:sub.id}),'',loading||!sub.configured);
  refresh.title=sub.configured?'Обновить список серверов и сценарии':'Укажите адрес подписки в редакторе';
  const buttons=row('flex wrap v-subtools',refresh,
      act('Изменить',()=>subscriptionEditor(sub),'',loading),
      act('Балансировка',()=>balanceEditor(sub),sub.automation?.enabled?'positive':'',loading),probe,
      mutate('Удалить',()=>remove({subscription:sub.id},window.uiText('Удалить подписку «')+sub.name+window.uiText('» вместе с её соединениями, сценариями и балансировщиками?')),'negative',loading));
  head.append(title,buttons);details.append(head);
  const ordinary=members.filter(n=>!n.profile),actions=row('flex');
  const line=row('spread v-subline');
  if(ordinary.length){
    const sel=box(false,'Выбрать показанные соединения подписки '+sub.name);sel.dataset.subPick=sub.id;
    sel.onchange=()=>{ordinary.forEach(n=>sel.checked?marks.add(n.name):marks.delete(n.name));expanded.add(sub.id);draw()};
    sel.disabled=loading;
    const mark=checkbox('Выбрать показанные · '+ordinary.length,sel);mark.className='v-group-pick';line.append(mark);
    const full=ordinary.length===nodes().filter(n=>n.subscription_id===sub.id&&!n.profile).length;
    const auto=full&&sub.automation?.enabled;
    const choose=enabled=>{
      const names=batchNames(ordinary,n=>n.subscription_id===sub.id);
      return save('set_enabled',full?{subscription:sub.id,enabled}:{names,enabled})
    };
    actions.append(act(full?'Включить все':'Включить показанные',()=>choose(true),'',loading||ordinary.every(n=>n.enabled)&&!(auto&&sub.balance_paused)),
      act(full?'Отключить все':'Отключить показанные',()=>choose(false),'',loading||ordinary.some(n=>assigned(n))||ordinary.every(n=>!n.enabled)&&!(auto&&!sub.balance_paused)))
  }
  actions.append(act('Обновить трафик',()=>save('usage',{subscription:sub.id}),'',loading||!sub.configured));
  line.append(el('small','hint','Включено '+sub.enabled+' из '+sub.count),actions);
  details.append(line);
  if(members.length)details.append(...members.map(item));else details.append(empty('Нет подходящих соединений'));
  return details
}
function fill(c,entries){
  const old=c.value;
  c.replaceChildren(...entries.map(([value,name])=>new Option(name,value)));
  if(entries.some(([v])=>v===old))c.value=old
}
function filters(flat){
  fill(group,[...(flat?[['-','Отдельные соединения'],['','Все соединения']]:[['','Все подписки']]),...subs().map(v=>[v.id,v.name])]);
  fill(kind,[['','Все типы'],...[...new Set(nodes().map(protocol))].sort().map(v=>[v,v])])
}
function matchFlag(n){
  switch(flag.value){
    case 'yes':return n.enabled;
    case 'no':return !n.enabled;
    case 'changed':return n.modified;
    case 'stale':return n.stale;
    case 'conflict':return n.conflict;
    case 'up':return Number.isFinite(latency.get(n.name));
    case 'down':return latency.get(n.name)===false;
    default:return true
  }
}
function filteredNodes(){
  const flat=tab(),term=search.value.toLowerCase().trim();
  const inGroup=n=>group.value==='-' ? n.warp||!n.profile&&(!n.subscription_id||n.stale) :
    !group.value||group.value===n.subscription_id;
  return nodes().filter(n=>(flat||n.subscription_id)&&inGroup(n)&&
    (!kind.value||kind.value===protocol(n))&&(!clientFilter.value||clientFilter.value===(n.client||'mihomo'))&&matchFlag(n)&&
    (!term||[n.label,n.name,n.protocol,n.subscription,n.transport,n.security,countryCode(n),clientLabels[n.client||'mihomo']].some(v=>String(v||'').toLowerCase().includes(term))))
}
const sameNames=(a,b)=>a.length===b.length&&a.every((n,i)=>n.name===b[i].name);
function batchNames(shown,include){
  // A health report may arrive after the button was rendered. Never retarget
  // a click to a different set of connections without showing the new list.
  updateLatency();
  const current=filteredNodes().filter(n=>!n.profile&&include(n));
  if(!sameNames(shown,current)){
    draw();throw Error('Список изменился. Проверьте выбор и повторите действие.')
  }
  return current.map(n=>n.name)
}
function draw(){
  if(!initialized)return;
  const flat=tab(),loading=!!task||checking;
  if(top.dataset.mode!==flat+':'+loading){
    const controls=row('flex wrap',search,flat?mutate('Импорт соединений',importEditor,'primary',loading):mutate('Добавить подписку',()=>subscriptionEditor(),'primary',loading));
    if(section){
      top.replaceChildren(controls);
      onBusy?.(loading)
    }else{
      const tabs=[act('Подписки',()=>selectTab(false),'',loading),act('Соединения',()=>selectTab(true),'',loading)];
      tabs.forEach((b,i)=>b.setAttribute('aria-pressed',String(!!i===flat)));
      top.replaceChildren(row('segments',...tabs),controls)
    }
    top.dataset.mode=flat+':'+loading
  }
  const term=search.value.toLowerCase().trim();
  updateLatency();
  visible=filteredNodes();
  const keep=new Set(visible.map(n=>n.name));
  for(const name of marks)if(!keep.has(name))marks.delete(name);
  const blocks=[];
  if(flat&&visible.length){
    blocks.push(...visible.filter(n=>!n.warp).map(item));
    const warp=visible.filter(n=>n.warp);
    if(warp.length)blocks.push(el('h3','v-warp-heading','Сценарии WARP'),...warp.map(item))
  }
  if(!flat){
    const byId=new Map();
    for(const n of visible){
      if(!byId.has(n.subscription_id))byId.set(n.subscription_id,[]);
      byId.get(n.subscription_id).push(n)
    }
    for(const sub of subs()){
      const members=byId.get(sub.id)||[];
      if(members.length||(!term||sub.name.toLowerCase().includes(term))&&!kind.value&&!clientFilter.value&&!flag.value&&(!group.value||group.value===sub.id))
        blocks.push(subscription(sub,members))
    }
  }
  const fallback=filtered()?'Нет подходящих соединений':flat?'Отдельных соединений пока нет. Для просмотра подписок выберите «Все соединения».':'Подписок пока нет. Добавьте подписку по HTTPS-адресу.';
  items.replaceChildren(...(blocks.length?blocks:[empty(fallback)]));
  updateTools();syncGroupMarks();updateMeters();
  if(!section)summary.replaceChildren(el('div','hint',task?'Выполняется запрос…':'Нажмите на название, чтобы открыть редактор. Для просмотра состава нажмите на стрелку или свободное место в строке профиля.'),
    el('div','hint','↓ Принято · ↑ Отправлено. В строках показаны счётчики панели, в заголовке подписки — данные провайдера.'));
  const report=lastReport?.revision===data.revision?lastReport?.report:null;
  flash.className=report?.warp?'v-warp-report':'warning';
  flash.hidden=!report;
  if(!flash.hidden)flash.textContent=report.assigned!=null?'Назначен клиент '+clientLabels[report.client]+' · соединений '+report.assigned+' · пропущено '+report.skipped:
    [report.added!=null?'Добавлено '+report.added:'',report.updated!=null?'Обновлено '+report.updated:'',report.skipped?'Пропущено несовместимых записей '+report.skipped:'',report.kept?'Сохранено прежних соединений '+report.kept:'',report.compiled?'Обработано сценариев '+report.compiled:'',report.routed?'Пропущено несовместимых профилей '+report.routed:'',report.fallback?'Оставлено на Mihomo из-за несовместимости с выбранным клиентом '+report.fallback:''].filter(Boolean).join(' · ');
  if(report?.warp){
    const scenario=list(data.scenarios).find(s=>s.id===report.scenario);
    flash.replaceChildren(el('strong','','Создан неактивный сценарий WARP'));
    if(scenario)flash.append(' · ',window.editorLinks.scenario(scenario.id,scenario.name));
    flash.append(el('small','',report.warp+' · '+(window.uiText?.('Соединения')||'Соединения')+' '+report.members+' · '+(window.uiText?.('Правила')||'Правила')+' '+report.rules))
  }
  if(!flash.textContent)flash.hidden=true
}
function updateLatency(){
  if(section)return;
  for(const n of nodes())if(n.enabled){
    const ms=window.toolbarDelay?.(n.name);
    if(ms===-1||Number.isFinite(ms)&&ms>0)latency.set(n.name,ms===-1?false:ms)
  }
}
function updateMeters(){
  for(const test of items.querySelectorAll('.v-test'))showResult(test,test.dataset.name);
  for(const meter of items.querySelectorAll('.v-traffic')){
    const stat=data.traffic?.nodes?.[meter.dataset.name];
    meter.textContent=stat?'↓ '+size(stat.download??0)+' / ↑ '+size(stat.upload??0):'—';
    meter.title=stat?'Накопительный трафик соединения':'Нет показаний счётчика'
  }
}
function render(snapshot){
  data=snapshot;
  if(section){
    const scope=JSON.stringify([data.quick_setup_id,data.active,data.revision]);
    if(scope!==wizardRevision){wizardRevision=scope;latency.clear();marks.clear()}
  }
  if(!initialized){
    if(!root)return;
    root.classList.add('stack');root.replaceChildren(top,bar,flash,items);
    if(!section)root.append(summary);
    else bar.append(el('small','hint','Соединения проверяются во временном ядре по черновику. Рабочий маршрут не изменится.'));
    search.oninput=group.onchange=kind.onchange=clientFilter.onchange=flag.onchange=()=>{openDuringFilter.clear();draw()};
  }
  const key=JSON.stringify([nodes(),subs(),tab(),data.active,data.planned,data.revision,data.pending,data.vpn,data.pool?.selected,Object.entries(data.pool?.channels||{}).map(([k,p])=>[k,p?.selected])]);
  if(key===latest){
    updateLatency();
    if((flag.value==='up'||flag.value==='down')&&!sameNames(visible,filteredNodes()))draw();
    else updateMeters();
    return
  }
  latest=key;
  filters(tab());
  if(!initialized){initialized=true;group.value=tab()?'-':''}
  draw()
}
function chooseClient(current='mihomo',available=data.vpn?.clients||['mihomo']){
  const client=selector(Object.entries(clientLabels).map(([k,v])=>[k,v+(available.includes(k)?'':' · не установлен')]),current,'Клиент VPN');
  for(const opt of client.options)opt.disabled=!available.includes(opt.value)&&opt.value!==current;
  return client
}
function dialog(title,small=false,context=null){
  const revision=(context?context():data).revision;
  const d=el('dialog','v-dlg'+(small?' v-small':'')),f=el('form','dialog-card'),content=row('stack');
  f.autocomplete='off';d.setAttribute('aria-label',title);
  const close=()=>d.close();
  const cancel=act('Отмена',close);
  const submit=el('button','primary',window.inFirstSetup?.()?'Сохранить в мастере':'Сохранить и применить');
  submit.type='submit';
  const error=el('div','negative v-error');error.setAttribute('role','alert');
  const footer=row('v-buttons',error,cancel,submit);
  f.append(el('h2','',title),content,footer);d.append(f);document.body.append(d);
  let saving=false;
  d.oncancel=e=>{if(saving)e.preventDefault()};
  d.onclose=()=>{d.replaceChildren();d.remove()};
  function warn(e){error.textContent=e.message||String(e)}
  async function send(action,args){
    if(saving)return;
    if((context?context():data).revision!==revision){warn('Настройки изменились. Откройте редактор заново.');return}
    saving=true;
    const buttons=Array.from(footer.querySelectorAll('button:not(:disabled)'));
    buttons.forEach(b=>b.disabled=true);
    const caption=submit.textContent;
    error.textContent='';submit.textContent='Сохраняем…';
    try{
      if(context)await applyVPN(action,args);
      else await save(action,args);
      d.close('saved')
    }
    catch(e){warn(e)}
    finally{saving=false;buttons.forEach(b=>b.disabled=false);submit.textContent=caption}
  }
  function show(make){
    f.onsubmit=e=>{e.preventDefault();try{const [action,args]=make();send(action,args)}catch(e){warn(e)}};
    d.showModal()
  }
  return {d,content,footer,submit,send,show,warn,error}
}
async function compatibility(entries){
  const revision=data.revision;
  const result=await window.moduleRun('vpn','compatibility',{});
  if(revision!==data.revision)throw new Error('Список обновился. Откройте окно ещё раз.');
  const clients=list(result.clients);
  const form=dialog('Совместимость клиентов');
  const controls=el('div','v-grid'),matrix=el('div');
  matrix.id='vpn-matrix';
  const client=selector(Object.entries(clientLabels).map(([v,l])=>[v,l+(clients.includes(v)?'':' · не установлен')]),'mihomo','Новый клиент');
  const message=el('small','hint');
  controls.append(field('Назначить совместимым соединениям',client),message);
  const eligible=new Map(list(result.rows).map(row=>[row.client+'|'+row.name,row]));
  function supported(n,c){return eligible.get(c+'|'+n.name)?.supported===true}
  function chosen(){return entries.filter(n=>!n.profile&&supported(n,client.value)).map(n=>n.name)}
  function show(){
    const count=chosen().length;
    form.submit.disabled=!clients.includes(client.value)||!count;
    message.textContent=!clients.includes(client.value)?'Установите клиент в разделе «Компоненты».':
        'Подходит для '+count+' из '+entries.length+'. Настройки остальных соединений сохранятся.';
    table(matrix.id,['Соединение',...Object.values(clientLabels)],entries.map(n=>{
      const name=el('div');name.append(el('strong','',n.label||n.name),el('small','hint',' · '+(n.profile?'Профиль':n.protocol)));
      return [name,...Object.keys(clientLabels).map(c=>{
        const row=eligible.get(c+'|'+n.name);
        return supported(n,c)?el('span','positive',(n.client||'mihomo')===c?'Выбран':'Да'):el('small','',row?.reason||'Нет данных')
      })]
    }))
  }
  form.content.append(el('small','hint','Проверяется преобразование параметров. Доступность серверов проверяется отдельно.'),controls,matrix);
  client.onchange=show;show();
  form.show(()=>{
    const names=chosen();
    if(!names.length||!clients.includes(client.value))throw new Error('Выберите установленный клиент и совместимые соединения.');
    return ['assign_client',{client:client.value,names}]
  })
}
function disclosure(title,...children){
  const block=el('details','v-sub'),summary=el('summary','',title);
  block.append(summary,row('v-inside',...children));return block
}
function subScenarios(sub){
  const keys=new Set(nodes().filter(n=>n.subscription_id===sub.id&&n.profile).map(n=>n.name));
  return list(data.scenarios).filter(v=>!v.builtin&&!v.custom&&(v.subscription_id===sub.id||keys.has(v.profile)))
}
function secureLink(title,url){
  try{
    const parsed=new URL(url);
    if(parsed.protocol!=='https:'||parsed.username||parsed.password)return;
    const link=el('a','',title);link.href=parsed.href;link.rel='noopener noreferrer';link.target='_blank';link.referrerPolicy='no-referrer';
    return link
  }catch{return}
}
async function balanceEditor(sub){
  const revision=data.revision;
  const source=await window.moduleRun('vpn','subscription',{subscription:sub.id});
  if(data.revision!==revision)throw new Error('Подписка изменилась. Откройте настройки заново.');
  const ordinary=nodes().filter(n=>n.subscription_id===sub.id&&!n.profile);
  const profiles=subScenarios(sub);
  const form=dialog('Балансировка · '+sub.name,true);
  const meta=source.automation||sub.automation;
  if(profiles.length){
    const cards=profiles.map(s=>{
      const pool=data.automation?.profiles?.[s.id],task=pool?.task;
      const title=el('b');
      title.append(window.editorLinks?.scenario(s.id,s.name)??s.name);
      if(pool?.balance_strategy&&pool.balance_strategy!=='provider'&&window.editProfileStrategy){
        return row('spread wrap',row('',title,el('small','hint','Выбор серверов · Mihomo')),
          act('Стратегия',()=>window.editProfileStrategy(data,pool.strategy_owner||s.id)))
      }
      const note=el('small','hint',task?(task.enabled?'Проверка каждые '+task.interval+' с':'Расписание отключено'):'Настройки сценария');
      const edit=task&&window.editProfileTask?act('Настроить отбор',()=>window.editProfileTask(data,s.id)):
        act('Сценарий',()=>openSettings(s));
      return row('spread wrap',row('',title,note),edit)
    });
    const details=disclosure('Профили подписки · '+profiles.length,...cards);
    details.open=!ordinary.length;form.content.append(details)
  }
  if(!meta||(!ordinary.length&&!meta.enabled)){
    form.content.append(el('small','hint',!ordinary.length?'Стратегию каждого профиля можно выбрать в разделе «Балансировка». Автобалансировка доступна для отдельных соединений подписки.':'В этой сборке автоматический отбор серверов подписки недоступен.'));
    form.submit.hidden=true;form.footer.querySelector('button').textContent='Закрыть';
    form.d.showModal();return
  }
  const enabled=box(!!meta.enabled,'Автобалансировка');
  const controls=row('v-grid');
  function number(title,key,min,max,base,wide=false){
    const item=input(meta[key]??base,'number');
    item.required=true;item.min=min;item.max=max;item.step=1;
    controls.append(field(title,item,wide));return item
  }
  const hours=source.interval_hours;
  const every=number('Обновлять каждые, мин','refresh',5,10080,hours>=1&&hours<=168?hours*60:60);
  const amount=number('Серверов в балансе','target',1,32,3);
  const factor=number('Трафик меньше лидера в N раз (0 — отключено)','traffic_factor',0,1000,0,true);
  form.content.append(checkbox('Автобалансировка отдельных соединений',enabled),controls,
    el('small','hint','Сервер выбывает после шести неудачных проверок подряд или по объёму трафика за последние пять минут.'),
    el('h3','','Исключить из отбора'));
  const keys={},message=el('small','hint');
  function recount(){
    const candidates=ordinary.filter(n=>!n.stale&&!keys.excluded_nodes.has(n.name)&&!keys.excluded_protocols.has(n.protocol)&&!keys.excluded_countries.has(countryCode(n)));
    message.textContent='Подходит '+candidates.length+' из '+ordinary.length+' серверов. Целевой размер пула · '+amount.value
  }
  factor.oninput=()=>factor.setCustomValidity(Number(factor.value)===1?'Укажите 0 или число от 2 до 1000':'');
  const exclusions=(key,title,fieldName,label)=>{
    const selected=new Set(list(meta[key]));keys[key]=selected;
    const choices=new Map(ordinary.map(n=>[fieldName(n),label(n)]).filter(([id])=>id));
    for(const k of selected)if(!choices.has(k))choices.set(k,k+' · нет в подписке');
    const group=disclosure(title),options=group.lastChild;
    options.classList.add('v-exclusions');
    const summary=()=>group.firstChild.textContent=title+' · '+selected.size+' из '+choices.size;
    for(const [value,name] of [...choices].sort((a,b)=>a[1].localeCompare(b[1],'ru'))){
      const c=box(selected.has(value),'Исключить '+name);
      c.onchange=()=>{c.checked?selected.add(value):selected.delete(value);summary();recount()};
      options.append(checkbox(name,c))
    }
    if(!choices.size)options.append(el('small','hint','Нет доступных вариантов'));
    summary();form.content.append(group)
  };
  const regions=typeof Intl.DisplayNames==='function'?new Intl.DisplayNames('ru',{type:'region'}):null;
  exclusions('excluded_countries','Страны',countryCode,n=>countryCode(n)?(regions?.of(countryCode(n))||countryCode(n))+' · '+countryCode(n):'');
  exclusions('excluded_protocols','Протоколы',n=>n.protocol,protocol);
  exclusions('excluded_nodes','Серверы',n=>n.name,n=>n.label||n.name);
  amount.oninput=recount;recount();form.content.append(message);
  form.show(()=>['automation',{subscription:sub.id,enabled:enabled.checked,refresh:Number(every.value),target:Number(amount.value),
    traffic_factor:Number(factor.value),...Object.fromEntries(Object.entries(keys).map(([k,v])=>[k,[...v]]))}])
}
function scenarioView(scenario){
  const active=scenario.id===(data.planned||data.active);
  const button=act('Параметры и JSON',()=>openSettings(scenario));
  const body=row('v-info');
  const details=disclosure(scenario.name,row('spread wrap',el('small',active?'positive':'hint',active?'Выбран':'Не выбран'),button),body);
  if(window.editorLinks)details.querySelector('summary').replaceChildren(window.editorLinks.scenario(scenario.id,scenario.name));
  let loaded=false;
  details.ontoggle=async()=>{
    if(!details.open||loaded)return;
    loaded=true;body.replaceChildren(el('small','hint','Загрузка правил…'));
    try{
      const info=await window.moduleRun('scenario','inspect',{key:scenario.id});
      if(!details.isConnected)return;
      const rules=list(info.rules).map(r=>[r.type,r.payload,r.target].filter(Boolean).join(','));
      const original=list(info.source_rules).filter(v=>typeof v==='string');
      const display=(title,lines)=>{
        if(!lines.length)return;
        const pre=el('pre','v-preview');pre.textContent=lines.join('\n');
        body.append(disclosure(title+' · '+lines.length,pre))
      };
      body.replaceChildren();
      display('Исходные правила профиля',original);
      display('Правила Mihomo',rules);
      display('DNS',list(info.dns?.upstreams));
      const names=new Set();
      for(const rule of rules)for(const m of rule.matchAll(/(?:^|[,(])RULE-SET,([^,()]+)/g))names.add(m[1]);
      const sets=list(data.geodata).filter(r=>names.has(r.key)).map(r=>[r.key,r.category,r.format,r.bytes!=null?size(r.bytes):''].filter(Boolean).join(' · '));
      display('Наборы GeoDAT',sets);
      if(!body.childNodes.length)body.append(el('small','hint','Сохранённых правил нет.'))
    }catch(e){loaded=false;body.replaceChildren(el('small','negative',e.message||'Не удалось получить правила'))}
  };
  return details
}
async function subscriptionEditor(sub){
  const revision=data.revision;
  const source=sub?await window.moduleRun('vpn','subscription',{subscription:sub.id}):{};
  const savedURL=source.configured&&!window.readerMode?.active?(await window.moduleRun('vpn','subscription_address',{subscription:sub.id})).url:'';
  if(data.revision!==revision)throw new Error('Данные подписки изменились. Откройте редактор заново.');
  const form=dialog(sub?'Изменить подписку':'Добавить подписку',true);
  const name=input(sub?.name||''),url=input(savedURL,'url','https://…');
  url.autocomplete='off';url.spellcheck=false;url.autocapitalize='none';
  form.d.addEventListener('close',()=>{url.value=''},{once:true});
  name.required=!!sub;url.required=true;url.pattern='https://.+';url.maxLength=4096;name.maxLength=160;
  if(window.readerMode?.active){url.placeholder=window.uiText('Секретные параметры скрыты');url.required=false}
  if(!sub)name.placeholder='Из ответа сервера';
  const options=row('v-grid',field(sub?'Название':'Название (необязательно)',name,true),field('HTTPS-адрес подписки',url,true));
  const interval=input(source.usage_interval??(sub?0:5),'number'),client=chooseClient(source.client||'mihomo');
  interval.min=0;interval.max=10080;interval.step=1;interval.required=true;
  options.append(field('Клиент для новых соединений',client),field('Обновлять трафик и срок, мин',interval),
    el('small','v-wide','Запросы к серверу подписки используют Happ и постоянный идентификатор установки (HWID).'),
    el('small','v-wide','0 отключает обновление статистики. Список соединений и настройки изменяются только по вашей команде. Сценарии и несовместимые с выбранным клиентом подключения работают через Mihomo.'));
  form.content.append(options);
  const geo=el('details','v-sub'),sources=row('box v-grid'),geoValues={};
  for(const [key,title] of [['domain','GeoSite.dat'],['ipcidr','GeoIP.dat']]){
    const saved=source.geo_configured?.[key],entry=input('','url',saved?'Адрес сохранён. Введите новый для замены':'Из подписки или по умолчанию');
    const reset=box(false,'Сбросить адрес '+title);
    geoValues[key]=()=>reset.checked?'':entry.value.trim()||undefined;
    sources.append(field(title+' · HTTPS',entry,true));
    if(saved){sources.append(checkbox('Вернуть автоматический выбор для '+title,reset));reset.onchange=()=>{entry.disabled=reset.checked}}
  }
  sources.append(el('small','v-wide','При обновлении в MRS преобразуются только категории из сценариев. Сохранённые адреса скрыты, поскольку могут содержать ключи доступа.'));
  geo.append(el('summary','','Источники GeoDAT'),sources);
  form.content.append(geo);
  const update=box(false,'Обновить соединения');
  if(sub){
    const hint=el('small','hint',window.inFirstSetup?.()?'Новые серверы попадут в черновик мастера.':'Панель загрузит серверы, сценарии и балансировщики и сразу применит изменения через очередь. Снимите флажок, чтобы обновить только параметры подписки.');
    hint.id='sub-refresh-hint';update.setAttribute('aria-describedby',hint.id);
    form.content.append(checkbox('Загрузить обновлённый список серверов',update),hint);
    const info=quota(sub);
    const facts=[source.title&&'Название у провайдера · '+source.title,
      source.announce&&'Объявление · '+source.announce,
      source.interval_hours&&'Интервал обновления · '+source.interval_hours+' ч',
      info.label,info.info].filter(Boolean).map(v=>el('span','',v));
    const links=[secureLink('Страница подписки',source.web_url),secureLink('Поддержка провайдера',source.support_url),
      secureLink('Страница объявления',source.announce_url)].filter(Boolean);
    form.content.append(disclosure('Данные провайдера',...facts,...links));
    const scenarios=subScenarios(sub);
    form.content.append(disclosure('Сценарии подписки · '+scenarios.length,...(scenarios.length?
      scenarios.map(scenarioView):[el('small','hint','В подписке нет сохранённых сценариев.')])))
  }
  if(!sub)form.content.append(el('small','',window.inFirstSetup?.()?'Подписка начнёт действовать после завершения настройки.':'Панель загрузит соединения, поддерживаемые сценарии и балансировщики Xray и сразу применит изменения через очередь.'));
  form.show(()=>['subscription',{subscription:sub?.id||'',name:name.value.trim(),url:url.value.trim()===savedURL?'':url.value.trim(),client:client.value,usage_interval:Number(interval.value),geo_sources:{domain:geoValues.domain(),ipcidr:geoValues.ipcidr()},refresh:!sub||update.checked}])
}
function importEditor(){
  const form=dialog('Импорт соединений'),body=el('textarea','v-source');
  body.required=true;body.spellcheck=false;body.placeholder='vless://…\nss://…\n\nили вставьте конфигурацию целиком';
  const name=input('','text','VPN'),file=input('','file'),enabled=box(false,'Включить в пул');
  const client=chooseClient();
  const hint=el('small','hint','Файлы WARP создают отдельный неактивный сценарий с соединениями и правилами.');
  const notice=el('div','warning');notice.hidden=true;
  let warpFile=false,readId=0;
  function update(){
    const raw=body.value;
    const wire=/^\s*Ip\s*=\s*quic\s*$/im.test(raw);
    const xray=/"dialerProxy"\s*:\s*"noise-out"/.test(raw)&&/"protocol"\s*:\s*"wireguard"/.test(raw);
    const warp=warpFile||wire||xray||/^(?:warp-common: &warp-common|msq: &msq)\s*$/m.test(raw)||
      /^\s*\[Interface\]/i.test(raw)&&/^\s*Jc\s*=\s*6\s*$/im.test(raw)&&/^\s*I1\s*=/im.test(raw)&&/(?:172\.16\.0\.2\b|cloudflareclient\.com|llimonix\.pw|Endpoint\s*=\s*(?:162\.159\.|188\.114\.|8\.(?:6|34|35|39|47)\.))/i.test(raw);
    enabled.disabled=client.disabled=warp;
    if(warp){enabled.checked=false;client.value='mihomo'}
    form.submit.textContent=warp?'Создать сценарий WARP':window.inFirstSetup?.()?'Сохранить в мастере':'Сохранить и применить';
    notice.hidden=!warp;
    notice.replaceChildren(el('strong','','WARP · Mihomo'),el('div','','Сценарий останется выключенным. Основной маршрут и общие правила сохранятся.'));
    if(wire||xray)notice.append(el('div','',wire?'WireSock будет преобразован в AmneziaWG с QUIC и указанным именем сервера. Отпечаток TLS может отличаться.':'Шумовые пакеты Xray будут преобразованы в параметры AmneziaWG. Интервалы отправки могут отличаться.'))
  }
  body.oninput=()=>{warpFile=false;update()};
  file.accept='.txt,.conf,.ovpn,.json,.yaml,.yml';
  file.onchange=async()=>{
    const source=file.files[0];if(!source)return;
    const id=++readId;body.value='';warpFile=false;update();
    if(source.size>2097152){form.warn('Выберите файл до 2 МиБ');return}
    form.submit.disabled=true;
    try{
      const text=await source.text();if(id!==readId)return;
      body.value=text;form.error.textContent='';
      warpFile=/(?:WARP(?:v[123]|w)_\d+\.conf|ClashWARP_\d+\.ya?ml|XrayWARP_\d+\.json)$/i.test(source.name);
      update()
    }catch{if(id===readId)form.warn('Не удалось прочитать файл')}
    finally{if(id===readId)form.submit.disabled=false}
  };
  form.content.append(el('div','hint','Вставьте URI по одному на строку, Base64, JSON или YAML Mihomo, JSON Xray с серверами и правилами либо конфигурацию WireGuard / AmneziaWG или OpenVPN (.ovpn со встроенными сертификатами). До 200 записей и 2 МиБ.'),
    row('v-grid',field('Загрузить из файла',file),field('Название для WG / AWG / OpenVPN',name),
      field('Клиент для новых соединений',client),
      el('small','','Сценарии и несовместимые с выбранным клиентом подключения будут добавлены в Mihomo.')),
    hint,notice,field('Конфигурация',body),checkbox('Сразу включить импортированные соединения в пул',enabled));
  form.show(()=>['import',{name:name.value,text:body.value,enabled:enabled.checked,client:client.value,...(warpFile?{warp_file:true}:{})}])
}
const read=(obj,path)=>path.reduce((v,k)=>v?.[k],obj)??null;
function write(obj,path,value){
  // Paths come from our static form schema, never from imported JSON.
  let cur=obj;const parents=[];
  for(const key of path.slice(0,-1)){
    if(!cur[key]||typeof cur[key]!=='object'||Array.isArray(cur[key]))cur[key]={};
    parents.push([cur,key]);cur=cur[key]
  }
  const key=path.at(-1);
  if(value==null||value===''){
    delete cur[key];
    for(const [v,k] of parents.reverse())if(Object.keys(v[k]).length===0)delete v[k]
  }else cur[key]=value
}
function proxyFields(host,proxy){
  if(['socks5','http'].includes(proxy.type)&&proxy.servername){
    proxy.sni ||= proxy.servername;
    delete proxy.servername
  }
  const groups=Object.hasOwn(schema,proxy.type)?schema[proxy.type]:[{label:'Подключение',fields:[{path:['server'],label:'Адрес'},{path:['port'],label:'Порт',kind:'number'}]}];
  const fields=[],sets=[];host.replaceChildren();
  const peerFields=new Set(['server','port','public-key','pre-shared-key','reserved','allowed-ips']);
  function valueOf(path){
    const value=read(proxy,path);
    if(value==null&&path[0]==='amnezia-wg-option'&&path[1]==='version'&&proxy['amnezia-wg-option'])return 2;
    return value
  }
  function visible(f){
    if(proxy.type==='wireguard'&&list(proxy.peers).length&&peerFields.has(f.path[0]))return false;
    return (f.when||[]).every(([path,values])=>values.includes(valueOf(path)))
  }
  function refreshFields(){
    for(const [f,l,c] of fields){
      l.hidden=!visible(f);
      if(f.path[0]==='port'){
        const range=proxy.type==='mieru'?proxy['port-range']:['hysteria','hysteria2'].includes(proxy.type)?proxy.ports:null;
        c.required=!l.hidden&&!String(range||'').trim();
        c.setCustomValidity(!l.hidden&&proxy.type==='mieru'&&range&&c.value?'Укажите порт или диапазон портов':'')
      }
    }
    for(const [block,grid] of sets)block.hidden=Array.from(grid.children).every(l=>l.hidden)
  }
  for(const group of groups){
    const block=el('fieldset','v-group'),grid=row('v-grid');
    sets.push([block,grid]);block.append(el('legend','',group.label),grid);
    for(const f of group.fields){
      const v=valueOf(f.path)??f.default??null;
      let c,get;
      switch(f.kind){
        case 'number':
          c=input(v,'number');get=()=>c.value?Number(c.value):null;
          if(f.path[0]==='padding-rate'){c.step='any';c.min=0;c.max=1}
          if(f.path[0]==='port'){c.min=1;c.max=65535;c.required=true}
          break;
        case 'select':{
          const opts=[...f.options];
          if(!opts.some(([k])=>String(k??'')===String(v??'')))opts.unshift([v,v==null?'По умолчанию':String(v)]);
          c=selector(opts,v,f.label);get=()=>opts[c.selectedIndex][0];break
        }
        case 'boolean':
          c=selector([['','По умолчанию'],['true','Да'],['false','Нет']],v,f.label);
          get=()=>c.value===''?null:c.value==='true';break;
        case 'pem':
          c=el('textarea');c.rows=4;c.spellcheck=false;c.value=v??'';c.autocomplete='off';
          c.required=f.path[0]==='ca';get=()=>c.value.trim()?c.value.trim()+'\n':null;break;
        case 'json':case 'list':
          c=el('textarea');c.spellcheck=false;c.rows=3;
          c.value=v==null?'':f.kind==='json'?JSON.stringify(v,null,2):Array.isArray(v)?v.join('\n'):String(v);
          get=()=>!c.value.trim()?null:f.kind==='json'?JSON.parse(c.value):c.value.split(/[\n,]+/).map(x=>x.trim()).filter(Boolean);break;
        default:
          c=input(v,f.kind==='secret'?'password':'text');if(c.type==='password')c.autocomplete='new-password';
          get=()=>c.value
      }
      if(f.placeholder)c.placeholder=f.placeholder;
      const l=field(f.label,c,f.kind==='pem');fields.push([f,l,c]);grid.append(l);
      c.oninput=()=>{
        let value;
        try{value=get();c.setCustomValidity('')}
        catch{c.setCustomValidity('Проверьте JSON');return}
        write(proxy,f.path,value);
        for(const [conditions,paths] of f.clear||[]){
          if(!conditions.includes(value))continue;
          for(const path of paths){
            write(proxy,path,null);
            for(const [other,,control] of fields)if(path.every((k,i)=>other.path[i]===k)){control.value='';control.setCustomValidity('')}
          }
        }
        refreshFields()
      }
    }
    host.append(block)
  }
  refreshFields();
  return ()=>{for(const [,l,c] of fields)if(!l.hidden&&!c.checkValidity())throw new Error('Проверьте поле «'+l.firstChild.textContent+'»')}
}
// Object key order and JSON formatting do not change a connection. Array order does.
function sameSettings(a,b){
  if(a===b)return true;
  if(!a||!b||typeof a!=='object'||typeof b!=='object'||Array.isArray(a)!==Array.isArray(b))return false;
  const keys=Object.keys(a);
  return keys.length===Object.keys(b).length&&keys.every(k=>Object.hasOwn(b,k)&&sameSettings(a[k],b[k]))
}
async function editor(n,context=null){
  const snapshot=context||(()=>data);
  const identity={name:n.name,member:n.member},revision=snapshot().revision;
  const source=await window.moduleRun('vpn','connection',identity);
  if(snapshot().revision!==revision)throw new Error('Соединение изменилось. Откройте редактор заново.');
  const channel=source.proxy.name;
  let proxy=source.proxy;
  const form=dialog('Изменить соединение',false,context),name=input(n.label||n.name),host=row('stack');
  name.required=true;name.maxLength=160;
  const code=el('textarea','v-json');code.spellcheck=false;code.autocorrect='off';code.setAttribute('aria-label','Полный JSON соединения');
  let asJson=false,validate=proxyFields(host,proxy);
  function parse(){
    let v;
    try{v=JSON.parse(code.value)}
    catch(e){throw new Error('Проверьте синтаксис JSON. '+(String(e.message).match(/position \d+/)?.[0]||''))}
    if(!v||typeof v!=='object'||Array.isArray(v)||v.name!==channel||typeof v.type!=='string')throw new Error('Нужен объект с исходным системным именем «'+channel+'» и типом соединения.');
    return v
  }
  function set(value){
    if(value===asJson)return;
    try{
      if(value){if(!source.masked)validate();code.value=JSON.stringify(proxy,null,2)}
      else{proxy=parse();validate=proxyFields(host,proxy)}
      asJson=value;form.error.textContent='';show()
    }catch(e){form.warn(e)}
  }
  const params=act('Параметры',()=>set(false)),json=act('JSON',()=>set(true));
  const current=source.client||n.client||'mihomo';
  const client=chooseClient(current,source.clients||snapshot().vpn?.clients||['mihomo']);
  const about=row('v-grid',field('Название в панели',name),field('Клиент VPN',client));
  const clientHint=el('small','v-wide');
  client.onchange=()=>{clientHint.textContent=client.value==='mihomo'?'Дополнительные клиенты устанавливаются в «Компонентах».':client.value==='sing-box'?'Для sing-box параметры SpiderX и ML-KEM останутся в исходном JSON. XHTTP, VLESS Encryption и AmneziaWG недоступны.':'Панель преобразует исходную конфигурацию для Xray при применении. Выбор клиента сохранится за соединением.'};
  client.onchange();about.append(clientHint);
  if(n.member){
    name.readOnly=true;client.disabled=true;
    about.firstChild.firstChild.textContent='Участник профиля';
    clientHint.textContent='Участник работает в ядре Mihomo вместе со сценарием. Локальные изменения сохранятся при обновлении подписки.'
  }
  const warn=el('small','warn','JSON содержит ключи доступа. Не публикуйте его. Системное имя канала закреплено за соединением.');
  if(source.masked){
    warn.textContent='Секретные параметры скрыты';
    form.content.append(el('small','hint','Секретные параметры скрыты'))
  }
  function show(){
    host.hidden=about.hidden=asJson;code.hidden=warn.hidden=!asJson;
    params.setAttribute('aria-pressed',String(!asJson));json.setAttribute('aria-pressed',String(asJson));
    for(const e of host.querySelectorAll('input,select,textarea'))e.disabled=asJson;
    if(asJson)code.focus()
  }
  form.content.append(row('segments',params,json),about,host,code,warn);
  if(n.modified||source.provider_proxy||source.conflict){
    const paths=list(source.conflict_fields);
    if(paths.length)form.content.append(el('div','warn','Конфликт с провайдером · '+paths.join(', ')));
    else if(source.conflict||n.conflict)form.content.append(el('div','warn','Провайдер обновил изменённые вами параметры. Проверьте конфигурацию перед сохранением.'));
    if(source.provider_proxy){
      const pre=el('pre','v-preview'),details=disclosure('Исходный JSON провайдера',el('small','warn','В этом разделе видны ключи доступа.'),pre);
      details.ontoggle=()=>{pre.textContent=details.open?JSON.stringify(source.provider_proxy,null,2):''};
      function compareProvider(){
        let current=proxy;
        if(asJson){
          try{current=JSON.parse(code.value)}catch{return}
        }
        if(sameSettings(current,source.provider_proxy)){
          details.open=false;
          pre.textContent='';
          details.remove()
        }else if(!details.parentNode)form.content.append(details)
      }
      host.addEventListener('input',compareProvider);
      code.addEventListener('input',compareProvider);
      compareProvider()
    }
  }
  if(n.modified)form.footer.append(mutate('Вернуть настройки провайдера',()=>{if(confirmChange('Сразу применить настройки провайдера?'))form.send('reset',identity)}));
  if(!n.member&&!n.profile)form.footer.insertBefore(mutate('Удалить',()=>remove({names:[n.name]},'Удалить соединение «'+n.label+'»?',form.d),'negative'),form.error.nextSibling);
  show();
  form.show(()=>{
    if(asJson)proxy=parse();else validate();
    return ['connection',{...identity,label:name.value,proxy,client:client.value}]
  })
}
return {root,render,flagIcon,memberFlag,
  editMember:(context,node,member)=>editor({...node,member:member.tag,label:member.tag,modified:member.modified},context)}
}

// Mihomo-only fields derived from vpn_editor_schema.py in 0.7.3.
const schema={
"vless": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["uuid"],"label":"UUID","kind":"text"},{"path":["flow"],"label":"Управление потоком (Flow)","kind":"select","options":[["","Нет"],["xtls-rprx-vision","xtls-rprx-vision"]]},{"path":["encryption"],"label":"Шифрование VLESS","kind":"text","default":"none"},{"path":["packet-encoding"],"label":"Кодирование UDP-пакетов","kind":"select","options":[["","По умолчанию"],["packetaddr","packetaddr"],["xudp","xudp"]]}]},{"label":"Транспорт","fields":[{"path":["network"],"label":"Транспорт","kind":"select","options":[["tcp","raw / TCP"],["ws","WebSocket"],["grpc","gRPC"],["http","HTTP"],["h2","HTTP/2"],["xhttp","XHTTP"]],"default":"tcp"}]},{"label":"WebSocket / HTTPUpgrade","fields":[{"path":["ws-opts","path"],"label":"Путь","kind":"text","placeholder":"/","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","headers","Host"],"label":"HTTP Host","kind":"text","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","v2ray-http-upgrade"],"label":"HTTPUpgrade","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]]]},{"path":["ws-opts","v2ray-http-upgrade-fast-open"],"label":"HTTPUpgrade Fast Open","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["ws-opts","v2ray-http-upgrade"],[true]]]},{"path":["ws-opts","max-early-data"],"label":"Ранние данные WebSocket, байт","kind":"number","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]},{"path":["ws-opts","early-data-header-name"],"label":"Заголовок ранних данных","kind":"text","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]}]},{"label":"gRPC","fields":[{"path":["grpc-opts","grpc-service-name"],"label":"Имя сервиса gRPC","kind":"text","when":[[["network"],["grpc"]]]},{"path":["grpc-opts","grpc-user-agent"],"label":"User-Agent","kind":"text","when":[[["network"],["grpc"]]]}]},{"label":"HTTP","fields":[{"path":["http-opts","path"],"label":"Пути HTTP","kind":"list","when":[[["network"],["http"]]]},{"path":["http-opts","headers","Host"],"label":"HTTP Host","kind":"list","when":[[["network"],["http"]]]}]},{"label":"HTTP/2","fields":[{"path":["h2-opts","path"],"label":"Путь HTTP/2","kind":"text","when":[[["network"],["h2"]]]},{"path":["h2-opts","host"],"label":"HTTP Host","kind":"list","when":[[["network"],["h2"]]]}]},{"label":"XHTTP","fields":[{"path":["xhttp-opts","path"],"label":"Путь XHTTP","kind":"text","placeholder":"/","when":[[["network"],["xhttp"]]]},{"path":["xhttp-opts","host"],"label":"HTTP Host","kind":"text","when":[[["network"],["xhttp"]]]},{"path":["xhttp-opts","mode"],"label":"Режим XHTTP","kind":"select","default":"auto","options":[["auto","auto"],["packet-up","packet-up"],["stream-up","stream-up"],["stream-one","stream-one"]],"when":[[["network"],["xhttp"]]]},{"path":["xhttp-opts","x-padding-bytes"],"label":"Диапазон заполнения XHTTP","kind":"text","when":[[["network"],["xhttp"]]]}]},{"label":"TLS","fields":[{"path":["tls"],"label":"Использовать TLS","kind":"boolean","default":false,"clear":[[[null,false],[["alpn"],["reality-opts"]]]]},{"path":["servername"],"label":"SNI","kind":"text","when":[[["tls"],[true]]]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[[["tls"],[true]]],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[[["tls"],[true]]]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[[["tls"],[true]]]},{"path":["client-fingerprint"],"label":"Отпечаток TLS-клиента","kind":"select","when":[[["tls"],[true]]],"options":[["","По умолчанию"],["chrome","chrome"],["firefox","firefox"],["safari","safari"],["ios","ios"],["android","android"],["edge","edge"],["360","360"],["qq","qq"],["random","random"],["randomized","randomized"],["randomizednoalpn","randomizednoalpn"]]}]},{"label":"REALITY","fields":[{"path":["reality-opts","public-key"],"label":"Открытый ключ","kind":"text","when":[[["tls"],[true]]]},{"path":["reality-opts","short-id"],"label":"Short ID","kind":"text","when":[[["tls"],[true]]]},{"path":["reality-opts","support-x25519mlkem768"],"label":"Гибридный обмен X25519/ML-KEM","kind":"boolean","when":[[["tls"],[true]]]}]}],
"vmess": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["uuid"],"label":"UUID","kind":"text"},{"path":["alterId"],"label":"Alter ID","kind":"number","default":0},{"path":["cipher"],"label":"Шифр","kind":"select","default":"auto","options":[["auto","auto"],["aes-128-gcm","aes-128-gcm"],["chacha20-poly1305","chacha20-poly1305"],["none","none"],["zero","zero"]]},{"path":["packet-encoding"],"label":"Кодирование UDP-пакетов","kind":"select","options":[["","По умолчанию"],["packetaddr","packetaddr"],["xudp","xudp"]]}]},{"label":"Транспорт","fields":[{"path":["network"],"label":"Транспорт","kind":"select","options":[["tcp","raw / TCP"],["ws","WebSocket"],["grpc","gRPC"],["http","HTTP"],["h2","HTTP/2"],["mkcp","mKCP"],["mekya","Mekya"]],"default":"tcp"}]},{"label":"WebSocket / HTTPUpgrade","fields":[{"path":["ws-opts","path"],"label":"Путь","kind":"text","placeholder":"/","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","headers","Host"],"label":"HTTP Host","kind":"text","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","v2ray-http-upgrade"],"label":"HTTPUpgrade","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]]]},{"path":["ws-opts","v2ray-http-upgrade-fast-open"],"label":"HTTPUpgrade Fast Open","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["ws-opts","v2ray-http-upgrade"],[true]]]},{"path":["ws-opts","max-early-data"],"label":"Ранние данные WebSocket, байт","kind":"number","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]},{"path":["ws-opts","early-data-header-name"],"label":"Заголовок ранних данных","kind":"text","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]}]},{"label":"gRPC","fields":[{"path":["grpc-opts","grpc-service-name"],"label":"Имя сервиса gRPC","kind":"text","when":[[["network"],["grpc"]]]},{"path":["grpc-opts","grpc-user-agent"],"label":"User-Agent","kind":"text","when":[[["network"],["grpc"]]]}]},{"label":"HTTP","fields":[{"path":["http-opts","path"],"label":"Пути HTTP","kind":"list","when":[[["network"],["http"]]]},{"path":["http-opts","headers","Host"],"label":"HTTP Host","kind":"list","when":[[["network"],["http"]]]}]},{"label":"HTTP/2","fields":[{"path":["h2-opts","path"],"label":"Путь HTTP/2","kind":"text","when":[[["network"],["h2"]]]},{"path":["h2-opts","host"],"label":"HTTP Host","kind":"list","when":[[["network"],["h2"]]]}]},{"label":"mKCP","fields":[{"path":["mkcp-opts","mtu"],"label":"MTU","kind":"number","when":[[["network"],["mkcp"]]]},{"path":["mkcp-opts","tti"],"label":"Интервал передачи, мс","kind":"number","when":[[["network"],["mkcp"]]]},{"path":["mkcp-opts","seed"],"label":"Seed","kind":"secret","when":[[["network"],["mkcp"]]]},{"path":["mkcp-opts","header"],"label":"Тип заголовка mKCP","kind":"text","when":[[["network"],["mkcp"]]]}]},{"label":"Mekya","fields":[{"path":["mekya-opts","url"],"label":"URL Mekya","kind":"text","when":[[["network"],["mekya"]]]}]},{"label":"TLS","fields":[{"path":["tls"],"label":"Использовать TLS","kind":"boolean","default":false,"clear":[[[null,false],[["alpn"],["reality-opts"]]]]},{"path":["servername"],"label":"SNI","kind":"text","when":[[["tls"],[true]]]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[[["tls"],[true]]],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[[["tls"],[true]]]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[[["tls"],[true]]]},{"path":["client-fingerprint"],"label":"Отпечаток TLS-клиента","kind":"select","when":[[["tls"],[true]]],"options":[["","По умолчанию"],["chrome","chrome"],["firefox","firefox"],["safari","safari"],["ios","ios"],["android","android"],["edge","edge"],["360","360"],["qq","qq"],["random","random"],["randomized","randomized"],["randomizednoalpn","randomizednoalpn"]]}]},{"label":"REALITY","fields":[{"path":["reality-opts","public-key"],"label":"Открытый ключ","kind":"text","when":[[["tls"],[true]]]},{"path":["reality-opts","short-id"],"label":"Short ID","kind":"text","when":[[["tls"],[true]]]},{"path":["reality-opts","support-x25519mlkem768"],"label":"Гибридный обмен X25519/ML-KEM","kind":"boolean","when":[[["tls"],[true]]]}]}],
"trojan": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["password"],"label":"Пароль","kind":"secret"}]},{"label":"Транспорт","fields":[{"path":["network"],"label":"Транспорт","kind":"select","options":[["tcp","raw / TCP"],["ws","WebSocket"],["grpc","gRPC"]],"default":"tcp"}]},{"label":"WebSocket / HTTPUpgrade","fields":[{"path":["ws-opts","path"],"label":"Путь","kind":"text","placeholder":"/","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","headers","Host"],"label":"HTTP Host","kind":"text","when":[[["network"],["ws","httpupgrade"]]]},{"path":["ws-opts","v2ray-http-upgrade"],"label":"HTTPUpgrade","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]]]},{"path":["ws-opts","v2ray-http-upgrade-fast-open"],"label":"HTTPUpgrade Fast Open","kind":"boolean","when":[[["network"],["ws","httpupgrade"]],[["ws-opts","v2ray-http-upgrade"],[true]]]},{"path":["ws-opts","max-early-data"],"label":"Ранние данные WebSocket, байт","kind":"number","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]},{"path":["ws-opts","early-data-header-name"],"label":"Заголовок ранних данных","kind":"text","when":[[["network"],["ws","httpupgrade"]],[["network"],["ws"]],[["ws-opts","v2ray-http-upgrade"],[null,false]]]}]},{"label":"gRPC","fields":[{"path":["grpc-opts","grpc-service-name"],"label":"Имя сервиса gRPC","kind":"text","when":[[["network"],["grpc"]]]},{"path":["grpc-opts","grpc-user-agent"],"label":"User-Agent","kind":"text","when":[[["network"],["grpc"]]]}]},{"label":"TLS","fields":[{"path":["sni"],"label":"SNI","kind":"text","when":[]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[]},{"path":["client-fingerprint"],"label":"Отпечаток TLS-клиента","kind":"select","when":[],"options":[["","По умолчанию"],["chrome","chrome"],["firefox","firefox"],["safari","safari"],["ios","ios"],["android","android"],["edge","edge"],["360","360"],["qq","qq"],["random","random"],["randomized","randomized"],["randomizednoalpn","randomizednoalpn"]]}]},{"label":"REALITY","fields":[{"path":["reality-opts","public-key"],"label":"Открытый ключ","kind":"text"},{"path":["reality-opts","short-id"],"label":"Short ID","kind":"text"},{"path":["reality-opts","support-x25519mlkem768"],"label":"Гибридный обмен X25519/ML-KEM","kind":"boolean"}]},{"label":"Trojan-Go","fields":[{"path":["ss-opts","enabled"],"label":"Шифрование Shadowsocks","kind":"boolean"},{"path":["ss-opts","method"],"label":"Шифр","kind":"text","when":[[["ss-opts","enabled"],[true]]]},{"path":["ss-opts","password"],"label":"Пароль Shadowsocks","kind":"secret","when":[[["ss-opts","enabled"],[true]]]}]}],
"ss": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["cipher"],"label":"Шифр","kind":"select","options":[["aes-128-gcm","aes-128-gcm"],["aes-192-gcm","aes-192-gcm"],["aes-256-gcm","aes-256-gcm"],["chacha20-ietf-poly1305","chacha20-ietf-poly1305"],["xchacha20-ietf-poly1305","xchacha20-ietf-poly1305"],["2022-blake3-aes-128-gcm","2022-blake3-aes-128-gcm"],["2022-blake3-aes-256-gcm","2022-blake3-aes-256-gcm"],["2022-blake3-chacha20-poly1305","2022-blake3-chacha20-poly1305"]]},{"path":["password"],"label":"Пароль или ключи 2022","kind":"secret"}]},{"label":"Плагин и UDP","fields":[{"path":["plugin"],"label":"Плагин SIP003","kind":"text"},{"path":["plugin-opts"],"label":"Параметры плагина (JSON)","kind":"json"},{"path":["udp-over-tcp"],"label":"UDP через TCP","kind":"boolean"},{"path":["udp-over-tcp-version"],"label":"Версия UDP через TCP","kind":"number","when":[[["udp-over-tcp"],[true]]]}]}],
"hysteria2": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["password"],"label":"Пароль","kind":"secret"}]},{"label":"Транспорт Hysteria 2","fields":[{"path":["up"],"label":"Скорость отправки","kind":"text","placeholder":"20 Mbps"},{"path":["down"],"label":"Скорость приёма","kind":"text","placeholder":"100 Mbps"},{"path":["ports"],"label":"Порты и диапазоны","kind":"text","placeholder":"443,10000-20000"},{"path":["hop-interval"],"label":"Интервал смены портов, с","kind":"text"},{"path":["obfs"],"label":"Обфускация","kind":"select","options":[["","Нет"],["salamander","Salamander"]],"clear":[[[null,""],[["obfs"],["obfs-password"]]]]},{"path":["obfs-password"],"label":"Пароль обфускации","kind":"secret","when":[[["obfs"],["salamander"]]]}]},{"label":"TLS","fields":[{"path":["sni"],"label":"SNI","kind":"text","when":[]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[]}]}],
"tuic": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["token"],"label":"Токен TUIC v4","kind":"secret"},{"path":["uuid"],"label":"UUID TUIC v5","kind":"text","when":[[["token"],[null,""]]]},{"path":["password"],"label":"Пароль TUIC v5","kind":"secret","when":[[["token"],[null,""]]]}]},{"label":"Транспорт TUIC","fields":[{"path":["udp-relay-mode"],"label":"Режим UDP relay","kind":"select","default":"native","options":[["native","native"],["quic","quic"]]},{"path":["congestion-controller"],"label":"Алгоритм контроля перегрузки","kind":"select","options":[["","По умолчанию"],["bbr","bbr"],["cubic","cubic"],["new_reno","new_reno"]]},{"path":["heartbeat-interval"],"label":"Интервал heartbeat, мс","kind":"number"},{"path":["request-timeout"],"label":"Таймаут запроса, мс","kind":"number"},{"path":["reduce-rtt"],"label":"Режим 0-RTT","kind":"boolean"}]},{"label":"TLS","fields":[{"path":["sni"],"label":"SNI","kind":"text","when":[]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[]}]}],
"wireguard": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["public-key"],"label":"Открытый ключ пира","kind":"text"},{"path":["pre-shared-key"],"label":"Предварительный ключ (PSK)","kind":"secret"},{"path":["allowed-ips"],"label":"Подсети пира (AllowedIPs)","kind":"list"},{"path":["reserved"],"label":"Зарезервированные байты (JSON)","kind":"json"}]},{"label":"Интерфейс WireGuard","fields":[{"path":["ip"],"label":"Адрес IPv4 интерфейса","kind":"text"},{"path":["ipv6"],"label":"Адрес IPv6 интерфейса","kind":"text"},{"path":["private-key"],"label":"Приватный ключ интерфейса","kind":"secret"},{"path":["mtu"],"label":"MTU","kind":"number"},{"path":["persistent-keepalive"],"label":"Интервал keepalive, с","kind":"number"},{"path":["remote-dns-resolve"],"label":"Разрешать DNS через туннель","kind":"boolean"},{"path":["dns"],"label":"DNS-серверы","kind":"list"}]},{"label":"Несколько пиров","fields":[{"path":["peers"],"label":"Пиры WireGuard (JSON)","kind":"json"}]},{"label":"AmneziaWG","fields":[{"path":["amnezia-wg-option","version"],"label":"Режим WireGuard","kind":"select","default":null,"options":[[null,"WireGuard"],[1,"AmneziaWG 1 / 1.5"],[2,"AmneziaWG 2"],[3,"AmneziaWG 3 / 3.1"]],"clear":[[[null],[["amnezia-wg-option"]]]]},{"path":["amnezia-wg-option","jc"],"label":"Jc","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","jmin"],"label":"Jmin","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","jmax"],"label":"Jmax","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","s1"],"label":"S1","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","s2"],"label":"S2","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","s3"],"label":"S3","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","s4"],"label":"S4","kind":"number","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","h1"],"label":"H1","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","h2"],"label":"H2","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","h3"],"label":"H3","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","h4"],"label":"H4","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","i1"],"label":"I1","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","i2"],"label":"I2","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","i3"],"label":"I3","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","i4"],"label":"I4","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","i5"],"label":"I5","kind":"text","when":[[["amnezia-wg-option","version"],[1,2,3]]]},{"path":["amnezia-wg-option","header-protection-key"],"label":"Ключ защиты заголовка","kind":"secret","when":[[["amnezia-wg-option","version"],[3]]]},{"path":["amnezia-wg-option","content-padding-addition"],"label":"Диапазон дополнительного заполнения","kind":"text","when":[[["amnezia-wg-option","version"],[3]]]},{"path":["amnezia-wg-option","random-trailers"],"label":"Случайные дополнения пакетов","kind":"boolean","when":[[["amnezia-wg-option","version"],[3]]]},{"path":["amnezia-wg-option","disable-cookies"],"label":"Отключить cookie WireGuard","kind":"boolean","when":[[["amnezia-wg-option","version"],[3]]]}]}],
"socks5": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["username"],"label":"Пользователь","kind":"text"},{"path":["password"],"label":"Пароль","kind":"secret"}]},{"label":"TLS","fields":[{"path":["tls"],"label":"Использовать TLS","kind":"boolean","default":false,"clear":[[[null,false],[["alpn"]]]]},{"path":["servername"],"label":"SNI","kind":"text","when":[[["tls"],[true]]]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[[["tls"],[true]]],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[[["tls"],[true]]]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[[["tls"],[true]]]}]}],
"http": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["username"],"label":"Пользователь","kind":"text"},{"path":["password"],"label":"Пароль","kind":"secret"}]},{"label":"TLS","fields":[{"path":["tls"],"label":"Использовать TLS","kind":"boolean","default":false,"clear":[[[null,false],[["alpn"]]]]},{"path":["servername"],"label":"SNI","kind":"text","when":[[["tls"],[true]]]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[[["tls"],[true]]],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[[["tls"],[true]]]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[[["tls"],[true]]]}]}],
"anytls": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["password"],"label":"Пароль","kind":"secret"}]},{"label":"TLS","fields":[{"path":["sni"],"label":"SNI","kind":"text","when":[]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[]}]}],
"ssr": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["cipher"],"label":"Шифр","kind":"text"},{"path":["password"],"label":"Пароль","kind":"secret"},{"path":["protocol"],"label":"Протокол","kind":"text"},{"path":["obfs"],"label":"Обфускация","kind":"text"},{"path":["obfs-param"],"label":"obfs-param","kind":"text"},{"path":["protocol-param"],"label":"protocol-param","kind":"text"}]}],
"snell": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["psk"],"label":"psk","kind":"secret"},{"path":["version"],"label":"Версия","kind":"number"},{"path":["obfs-opts"],"label":"obfs-opts","kind":"json"}]}],
"hysteria": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["auth-str"],"label":"auth-str","kind":"secret"},{"path":["protocol"],"label":"Протокол","kind":"text"},{"path":["up"],"label":"Скорость отправки","kind":"text"},{"path":["down"],"label":"Скорость приёма","kind":"text"},{"path":["obfs"],"label":"Обфускация","kind":"text"}]},{"label":"TLS","fields":[{"path":["sni"],"label":"SNI","kind":"text","when":[]},{"path":["alpn"],"label":"ALPN","kind":"list","when":[],"placeholder":"h2\nhttp/1.1"},{"path":["skip-cert-verify"],"label":"Пропускать проверку сертификата","kind":"boolean","when":[]},{"path":["fingerprint"],"label":"Отпечаток сертификата (SHA-256)","kind":"text","when":[]}]}],
"mieru": [{"label":"Подключение","fields":[{"path":["server"],"label":"Адрес","kind":"text"},{"path":["port"],"label":"Порт","kind":"number"},{"path":["udp"],"label":"UDP","kind":"boolean"},{"path":["username"],"label":"Пользователь","kind":"text"},{"path":["password"],"label":"Пароль","kind":"secret"},{"path":["transport"],"label":"transport","kind":"text"},{"path":["port-range"],"label":"port-range","kind":"text"},{"path":["multiplexing"],"label":"multiplexing","kind":"text"}]}],
};
// Mihomo JSON outbounds. These forms share the same JSON tab.
const parameter=(key,label,kind='text')=>({path:[key],label,kind});
const identity=[parameter('username','Логин'),parameter('password','Пароль','secret')];
const endpoint=[parameter('server','Адрес'),parameter('port','Порт','number')];
const tlsSettings=[parameter('sni','SNI'),parameter('alpn','ALPN','list'),parameter('skip-cert-verify','Пропустить проверку сертификата','boolean')];
schema.ssh=[{label:'SSH',fields:[...endpoint,...identity,
  parameter('private-key','Приватный ключ SSH в формате PEM','pem'),parameter('private-key-passphrase','Пароль ключа','secret'),
  parameter('host-key','Ключи сервера','list'),parameter('host-key-algorithms','Алгоритмы ключей','list')]}];
schema.shadowquic=[{label:'ShadowQUIC',fields:[...endpoint,...identity,parameter('sni','SNI'),parameter('alpn','ALPN','list'),
  parameter('quic-versions','Версии QUIC','list'),parameter('congestion-controller','Управление перегрузкой'),
  parameter('udp-over-stream','UDP поверх потока','boolean'),parameter('zero-rtt','0-RTT','boolean'),
  parameter('up','Скорость отправки'),parameter('down','Скорость приёма'),
  parameter('keep-alive-interval','Интервал поддержки соединения','number'),parameter('max-open-streams','Лимит потоков','number')]}];
schema['gost-relay']=[{label:'GOST Relay',fields:[...endpoint,...identity,
  parameter('udp','UDP','boolean'),parameter('forward','Перенаправление','boolean'),
  parameter('tls','TLS','boolean'),parameter('mux','Мультиплексирование','boolean'),
  parameter('sni','SNI'),parameter('skip-cert-verify','Пропустить проверку сертификата','boolean')]}];
schema.sudoku=[{label:'Sudoku',fields:[...endpoint,parameter('key','Ключ','secret'),parameter('aead-method','AEAD'),
  parameter('padding-min','Минимальное дополнение','number'),parameter('padding-max','Максимальное дополнение','number'),
  parameter('table-type','Тип таблицы'),parameter('multiplex','Мультиплексирование'),
  parameter('http-mask','Маскирование HTTP','boolean'),parameter('http-mask-mode','Режим HTTP'),
  parameter('http-mask-tls','TLS для HTTP','boolean'),parameter('http-mask-host','Имя узла HTTP')]}];
schema.masque=[{label:'MASQUE',fields:[...endpoint,parameter('network','Транспорт'),parameter('uri','URI'),
  parameter('private-key','Приватный ключ (DER, Base64)','secret'),parameter('public-key','Публичный ключ (DER, Base64)'),
  parameter('ip','IPv4'),parameter('ipv6','IPv6'),parameter('sni','SNI'),parameter('mtu','MTU','number'),
  parameter('udp','UDP','boolean'),parameter('dns','Серверы DNS','list')]}];
schema.trusttunnel=[{label:'TrustTunnel',fields:[...endpoint,...identity,...tlsSettings,
  parameter('client-fingerprint','Отпечаток клиента'),parameter('udp','UDP','boolean'),
  parameter('quic','QUIC','boolean'),parameter('max-connections','Лимит соединений','number'),
  parameter('min-streams','Минимум потоков','number'),parameter('max-streams','Максимум потоков','number')]}];
schema.tailscale=[{label:'Tailscale',fields:[
  parameter('hostname','Имя устройства'),parameter('auth-key','Ключ авторизации','secret'),
  parameter('control-url','Адрес контроллера'),parameter('exit-node','Выходной узел'),
  parameter('ephemeral','Временное устройство','boolean'),parameter('accept-routes','Принимать маршруты','boolean'),
  parameter('exit-node-allow-lan-access','Доступ к локальной сети','boolean'),parameter('udp','UDP','boolean')]}];
schema.zerotier=[{label:'ZeroTier',fields:[
  parameter('network','Идентификатор сети'),parameter('identity-secret','Секретный ключ узла','secret'),
  parameter('mtu','MTU','number'),parameter('physical-mtu','Физический MTU','number'),
  parameter('low-bandwidth','Экономия трафика','boolean'),parameter('udp','UDP','boolean'),
  parameter('remote-dns-resolve','Удалённое разрешение имён','boolean'),parameter('dns','Серверы DNS','list')]}];
schema.easytier=[{label:'EasyTier',fields:[
  parameter('network-name','Имя сети'),parameter('network-secret','Ключ сети','secret'),parameter('hostname','Имя устройства'),
  parameter('ipv4','IPv4'),parameter('peers','Адреса узлов','list'),parameter('exit-nodes','Выходные узлы','list'),
  parameter('dhcp','DHCP','boolean'),parameter('udp','UDP','boolean'),parameter('accept-dns','Принимать настройки DNS','boolean'),
  parameter('enable-encryption','Шифрование','boolean'),parameter('mtu','MTU','number'),parameter('private-mode','Частный режим','boolean')]}];
schema.openvpn=[
 {label:'Сервер OpenVPN',fields:[
   {path:['server'],label:'Адрес'},{path:['port'],label:'Порт',kind:'number'},
   {path:['proto'],label:'Транспорт',kind:'select',options:[['udp','UDP'],['tcp-client','TCP']]},
   {path:['mtu'],label:'MTU',kind:'number'},
   {path:['username'],label:'Логин'},{path:['password'],label:'Пароль',kind:'secret'}]},
 {label:'Шифрование и аутентификация',fields:[
   {path:['cipher'],label:'Шифр'},{path:['auth'],label:'Алгоритм аутентификации'},
   {path:['data-ciphers'],label:'Шифры канала данных',kind:'list'},
   {path:['data-ciphers-fallback'],label:'Резервный шифр'},
   {path:['comp-lzo'],label:'Сжатие LZO',kind:'select',options:[['','По умолчанию'],['no','no'],['yes','yes'],['adaptive','adaptive']]},
   {path:['key-direction'],label:'Направление ключа',kind:'select',options:[['','Не задано'],['0','0'],['1','1']]}]},
 {label:'Сертификаты и ключи в конфигурации',fields:[
   {path:['ca'],label:'Корневой сертификат CA',kind:'pem'},
   {path:['cert'],label:'Сертификат клиента',kind:'pem'},{path:['key'],label:'Приватный ключ клиента',kind:'pem'},
   {path:['tls-auth'],label:'TLS Auth',kind:'pem'},{path:['tls-crypt'],label:'TLS Crypt',kind:'pem'},
   {path:['tls-crypt-v2'],label:'TLS Crypt v2',kind:'pem'}]},
 {label:'Соединение',fields:[
   {path:['ping'],label:'Интервал проверки, с',kind:'number'},
   {path:['ping-restart'],label:'Повторное подключение, с',kind:'number'},
   {path:['handshake-timeout'],label:'Таймаут подключения, с',kind:'number'},
   {path:['tran-window'],label:'Окно смены ключа, с',kind:'number'},
   {path:['remote-dns-resolve'],label:'Удалённое разрешение имён',kind:'boolean'},
   {path:['dns'],label:'Серверы DNS',kind:'list'}]}
];

// The imported object remains the source of truth. Optional fields have no
// implicit defaults and are written only after an explicit user edit.
schema.naive=[{label:'Naive',fields:[...endpoint,...identity,
  {...parameter('protocol','Протокол','select'),options:[['https','HTTPS'],['http','HTTP'],['quic','QUIC']]},
  parameter('sni','SNI'),parameter('udp','UDP','boolean'),parameter('udp-over-tcp','UDP поверх TCP','boolean'),
  parameter('udp-over-tcp-version','Версия UoT','number'),parameter('extra-headers','Дополнительные заголовки'),
  parameter('idle-timeout','Таймаут простоя, с','number'),parameter('tunnel-timeout','Время жизни туннеля, с','number'),
  parameter('insecure-concurrency','Параллельные туннели (снижает приватность)','number'),parameter('ech-opts','ECH','json')]}];
const proxyOption=(type,key)=>schema[type].flatMap(g=>g.fields).find(f=>f.path.length===1&&f.path[0]===key);
for(const type of ['http','socks5'])proxyOption(type,'servername').path=['sni'];
for(const type of ['http','hysteria'])for(const group of schema[type])group.fields=group.fields.filter(f=>f.path[0]!=='udp');
proxyOption('http','alpn').placeholder='http/1.1';
proxyOption('socks5','alpn').placeholder='';
proxyOption('mieru','port-range').placeholder='10000-20000';
const gecko=proxyOption('hysteria2','obfs');
gecko.options.push(['gecko','Gecko']);
gecko.clear.push([[null,'','salamander'],[['obfs-min-packet-size'],['obfs-max-packet-size']]]);
proxyOption('hysteria2','obfs-password').when[0][1].push('gecko');
for(const cipher of ('aes-128-ctr aes-192-ctr aes-256-ctr aes-128-cfb aes-192-cfb aes-256-cfb aes-128-ccm aes-192-ccm aes-256-ccm '+
  'aes-128-gcm-siv aes-256-gcm-siv chacha20-ietf chacha20 xchacha20 chacha8-ietf-poly1305 xchacha8-ietf-poly1305 '+
  'lea-128-gcm lea-192-gcm lea-256-gcm rabbit128-poly1305 aegis-128l aegis-256 aez-384 deoxys-ii-256-128 rc4-md5 none').split(' '))
  proxyOption('ss','cipher').options.push([cipher,cipher]);
function moreOptions(types,kind,keys){
  for(const type of types.split(' ')){
    let group=schema[type].find(g=>g.label==='Дополнительно · Mihomo');
    if(!group){group={label:'Дополнительно · Mihomo',fields:[]};schema[type].push(group)}
    for(const key of keys.split(' ')){
      const opt=parameter(key,key,kind);
      if(key.startsWith('obfs-'))opt.when=[[['obfs'],['gecko']]];
      group.fields.push(opt)
    }
  }
}
moreOptions('http socks5 ss tailscale zerotier easytier naive','text','ip-version');
moreOptions('http socks5 vless vmess trojan hysteria hysteria2 tuic anytls trusttunnel','text','name-cert-verify');
moreOptions('vless vmess trojan anytls','json','jls-opts restls-opts shadow-tls-opts');
moreOptions('http','json','headers');
moreOptions('vmess','json','tlsmirror-opts');
moreOptions('vmess','boolean','global-padding authenticated-length');
moreOptions('hysteria2 tuic shadowquic masque trusttunnel','text','bbr-profile');
moreOptions('hysteria2 masque','number','handshake-timeout');
moreOptions('hysteria2','number','obfs-min-packet-size obfs-max-packet-size');
moreOptions('hysteria2','json','realm-opts');
moreOptions('hysteria tuic','boolean','fast-open');
moreOptions('hysteria shadowquic','number','recv-window recv-window-conn');
moreOptions('hysteria','text','ports');
moreOptions('hysteria','number','hop-interval');
moreOptions('hysteria','boolean','disable-mtu-discovery');
moreOptions('tuic','boolean','disable-sni');
moreOptions('tuic','text','ip');
moreOptions('tuic','number','max-open-streams max-udp-relay-packet-size');
moreOptions('wireguard masque zerotier openvpn','json','ip-stack');
moreOptions('anytls snell','text','client-fingerprint');
moreOptions('anytls','text','client-metadata');
moreOptions('anytls','number','idle-session-check-interval idle-session-timeout min-idle-session');
moreOptions('snell','text','mode');
moreOptions('snell','boolean','reuse');
moreOptions('snell','secret','userkey');
moreOptions('mieru','text','handshake-mode traffic-pattern');
moreOptions('shadowquic','number','cwnd max-datagram-frame-size');
moreOptions('shadowquic','boolean','disable-mtu-discovery');
moreOptions('sudoku','text','custom-table server-key udp-mode');
moreOptions('sudoku','list','custom-tables');
moreOptions('sudoku','number','padding-rate conns');
moreOptions('sudoku','boolean','enable-pure-downlink');
moreOptions('sudoku','json','httpmask');
moreOptions('masque trusttunnel','text','congestion-controller');
moreOptions('masque','boolean','remote-dns-resolve');
moreOptions('trusttunnel','boolean','health-check');
moreOptions('tailscale','list','advertise-tags');
moreOptions('zerotier','boolean','encrypted-hello');
moreOptions('zerotier','text','tcp-fallback-mode tcp-fallback-relay');
moreOptions('zerotier','json','orbit');
moreOptions('easytier','text','instance-name encryption-algorithm local-public-key tld-dns-zone');
moreOptions('easytier','secret','local-private-key');
moreOptions('easytier','boolean','disable-kcp-input disable-p2p disable-quic-input enable-kcp-proxy enable-quic-proxy latency-first secure-mode');
moreOptions('openvpn','text','dev');
moreOptions('openvpn','json','peer-info');
moreOptions('openvpn','boolean','udp');

const main=createPanel();
window.renderVPN=main.render;
window.vpnProfile={flagIcon:main.flagIcon,memberFlag:main.memberFlag,editMember:main.editMember,profileInfo};
window.createWizardVPN=(section,onBusy)=>createPanel(section,onBusy);
})();
