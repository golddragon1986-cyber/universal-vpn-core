(()=>{
'use strict';
const ui=(title,...nodes)=>{const a=el('div','box stack');a.append(el('h2','',title),...nodes);return a};
const note=t=>el('p','hint',t===''?undefined:t);
const row=(...nodes)=>{const a=el('div','flex wrap');a.append(...nodes);return a};
const link=(title,tab)=>{const a=el('a','button',title);a.dataset.page=tab;a.href='?tab='+tab;return a};
const field=(label,control)=>{const a=el('label','form-field');a.append(el('span','',label),control);return a};
const input=(value='',type='text')=>{const a=el('input');a.type=type;a.value=value;return a};
function select(items,value){const a=el('select');for(const [v,label] of items)a.add(new Option(routeOptionText(v,label),v));if(value!=null)a.value=value;return a}
function act(title,fn,disabled=false){
 const b=button(title,async()=>{b.disabled=true;const label=b.textContent;b.textContent='Выполняется…';
 try{await fn()}catch(err){toast(err.message,true)}finally{b.disabled=false;b.textContent=label}},disabled);return b
}
const run=(action,args)=>moduleRun('system',action,args);
const mutate=(...args)=>writeControl(act(...args));
async function save(module,action,args,version){
 const result=await moduleEdit(module,action,args,version);
 toast(result.message||'Изменения в черновике')
}
function library(v){
 if(!stamp('scenarios-extra',[v.revision,v.active,v.pending]))return;
 const host=$('scenarios-extra');
 const entries=list(v.scenarios);
 function nameDialog(action,item){
  const version={id:v.active,revision:v.revision};
  const d=el('dialog'),f=el('form','dialog-card stack'),n=input(action==='clone'?label(item)+' · копия':action==='rename'?label(item):'');
  const error=el('p','negative');n.required=true;n.maxLength=100;
  const submit=el('button','primary','Сохранить в черновик');
  f.append(el('h2','',({clone:'Клонировать сценарий',rename:'Переименовать сценарий',create:'Новый сценарий'})[action]),field('Название',n),note(action==='create'?'Локальные адреса остаются доступны. После выбора настройте правила и DNS.':'Сценарий использует транспорт исходного профиля.'),error,row(submit,button('Отмена',()=>d.close())));
  f.onsubmit=async e=>{e.preventDefault();submit.disabled=true;
    try{await save('library',action,{key:item.id,name:n.value},version);d.close()}catch(err){error.textContent=err.message}finally{submit.disabled=false}};
  d.append(f);document.body.append(d);d.onclose=()=>d.remove();d.showModal();n.select()
 }
 function fileDialog(importing){
  const version={id:v.active,revision:v.revision},limit=2*1024*1024;
  const d=el('dialog'),f=el('form','dialog-card stack'),error=el('p','negative');
  d.id='scenario-file-dialog';d.setAttribute('aria-labelledby','scenario-file-title');
  const title=el('h2','',importing?'Импорт сценария':'Экспорт сценария');
  title.id='scenario-file-title';error.setAttribute('role','alert');
  const options=items=>items.map(r=>[r.id,[r.subscription,label(r)].filter(Boolean).join(' · ')]);
  const local=entries.filter(item=>!item.kind&&!item.custom&&!item.builtin);
  const target=select(options(entries),v.planned||v.active);
  const transport=select([['','Выберите исходный профиль'],...options(local)]);
  const binding=field('Профиль на этом устройстве',transport);binding.hidden=true;
  const file=input('','file'),name=input(),summary=note('');
  file.accept='.json,application/json';file.required=true;name.required=true;name.maxLength=100;
  name.autocomplete='off';name.disabled=true;
  const submit=el('button','primary',importing?'Сохранить в черновик':'Скачать JSON');
  submit.disabled=importing||!target.value;
  let documentData=null,sequence=0;
  const check=()=>{if(stale(version))throw Error('Список сценариев изменился. Обновите страницу.')};
  file.onchange=async()=>{
    const attempt=++sequence,chosen=file.files[0];
    documentData=null;name.value=summary.textContent=error.textContent='';
    name.disabled=submit.disabled=binding.hidden=true;transport.required=false;
    if(!chosen)return;
    try{
      if(chosen.size>limit)throw Error('Файл должен быть не больше 2 МиБ');
      const doc=JSON.parse((await chosen.text()).replace(/^\uFEFF/,''));
      if(attempt!==sequence||!d.open)return;
      check();
      if(!doc||typeof doc.id!=='string'||typeof doc.revision!=='string'||!Array.isArray(doc.rules)||
         !(doc.profile?.base||doc.references&&Array.isArray(doc.dns_groups)))throw Error('Выберите JSON-файл сценария UvpnC');
      const original=String(doc.profile?.name||doc.name||chosen.name.replace(/\.json$/i,'')).trim().slice(0,90);
      let candidate=original,i=2;
      while(entries.some(r=>r.name===candidate))candidate=original+' ('+(i++)+')';
      name.value=candidate;name.disabled=false;
      if(!doc.profile){
        const source=entries.find(r=>r.id===doc.id);
        transport.value=local.find(r=>r.id===(source?.source||doc.id))?.id||'';
        binding.hidden=false;transport.required=true;
      }
      summary.replaceChildren(el('span','','Правил'),' · '+doc.rules.length);
      documentData=doc;submit.disabled=false;
    }catch(e){if(attempt===sequence)error.textContent=e instanceof SyntaxError?'Ошибка синтаксиса JSON. Проверьте кавычки, запятые и скобки.':e.message}
  };
  f.append(title,...(importing?[field('Файл сценария JSON',file),field('Название',name),binding,summary]:[field('Сценарий',target)]),
   note(importing?'Появится новый сценарий в черновике. Текущий маршрут и сценарий сохранятся.':'Файл содержит правила и настройки DNS. VPN-соединения, ключи и файлы GeoDAT не включаются.'),
   error,row(button('Отмена',()=>d.close()),submit));
  f.onsubmit=async event=>{
    event.preventDefault();if(d.inert)return;
    d.inert=true;error.textContent='';
    try{
      check();
      if(importing){
        if(!documentData)throw Error('Выберите JSON-файл сценария UvpnC');
        await save('library','import_file',{name:name.value.trim(),key:transport.value,document:documentData},version)
      }else{
        const {document:doc}=await moduleRun('scenario','export_file',{key:target.value},version);
        check();if(!d.open)return;
        const blob=text=>new Blob([text],{type:'application/json'});
        let data=blob(JSON.stringify(doc,null,2));
        if(data.size>limit)data=blob(JSON.stringify(doc));
        if(data.size>limit)throw Error('Файл должен быть не больше 2 МиБ');
        const anchor=el('a'),url=URL.createObjectURL(data);
        anchor.href=url;anchor.download='uvpnc-scenario-'+target.value+'.json';
        anchor.click();setTimeout(()=>URL.revokeObjectURL(url),2000)
      }
      d.close()
    }catch(e){error.textContent=e.message}
    finally{d.inert=false}
  };
  d.append(f);document.body.append(d);d.onclose=()=>d.remove();d.showModal()
 }
 const actions=row(writeButton('Новый сценарий',()=>nameDialog('create',current())),
   writeButton('Импорт сценария',()=>fileDialog(true)),writeButton('Экспорт сценария',()=>fileDialog(false)),
   link('Автопереключение','scheduler'));
 host.replaceChildren(actions);
 const nodes=$('scenarios-list').children;
 if(!entries.some(item=>item.kind==='blocked'))actions.append(mutate(v.network?.blocked_ready?'Обновить GeoDAT':'Загрузить GeoDAT',()=>save('geo','preset',{key:'blocked'})));
 [...nodes].forEach((a,i)=>{
   const item=entries[i];if(!item)return;
   const choice=a.lastElementChild;
   choice.classList.add('scenario-choice');
   const box=el('div','scenario-tools');
   if(item.builtin||item.custom)a.querySelector('small')?.replaceChildren(item.builtin?'Встроенный сценарий':'Пользовательский сценарий');
   if(['whitelist','outside-ru'].includes(item.kind)&&item.builtin)box.append(mutate('Обновить GeoDAT',()=>save('geo','preset',{key:item.kind})));
   if(item.kind==='blocked')box.append(mutate(v.network?.blocked_ready?'Обновить GeoDAT':'Загрузить GeoDAT',()=>save('geo','preset',{key:'blocked'})));
   if(item.custom)box.append(writeButton('Переименовать',()=>nameDialog('rename',item)),mutate('Удалить',async()=>{if(confirm('Удалить сценарий «'+label(item)+'»?'))await save('library','delete',{key:item.id})},item.id===v.active));
   const controls=row(box,choice,button('Изменить',()=>openSettings(item)),writeButton('Клонировать',()=>nameDialog('clone',item)));
   controls.classList.add('scenario-actions');
   a.append(controls)
 })
}
// Shared by the GeoDAT page and the scenario editor. The server resolves
// the chosen pair to a public MRS. Never trust a URL in a search result.
window.metaCubePicker=route=>{
 const root=el('div','stack'),q=input('','search'),results=select([]),key=input(),status=el('small','hint');
 const storage=select([['disk','На носителе'],['ram','Только в ОЗУ']]),hint=note('');
 try{if(localStorage.getItem('uvpnc.indexStorage')==='ram')storage.value='ram'}catch{}
 function describe(){
  hint.textContent=storage.value==='ram'
   ?'Индекс загружается на RAM-диск и удаляется после 5 минут без поиска. На носитель записываются только добавленные наборы.'
   :'Индекс сохраняется на носителе и обновляется раз в неделю при поиске.';
 }
 storage.onchange=()=>{
  reset();describe();
  try{localStorage.setItem('uvpnc.indexStorage',storage.value)}catch{}
 };
 describe();
 q.placeholder='Например, google или www.youtube.com';q.maxLength=253;key.maxLength=64;
 status.setAttribute('role','status');
 const selected=el('div','stack');
 selected.append(field('Категория MetaCubeX',results),field('Название набора',key));
 let matches=[],seq=0;
 function choose(){
  const item=matches[results.selectedIndex];
  selected.hidden=!item;
  key.value=item?('meta-'+item.kind+'-'+item.name.replace(/!/g,'not-').replace(/[^A-Za-z0-9_-]+/g,'-')).slice(0,64):'';
 }
 function reset(){seq++;matches=[];results.replaceChildren();choose();status.textContent='';status.className='hint'}
 async function search(refresh){
  reset();
  if(!q.value.trim()){status.textContent='Введите название категории или домен';return}
  const id=seq;
  status.textContent=refresh?'Обновление индекса…':'Поиск по индексу…';
  try{
   const r=await moduleRun('geo','index_search',{query:q.value.trim(),download_route:route.value,refresh,index_storage:storage.value});
   if(id!==seq)return;
   matches=list(r.results);
   results.replaceChildren(...matches.map((v,i)=>new Option((v.kind==='geoip'?'GeoIP':'GeoSite')+' · '+v.name+' · '+fmt(v.count)+' · '+v.match,i)));
   choose();
   status.textContent=(r.stale?'Не удалось обновить индекс. Используется сохранённая копия. ':'')+
    (matches.length?'Найдено категорий · '+matches.length:'Совпадений нет');
  }catch(e){if(id===seq){status.textContent=e.message;status.className='negative'}}
 }
 q.oninput=reset;results.onchange=choose;
 q.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();search(false)}};
 root.append(field('Хранение индекса',storage),hint,field('Категория или домен',q),row(button('Найти в MetaCubeX',()=>search(false)),button('Обновить индекс и найти',()=>search(true))),status,selected);
 reset();
 return {root,selected,args(){
  const item=matches[results.selectedIndex];
  if(!item)throw Error('Выберите категорию MetaCubeX');
  if(!key.value.trim())throw Error('Укажите название набора');
  return {meta:{kind:item.kind,name:item.name},index_storage:storage.value,download_route:route.value,key:key.value.trim(),target:''}
 }};
};
function geo(v){
 const host=$('geodata');
 if(!stamp('geodata',[v.revision,v.active,v.planned,v.pending,v.geodata,v.geo_rule_links]))return;
 const query=(action,args)=>moduleRun('geo',action,args);
 const kinds=[['domain','Домены'],['ipcidr','IP и подсети']];
 const targets=[['','Без отдельного правила'],['SELECTOR','Основной маршрут'],['DIRECT','Напрямую'],['TRANSIT','Через роутер'],['REJECT','Блокировать']];
 const typeLabel=t=>kinds.find(x=>x[0]===t)?.[1]||({classical:'Смешанные правила'}[t]||t);
 const split=t=>t.trim().split(/\r?\n/).map(x=>x.trim()).filter(Boolean);
 function details(title,...nodes){
  const block=el('details','box'),content=el('div','stack');
  content.append(...nodes);block.append(el('summary','',title),content);return block
 }
 const title=note('Загрузка каталога…'),grid=el('div'),find=input('','search');
 grid.id='geo-items';find.placeholder='Набор, категория, источник или файл';
 find.style.flex='1 1 270px';find.setAttribute('aria-label','Фильтр источников и наборов');
 const scope=select([['','Все наборы'],['live','В ядре'],['registered','Источники'],['editable','Пользовательские'],...kinds,['classical','Смешанные правила']]);
 scope.setAttribute('aria-label','Вид набора');
 let data=list(v.geodata),seq=0;
 const sourceGrid=el('div'),groups=new Map([['blocked','Заблокированные ресурсы'],['outside-ru','Всё кроме России'],['whitelist','Белые списки']]);
 sourceGrid.id='geo-builtins';
 function listSources(rows){
  table(sourceGrid.id,['Источник','Сценарий','Тип','Состояние','Действие'],list(rows).map(r=>{
   const saved=data.find(x=>r.key===x.key&&x.preset);
   const name=el(r.url?'a':'span',r.url?'link':'',r.key);
   if(r.url){name.href=r.url;name.target='_blank';name.rel='noopener noreferrer'}
   const format=r.category==='*'?'MRS':'GeoDAT';
   const action=act(saved?'Обновить':'Скачать',()=>save('geo','builtin',{key:r.key}));
   const group=groups.get(r.scenario),preset=list(v.scenarios).find(s=>s.builtin&&s.kind===r.scenario);
   const scenario=group&&preset&&window.editorLinks?window.editorLinks.scenario(preset.id,group):group;
   return [name,scenario,typeLabel(r.kind)+' · '+format,saved?.available?size(saved.bytes):'Не загружен',action]
  }))
 }
 const attached=()=>host.contains(grid);
 function inspect(name,action,params,initial=''){
  const dialog=el('dialog'),body=el('div','dialog-card stack'),q=input(initial,'search'),limit=select([25,100,200].map(n=>[n,'По '+n]),100);
  dialog.dataset.browser='';
  const state=note(''),results=el('div'),nav=row();
  q.placeholder='Домен, IP, подсеть или фрагмент записи';
  dialog.style.setProperty('--dialog-width','780px');results.style.overflowWrap='anywhere';
  let request=0;
  async function load(offset=0){
   const id=++request;
   state.textContent='Читаю набор…';results.replaceChildren();nav.replaceChildren();
   try{
    const p=await query(action,{...params,query:q.value.trim(),limit:+limit.value,offset});
    if(id!==request||!dialog.open)return;
    const end=p.offset+p.rows.length;
    state.textContent='Найдено '+p.count+' из '+p.total+(p.count?' · '+(p.offset+1)+'–'+end:'');
    const values=el('ol');values.start=p.offset+1;
    values.append(...p.rows.map(x=>el('li','',x)));
    results.replaceChildren(p.count?values:empty('Совпадений нет'));dialog.scrollTop=0;
    nav.replaceChildren(button('В начало',()=>load(0),!p.offset),button('Назад',()=>load(Math.max(0,p.offset-p.limit)),!p.offset),
     note('Страница '+(Math.floor(p.offset/p.limit)+1)+' из '+Math.max(1,Math.ceil(p.count/p.limit))),
     button('Далее',()=>load(end),end>=p.count))
   }catch(e){if(id===request)state.textContent=e.message}
  }
  limit.onchange=()=>load();q.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();load()}};
  body.append(row(el('h2','',name),button('Закрыть',()=>dialog.close())),q,row(button('Найти',()=>load()),limit,state),results,nav);
  dialog.append(body);document.body.append(dialog);dialog.onclose=()=>{request++;dialog.remove()};dialog.showModal();load()
 }
 const source=select([['','Новый источник']]),key=input(),kind=select(kinds),format=select([['dat','GeoDAT'],['mrs','MRS'],['inline','Список вручную']]);
 const url=input('','url'),mirrors=el('textarea'),file=input('','file'),manual=el('textarea'),category=input(),target=select(targets);
 key.placeholder='Латиница, цифры, дефис и подчёркивание';key.maxLength=64;
 url.placeholder='https://…';mirrors.rows=2;manual.rows=6;file.accept='.dat,.mrs';
 const tags=el('datalist');tags.id='geo-tags';category.setAttribute('list',tags.id);
 const remote=el('div','stack'),cat=el('div','stack'),textArea=field('По одной записи в строке',manual),upload=field('Или локальный файл до 8 МиБ',file);
 remote.append(field('HTTPS-адрес файла',url),field('Зеркала, по одному адресу в строке',mirrors));
 async function args(){
  const item={key:key.value.trim(),kind:kind.value,target:target.value,category:format.value==='mrs'?'*':category.value.trim()};
  if(source.value)return {...item,source:source.value};
  if(format.value==='inline')return {...item,category:'',text:manual.value};
  if(file.files.length){
   const f=file.files[0];if(f.size>8388608)throw Error('Файл превышает 8 МиБ');
   const encoded=await new Promise((ok,fail)=>{const r=new FileReader();r.onload=()=>ok(String(r.result).split(',')[1]);r.onerror=()=>fail(Error('Не удалось прочитать файл'));r.readAsDataURL(f)});
   return {...item,upload:encoded}
  }
  return {...item,url:url.value.trim(),mirrors:split(mirrors.value)}
 }
 const fetchTags=act('Загрузить категории',async()=>{
  const r=await query('categories',await args());
  tags.replaceChildren(...r.categories.map(x=>new Option(x,x)));
  catStatus.textContent='Категорий · '+r.categories.length+'  /  '+size(r.bytes);category.focus();try{category.showPicker?.()}catch{}
 });
 const catStatus=note('');cat.append(field('Категория GeoDAT',category),tags,row(fetchTags,catStatus));
 const register=act('Сохранить источник',async()=>save('geo','register',{...await args(),category:format.value==='mrs'?'*':''}));
 const preview=act('Предпросмотр',async()=>inspect(category.value||key.value||'Содержимое','preview',await args()));
 const add=act('Добавить набор в черновик',async()=>save('geo','add',await args()));
 function mode(){
  const src=data.find(r=>r.key===source.value),saved=!!src;
  if(saved){format.value=src.category==='*'?'mrs':'dat';kind.value=src.kind}
  const inline=format.value==='inline';
  format.disabled=kind.disabled=saved;remote.hidden=register.hidden=saved||inline||!!file.files.length;
  upload.hidden=saved||inline;textArea.hidden=!inline;cat.hidden=format.value!=='dat';preview.hidden=inline;
  category.value='';tags.replaceChildren();catStatus.textContent=''
 }
 source.onchange=format.onchange=file.onchange=kind.onchange=url.onchange=mode;mode();
 const create=details('Добавить источник или набор',field('Источник',source),field('Название',key),row(field('Тип',kind),field('Формат',format)),remote,upload,textArea,cat,
  note('Сохранённый источник можно использовать для нескольких категорий. Из GeoDAT на диск попадает только выбранный набор.'),field('Маршрут для набора',target),row(register,preview,add));
 function choose(item){
  source.value=item.key;mode();create.open=true;create.scrollIntoView({block:'start'});key.focus()
 }
 function actions(item){
  const params={key:item.key},buttons=row();
  if(item.registered)buttons.append(writeButton('Выбрать',()=>choose(item)));
  else if(item.available)buttons.append(button('Открыть',()=>inspect(item.key,'browse',params)));
  if(!item.editable)return buttons;
  if(!item.registered&&!item.local)buttons.prepend(mutate('Обновить',()=>save('geo','refresh',params,{id:v.active,revision:v.revision})));
  buttons.append(button('Настроить',()=>{
   const d=window.conditionUI.modal('Настройки GeoDAT'),menu=d.content;
   d.dialog.classList.add('geo-settings');
   const version={id:v.active,revision:v.revision};
   const title=el('strong','',item.key);title.translate=false;menu.append(title);
   let busy=false;
   function command(label,action,values,question){
     return writeButton(label,d.guard(async()=>{
       if(busy||question&&!confirm(question))return;
       busy=true;d.dialog.inert=true;
       try{await save('geo',action,{...params,...values?.()},version);d.close()}
       finally{d.dialog.inert=false;busy=false}
     }));
   }
   if(!item.registered){
     const route=select(targets,item.target);
     menu.append(field('Маршрут',route),row(command('Сохранить маршрут','target',()=>({target:route.value}))));
   }
   if(!item.local){
     const mirrors=el('textarea');mirrors.rows=3;mirrors.placeholder='https://…';
     menu.append(field('Заменить зеркала · сейчас '+(item.mirrors||0),mirrors),
       row(command('Сохранить зеркала','mirrors',()=>({mirrors:split(mirrors.value)}),item.mirrors?'Заменить все зеркала этого источника?':'')));
   }
   const remove=command('Удалить','delete',null,'Убрать «'+item.key+'» из черновика?');
   remove.className='negative';d.buttons.append(remove);
   d.buttons.append(button('Закрыть',()=>d.close()));
   d.open();
  }));
  return buttons
 }
 function filtered(){
  const q=find.value.trim().toLowerCase(),f=scope.value;
  return data.filter(r=>(!f||r.kind===f||r[f]===true)&&[r.key,r.category,r.origin,r.file].join(' ').toLowerCase().includes(q))
 }
 function binding(key,label){
   const ref=note(label),match=/^Правило №(\d+)$/.exec(label);
   // GeoDAT numbers refer to the applied root table. Do not resolve these
   // against a reordered draft or another provider at the same position.
   if(!match||v.pending||!window.editorLinks)return ref;
   const index=Number(match[1]),rule=list(v.rules)[index-1];
   if(!rule?.type||!rule.target)return ref;
   const line=[rule.type,rule.payload,rule.target,rule.no_resolve?'no-resolve':''].filter(Boolean).join(',');
   const words=line.split(',').map(s=>s.replace(/^[() ]+|[() ]+$/g,''));
   if(!words.some((kind,i)=>kind.toUpperCase()==='RULE-SET'&&words[i+1]===key))return ref;
   const net=v.network||{},owner=list(net.route_owners)[index-1-net.route_start];
   if(owner>0){
     const service=list(net.rules)[owner-1];
     if(service?.id)ref.replaceChildren(window.editorLinks.rule(service.id,label))
   }else if(owner==null){
     ref.replaceChildren(window.editorLinks.scenarioRule(v.active,{index,kind:rule.type,payload:rule.payload,target:rule.target,table:'',line},label))
   }
   return ref
 }
 function draw(){
  const items=filtered(),seen=new Set();
  const bytes=items.reduce((sum,r)=>{if(!r.file||seen.has(r.file))return sum;seen.add(r.file);return sum+(r.bytes||0)},0);
  title.textContent='Показано '+items.length+' из '+data.length+' · файлов '+seen.size+' · '+size(bytes);
  table('geo-items',['Набор и источник','Тип и категория','Размер и записи','Привязки','Действия'],items.map(r=>{
   const name=el('div','stack'),desc=el('div','stack'),meta=el('div','stack'),bindings=list(r.bindings);
   const origin=r.origin||(r.local?'Локальный набор':/^PROFILE-|^vpn-/.test(r.key)?'Профиль подписки':'Конфигурация');
   name.append(el('strong','',r.key),note(origin));
   desc.append(el('span','',typeLabel(r.kind)),note([String(r.format||'').toUpperCase(),r.category==='*'?'':r.category].filter(Boolean).join(' · ')));
   if(r.registered)meta.append(badge('Источник'));
   else{
    meta.append(badge(r.changed?'В черновике':r.live?'В ядре':'В конфигурации',r.live&&!r.changed?'positive':'dim'));
    if(r.file)meta.append(note(size(r.bytes)));
    if(r.count!=null)meta.append(note('Записей · '+fmt(r.count)))
   }
   const refs=el('div','stack geo-bindings'),seen=new Set();
   for(const hit of list(v.geo_rule_links?.[r.key])){
     const uid=hit.uid,rec=v.rule_book?.[uid];
     if(!rec||seen.has(uid))continue;
     seen.add(uid);
     const links=window.editorLinks,scene=list(v.scenarios).find(i=>i.id===hit.scenario);
     const txt=rec.name||'Правило №'+hit.index;
     if(scene&&rec.scenario)refs.append(links?.scenario(scene.id,scene.name)||note(scene.name));
     refs.append(rec.origin==='rule'?links?.rule(rec.editor,txt)||note(txt):
       rec.scenario?links?.scenarioRule(rec.scenario,{rule_uid:uid,scenario_id:rec.scenario},txt)||note(txt):note(txt));
   }
   for(const entry of bindings){
     if(v.geo_rule_links&&/^Правило №/.test(entry))continue;
     refs.append(binding(r.key,entry));
   }
   if(!refs.childElementCount){
     if(r.target)refs.append(note(targets.find(t=>t[0]===r.target)?.[1]||routeCaption(r.target)));
     else refs.append(note('Нет активных привязок'));
   }
   return [name,desc,meta,refs,actions(r)]
  }),'Подходящих наборов нет')
 }
 find.oninput=scope.onchange=draw;
 const status=note(''),global=input('','search'),matches=el('div','stack'),progress=note('');
 global.placeholder='Домен, IP или подсеть';
 const stop=button('Остановить',()=>{seq++;stop.hidden=true;progress.textContent='Поиск остановлен'});stop.hidden=true;
 const search=act('Искать по содержимому',async()=>{
  const q=global.value.trim();if(!q)throw Error('Введите домен, IP или подсеть');
  const sets=filtered().filter(x=>x.available&&!x.registered),n=++seq;
  matches.replaceChildren();stop.hidden=false;let found=0,failed=0;
  for(let i=0;i<sets.length;i++){
   const key=sets[i].key;progress.textContent='Проверяю '+(i+1)+' из '+sets.length+' · '+key;
   try{
    const p=await query('browse',{key,query:q,limit:4});
    if(!attached()||seq!==n)return;
    if(p.count){found++;matches.append(row(button(key+' · '+p.count,()=>inspect(key,'browse',{key},q)),note(p.rows.join(' · '))))}
   }catch(e){failed++;matches.append(note(key+' · '+e.message))}
   if(!attached()||seq!==n)return
  }
  progress.textContent='Наборов с совпадениями · '+found+' из '+sets.length+(failed?' · ошибок '+failed:'');stop.hidden=true
 });
 global.onkeydown=e=>{if(e.key==='Enter')search.click()};
 async function refreshCatalog(){
  const result=await query('catalog',{});
  if(!attached())return;
  data=result.rows;
  status.textContent=(result.online?'Получены данные работающего ядра':'Число записей ядра недоступно')+(result.pending?' · Есть изменения в черновике':'');
  const selected=source.value;
  source.replaceChildren(new Option('Новый источник',''),...data.filter(r=>r.registered).map(r=>new Option(r.key+' · '+typeLabel(r.kind),r.key)));
  source.value=selected;listSources(result.builtins);draw()
 }
 const presets=ui('Встроенные источники GeoDAT',note('Скачайте или обновите нужный набор. Изменения попадут в общий черновик.'),sourceGrid);
 const via=select([['DIRECT','Напрямую'],['SELECTOR','Основной маршрут']]),meta=window.metaCubePicker(via),dest=select(targets);
 const index=details('Каталог MetaCubeX',note('Поиск выполняется на роутере.'),
  field('Маршрут загрузки',via),meta.root);
 meta.selected.append(field('Маршрут для набора',dest),row(
  act('Предпросмотр',()=>{const p=meta.args();inspect(p.meta.name,'preview',p)}),
  act('Добавить набор в черновик',()=>save('geo','add',{...meta.args(),target:dest.value}))));
 const summary=row(title,act('Обновить список',refreshCatalog));summary.className='spread';
 const catalog=details('Источники и наборы правил',summary,status,row(find,scope),
  details('Поиск по содержимому',note('Поиск выполняется по показанным наборам. Фильтры каталога ограничивают область поиска.'),row(global,search,stop),progress,matches),grid);
 catalog.id='geo-catalog';
 catalog.open=!!$('geo-catalog')?.open;
 host.replaceChildren(create,index,catalog,presets);
 draw();refreshCatalog().catch(e=>{status.textContent=e.message})
}
function backups(v){
 const version={id:v.active,revision:v.revision};
 const portable=window.portableBackup;
 const mode=select([['portable','Переносимая, с паролем'],['local','Для текущего тома']],portable?'portable':'local');
 const password=()=>{const p=input('','password');p.autocomplete='new-password';p.maxLength=256;p.spellcheck=false;return p};
 const secret=password(),repeat=password(),unlock=password(),file=input('','file');
 file.accept='.json,application/json';
 const mrs=input('','checkbox');mrs.checked=true;mrs.style.width='auto';
 const include=el('label','flex');include.append(mrs,'Включить используемые файлы MRS');
 const encrypted=el('div','stack'),keys=el('div','cols'),legacy=note('Локальная копия зашифрована ключом текущего тома. Для восстановления нужны исходные профили и файлы MRS.');
 keys.append(field('Пароль от 12 символов',secret),field('Повторите пароль',repeat));
 encrypted.append(note('Пароль обрабатывается в браузере. Пользуйтесь доверенной сетью и отдельным паролем. Если его потерять, открыть файл не получится.'),keys,include,
  note('Сохраняются подписки, соединения, настройки сценариев, DNS, правила, балансировщики и задачи. На новом томе предварительно установите нужные VPN-клиенты. Если отключить MRS, файлы правил должны уже быть на томе.'));
 mode.onchange=()=>{encrypted.hidden=mode.value==='local';legacy.hidden=!encrypted.hidden;secret.value=repeat.value=''};mode.onchange();
 const status=note('');status.setAttribute('role','status');
 const download=act('Скачать копию',async()=>{
   let data,old=0,incomplete=false;
   status.textContent='';
   if(mode.value==='local'){
     data=await run('backup');
     incomplete=data.routeros_incomplete===true
   }
   else{
     if(!portable)throw Error('Модуль шифрования недоступен. Перезагрузите страницу');
     if(secret.value.length<12)throw Error('Укажите пароль длиной от 12 символов');
     if(secret.value!==repeat.value)throw Error('Пароли не совпадают');
     const password=secret.value;secret.value=repeat.value='';
     const make=async(action,args)=>{
       const reply=await run(action,args);
       old=reply.legacy_profiles||0;incomplete=reply.routeros_incomplete===true;
       return reply
     };
     data=await portable.download(make,password,mrs.checked);
   }
   const a=el('a');a.href=URL.createObjectURL(new Blob([JSON.stringify(data)],{type:'application/json'}));a.download='uvpnc-rust-'+(data.format===portable?.format?'portable-':'')+data.created+'.json';a.click();setTimeout(()=>URL.revokeObjectURL(a.href),5000);
   status.textContent=old?'Копия сохранена. Старых профилей с привязкой к исходному тому — '+old+'. Для их восстановления нужен исходный том.':'Копия подготовлена для скачивания.';
   if(incomplete)status.append(el('span','warn','Не удалось прочитать аварийный режим RouterOS. При восстановлении сохранятся текущие параметры защиты.'));
   status.className=old||incomplete?'stack warn':'hint';
 });
 const unlockRow=field('Пароль переносимой копии',unlock);unlockRow.hidden=true;
 const chosen=note('Выберите файл .json до 12 МиБ');
 chosen.setAttribute('role','status');chosen.style.whiteSpace='pre-line';
 let source=null,python=null;
 const scope='Частичный импорт Python 0.7.3 добавит только новые HTTPS-подписки и обычные соединения Mihomo. Соединения останутся выключенными, автоматизация подписок не запустится. Профили, сценарии, правила, DNS, задачи, скрипты и системные файлы не переносятся.';
 const check=act('Проверить состав',async()=>{
   const selected=python;
   if(!selected)return;
   selected.confirmation=null;add.hidden=true;
   chosen.textContent='Проверяем состав копии Python…';
   try{
     const r=await run('legacy_preview',{archive:selected.archive});
     if(python!==selected)return;
     const counts='Проверено файлов — '+r.files+'. Новых подписок — '+r.subscriptions+', соединений — '+r.nodes+'.\nПропущено профилей — '+r.profiles+', конфликтов и зависимых записей — '+r.conflicts+', неподдерживаемых записей — '+r.unsupported+'.';
     selected.confirmation=r.confirmation;
     add.hidden=!(r.nodes||r.subscriptions);
     chosen.textContent=counts+'\n'+scope+(add.hidden?'\nНет новых совместимых записей.':'')
   }catch(err){
     if(python===selected)chosen.textContent='Не удалось проверить копию. '+err.message
   }
 });
 const add=act('Добавить в черновик',async()=>{
   const selected=python;
   if(!selected?.confirmation||!confirm(chosen.textContent+'\nПодтвердить частичный импорт в общий черновик?'))return;
   file.disabled=check.disabled=true;
   try{
     await save('system','restore',{format:'mihomo-control-backup',archive:selected.archive,confirmation:selected.confirmation,confirm_partial:true});
     python=null;file.value='';check.hidden=add.hidden=true;restore.hidden=false;
     chosen.textContent='Совместимые записи добавлены в черновик.'
   }finally{file.disabled=check.disabled=false}
 });
 check.hidden=add.hidden=true;
 file.onchange=async()=>{
   source=python=null;unlock.value='';unlockRow.hidden=check.hidden=add.hidden=true;
   restore.hidden=false;chosen.textContent='';
   const selected=file.files[0];
   if(!selected||selected.size>12*1024*1024){chosen.textContent='Выберите файл .json до 12 МиБ';return}
   let body,raw;
   try{raw=await selected.text();body=JSON.parse(raw)}catch{if(file.files[0]===selected)chosen.textContent='Файл не является JSON';return}
   if(file.files[0]!==selected)return;
   if(body?.format==='mihomo-control-backup'){
     restore.hidden=true;
     if(body.version!==2||body.scope!=='settings-and-databases'){chosen.textContent='Для импорта нужна копия Python 0.7.3 версии 2';return}
     if(new Blob([JSON.stringify({archive:raw})]).size>12*1024*1024-4096){chosen.textContent='После упаковки запрос превышает лимит панели 12 МиБ. Импорт отменён.';return}
     python={archive:raw};check.hidden=false;
     chosen.textContent=scope+'\nКопия содержит данные доступа. Кнопка «Проверить состав» отправит весь незашифрованный файл на эту панель. Используйте доверенную сеть.';
     return
   }
   if(body?.format==='uvpnc.rust/1')chosen.textContent='Локальная копия для исходного тома';
   else if(body?.format==='uvpnc.rust/2'&&portable){unlockRow.hidden=false;chosen.textContent='Переносимая копия с паролем'}
   else{chosen.textContent='Неизвестный формат или недоступен модуль шифрования';return}
   source=body
 };
 const restore=act('Загрузить и восстановить',async()=>{
    if(!source)throw Error('Выберите корректный файл копии');
    if(stale(version))throw Error('Конфигурация изменилась. Откройте редактор заново.');
    file.disabled=unlock.disabled=true;
    try{
      const {format,nonce,data,created}=source;
      let body;
      if(format==='uvpnc.rust/1'){
          if(![nonce,data].every(v=>typeof v==='string')||!Number.isSafeInteger(created))throw Error('Неверный формат локальной копии');
          body={format,nonce,data,created}
      }else{
          if(!unlock.value)throw Error('Введите пароль копии');
          const password=unlock.value;unlock.value='';
          body=await portable.restore(run,source,password)
      }
      await window.moduleEdit('system','restore',body,version);
      // The upload stages one revision. Never offer to apply a different
      // draft if another administrator replaced it while we waited.
      if(state.active!==version.id||state.revision!==version.revision+1||!state.pending||!state.restore_info||state.restore_info.finish_only)
        throw Error('Черновик изменился. Проверьте его перед продолжением.');
      source=null;
      askDraft('apply')
    }finally{
      file.disabled=unlock.disabled=false
    }
 });
 $('backup').replaceChildren(
    ui('Резервная копия',note('В копию попадают только применённые настройки.'),
      note('Копия включает параметры аварийного режима и данные для восстановления правил UvpnC в RouterOS.'),
      field('Тип копии',mode),encrypted,legacy,row(download),status),
    v.restore_info?.finish_only?
      ui('Восстановление',note('Настройки ядра уже применены. Завершите восстановление RouterOS в верхней панели.')):
      ui('Восстановление',file,chosen,unlockRow,row(check,add,restore),
        note('После загрузки проверьте параметры и подтвердите восстановление. Панель сама сверит и восстановит управляемые правила RouterOS, если они включены в копию.'))
 );
}
let logMode='actions',logFilter='',watchingConnections=false;
const logVisible=()=>page==='logs'&&!document.hidden&&$('action-log-fold').open;
function watchConnections(){
 const wanted=logVisible()&&logMode==='connections';
 if(wanted===watchingConnections)return;
 watchingConnections=wanted;
 window.dispatchEvent(new CustomEvent('uvpnc-connections',{detail:wanted}));
}
function switchLog(mode){
 logMode=mode;
 watchConnections();
 showLog();
}
function showLog(){
 if(window.telemetryLive?.()&&logMode==='connections'){
   const host=$('action-log');
   host.ticket=null;
   if(host.logView?.actions!==false)host.logView=logPanel(host,'logs',false);
   return
 }
 logs('logs').catch(fail);
}
async function logs(p,incoming){
 if(p==='logs'&&!logVisible())return;
 const host=$(p==='logs'?'action-log':p);
 const actions=p==='queue'||logMode==='actions';
 if(Array.isArray(incoming))host.ticket=null;
 else{
   if(host.ticket?.actions===actions)return;
   const ticket=host.ticket={actions};
   try{
     const result=await run(actions?'events':'connections');
     if(host.ticket!==ticket||page!==p||p==='logs'&&!logVisible())return;
     incoming=list(actions?result.entries:result.rows);
   }catch(error){if(host.ticket===ticket)throw error;return}
   finally{if(host.ticket===ticket)host.ticket=null}
 }
 if(host.logView?.actions!==actions||!host.logView.grid.isConnected)host.logView=logPanel(host,p,actions);
 host.logView.update(incoming);
}
function logPanel(host,p,actions){
 let rows=[];
 const grid=el('div');grid.id=p+'-grid';
 const filter=input(logFilter,'search');filter.placeholder='Поиск';filter.oninput=()=>{logFilter=filter.value;paint()};
 const head=row(act('Обновить',()=>logs(p)));
 if(p!=='queue'){
   const tabs=el('div','segments');
   for(const [key,name] of [['actions','Операции'],['connections','Соединения']]){
     const tab=button(name,()=>switchLog(key));
     tab.setAttribute('aria-pressed',String((key==='actions')===actions));
     tabs.append(tab)
   }
   head.prepend(tabs)
 }
 if(actions)head.append(mutate('Очистить завершённые',async()=>{if(confirm('Очистить журнал операций?')){await run('clear');await logs(p)}}));
 const titles={vpn:'VPN',network:'Сеть',geo:'GeoDAT',library:'Сценарии',automation:'Задачи',router:'RouterOS',speed:'Скорость',system:'Система',channel:'Маршрут'};
 const verbs={cleanup_apply:'Очистка диска',draft:'Черновик',discard:'Отмена',apply:'Применение',probe:'Проверка соединения',switch:'Смена сценария',policy:'Условия отбора',pool:'Проверка пула',versions:'Получение версий',restore:'Восстановление',backup:'Создание копии',clone:'Клонирование',select:'Выбор',refresh:'Обновление',start:'Запуск',stop:'Остановка'};
 const labels={done:'Готово',queued:'Ожидает',canceled:'Отменено',running:'Выполняется',error:'Ошибка',interrupted:'Прервано'};
 function paint(){
   const term=logFilter.toLowerCase();
   const data=term?rows.filter(r=>JSON.stringify(r).toLowerCase().includes(term)):rows;
   const scroll=grid.firstElementChild?.scrollTop||0;
   if(actions)table(grid.id,['Начало','Раздел','Операция','Результат','Время'],data.map(r=>{
     const result=el('div');
     result.append(badge(labels[r.state],r.state==='done'?'positive':r.state==='error'?'negative':'dim'));
     if(r.message&&['error','interrupted'].includes(r.state)){
       const reason=el('div','negative');
       reason.textContent=String(r.message).split('\n').map(txt).join('\n');
       reason.style.cssText='white-space:pre-line;overflow-wrap:anywhere;line-height:1.45;margin-top:4px;max-width:60ch';
       result.append(reason)
     }
     return [new Date(r.at*1000).toLocaleString('ru-RU'),titles[r.module]||'Панель',verbs[r.action]||r.action,result,r.ms!=null?fmt(r.ms)+' мс':'—']
   }));
   else table(grid.id,['Клиент','Протокол','Назначение','Правило','Маршрут','↓ / ↑'],data.map(r=>[r.source,r.network,r.host||r.port,r.rule,routeCaption(r.route),size(r.download)+' / '+size(r.upload)]))
   if(grid.firstElementChild)grid.firstElementChild.scrollTop=scroll;
 }
 if(p==='logs')host.replaceChildren(head,filter,grid);
 else host.replaceChildren(ui('Очередь операций',head,filter,grid));
 return {actions,grid,update(items){
   // The queue repeats active jobs for its elapsed-time column. This log has no timer.
   if(actions&&!stamp(grid.id,[items,document.documentElement.lang]))return;
   rows=items;paint();
 }};
}
function routerCheck(v){
 const host=$('core-router-check');host.hidden=!v.router_configured&&!v.router_pending;
 if(host.hidden||!stamp(host.id,[v.revision,v.active,v.pending,v.router_configured,!!v.router_pending,!!v.router_retry,!!v.read_only]))return;
 const version={id:v.active,revision:v.revision},report=el('div','stack ros-report'),status=note('Проверяются применённые настройки. Черновик и сторонние правила не меняются.');
 const audit=button('Проверить',()=>execute('router_audit')),repair=button('Восстановить',()=>{
   if(!v.read_only&&snapshot?.profile?.repairable&&snapshot.profile.token)return confirmNames();
   if(!snapshot?.can_restore||v.read_only)return;
   if(!snapshot.recovery)return execute('router_restore');
   const preview=snapshot;
   const d=window.conditionUI.modal('Завершить восстановление RouterOS?');
   d.content.append(note(snapshot.remaining?
     'Панель повторно сверит состояние и отменит только незавершённые изменения. Черновик останется без изменений.':
     'Изменений на роутере не требуется. После повторной сверки панель закроет журнал.'));
   d.save('Завершить восстановление',()=>{
     if(!report.isConnected||snapshot!==preview)throw Error('Состояние RouterOS изменилось. Повторите проверку');
     return execute('router_restore')
   });d.open();
 });
 const conflicts=button('',openConflicts);
 function showNames(profile){
   if(!profile)return;
   const names=el('details','profile-report');
   names.open=!profile.matches;
   const headline=profile.matches?'Имена соответствуют профилю установки':'Проверьте имена объектов RouterOS';
   names.append(el('summary',profile.matches?'positive':'warn',headline));
   report.append(names);
   if(profile.error)names.append(el('p','negative',profile.error));
   if(list(profile.rows).length){
     const grid=el('div');grid.id='core-profile-diff';names.append(grid);
     table(grid.id,['Объект','В профиле','В RouterOS','Состояние'],profile.rows.map(row=>[
       window.profileFieldLabel(row.key),row.expected,row.actual||'—',
       el('span',row.match?'positive':'warn',row.match?'Совпадает':row.occupied?'Имя занято':
         row.binding?'Другая привязка':row.actual?'Имя изменено':'Не найдено однозначно')]));
   }
   if(!profile.matches)names.append(note(profile.repairable?'Панель вернёт имена из профиля. При перезапуске контейнера связь с VPN прервётся.':
       'Сверьте привязки и доступ REST в WinBox. При неоднозначном совпадении автоматическое исправление отключено.'));
 }
 function confirmNames(){
   const preview=snapshot,profile=preview.profile;
   const d=window.conditionUI.modal('Вернуть имена из профиля?');
   for(const row of list(profile.rows).filter(r=>!r.match)){
     const line=el('div','spread');
     line.append(el('span','hint',window.profileFieldLabel(row.key)),el('b','',row.actual+' → '+row.expected));
     d.content.append(line)
   }
   d.content.append(note('Панель повторно проверит привязки и перезапустит контейнер. После запуска повторите проверку правил RouterOS.'));
   d.save('Восстановить имена',async()=>{
     if(v.read_only||stale(version)||!report.isConnected||snapshot!==preview)throw Error('Состояние RouterOS изменилось. Повторите проверку');
     repair.disabled=true;
     const result=await window.moduleRun('system','veth-apply',{repair_token:profile.token},version);
     snapshot=null;window.trackProfileRepair(result)
   });d.open()
 }
 conflicts.id='router-conflicts';conflicts.className='editor-link';conflicts.hidden=true;
 conflicts.setAttribute('aria-haspopup','dialog');
 audit.id='router-audit';repair.id='router-repair';repair.className='primary';repair.disabled=true;
 status.setAttribute('role','status');
 const info=el('div','ros-info'),actions=el('div','ros-actions');
 info.append(el('h3','','Правила и маршруты'),status,conflicts);
 actions.append(audit,repair);
 if(v.router_pending){
   status.className='warn';
   status.textContent='Сначала сверьте журнал с роутером. Проверка не меняет правила.';
   repair.textContent='Завершить восстановление'
 }
 host.replaceChildren(info,actions,report);
 const reasons={missing:'Отсутствует',disabled:'Отключено',changed:'Изменено',inactive:'Неактивно',conflict:'Конфликт',order:'Нарушен порядок'};
 let snapshot=null;
 function openConflicts(){
   const preview=snapshot;
   if(!preview||preview.recovery||!list(preview.conflicts).length||$('router-conflict-dialog')?.open)return;
   const d=window.conditionUI.modal('Конфликтующие правила RouterOS');
   d.dialog.id='router-conflict-dialog';
   const blocked={
     protected:'Защищённое правило. Отключение может нарушить доступ к управлению.',
     foreign:'Сторонняя запись. Проверьте её в RouterOS.',
     ambiguous:'Не удалось однозначно определить правило.',
     inactive:'Запись неактивна. Проверьте её зависимости в RouterOS.',
     order:'Проверьте порядок правил в RouterOS.',
     disabled:'Это правило уже отключено.',
     unsupported:'Эту запись можно изменить только в RouterOS.'
   };
   const items=el('div','ros-conflict-list'),count=el('span','hint'),selected=new Set();
   count.setAttribute('role','status');
   const submit=writeButton('Отключить выбранные',()=>{
     if(!selected.size||submit.disabled)return;
     if(!report.isConnected||snapshot!==preview||stale(version)){
       d.close();toast('Состояние RouterOS изменилось. Повторите проверку',true);return
     }
     const tr=t=>window.uiText?.(t)??t;
     if(!confirm(tr('Отключить выбранные правила RouterOS?')+' ('+selected.size+')\n'+
       tr('Изменения вступят в силу сразу. Активные соединения могут прерваться.')))return;
     submit.disabled=true;d.close();
     return execute('router_disable',[...selected])
   },true);
   submit.id='router-disable';submit.className='negative';
   const refresh=()=>{
     count.textContent='Выбрано · '+selected.size;
     submit.disabled=!selected.size
   };
   for(const rule of preview.conflicts){
     const check=input('','checkbox'),entry=el('label','ros-conflict'),body=el('span','stack');
     check.disabled=!!v.read_only||!preview.token||!rule.choice;
     check.onchange=()=>{
       if(check.disabled)return;
       if(check.checked)selected.add(rule.choice);else selected.delete(rule.choice);
       refresh()
     };
     const title=el('span','spread'),name=el('strong','',rule.key);
     name.setAttribute('translate','no');
     title.append(name,el('small','warn',reasons[rule.problem]||'Конфликт'));
     body.append(title,el('code','dim',rule.path));
     if(list(rule.fields).length)body.append(el('code','',rule.fields.join(' · ')));
     if(check.disabled)body.append(el('small','',blocked[rule.reason]||blocked.unsupported));
     else if(rule.duplicate)body.append(el('small','positive','Выше действует такое же правило IPsec. Оно останется включённым.'));
     entry.append(check,body);items.append(entry)
   }
   d.content.append(el('span','hint','Отмеченные правила будут отключены в RouterOS. Остальные останутся без изменений.'),items);
   d.buttons.classList.add('ros-conflict-actions');
   d.buttons.append(count,button('Отмена',d.close),submit);
   refresh();d.open()
 }
 async function execute(action,choices){
   if(audit.disabled||stale(version))return;
   const token=snapshot?.token,write=action!=='router_audit',disable=action==='router_disable';
   if(write&&(!token||v.read_only))return;
   conflicts.hidden=true;report.replaceChildren();
   snapshot=null;audit.disabled=repair.disabled=true;
   status.className='hint';status.textContent=disable?'Отключаем правила и проверяем…':write?'Восстанавливаем и проверяем…':'Проверяем RouterOS…';
   try{
     const answer=write?await window.moduleEdit('network',action,disable?{token,choices,confirm:true}:{token},version):
       await window.moduleRun('network',action,{},version);
     if(answer.recovered)toast('Восстановление RouterOS завершено');
     if(!report.isConnected||stale(version))return;
     snapshot=answer;
     showNames(answer.profile);
     if(answer.profile&&!answer.profile.matches){
       status.className='warn';
       status.textContent='Сначала сверьте имена. Проверка правил приостановлена.';
       repair.textContent='Восстановить имена';
       repair.disabled=v.read_only||!answer.profile.repairable||!answer.profile.token;
       return
     }
     const rows=list(answer.changes);
     repair.disabled=!!v.read_only||!answer.can_restore;
     repair.textContent=answer.recovery?'Завершить восстановление':'Восстановить';
     if(answer.recovery){
       const blocked=rows.some(r=>r.problem==='conflict');
       status.className=blocked?'negative':'warn';
       status.textContent=blocked?'Есть конфликты. Устраните их и повторите проверку.':
         answer.remaining?'Осталось отменить шагов · '+answer.remaining:
         'Состояние подтверждено. Можно закрыть журнал без записи в RouterOS.';
       if(rows.length){
         const grid=el('div');grid.id='core-router-diff';report.append(grid);
         table(grid.id,['Шаг','Раздел','Состояние','Причина'],rows.map(r=>[
           r.key,r.path,el('span',r.problem==='restored'?'positive':r.problem==='undo'?'warn':'negative',
             r.problem==='restored'?'Уже восстановлено':r.problem==='undo'?'Требуется откат':'Конфликт'),
           list(r.fields).join(', ')||'—']));
       }
       return
     }
     const issues=list(answer.conflicts),safe=rows.filter(r=>r.repairable);
     status.className=rows.length||issues.length?'warn':'positive';
     status.textContent=[answer.restored&&'Восстановлено · '+answer.restored,answer.disabled&&'Отключено · '+answer.disabled,
       'Проверено · '+answer.checked,rows.length||issues.length?'Расхождений · '+(rows.length||issues.length):'Всё соответствует',
       new Date().toLocaleTimeString()].filter(Boolean).join('   ·   ');
     if(safe.length){
       report.append(note('Кнопка «Восстановить» сразу исправит перечисленные расхождения. Соединения могут переподключиться.'));
       const grid=el('div');grid.id='core-router-diff';report.append(grid);
       table(grid.id,['Раздел','Запись','Состояние','Поля'],safe.map(r=>[
        r.path,r.key,el('span','warn',reasons[r.problem]||r.problem),list(r.fields).join(', ')||'—']));
     }
     if(issues.length){
       conflicts.hidden=false;conflicts.textContent='Конфликты · '+issues.length;
       if(action==='router_restore'&&!host.closest('[hidden]'))openConflicts()
     }
   }catch(e){status.className='negative';status.textContent=e.message;report.replaceChildren()}
   finally{audit.disabled=false}
 }
}
window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
 'Выше действует такое же правило IPsec. Оно останется включённым.':'An identical IPsec rule above this one will stay enabled.',
 'Настройки GeoDAT':'GeoDAT settings','Существующий':'Existing','Новый источник HTTPS':'New HTTPS source',
 'Каталог MetaCubeX':'MetaCubeX catalog','Размер и записи':'Size and entries','Без отдельного правила':'No standalone rule',
 'Нет активных привязок':'No active bindings','У клиентов':'In use','DNS для':'DNS for','Маршруты для':'Routes for',
 'Управление ручными маршрутами':'Manage manual routes',
 'Канал назначен клиенту. Сначала измените назначение в разделе «Клиенты»':'This channel is assigned to a client. Change the assignment under Clients first.',
 'Правила и маршруты':'Rules and routes',
 'Конфликты':'Conflicts','Конфликтующие правила RouterOS':'Conflicting RouterOS rules',
 'Кнопка «Восстановить» сразу исправит перечисленные расхождения. Соединения могут переподключиться.':'Restore will fix the listed differences immediately. Connections may reconnect.',
 'Защищённое правило. Отключение может нарушить доступ к управлению.':'Protected rule. Disabling it could interrupt management access.',
 'Сторонняя запись. Проверьте её в RouterOS.':'Third-party entry. Review it in RouterOS.',
 'Не удалось однозначно определить правило.':'Could not uniquely identify this rule.',
 'Запись неактивна. Проверьте её зависимости в RouterOS.':'Inactive entry. Check its dependencies in RouterOS.',
 'Проверьте порядок правил в RouterOS.':'Check the rule order in RouterOS.',
 'Это правило уже отключено.':'This rule is already disabled.',
 'Эту запись можно изменить только в RouterOS.':'This entry can only be changed in RouterOS.',
 'Отмеченные правила будут отключены в RouterOS. Остальные останутся без изменений.':'Selected rules will be disabled in RouterOS. Other rules will remain unchanged.',
 'Отключить выбранные правила RouterOS?':'Disable the selected RouterOS rules?',
 'Изменения вступят в силу сразу. Активные соединения могут прерваться.':'Changes will take effect immediately. Active connections may be interrupted.',
 'Отключаем правила и проверяем…':'Disabling rules and checking…',
 'Отключение конфликтующих правил RouterOS':'Disable conflicting RouterOS rules',
 'Отметьте правила для отключения и подтвердите выбор':'Select the rules to disable and confirm your choice',
 'Не удалось подтвердить отключение. Повторите проверку RouterOS':'Disabling rules could not be verified. Check RouterOS again.',
 'Проверить состояние RouterOS':'Check RouterOS status',
 'Откат RouterOS не завершён. Панель повторит проверку автоматически.':'RouterOS rollback is incomplete. The panel will check again automatically.',
 'Остались незавершённые изменения RouterOS. Откройте сверку перед восстановлением.':'RouterOS changes are pending. Review the current state before recovery.',
 'Сначала сверьте журнал с роутером. Проверка не меняет правила.':'Check the journal against the router first. Checking leaves the rules unchanged.',
 'Завершить восстановление RouterOS?':'Complete RouterOS recovery?',
 'Завершить восстановление':'Complete recovery','Уже восстановлено':'Already restored','Требуется откат':'Rollback required',
 'Повторный откат RouterOS':'Retry RouterOS rollback','Осталось отменить шагов':'Steps left to undo',
 'Состояние RouterOS изменилось. Повторите проверку':'RouterOS state has changed. Check again.',
 'Состояние подтверждено. Можно закрыть журнал без записи в RouterOS.':'State confirmed. The journal can be closed without writing to RouterOS.',
 'Изменений на роутере не требуется. После повторной сверки панель закроет журнал.':'No router changes are needed. The panel will verify the state again and close the journal.',
 'Панель повторно сверит состояние и отменит только незавершённые изменения. Черновик останется без изменений.':'The panel will check again and undo only unfinished changes. The draft stays intact.',
 'Есть конфликты. Устраните их и повторите проверку.':'Resolve the conflicts and check again.',
 'Восстановление RouterOS завершено':'RouterOS recovery completed',
 'Соединения сохранены без изменения RouterOS':'Connections saved without changing RouterOS',
 'Проверяются применённые настройки. Черновик и сторонние правила не меняются.':'Checks use the applied settings. The draft and unrelated rules stay unchanged.',
 'Восстанавливаем и проверяем…':'Restoring and checking…','Проверяем RouterOS…':'Checking RouterOS…',
 'Проверено':'Checked','Восстановлено':'Restored','Расхождений':'Differences','Всё соответствует':'All entries match',
 'Нарушен порядок':'Wrong order','Отсутствует':'Missing','Конфликт':'Conflict','Поля':'Fields','Неактивно':'Inactive',
 'Показана персональная таблица. Общие правила и маршруты не применяются.':'Showing personal routes. Shared rules and routes are excluded.',
 'Экспорт в RouterOS доступен для общих маршрутов. Для персональных назначений применяется таблица клиента.':'RouterOS export is available for shared routes. Personal assignments use the client table.',
 'DNS выбранного клиента. Изменения настроек затронут всех участников сценария.':'DNS for this client. Changes affect all participants of this scenario.',
 'Проверяется действующий DNS выбранного клиента без учёта черновика.':'Checks use the selected client’s applied DNS settings.',
 'Запись будет удалена у всех выбранных участников.':'This entry will be removed for all participants.'
}));
let last='';
const fail=e=>toast(e.message,true);
$('action-log-fold').addEventListener('toggle',()=>{
 watchConnections();
 if(logVisible())showLog();
});
document.addEventListener('visibilitychange',watchConnections);
window.addEventListener('uvpnc-telemetry',({detail})=>{
 if(!logVisible())return;
 if(logMode==='connections'&&detail?.connection_error)toast(detail.connection_error,true);
 const rows=logMode==='actions'?detail?.entries:detail?.connections;
 if(Array.isArray(rows))logs('logs',rows).catch(fail);
});
window.renderSystem=(v,p)=>{
 const changed=last!==p;last=p;
 if(changed)watchConnections();
 if(!changed&&!['logs','queue','quick-setup','components','core'].includes(p)&&$(p)._systemRev===v.revision)return;
 $(p)._systemRev=v.revision;
 if(p==='scenarios')library(v);
 if(p==='core'){routerCheck(v);window.renderRouterGuard?.(v)}
 if(p==='geodata')geo(v);
 if(p==='backup')backups(v);
 if(p==='logs'&&(changed||!window.telemetryLive?.()))logs(p).catch(fail);
 if(p==='queue'){if(window.renderQueue)window.renderQueue(v);else logs(p).catch(fail)}
 if(p==='components')window.renderReleases?.(v,changed);
 if(p==='quick-setup')window.renderWizard?.(v,changed)
}
})();
