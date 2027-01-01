// Native automation pages. Dialogs live outside polling sections.
(() => {
'use strict';
let view={}, data={}, templates={}, live={}, groups={}, tasks={}, meta={};
const css=document.createElement('style');
css.textContent=`
.au-dialog{--dialog-width:920px;--dialog-padding:0}
.au-dialog::backdrop{background:var(--backdrop)}
.au-body,.au-foot,.au-head{padding:var(--inset)}
.au-head,.au-foot{position:sticky;z-index:2;background:var(--surface)}
.au-head{border-radius:14px 14px 0 0;top:0;border-bottom:1px solid var(--line)}
.au-head h2{flex:1 1 270px;min-width:0}
.au-foot{border-radius:0 0 14px 14px;bottom:0;border-top:1px solid var(--line)}
.au-dialog .flex{justify-content:flex-start}
.au-grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(188px,100%),1fr));gap:12px;align-items:end}
.au-field{display:grid;grid-template-columns:minmax(0,1fr);gap:6px;min-width:0;font-size:var(--control-size)}
.au-field>span{color:var(--muted)}
.au-grid>.flex{align-items:center;min-height:var(--control-height);font-size:var(--control-size)}
.au-dialog input:not([type=checkbox]),.au-dialog select{width:100%;height:var(--control-height);min-height:var(--control-height);font-size:var(--control-size);padding-block:6px;text-overflow:ellipsis}
.au-dialog button:not(.au-chip button),:is(#balancers-extra,#scheduler,#templates) button{min-height:var(--control-height);padding-block:6px}
.au-wide{grid-column:1/-1}
.au-dialog input[type=checkbox]{min-height:0;width:17px;height:17px;flex:none;margin:0;accent-color:var(--blue)}
.au-chip{display:inline-flex;max-width:100%;align-items:center;gap:5px;border:1px solid #425f87;border-radius:7px;background:#213752;color:#d7eaff;padding:3px 7px;font-size:13px}
.au-chip button{flex:none;border:none;background:none;min-height:20px;line-height:1;padding:1px 5px;font-size:16px}
.au-tokens{display:flex;flex-wrap:wrap;align-items:center;gap:5px;border:1px solid var(--control-border);background:var(--input-bg);border-radius:8px;min-height:var(--control-height);padding:3px}
.au-tokens select{flex:1 1 173px;min-height:28px;height:28px;border:0;padding:4px 8px}
.au-step{border:1px solid var(--line);border-radius:10px;padding:12px;background:var(--alt)}
.au-step summary,.au-details summary{cursor:pointer;line-height:1.55}
.au-step>summary{font-weight:650}
.au-step[open]>summary,.au-details[open]>summary{margin-bottom:11px}
.au-step .spread:has(>.au-field){align-items:end}
.au-step .spread>.au-field{flex:1 1 240px}
.au-step .spread:has(>.au-field)>.au-actions,.au-step .spread:has(>.au-field)>button{flex:0 1 210px}
.au-step .au-actions button{min-width:36px}
.au-actions{display:flex;gap:7px;flex-wrap:wrap;align-items:stretch}
.au-actions button{min-height:var(--control-height);font-size:var(--control-size);padding:6px 9px}
.au-row{border-top:1px solid var(--line);padding-top:12px}
.au-dialog textarea{display:block;width:100%;min-height:min(65dvh,480px);resize:vertical;font:var(--control-size)/1.5 ui-monospace,Consolas,monospace;color:var(--ink);background:var(--input-bg);border:1px solid var(--control-border);border-radius:8px;padding:10px 12px}
.au-sub{font-size:13px;color:var(--muted)}
.au-tight{gap:9px}
.au-error:empty{display:none}
.au-dialog .au-error{flex-basis:100%}
.au-template{grid-template-columns:minmax(0,1fr);gap:10px}
.au-template>.au-details{min-width:0;background:var(--surface);border:1px solid var(--line);border-radius:13px;overflow-wrap:anywhere}
.au-template>.au-details>summary{margin:0;padding:13px var(--inset);font-weight:650}
.au-template>.au-details>.au-tight{padding:0 var(--inset) var(--inset)}
.au-card{display:grid;grid-template-columns:minmax(0,1fr);gap:11px}
.au-pair{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:10px}
.au-dialog .au-pair{grid-template-columns:minmax(0,1fr) minmax(112px,25%);align-items:center}
.au-result{padding:9px 0;border-top:1px solid var(--line)}
.au-profile-title,.au-member,.au-member-name{display:flex;align-items:center;gap:8px;min-width:0;overflow-wrap:anywhere}
.au-profile-title,.au-member,.au-member-name{flex-wrap:wrap}
.au-profile-title>.positive{font-size:13px;font-weight:600;white-space:nowrap}
.au-profile-context{display:block;flex-basis:100%;font-size:13px;font-weight:500;color:var(--muted)}
:is(#balancers-extra,.au-wizard-balancers) .v-flag{display:inline-flex;flex:none;color:var(--muted)}
:is(#balancers-extra,.au-wizard-balancers) .v-flag img{border-radius:2px;outline:1px solid #526078;outline-offset:-1px}
.au-member-link{background:none;color:#97b7ff;border:0;text-align:left;padding:4px 0;min-height:28px;min-width:0;overflow-wrap:anywhere}
.au-member-link:enabled:hover{text-decoration:underline;background:none}
.au-pool-monitor{border-top:1px solid var(--line);padding-top:10px}
.au-pool-table td,.au-pool-table th{padding:9px 10px}
.au-pool-table td:first-child{width:53%}
.au-pool-table td:last-child,.au-pool-table th:last-child{text-align:right}
.au-pool-table td:not(:first-child){white-space:nowrap}
@media(max-width:620px){
  .au-pool-table .au-member{justify-content:flex-end}
}
.au-dialog summary:focus-visible{outline:2px solid var(--blue)}
#scheduler,#balancers-extra,.au-wizard-balancers{container-type:inline-size}
:is(#scheduler,#balancers-extra,.au-wizard-balancers) .au-card>.spread:first-child{display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center}
:is(#scheduler,#balancers-extra) .au-card .au-actions{display:grid}
#scheduler .au-card .au-actions{
  grid-template-columns:94px 124px 114px minmax(112px,max-content);
  grid-auto-flow:column;grid-auto-columns:86px;justify-content:end
}
#balancers-extra .au-card .au-actions{grid-template-columns:148px 116px 88px}
@container (max-width:810px){
  #scheduler .au-card>.spread:first-child{grid-template-columns:minmax(0,1fr)}
}
@container (max-width:650px){
  :is(#balancers-extra,.au-wizard-balancers) .au-card>.spread:first-child{grid-template-columns:minmax(0,1fr)}
  #balancers-extra .au-card .au-actions{grid-template-columns:repeat(3,minmax(0,1fr))}
  #scheduler .au-card .au-actions{grid-auto-flow:row;grid-template-columns:repeat(2,minmax(0,1fr))}
  #scheduler .au-card .au-actions>button:nth-child(5){grid-column:1/-1}
  #scheduler .au-card .au-actions>button{overflow-wrap:anywhere}
}
@container (max-width:455px){
  #scheduler .au-card .au-actions,#balancers-extra .au-card .au-actions{grid-template-columns:repeat(2,minmax(0,1fr))}
}
@media(max-width:620px){
  .au-pair{grid-template-columns:minmax(0,1fr)}
  .au-grid{grid-template-columns:repeat(auto-fit,minmax(min(154px,100%),1fr))}
  .au-step .spread:has(>.au-field)>:is(button,.au-actions,.au-field){flex-basis:100%}
  .au-foot button{font-size:13px;padding-inline:8px}
}
`;
document.head.append(css);
const copy=o=>structuredClone(o), entries=o=>Object.entries(o||{});
function element(type,cls,...nodes){
    const e=el(type,cls);e.append(...nodes.filter(v=>v!==undefined&&v!==false&&v!==null));return e
}
const box=(...children)=>element('div','box au-card',...children);
const row=(...children)=>element('div','flex wrap',...children);
const grid=(...children)=>element('div','au-grid',...children);
const stack=(...children)=>element('div','stack au-tight',...children);
const bar=(...children)=>element('div','spread',...children);
const actions=(...children)=>element('div','au-actions',...children);
const hint=t=>el('div','au-sub',t);
const changeButton=(...args)=>writeControl(btn(...args));
const btn=(label,fn,cls='',disabled=false)=>{const x=button(label,fn,disabled);x.className=cls;return x};
const field=(label,control,wide=false)=>element('label','au-field'+(wide?' au-wide':''),element('span','',label),control);
function fold(label,child,key='',opened=false){
    const d=element('details','au-details',el('summary','',label),child);d.open=opened;
    if(key)d.dataset.fold=key;return d
}
function editText(value,onInput,opts={}){
    const input=el('input');Object.assign(input,{type:'text',value:value??'',maxLength:256,...opts});
    input.oninput=()=>onInput(input.type==='number'?(input.value===''?null:Number(input.value)):input.value);return input
}
const number=(value,change,min=0,max=60000,step=1)=>editText(value,change,{type:'number',min,max,step});
function options(items,value,onSelect){
    const s=el('select');const known=new Set();
    for(const [key,label] of items){if(!known.has(key)){s.add(new Option(routeOptionText(String(key).replace(/^group:/,''),label),key));known.add(key)}}
    if(value!=null&&value!==''&&!known.has(value))s.add(new Option('Недоступно · '+value,value));
    if(value!=null)s.value=value;
    s.onchange=()=>onSelect(s.value);return s
}
function toggle(label,value,change){
    const input=el('input');input.type='checkbox';input.checked=!!value;input.onchange=()=>change(input.checked);
    return element('label','flex',input,label)
}
function chips(choices,selected,change){
    const zone=element('div','au-tokens');
    const names=new Map(choices);
    function paint(){
        const select=options([['','Добавить…'],...choices.filter(([k])=>!selected.includes(k))],'',key=>{
            if(key){selected.push(key);paint();change?.()}
        });
        select.setAttribute('aria-label','Добавить в пул');
        zone.replaceChildren(...selected.map((key,i)=>{
            const remove=btn('×',()=>{selected.splice(i,1);paint();change?.()});
            remove.setAttribute('aria-label','Убрать '+(names.get(key)||key));
            return element('span','au-chip',names.get(key)||key,remove)
        }),select);
        zone.onclick=e=>{if(e.target===zone){select.focus();try{select.showPicker?.()}catch{}}}
    }
    paint();return zone
}
const asList=s=>s.split(',').map(k=>k.trim()).filter(Boolean);
const namesOf=options=>new Map(options);
const channelList=()=>list(view.nodes).filter(n=>!n.stale).map(n=>[n.name,(n.subscription?n.subscription+' · ':'')+(n.label||n.name)]);
const subs=()=>list(view.subs).map(s=>[s.id||s.name,s.name]);
const scenarioList=()=>list(view.scenarios).map(s=>[s.id,s.name||s.label||s.id]);
const scenarioLink=(id,name)=>window.editorLinks?.scenario(id,name)??el('span','',name);
const routeList=()=>[['DIRECT','Напрямую'],...entries(groups).map(([id,g])=>[id,routeCaption(id,g.name)]),...channelList().map(([n,l])=>['CHANNEL-'+n,l])];
const strategies=[['round-robin','По очереди'],['consistent-hashing','По назначению'],['sticky-sessions','Липкие сессии'],['url-test','Самый быстрый'],['fallback','Резервирование']];
function sources(profile=false,pool=meta){
    return [...(pool.tags?.length?[['group:active','Группа профиля · '+(pool.group||'Текущая')+' ('+pool.tags.length+')'],...pool.tags.map(t=>['server:'+t,'Сервер · '+t])]:[]),
        ...profile?[]:[...entries(groups).map(([k,g])=>['group:'+k,'Балансировщик · '+routeCaption(k,g.name)]),...channelList().map(([k,l])=>['node:'+k,l])]]
}
function candidates(probe,pool=meta){
    const found=new Map(),add=(k,l)=>found.set(k,l||k),nodes=new Map(channelList());
    for(const ref of list(probe?.inputs.sources)){
        if(ref==='group:active')list(pool.tags).forEach(t=>add(t));
        else if(ref.startsWith('server:'))add(ref.slice(7));
        else if(ref.startsWith('group:'))list(groups[ref.slice(6)]?.effective).forEach(n=>add('node:'+n,nodes.get(n)));
        else if(ref.startsWith('node:'))add(ref,nodes.get(ref.slice(5)))
    }
    return [...found]
}
async function submit(action,args){
    try{await window.moduleEdit('automation',action,args);toast('Изменения сохранены в черновике');return true}
    catch(e){toast(e.message,true);return false}
}
function dialog(title,save){
    const dlg=element('dialog','au-dialog'),area=stack(),err=el('div','negative au-error');
    const snapshot={id:view.active,revision:view.revision};
    const edit=(action,args)=>window.moduleEdit('automation',action,args,snapshot);
    const ok=btn('Сохранить в черновик',async()=>{
        err.textContent='';
        if(stale(snapshot)){err.textContent='Конфигурация изменилась. Откройте редактор заново.';return}
        ok.disabled=true;
        try{await save(edit);dlg.close();toast('Изменения сохранены в черновике')}
        catch(e){err.textContent=e.message||'Ошибка сохранения'}
        finally{ok.disabled=false}
    },'primary');
    const tabs=actions();
    const header=bar(element('h2','',title),tabs);
    header.classList.add('au-head');area.classList.add('au-body');
    const foot=element('div','au-foot stack au-tight',err,bar(btn('Отмена',()=>dlg.close()),ok));
    dlg.append(element('div','dialog-card',header,area,foot));document.body.append(dlg);dlg.onclose=()=>dlg.remove();dlg.showModal();
    return {dlg,area,tabs,err}
}
function confirmDelete(title,action,key,scenario){
    const {area}=dialog('Подтвердите изменение',edit=>edit(action,{key,scenario}));
    area.append(el('div','',title))
}
function balancer(id='',source=null){
    const group=copy(source||{name:'',strategy:'round-robin',failure:'REJECT',members:[],conditions:{include:[],exclude:[],enabled_only:false,interval:120,timeout:5000}});
    delete group.effective;delete group.default;delete group.subscription_id;
    const c=group.conditions;
    const {area}=dialog(id?'Изменить балансировщик':'Добавить балансировщик',
        edit=>edit('save_balancer',{key:id,group}));
    const choices=[['enabled','Все включённые соединения'],...subs().map(([k,l])=>['sub:'+k,'Подписка · '+l]),...channelList().map(([k,l])=>['node:'+k,l])];
    const hash=field('Ключ привязки',options([['','По умолчанию'],['in-user','Пользователь входа']],group['hash-key']||'',v=>{
        if(v)group['hash-key']=v;else delete group['hash-key']
    }));
    const refreshHash=()=>{
        hash.hidden=!['consistent-hashing','sticky-sessions'].includes(group.strategy);
        if(hash.hidden){delete group['hash-key'];hash.querySelector('select').value=''}
    };
    refreshHash();
    const fallback=[['REJECT','Блокировать'],['DIRECT','Напрямую'],...id==='LOADBALANCE'?[]:entries(groups).filter(([k])=>k!==id).map(([k,g])=>[k,routeCaption(k,g.name)])];
    area.append(grid(
        field('Название',editText(id==='LOADBALANCE'?window.uiText(sharedPoolLabel):group.name,v=>group.name=v,{maxLength:64,disabled:id==='LOADBALANCE'})),
        field('Стратегия',options(strategies,group.strategy,v=>{group.strategy=v;refreshHash()})),hash,
        field('Если все недоступны',options(fallback,group.failure,v=>group.failure=v))),
        el('h3','','Участники'),chips(choices,group.members),el('h3','','Условия участия'),
        grid(field('Имя содержит',editText(c.include.join(', '),v=>c.include=asList(v))),
            field('Исключить по имени',editText(c.exclude.join(', '),v=>c.exclude=asList(v)))),
        hint('Достаточно одного совпадения. Разделяйте фрагменты запятыми. Исключения имеют приоритет.'),
        toggle('Только включённые соединения',c.enabled_only,v=>c.enabled_only=v),
        grid(field('Интервал проверки, с',number(c.interval,v=>c.interval=v,10,86400)),
            field('Таймаут, с',number(c.timeout/1000,v=>c.timeout=v*1000,1,60))),
        hint('После сбоя узел выбывает до успешной проверки HTTP 204. Таймаут должен быть короче интервала.'))
}
const labels={
    channels:'Соединения',routes:'Балансировщики',subscriptions:'Подписки',all_connections:'Все соединения',
    success:'Успех',time_ms:'Время, мс',successful_count:'Успешно',failed_count:'Недоступно',
    empty_subscriptions_count:'Пустых подписок',changed:'Состав изменился',selected_count:'Выбрано',
    scenario:'Сценарий',job_id:'Номер операции',known:'Данные известны',ended:'Лимит или срок исчерпан',
    usable:'Можно использовать',expired:'Срок истёк',limit_reached:'Достигнут лимит',used_bytes:'Использовано, Б',
    limit_bytes:'Лимит, Б',remaining_bytes:'Остаток, Б',remaining_mib:'Остаток, МиБ',remaining_seconds:'Осталось секунд',expires_at:'Окончание срока'
};
const fieldLabel=(k,spec)=>spec?.label||labels[k]||k;
const labelOf=id=>templates[id]?.name||id;
function initStep(template,id,steps=[]){
    const inputs={};
    for(const [k,spec] of entries(templates[template].inputs)){
        if(['profile','group'].includes(k))continue;
        inputs[k]=copy(spec.default??(spec.type==='url'?'https://www.gstatic.com/generate_204':spec.type==='boolean'?false:''))
    }
    if(template==='profile_rank')inputs.probe_step=steps.find(s=>s.template==='profile_probe')?.id||'';
    if(template==='profile_probe'&&meta.tags?.length)inputs.sources=['group:active'];
    return {id,template,inputs,conditions:[],next:''}
}
function newTask(template='check'){
    const steps=['profile_rank','profile_probe'].includes(template)?[initStep('profile_probe','probe')]:[initStep(template,'step1')];
    if(template==='profile_rank'){steps[0].next='rank';steps.push(initStep('profile_rank','rank',steps))}
    return {name:labelOf(template),interval:120,enabled:true,steps}
}

function taskEditor(key='',source=null,clone=false,owner=null){
    const pool=owner?.meta||meta;
    let task=copy(source||newTask()),jsonMode=false;
    const profile=key==='profile',health=key==='vpn-health';
    if(clone){task.name+=' · копия';task.enabled=false;delete task.owner_scenario;delete task.owner_scope}
    const personal=()=>!!task.owner_scenario&&(task.owner_scope==='personal'||!!view.personal?.[task.owner_scenario]);
    const {area,tabs,dlg,err}=dialog(profile?element('span','','Отбор серверов · ',owner?profileTitle(owner):pool.group||'Профиль'):key?'Редактировать задачу':'Создать задачу',async edit=>{
        if(jsonMode)task=readJSON();
        if(!profile&&!health&&personal()){
            if(task.steps.some(s=>s.template==='subscription_state'))throw Error('Для группы клиентов нельзя менять состояние подписки.');
            task.owner_scope='personal'
        }
        await edit('save_task',{key,task,scenario:owner?.id})
    });
    const raw=el('textarea');raw.spellcheck=false;raw.setAttribute('aria-label','JSON задачи');
    const readJSON=()=>{
        let v;try{v=JSON.parse(raw.value)}catch(e){throw Error('Проверьте синтаксис JSON. '+e.message)}
        if(!Array.isArray(v?.steps)||!v.steps.length||v.steps.some(s=>!templates[s?.template]||!s.inputs||!Array.isArray(s.conditions)))throw Error('Проверьте шаблоны и поля шагов.');
        return v
    };
    const formTab=btn('Параметры',()=>{
        if(!jsonMode)return;
        try{task=readJSON();jsonMode=false;draw();err.textContent=''}catch(e){err.textContent=e.message}
    });
    const jsonTab=btn('JSON',()=>{
        if(jsonMode)return;
        raw.value=JSON.stringify(task,null,2);area.replaceChildren(raw);jsonMode=true;tabState()
    });
    tabs.append(formTab,jsonTab);
    function tabState(){formTab.className=jsonMode?'':'primary';jsonTab.className=jsonMode?'primary':''}
    function destinations(step){
        return [['','Завершить задачу'],...task.steps.flatMap((s,i)=>s===step?[]:[[s.id,(i+1)+'. '+labelOf(s.template)]])]
    }
    function condition(step,c,i){
        const outputs=templates[step.template].outputs;
        const refs=[];
        for(const [id,t] of entries(tasks)){
            if(id===key)continue;
            for(const s of t.steps.filter(s=>['check','profile_probe'].includes(s.template))){
                const trace=list(live.latest?.[id]?.trace).find(r=>r.step===s.id);
                const keys=new Set([...Object.keys(trace?.output?.results||{}),...list(s.inputs.channels),...list(s.inputs.routes)]);
                if(s.template==='check'){
                    for(const n of list(view.nodes))if(s.inputs.all_connections||list(s.inputs.subscriptions).includes(n.subscription_id||n.subscription))keys.add(n.name);
                    if(s.inputs.all_connections)keys.add('DIRECT')
                }else{for(const [tag] of candidates(s))keys.add(tag)}
                for(const channel of keys)refs.push([{task:id,step:s.id,channel},t.name+' · '+s.id+' · '+routeCaption(channel)])
            }
        }
        const typed=c.reference?{success:'boolean',time_ms:'integer'}:outputs;
        const kind=typed[c.output];
        const src=refs.findIndex(([r])=>r.task===c.reference?.task&&r.channel===c.reference?.channel&&r.step===c.reference?.step);
        function reset(k,t){
            c.output=k;c.value=t==='boolean'?true:t==='integer'?0:view.active;
            c.op='eq';draw()
        }
        const from=options([['','Результат этого шага'],...refs.map(([,label],i)=>[String(i),label])],c.reference?String(src):'',v=>{
            if(v==='')delete c.reference;else c.reference=refs[+v][0];
            const [k,t]=entries(c.reference?{success:'boolean'}:outputs)[0];reset(k,t)
        });
        const ops=[['eq','='],['ne','≠'],...kind==='integer'?[['lt','<'],['le','≤'],['gt','>'],['ge','≥']]:[]];
        const val=kind==='boolean'?options([['true','Да'],['false','Нет']],String(c.value),v=>c.value=v==='true'):
            kind==='scenario'?options(scenarioList(),c.value,v=>c.value=v):number(c.value,v=>c.value=v,-Number.MAX_SAFE_INTEGER,Number.MAX_SAFE_INTEGER);
        const block=stack(bar(el('h3','','Условие '+(i+1)),actions(
            btn('↑',()=>{step.conditions.splice(i-1,0,...step.conditions.splice(i,1));draw()},'',!i),
            btn('Удалить',()=>{step.conditions.splice(i,1);draw()},'negative'))),
            field('Источник',from),grid(
                field('Выход',options(entries(typed).map(([k])=>[k,fieldLabel(k)]),c.output,k=>reset(k,typed[k]))),
                field('Сравнение',options(ops,c.op,v=>c.op=v)),field('Значение',val),
                field('Перейти к',options(destinations(step),c.next,v=>c.next=v))));
        block.classList.add('au-row');return block
    }
    function inputs(step,index){
        const spec=templates[step.template],val=step.inputs,fields=[];
        for(const [k,f] of entries(spec.inputs)){
            if(['profile','group'].includes(k) || health&&['all_connections','connection_status','subscriptions','routes','channels'].includes(k))continue;
            const label=fieldLabel(k,f),v=val[k],set=x=>val[k]=x;
            let choices,control,wide=false;
            const available=candidates(task.steps.find(row=>row.id===val.probe_step),pool);
            switch(f.type){
                case 'choices':
                    choices=k==='subscriptions'?subs():k==='routes'?entries(groups).map(([id,g])=>[id,routeCaption(id,g.name)]):[['DIRECT','Напрямую'],...channelList()];
                    control=chips(choices,val[k]??=[]);wide=true;break;
                case 'sources':
                    control=chips(sources(profile,pool),val[k]??=[],()=>{
                        for(const target of task.steps.filter(s=>s.template==='profile_rank'&&s.inputs.probe_step===step.id)){
                            const allowed=namesOf(candidates(step,pool)),params=target.inputs;
                            if(!allowed.has(params.fallback))params.fallback='';
                            if(allowed.size&&params.expected>allowed.size)params.expected=allowed.size;
                            params.costs=Object.fromEntries(entries(params.costs).filter(([id])=>allowed.has(id)));
                        }
                        draw()
                    });wide=true;break;
                case 'boolean':control=options([['true',f.options?.true||'Да'],['false',f.options?.false||'Нет']],String(v),x=>set(x==='true'));break;
                case 'option':control=options(entries(f.options),v,x=>{set(x);draw()});break;
                case 'integer':case 'number':
                    if(k==='sampling'&&val.mode==='simple')continue;
                    control=number(v,set,f.min??0,f.max??(k==='retries'?20:4096),f.type==='integer'?1:'any');break;
                case 'url':case 'probe_url':
                    control=editText(v,set,{maxLength:512,placeholder:profile?'Адрес провайдера':'https://www.gstatic.com/generate_204'});wide=true;break;
                case 'route':case 'scenario':case 'subscription':
                    choices=f.type==='route'?routeList():f.type==='scenario'?scenarioList():subs();
                    if(step.template==='subscription_switch'){
                        if(k==='target_subscription')choices=choices.filter(([id])=>id!==val.source_subscription);
                        if(k==='target_route')choices=entries(groups).filter(([id,g])=>id.startsWith('BAL-')&&g.subscription_id&&g.subscription_id===val.target_subscription).map(([id,g])=>[id,routeCaption(id,g.name)]);
                        const empty=k==='target_route'&&!choices.length?(val.target_subscription?'Нет балансировщиков этой подписки':'Сначала выберите резервную подписку'):'Выберите…';
                        control=options([['',empty],...choices],v,x=>{
                            if(k==='source_subscription'&&x===val.target_subscription){val.target_subscription='';val.target_route=''}
                            if(k==='target_subscription'&&x!==v)val.target_route='';
                            set(x);draw()
                        })
                    }else control=options([['','Выберите…'],...choices],v,set);
                    break;
                case 'probe_step':
                    if(profile)continue;
                    choices=task.steps.slice(0,index).flatMap((s,i)=>s.template==='profile_probe'?[[s.id,(i+1)+'. '+labelOf(s.template)]]:[]);
                    control=options([['','Выберите шаг'],...choices],v,x=>{set(x);val.fallback='';val.costs={};draw()});wide=true;break;
                case 'fallback':
                    control=options([['','Без резерва'],...available],v,set);break;
                case 'delays':
                    control=editText(list(v).join(', '),x=>set(asList(x).map(Number)),{placeholder:'Например, 100, 150'});break;
                case 'weights':{
                    const content=stack();
                    for(const [id,name] of available){
                        content.append(element('label','au-pair',el('span','',name),number(v?.[id]??1,x=>{
                            if(x===1||x===null)delete val[k][id];else val[k][id]=x
                        },0.001,10000,'any')))
                    }
                    if(!available.length)content.append(hint('Выберите источники в шаге проверки.'));
                    const details=fold(label+' ('+available.length+')',content,'cost-'+step.id);details.classList.add('au-wide');fields.push(details);continue
                }
                default:control=editText(v,set);
            }
            if(f.type==='choices'||f.type==='sources')fields.push(element('div','au-field au-wide',el('span','',label),control));
            else fields.push(field(label,control,wide))
        }
        return grid(...fields)
    }
    function draw(expand){
        const top=dlg.scrollTop,previous=new Map([...area.querySelectorAll('details')].map(e=>[e.dataset.fold,e.open]));
        tabState();
        const groupHint=hint('Задача выполняется один раз для всех клиентов этого сценария. Общий сценарий не меняется.');
        const showGroup=()=>{groupHint.hidden=profile||health||!personal()};
        const owners=[['','В любом'],...scenarioList().map(([id,name])=>
            view.personal?.[id]?['personal:'+id,'Группа клиентов · '+name]:[id,name])];
        if(personal()&&!view.personal?.[task.owner_scenario]){
            const name=scenarioList().find(([id])=>id===task.owner_scenario)?.[1]||'Сценарий недоступен';
            owners.push(['personal:'+task.owner_scenario,'Нет назначенных клиентов · '+name])
        }
        const ownerValue=personal()?'personal:'+task.owner_scenario:task.owner_scenario||'';
        const pickOwner=value=>{
            task.owner_scenario=value.replace(/^personal:/,'');
            if(value.startsWith('personal:'))task.owner_scope='personal';
            else delete task.owner_scope;
            showGroup()
        };
        showGroup();
        area.replaceChildren(grid(
            field('Название',editText(task.name,v=>task.name=v,{maxLength:128})),
            field('Интервал, с',number(task.interval,v=>task.interval=v,1,profile?86400:31536000)),
            !profile&&!health&&field('Выполнять в сценарии',options(owners,ownerValue,pickOwner)),
            toggle('Включить расписание',task.enabled,v=>task.enabled=v)),
            groupHint,
            hint(health?'Проверяются включённые соединения и прямой маршрут.':'Шаги начинаются с первого. Действует первое совпавшее условие. Если совпадений нет, используется переход «Иначе».'));
        task.steps.forEach((step,i)=>{
            const spec=templates[step.template],content=stack();
            if(!profile&&!health){
                const controls=actions(btn('↑',()=>{task.steps.splice(i-1,0,...task.steps.splice(i,1));draw()},'',!i),
                    btn('↓',()=>{task.steps.splice(i+1,0,...task.steps.splice(i,1));draw()},'',i===task.steps.length-1),
                    btn('Удалить шаг',()=>{
                        task.steps.splice(i,1);
                        for(const s of task.steps)for(const edge of [s,...s.conditions])if(edge.next===step.id)edge.next='';
                        draw()
                    },'negative',task.steps.length===1));
                content.append(bar(field('Шаблон',options(entries(templates).map(([k,t])=>[k,t.name]),step.template,v=>{
                    const next=step.next;
                    Object.assign(step,initStep(v,step.id,task.steps.slice(0,i)),{next});draw()
                })),controls))
            }
            if(spec.help)content.append(hint(spec.help));
            content.append(inputs(step,i));
            if(!health&&(!profile||i===0)){
                step.conditions.forEach((c,j)=>content.append(condition(step,c,j)));
                content.append(bar(btn('Добавить условие',()=>{
                    const [output,kind]=entries(spec.outputs)[0];step.conditions.push({output,op:'eq',value:kind==='boolean'?true:kind==='integer'?0:view.active,next:''});draw()
                }),field('Иначе',options(destinations(step),step.next,v=>step.next=v))))
            }
            const details=fold((i+1)+'. '+spec.name,content,step.id,expand===step.id||(previous.get(step.id)??(i===0||profile)));
            details.classList.add('au-step');area.append(details)
        });
        if(!profile&&!health)area.append(row(btn('Добавить шаг',()=>{
            let i=task.steps.length+1;while(task.steps.some(s=>s.id==='step'+i))i++;
            const s=initStep('check','step'+i);const prior=task.steps.at(-1);
            if(prior&&!prior.next)prior.next=s.id;
            task.steps.push(s);draw(s.id)
        })));
        for(const d of area.querySelectorAll('details'))if(d.dataset.fold.startsWith('cost-')&&previous.has(d.dataset.fold))d.open=previous.get(d.dataset.fold);
        dlg.scrollTop=expand?dlg.scrollHeight:top
    }
    draw()
}

function showGroup(id,g){
    const members=list(g.effective),c=g.conditions;
    const fallback=groups[g.failure]&&routeCaption(g.failure,groups[g.failure].name)||({DIRECT:'Напрямую',REJECT:'Блокировать'})[g.failure];
    const label=namesOf(strategies).get(g.strategy)||g.strategy;
    const tools=actions(btn('Изменить',()=>balancer(id,g)),
        changeButton('Клонировать',()=>balancer('',{...g,name:routeCaption(id,g.name)+' · копия'})),
        !g.default&&changeButton(id==='LOADBALANCE'?'Сбросить':'Удалить',()=>confirmDelete(id==='LOADBALANCE'?'Вернуть общий пул включённых соединений?':'Удалить балансировщик «'+g.name+'»?', 'delete_balancer',id),'negative'));
    const channels=namesOf(channelList());
    const details=stack(hint('Если всё недоступно · '+(fallback||'По умолчанию')),
        hint('Проверка каждые '+c.interval+' с · таймаут '+(c.timeout/1000)+' с'+(c.enabled_only?' · только включённые':'')));
    if(c.include.length)details.append(hint('Имя содержит · '+c.include.join(', ')));
    if(c.exclude.length)details.append(hint('Исключены · '+c.exclude.join(', ')));
    members.forEach((key,i)=>details.append(element('div','au-result',(i+1)+'. '+(channels.get(key)||key))));
    if(!members.length)details.append(hint('Нет подходящих участников. Будет использован резерв.'));
    return box(bar(stack(el('h3','',routeCaption(id,g.name)),hint(label)),tools),fold('Состав группы · '+members.length,details,'group-'+id))
}
const profileRows=()=>{
    const available=data.profiles||{};
    const byName=new Map(list(view.nodes).filter(n=>n.profile).map(n=>[n.name,n]));
    const scenes=new Map(list(view.scenarios).map(s=>[s.id,s]));
    const priority=p=>p.id===view.active?2:p.independent?1:0;
    return list(view.scenarios).flatMap(s=>{
        const item=available[s.id];
        if(!item?.task)return [];
        const group=view.profiles_meta?.[s.id]||{};
        const node=byName.get(s.profile);
        // The task belongs to the applied scenario. Its transport and strategy
        // can belong to a different, original subscription profile.
        const derived=s.builtin||s.custom;
        const source=derived?scenes.get(item.strategy_owner||node?.scenario_id):s;
        const owner=source&&!source.builtin&&!source.custom&&source.profile===s.profile?source:null;
        const subscription=owner?.subscription||node?.subscription||s.subscription;
        const label=owner?.name||owner?.label||node?.label||owner?.id;
        const name=[subscription,label,group.group,derived&&s.name].filter(Boolean).join(' · ');
        return [{...item,id:s.id,name,scene:s,node,meta:group,owner,subscription,label}]
    }).sort((a,b)=>priority(b)-priority(a))
};
function profileContext(p){
    if(!p.scene.builtin&&!p.scene.custom)return null;
    return element('span','au-profile-context','Сценарий · ',
        scenarioLink(p.scene.id,p.scene.name||p.scene.label||p.scene.id))
}
function profileTitle(p,compact=false){
    const {owner,meta,node,subscription,label}=p;
    const title=[subscription,compact&&node&&label?serverName(label):label].filter(Boolean).join(' · ');
    return element('span','',owner?scenarioLink(owner.id,title):title,
        title&&meta.group?' · '+meta.group:meta.group,!compact&&profileContext(p))
}
function cloneProfile(profile){
    const choices=profileRows().filter(p=>p.id!==profile.id);
    if(!choices.length){taskEditor('',profile.task,true);return}
    let target=choices[0].id;
    const {area}=dialog('Клонировать задачу отбора',edit=>edit('clone_profile',{source:profile.id,scenario:target}));
    const note=el('div','au-sub');
    function preview(){
        const dst=choices.find(p=>p.id===target);
        const count=list(dst.meta.tags).length;
        const expected=Math.min(Number(profile.task.steps[1].inputs.expected)||1,count);
        note.replaceChildren(hint('Серверов в новой группе '+count+' · цель отбора '+expected+'.'),
            hint('Источником станет вся выбранная группа. Поправки сохранятся для совпадающих имён серверов. Если резервного сервера в группе нет, будет использован резерв провайдера.'),
            el('div',dst.modified?'warn':'hint',dst.modified?'Текущая пользовательская задача этой группы будет заменена в черновике.':'Изменения затронут только выбранную группу.'))
    }
    preview();
    area.append(element('div','au-sub','Источник · ',profileTitle(profile)),
        field('Куда скопировать',options(choices.map(p=>[p.id,p.name]),target,v=>{target=v;preview()})),note)
}
const manualProfile=p=>!!p.balance_strategy&&p.balance_strategy!=='provider';
function strategyEditor(p){
    let strategy=p.balance_strategy||'provider';
    const {area}=dialog('Стратегия балансировки',edit=>edit('profile_strategy',{scenario:p.id,strategy}));
    const choices=[['provider','Как у провайдера'],...p.can_choose_strategy?strategies:[]];
    const note=el('div','au-sub');
    const explain=()=>note.textContent=strategy==='provider'?
        'Отбор серверов выполняет задача профиля. Её сохранённые настройки и расписание будут восстановлены.':
        'Mihomo будет проверять всю группу провайдера. Задача отбора приостановится, её настройки сохранятся.';
    area.append(element('div','au-sub',profileTitle(p)),field('Стратегия',options(choices,strategy,v=>{strategy=v;explain()})),note);
    explain()
}
window.editProfileStrategy=(snapshot,id)=>{
    setState(snapshot);
    const p=profileRows().find(p=>p.id===id);
    if(!p)throw Error('Профиль недоступен');
    strategyEditor(p)
};
const poolReport=p=>p.id===view.active?view.pool:p.independent?view.pool?.channels?.[p.id]:null;
const poolLabel=p=>p.id===view.active?'Активен':p.independent?'Дополнительный канал':'Профиль неактивен';
const poolStates={idle:'Ожидает проверки',queued:'В очереди',checking:'Идёт проверка',ready:'Проверка завершена',error:'Ошибка проверки',disabled:'Отключено'};
const isRunning=pool=>['queued','checking'].includes(pool?.state);
const checkingPools=new Set();
function poolMonitor(p,pool,mode,showTasks){
    const rank=p.task.steps[1].inputs;
    const running=isRunning(pool)||checkingPools.has(p.id);
    const check=showTasks&&!mode&&changeButton(running?'Идёт проверка…':'Проверить сейчас',async e=>{
        if(checkingPools.has(p.id))return;
        const button=e.currentTarget;
        checkingPools.add(p.id);button.disabled=true;
        try{
            await window.moduleRun('automation','run_task',{key:'profile',scenario:p.id});
            toast('Проверка поставлена в очередь');
            await window.refresh?.(true)
        }catch(e){toast(e.message,true)}
        finally{checkingPools.delete(p.id);button.disabled=false}
    },'primary',running||view.pending||!!view.draft);
    const status=mode?'Выбор серверов · Mihomo':poolStates[pool?.state]||'Ожидает проверки';
    const stats=[
        pool?.checked_at>0&&'Последняя проверка · '+timestamp(pool.checked_at),
        !mode&&pool?.next_at>0&&p.task.enabled&&'Следующая проверка · '+timestamp(pool.next_at),
        !mode&&pool?.state==='ready'&&typeof pool.changed==='boolean'&&(pool.changed?'Состав обновлён':'Состав без изменений')
    ].filter(Boolean);
    const limits=[
        'Максимальная задержка · '+(rank.max_rtt_ms?fmt(rank.max_rtt_ms)+' мс':'без ограничения'),
        'Допустимая доля ошибок · '+pct(rank.tolerance??0)
    ];
    return element('div','stack au-tight au-pool-monitor',
        bar(badge(status,pool?.state==='error'?'negative':pool?.state==='ready'?'positive':'dim'),check),
        stats.length>0&&hint(stats.join(' · ')),!mode&&hint(limits.join(' · ')),
        pool?.error&&el('small','negative',pool.error))
}
const serverName=tag=>tag.replace(/^[\u{1F1E6}-\u{1F1FF}]{2}\s*/u,'')||tag;
function poolTable(p,pool,enabled,mode,candidateTags,selected){
    const rank=p.task.steps[1].inputs;
    const header=['Сервер',...(enabled?['Последний замер']:[]),enabled?'Состав пула':'Участие в отборе'];
    const table=el('table','au-pool-table'),head=table.createTHead().insertRow(),body=table.createTBody();
    for(const text of header)head.append(el('th','',text));
    const slots=new Map(),measurements=new Map();
    for(const tag of list(p.meta.tags)){
        const row=body.insertRow();
        const cell=()=>{const td=row.insertCell();td.dataset.label=header[td.cellIndex];return td};
        const identity=element('span','au-member-name',el('span','',tag));
        slots.set(tag,identity);
        cell().append(element('span','au-member',identity,!mode&&tag===rank.fallback&&el('small','hint','Резерв')));
        measurements.set(tag,{delay:enabled&&cell(),status:cell()})
    }
    function update(report,chosen){
        const servers=new Map(list(report?.servers).map(s=>[s.tag,s]));
        for(const [tag,cells] of measurements){
            const server=servers.get(tag);
            if(cells.delay)cells.delay.replaceChildren(server?.ok===false?badge('Недоступен','negative'):
                Number.isFinite(server?.delay_ms)&&server.delay_ms>=0?fmt(server.delay_ms,1)+' мс':'—');
            const status=mode?'Участник группы':candidateTags.has(tag)?'В отборе':'Вне отбора';
            cells.status.replaceChildren(chosen.has(tag)?badge('В пуле','positive'):el('span','hint',status))
        }
    }
    update(pool,selected);
    const error=el('small','negative');error.hidden=true;
    const node=p.node;
    const hydrate=async()=>{
        if(!node||!window.vpnProfile)return;
        const revision=view.revision;
        const {members}=await window.vpnProfile.profileInfo(view,node.name);
        if(!body.isConnected||view.revision!==revision)return;
        for(const member of list(members)){
            const slot=slots.get(member.tag);
            if(!slot)continue;
            const name=serverName(member.tag);
            const link=member.editable?btn(name,async e=>{
                const b=e.currentTarget;b.disabled=true;
                try{await window.vpnProfile.editMember(()=>view,node,member)}
                catch(e){toast(e.message,true)}finally{b.disabled=false}
            },'au-member-link'):el('span','',name);
            const {icon,source}=window.vpnProfile.memberFlag(member);
            slot.replaceChildren(icon,link);
            if(source)slot.append(source)
        }
    };
    return {element:stack(element('div','table',table),error),hydrate,error,update}
}
function profileGroup(p,profileCount,showTasks,updates){
    const mode=manualProfile(p),label=namesOf(strategies).get(p.balance_strategy);
    const showStrategy=p.can_choose_strategy||p.suspended_strategy&&p.strategy_owner===p.id;
    const probe=p.task.steps[0].inputs,rank=p.task.steps[1].inputs;
    const candidateTags=new Set(candidates(p.task.steps[0],p.meta).map(([k])=>k));
    const enabled=p.id===view.active||p.independent;
    const count=list(p.meta.tags).length;
    let pool=poolReport(p),selected=new Set(list(pool?.selected));
    const summary=[poolLabel(p),...(mode?
        [label,'Mihomo','каждые '+Math.max(10,p.meta.interval)+' с']:
        [p.can_choose_strategy?'Как у провайдера':'',p.meta.strategy,probe.mode==='burst'?'По серии замеров':'По последнему замеру',
        'цель '+rank.expected+' из '+candidateTags.size,p.task.enabled?'каждые '+p.task.interval+' с':'расписание отключено'])];
    const sizeLabel=()=>'В пуле '+(Array.isArray(pool?.selected)?selected.size:'—')+' из '+count;
    const size=enabled&&el('span','positive',sizeLabel());
    const title=element('h3','au-profile-title',p.node&&window.vpnProfile?.flagIcon(p.node),profileTitle(p,true),size,profileContext(p));
    const details=stack(enabled&&poolMonitor(p,pool,mode,showTasks));
    const disclosure=fold('Состав группы · '+count,details,'profile-'+p.id);
    let members,loaded=false;
    if(enabled&&updates){
        let key=JSON.stringify(pool);
        updates.push(()=>{
            const next=poolReport(p),stamp=JSON.stringify(next);
            if(stamp===key)return;
            key=stamp;pool=next;selected=new Set(list(pool?.selected));
            size.textContent=sizeLabel();
            details.firstElementChild.replaceWith(poolMonitor(p,pool,mode,showTasks));
            members?.update(pool,selected)
        })
    }
    disclosure.ontoggle=()=>{
        if(!disclosure.open||!disclosure.isConnected||loaded)return;
        if(!members){members=poolTable(p,pool,enabled,mode,candidateTags,selected);details.append(members.element)}
        loaded=true;members.error.hidden=true;
        members.hydrate().catch(e=>{loaded=false;members.error.hidden=false;members.error.textContent=e.message})
    };
    return box(bar(stack(title,hint(summary.filter(Boolean).join(' · '))),
          actions(showTasks&&btn('Настроить задачу',()=>window.editProfileTask(view,p.id),'',mode),
              btn('Стратегия',()=>strategyEditor(p),'',!showStrategy),
              showTasks&&changeButton('Клонировать',()=>cloneProfile(p),'',mode||profileCount<2))),
          mode&&hint('Задача отбора приостановлена. Серверы выбирает Mihomo.'),
          p.suspended_strategy&&hint('В группе меньше двух серверов. Выбранная стратегия временно не используется.'),
          p.issue&&el('div','warn',p.issue),disclosure)
}
function balancerPage({showTasks=true,updates}={}){
    const add=changeButton('Добавить балансировщик',()=>balancer(),'primary');
    const out=[showTasks?bar(el('h2','','Балансировщики'),add):actions(add)];
    const profiles=profileRows();
    if(profiles.length)out.push(el('h3','','Балансировщики подписок'),...profiles.map(p=>profileGroup(p,profiles.length,showTasks,updates)));
    if(groups.LOADBALANCE)out.push(showGroup('LOADBALANCE',groups.LOADBALANCE));
    for(const [k,g] of entries(groups))if(k!=='LOADBALANCE')out.push(showGroup(k,g));
    return out
}
function templatePage(){
    const content=element('div','stack au-template');
    for(const [id,t] of entries(templates)){
        const inputs=entries(t.inputs).filter(([k])=>!['profile','group'].includes(k));
        const fields=stack(...inputs.map(([k,f])=>{
            const bounds=f.min!==undefined?' · от '+f.min+(f.max!==undefined?' до '+f.max:''):'';
            const def=f.default!=null&&typeof f.default!=='object'&&f.default!==''?' · '+(f.options?.[f.default]??(typeof f.default==='boolean'?(f.default?'Да':'Нет'):f.default)):'';
            return hint(fieldLabel(k,f)+bounds+def)
        }));
        const outputs=stack(...entries(t.outputs).map(([k,kind])=>bar(fieldLabel(k),hint(({boolean:'Да / нет',integer:'Число',scenario:'Сценарий'})[kind]||kind))));
        const body=stack(t.help&&hint(t.help),
            inputs.length>0&&fold('Входные параметры · '+inputs.length,fields,'in-'+id),
            fold('Выходные переменные · '+entries(t.outputs).length,outputs,'out-'+id),
            actions(btn('Создать задачу',()=>taskEditor('',newTask(id)))))
        content.append(fold(t.name,body,'template-'+id))
    }
    return [bar(el('h2','','Шаблоны шагов'),hint('Всего '+entries(templates).length)),content]
}
const showValue=v=>typeof v==='boolean'?(v?'Да':'Нет'):Array.isArray(v)?v.join(', '):txt(v);
function traceView(id,report){
    const trace=list(report?.trace),steps=stack(),published=stack();
    if(report?.error)steps.append(el('div','negative',report.error));
    for(const r of trace){
        const output=r.output||{};
        const block=stack(bar(el('h3','',labelOf(r.template)),hint(r.next?'Следующий шаг · '+r.next:'Завершение')));
        if(r.error)block.append(el('div','negative',r.error));
        for(const [key,value] of entries(output)){
            if(key==='results'){
                const rows=stack();
                for(const [name,reading] of entries(value))rows.append(bar(el('span','',routeCaption(name)),el('span',reading.success?'positive':'negative',reading.success?(reading.time_ms+' мс'):'Нет ответа')));
                published.append(el('strong','',r.step+' · '+labelOf(r.template)),rows);
            }else if(value!=null){
                const scene=key==='scenario'&&list(view.scenarios).find(s=>s.id===value);
                const detail=hint(routeCaption(value,showValue(value)));
                if(scene)detail.replaceChildren(scenarioLink(scene.id,scene.name||scene.label||scene.id));
                block.append(bar(fieldLabel(key),detail))
            }
        }
        block.classList.add('au-result');steps.append(block)
    }
    return [steps.children.length>0&&fold('Последнее выполнение',steps,'trace-'+id),
        published.children.length>0&&fold('Опубликованные переменные',published,'vars-'+id)]
}
function taskRow(id,task,owner=null){
    const profile=id==='profile',health=id==='vpn-health',report=live.latest?.[id],pool=(owner?poolReport(owner):view.pool)||{};
    const running=profile?['checking','queued'].includes(pool.state):live.running===id||list(live.queued).includes(id);
    const group=!owner&&task.owner_scenario&&view.personal?.[task.owner_scenario];
    const inactive=owner?owner.id!==view.active&&!owner.independent:
        !group&&(task.owner_scope==='personal'||!!task.owner_scenario&&task.owner_scenario!==view.active);
    const status=running?'Выполняется':inactive?(profile?'Профиль неактивен':'Другой сценарий'):task.enabled?'Включено':'Выключено';
    const when=profile?pool.checked_at:report?.checked_at,next=profile?pool.next_at:live.due?.[id];
    const src=profile?element('h3','',(task.name==='Отбор серверов профиля'?'Отбор серверов':task.name)+' · ',
        owner?profileTitle(owner):meta.group||'Текущий профиль'):el('h3','',task.name);
    const control=actions(
        changeButton(task.enabled?'Отключить':'Включить',()=>submit('save_task',{key:id,scenario:owner?.id,task:{...task,enabled:!task.enabled}})),
        btn('Редактировать',()=>taskEditor(id,task,false,owner)),
        changeButton('Клонировать',()=>owner?cloneProfile(owner):taskEditor('',task,true)),
        changeButton(running?'Выполняется…':'Запустить',async e=>{
            const elem=e.currentTarget;elem.disabled=true;
            try{await window.moduleRun('automation','run_task',{key:id,scenario:owner?.id});toast('Проверка поставлена в очередь')}
            catch(err){toast(err.message,true)}finally{elem.disabled=false}
        },'',running||inactive||view.pending||!!view.draft),
        !health&&(!profile||owner?.modified)&&changeButton(profile?'Сбросить':'Удалить',()=>confirmDelete(profile?'Восстановить настройки отбора провайдера?':'Удалить задачу «'+task.name+'»?', 'delete_task',id,owner?.id),'negative'));
    const times=[status,owner?.independent?'Дополнительный канал':'',profile&&pool.state==='error'?'Ошибка проверки':'',inactive&&profile?(task.enabled?'Ожидает активации':'Выключено'):'','каждые '+task.interval+' с',when?'Последнее выполнение '+timestamp(when):'',task.enabled&&next?'Следующее '+timestamp(next):''].filter(Boolean).join(' · ');
    const details=profile?[owner?.issue&&el('div','warn',owner.issue),!inactive&&hint('В пуле · '+(list(pool.selected).join(', ')||'—'))]:traceView(id,report);
    const scene=list(view.scenarios).find(s=>s.id===task.owner_scenario);
    const scope=(group||task.owner_scope==='personal')&&element('div','au-sub au-personal',
        el('span','',group?'Один запуск на группу':'Нет назначенных клиентов'),' · ',
        scene?scenarioLink(scene.id,group?.name||scene.name||scene.label||scene.id):el('span','',group?.name||'Сценарий недоступен'));
    if(scope&&scene&&!scene.builtin)scope.lastChild.translate=false;
    return box(bar(stack(src,hint(times),scope||false),control),...details)
}

function failover(){
    const scenarios=scenarioList(),routes=routeList().filter(([key])=>key!=='DIRECT'&&!key.startsWith('CHANNEL-profile-'));
    const o={name:'Автопереключение',enabled:true,primary:view.active,reserve:scenarios.find(([k])=>k!==view.active)?.[0]||'',
        from:'LOADBALANCE',to:routes.find(([k])=>k!=='LOADBALANCE')?.[0]||'LOADBALANCE',
        address:'https://www.gstatic.com/generate_204',control:'https://cp.cloudflare.com/generate_204',interval:120,timeout:5,retries:1};
    const {area}=dialog('Новое автопереключение',async edit=>{
        if(!o.primary||!o.reserve||o.primary===o.reserve)throw Error('Выберите два разных сценария.');
        const condition=(output,value,next)=>({output,op:'eq',value,next});
        function test(id,address,route,expected,next){
            const s=initStep('check',id);
            Object.assign(s.inputs,{address,retries:o.retries,timeout_seconds:o.timeout});
            if(route==='DIRECT'||route.startsWith('CHANNEL-'))s.inputs.channels=[route.replace(/^CHANNEL-/,'')];
            else s.inputs.routes=[route];
            s.conditions=[condition('success',expected,next)];return s
        }
        const move=(id,source_scenario,scenario,route)=>({id,template:'failover_transition',inputs:{scenario,source_scenario,route},conditions:[],next:''});
        const task={name:o.name,interval:o.interval,enabled:o.enabled,steps:[
            {...initStep('active_scenario','active'),conditions:[condition('scenario',o.primary,'failover'),condition('scenario',o.reserve,'recovery')]},
            test('failover',o.address,'DIRECT',false,'control'),test('control',o.control,'DIRECT',true,'reserve-health'),
            test('reserve-health',o.address,o.to,true,'reserve-scenario'),move('reserve-scenario',o.primary,o.reserve,o.to),
            test('recovery',o.address,'DIRECT',true,'primary-health'),test('primary-health',o.address,o.from,true,'primary-scenario'),
            move('primary-scenario',o.reserve,o.primary,o.from)
        ]};
        await edit('save_task',{key:'',task})
    });
    area.append(hint('Если адрес недоступен напрямую, проверим контрольный адрес и резервный маршрут. После восстановления прямого доступа проверим основной маршрут перед возвратом.'),
        grid(field('Название',editText(o.name,v=>o.name=v)),toggle('Включить расписание',o.enabled,v=>o.enabled=v)),
        grid(field('Основной сценарий',options(scenarios,o.primary,v=>o.primary=v)),field('Основной маршрут',options(routes,o.from,v=>o.from=v))),
        grid(field('Резервный сценарий',options(scenarios,o.reserve,v=>o.reserve=v)),field('Резервный маршрут',options(routes,o.to,v=>o.to=v))),
        field('Адрес для проверки',editText(o.address,v=>o.address=v)),field('Контрольный адрес',editText(o.control,v=>o.control=v)),
        grid(field('Интервал, с',number(o.interval,v=>o.interval=v,1,86400)),field('Таймаут, с',number(o.timeout,v=>o.timeout=v,1,32)),field('Повторов',number(o.retries,v=>o.retries=v,0,20))))
}

function schedulerPage(){
    return [bar(el('h2','','Расписание'),actions(changeButton('Автопереключение',failover),changeButton('Создать задачу',()=>taskEditor(),'primary'))),
        tasks['vpn-health']&&taskRow('vpn-health',tasks['vpn-health']),
        ...profileRows().filter(p=>!manualProfile(p)).map(p=>taskRow('profile',p.task,p)),
        ...entries(tasks).filter(([k])=>k!=='vpn-health').map(([k,t])=>taskRow(k,t))].filter(Boolean)
}
function setState(state){
    view=state;data=view.automation||{};templates=data.templates||{};groups=data.balancers||{};tasks=data.tasks||{};
    live=data.runtime||{};meta=view.pool_meta||{};
}
window.wizardFailover=state=>{setState(state);failover()};
window.editProfileTask=(snapshot,id)=>{
    setState(snapshot);
    const owner=profileRows().find(p=>p.id===id);
    if(!owner)throw new Error('В профиле нет задачи отбора серверов');
    taskEditor('profile',owner.task,false,owner)
};
const wizardFolds=new Set();
window.renderWizardBalancers=(state,host)=>{
    setState(state);
    const key=JSON.stringify([view.active,view.revision,view.pending,groups,data.profiles,view.profiles_meta]);
    const previous=host._wizardBalancers;
    if(previous?.key===key){
        for(const update of previous.updates)update();
        return
    }
    if(previous&&host.contains(document.activeElement))return;
    const updates=[];
    host.classList.add('stack','au-wizard-balancers');
    host.replaceChildren(...balancerPage({showTasks:false,updates}));
    host._wizardBalancers={key,updates};
    for(const d of host.querySelectorAll('details[data-fold]')){
        const id=d.dataset.fold;
        d.open=wizardFolds.has(id);
        d.addEventListener('toggle',()=>d.open?wizardFolds.add(id):wizardFolds.delete(id))
    }
};
window.renderAutomation=(state,page)=>{
    if(!['balancers','scheduler','templates'].includes(page))return;
    setState(state);
    const id=page==='balancers'?'balancers-extra':page,host=$(id);
    if(!host)return;
    const key=page==='templates'?templates:[view.active,view.revision,view.draft!=null,view.pending,groups,tasks,data.profiles,view.profiles_meta,view.pool,page==='scheduler'&&live,page==='scheduler'&&view.personal];
    if(!stamp(id,key))return;
    const open=new Set([...host.querySelectorAll('details[open]')].map(e=>e.dataset.fold));
    host.classList.add('stack');
    host.replaceChildren(...(page==='scheduler'?schedulerPage():page==='templates'?templatePage():balancerPage()));
    for(const d of host.querySelectorAll('details'))if(open.has(d.dataset.fold))d.open=true
}
})();
