// Same source list in the visual scenario editor and the rule picker.
// Downloading a set stages a library operation. Binding it to a scenario
// does not change any route until the user adds a rule and applies the draft.
(()=>{
'use strict';
const {field,select,modal}=window.conditionUI;
const row=(...items)=>{const n=el('div','flex wrap');n.append(...items);return n};
const input=(value='',placeholder='')=>{const n=el('input');n.value=value;n.placeholder=placeholder;return n};
const link=(address,title)=>{
 const n=el('a','link',title);n.href=address;n.target='_blank';n.rel='noopener noreferrer';return n;
};
const kind=k=>({domain:'GeoSite',ipcidr:'GeoIP',classical:'Правила'})[k]||'Набор';
const publicURL=s=>typeof s==='string'&&s.startsWith('https://');
window.scenarioGeo=(data,settings,version,ctx,ordinary,rows,append,rerender)=>{
 const host=$('sr-geo'),grid=el('div'),heading=el('div','spread wrap');
 grid.id='sr-assets';
 const aliases=new Map(Object.entries(settings.geo_refs||{}));
 let sources=list(data.scenario_geo),used=new Map();
 const known=key=>sources.find(r=>r.key===key);
 const standard=new Map(ctx.labels);
 const title=r=>aliases.get(r.key)||standard.get(r.key)||r.label||r.key;
 const bound=r=>used.has(r.key)||r.dns||r.sniffer;
 const providerKeys=new Set(ctx.providers.map(([key])=>key));
 function sync(){
   for(const r of sources){
     if(!providerKeys.has(r.key))continue;
     const label=title(r);
     ctx.labels.set(r.key,label);
     const pair=ctx.providers.find(([key])=>key===r.key);
     if(pair)pair[1]=label;else ctx.providers.push([r.key,label]);
   }
 }
 const downloadVia=route=>select([['DIRECT','Напрямую'],['SELECTOR','Основной маршрут']],route||'DIRECT');
 const splitURLs=n=>n.value.split('\n').map(s=>s.trim()).filter(Boolean);
 function probe(params){
   const status=el('small','hint');status.setAttribute('role','status');
   const check=button('Проверить',async()=>{
     check.disabled=true;status.textContent='Проверяем содержимое…';
     try{
       const args=params();
       const result=await window.moduleRun('geo','preview',{...args,limit:1});
       status.textContent='Записей · '+fmt(result.total);
     }catch(e){status.textContent=e.message}
     finally{check.disabled=false}
   });
   return row(check,status);
 }
 function editSource(r){
   const remote=!!(r.managed||r.preset),d=modal(remote?'Редактировать GeoDAT':'Название источника в сценарии');
   const name=input(aliases.get(r.key)||'',title(r));name.maxLength=100;
   d.content.append(field('Название',name),el('small','hint','Пустое поле возвращает исходную подпись в этом сценарии.'));
   const address=input(r.url||'',r.origin?'Текущий сервер · '+r.origin:'https://…');
   address.type='url';address.maxLength=2048;
   const mirrors=el('textarea'),replace=el('input'),route=downloadVia(r.download_route);
   replace.type='checkbox';mirrors.rows=2;mirrors.placeholder='https://…';
   const override=()=>({
     download_route:route.value,
     ...(address.value.trim()&&address.value.trim()!==r.url?{url:address.value.trim()}:{}),
     ...(replace.checked?{mirrors:splitURLs(mirrors)}:{})
   });
   const changed=()=>route.value!==(r.download_route||'DIRECT')||replace.checked||!!override().url;
   if(remote){
     mirrors.disabled=true;replace.onchange=()=>mirrors.disabled=!replace.checked;
     d.content.append(field('Маршрут загрузки',route),field('HTTPS-адрес источника',address),
       el('small','hint','Оставьте адрес пустым, чтобы сохранить текущий. Изменения адреса, маршрута и зеркал обновят общий набор в черновике для всех сценариев.'),
       row(replace,el('span','','Заменить зеркала · сейчас '+(r.mirror_count||0))),
       field('Зеркала HTTPS, по одному в строке',mirrors),
       probe(()=>({...sourceParams(r),...override()})));
   }
   let saving=false;
   d.save('Сохранить',async()=>{
     if(saving)return;
     if(remote&&changed()){
       saving=true;d.dialog.inert=true;
       try{await stage(r.preset?'builtin':'replace_source',{key:r.key,...override()})}
       finally{d.dialog.inert=false;saving=false}
     }
     if(providerKeys.has(r.key))aliases.set(r.key,name.value.trim());
     sync();rerender();
   });
   d.open();
 }
 function sourceParams(r){
   return r.managed?{source:r.key}:{url:r.url,kind:r.kind,category:r.category};
 }
 async function stage(action,args){
   if(stale(version))throw Error('Настройки изменились. Откройте сценарий повторно.');
   const rev=state.revision;
   await window.moduleEdit('geo',action,args);
   if(state.revision!==rev+1||draftEdit!==version||state.active!==version.id)throw Error('Черновик изменился. Откройте сценарий повторно.');
   const next=await window.moduleRun('scenario','inspect',{key:version.key});
   if(state.revision!==rev+1||draftEdit!==version)throw Error('Настройки изменились во время загрузки.');
   version.revision=state.revision;
   sources=data.scenario_geo=next.scenario_geo;
   data.providers=next.providers;
   for(const key of list(data.providers))providerKeys.add(key);
   sync();editorError();
 }
 function addSource(){
   const d=modal('Добавить GeoDAT');
   const ready=sources.filter(r=>!r.key.startsWith('meta:')&&!aliases.has(r.key)&&!bound(r)&&(r.preset||providerKeys.has(r.key)));
   const pick=select(ready.map(r=>[r.key,title(r)+(r.available?'':' · загрузить')]));
   const existing=field('Источник',pick),modes=el('div','segments geo-modes');
   let mode=ready.length?'existing':'new';
   for(const [key,title] of [['existing','Существующий'],['new','Новый источник HTTPS'],['catalog','Каталог MetaCubeX']]){
     const b=button(title,()=>{mode=key;change()},key==='existing'&&!ready.length);
     b.dataset.source=key;modes.append(b);
   }
   const form=el('div','stack'),name=input('','Имя набора'),address=input('','https://…'),mirror=el('textarea');
   const family=select([['domain','GeoSite · домены'],['ipcidr','GeoIP · сети']]),route=downloadVia();
   const fmt=select([['dat','GeoDAT'],['mrs','MRS']]),category=input('','Например, ru');
   name.maxLength=64;address.type='url';mirror.rows=2;
   const opts=el('datalist');opts.id='scenario-geo-tags';category.setAttribute('list',opts.id);
   const tags=button('Загрузить категории',async()=>{
     tags.disabled=true;
     try{
       const resp=await window.moduleRun('geo','categories',args());
       opts.replaceChildren(...resp.categories.map(v=>new Option(v,v)));
       category.focus();try{category.showPicker()}catch{}
     }catch(e){note.textContent=e.message}finally{tags.disabled=false}
   });
   const args=()=>({key:name.value.trim(),url:address.value.trim(),kind:family.value,target:'',
     category:fmt.value==='mrs'?'*':category.value.trim(),mirrors:splitURLs(mirror),download_route:route.value});
   const cat=field('Категория',category),note=el('small','hint');
   form.append(field('Название набора',name),field('Тип',family),field('Формат',fmt),field('Адрес HTTPS',address),
     field('Зеркала, по одному в строке',mirror),cat,opts,tags);
   const catalog=window.metaCubePicker(route);
   catalog.selected.append(probe(catalog.args));
   function change(){
     for(const b of modes.children)b.setAttribute('aria-pressed',String(b.dataset.source===mode));
     existing.hidden=mode!=='existing';
     catalog.root.hidden=mode!=='catalog';
     form.hidden=mode!=='new';
     via.hidden=mode==='existing'&&!!known(pick.value)?.available;
     cat.hidden=tags.hidden=fmt.value==='mrs';
     note.textContent=mode==='existing'&&known(pick.value)?.available?'Набор станет доступен для правил сценария.':
       'Загрузка добавит набор в общий черновик GeoDAT. Для маршрутизации добавьте правило.';
   }
   const via=field('Маршрут загрузки',route);
   form.append(probe(args));
   fmt.onchange=pick.onchange=change;change();
   d.content.append(modes,existing,via,catalog.root,form,note);
   let saving=false;
   d.save('Добавить в сценарий',async()=>{
     if(saving)throw Error('Загрузка уже начата.');
     saving=true;d.dialog.inert=true;
     try{
       const meta=mode==='catalog'?catalog.args():null;
       const key=mode==='existing'?pick.value:meta?.key||name.value.trim();
       if(!key)throw Error('Укажите название набора.');
       if(mode!=='existing')await stage('add',meta||args());
       else if(!known(key)?.available)await stage('builtin',{key,download_route:route.value});
       if(!providerKeys.has(key))throw Error('Набор недоступен. Проверьте раздел GeoDAT.');
       aliases.set(key,'');sync();rerender();
     }finally{d.dialog.inert=false;saving=false}
   });
   d.open();
 }
 function render(){
   const on=new Set();
   used=new Map();
   for(const r of rows()){
     const keys=new Set();
     for(const m of r.match.matchAll(/(?:^|[\(,])(RULE-SET|GEOIP|GEOSITE),([^,()]+)/g)){
       keys.add(m[1]==='RULE-SET'?m[2]:'meta:'+m[1].toLowerCase());
     }
     for(const key of keys){
       used.set(key,(used.get(key)||0)+1);
       if(r.enabled)on.add(key);
     }
   }
   const shown=sources.filter(r=>bound(r)||aliases.has(r.key)).filter(r=>
     !(r.bytes===0&&r.key.startsWith('RU-BLOCKED')&&!used.has(r.key)&&!aliases.has(r.key)));
   const records=shown.map(r=>{
     const info=el('div','stack'),actions=row();
     info.append(el('b','',title(r)));
     const details=[title(r).startsWith(kind(r.kind))?'':kind(r.kind),r.preset?r.key:'',r.format?.toUpperCase(),r.origin].filter(Boolean).join(' · ');
     info.append(el('small','hint',details));
     if(publicURL(r.url))actions.append(link(r.url,'Источник'));
     list(r.mirrors).filter(publicURL).forEach((m,i)=>actions.append(link(m,'Зеркало '+(i+1))));
     const state=[used.has(r.key)?'Правил · '+used.get(r.key):'',r.dns?'DNS':'',r.sniffer?'Сниффер':''].filter(Boolean);
     if(used.has(r.key)&&!on.has(r.key))state.push('Отключено');
     const stateText=state.join(' · ')||'Без привязки';
     if(ordinary&&r.preset&&!r.available){
       const download=button('Загрузить',async()=>{
         download.disabled=true;download.textContent='Загрузка…';
         try{await stage('builtin',{key:r.key});rerender()}
         catch(e){editorError(e.message)}
         finally{download.disabled=false;download.textContent='Загрузить'}
       });
       actions.append(download);
     }
     if(ordinary&&(r.managed||r.preset)){
       info.append(el('small','hint',r.download_route==='SELECTOR'?'Загрузка через основной маршрут':'Загрузка напрямую'));
       actions.append(probe(()=>sourceParams(r)));
     }
     if(ordinary&&(providerKeys.has(r.key)||r.preset))actions.append(button('Изменить',()=>editSource(r)));
     if(ordinary&&providerKeys.has(r.key)){
       if(!used.has(r.key))actions.append(button('Создать правило',()=>append({
         match:'RULE-SET,'+r.key+(r.kind==='ipcidr'?',no-resolve':''),target:'SELECTOR',enabled:true})));
       if(!bound(r))actions.append(button('Убрать',()=>{aliases.delete(r.key);sync();rerender()}));
     }
     const amount=Number.isFinite(r.bytes)?size(r.bytes):Number.isFinite(r.count)?fmt(r.count)+' записей':'Нет в кэше';
     return [info,amount,stateText,actions.childNodes.length?actions:el('small','hint','Локальный набор')];
   });
   table(grid.id,['Источник','Размер','Использование',ordinary?'Действия':'Ссылки'],records,
     ordinary?'У сценария пока нет источников GeoDAT.':'Профиль не использует GeoDAT.');
 }
 heading.append(el('h3','','GeoDAT'));
 if(ordinary)heading.append(button('Добавить GeoDAT',addSource));
 host.replaceChildren(heading,grid);
 sync();
 return {render,read:()=>aliases.size?{geo_refs:Object.fromEntries(aliases)}:{}};
};
})();
