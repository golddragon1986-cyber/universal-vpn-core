// Subscription rules belong to the scenario, never to the global service rules.
// Keep the original match text until an actual condition edit is confirmed.
(()=>{
'use strict';
const {ruleTypes,conditionMatches,modal,field,select}=window.conditionUI;
let scopedView=null;
const requireLogin=()=>window.guestAccess.signIn(true);
const join=(tag,cls,...nodes)=>{const n=el(tag,cls);n.append(...nodes);return n};
const hint=s=>el('small','hint',s);
const kinds=new Map(ruleTypes);
const logic={AND:'Все условия',OR:'Любое из условий',NOT:'Исключение'};
const sets=new Map([['RU-BLOCKED','Заблокированные домены'],['RU-BLOCKED-EXCLUDED','Исключения из блокировок'],
  ['RU-BLOCKED-LOCAL','Локальные дополнения'],['TELEGRAM-IP','Сети Telegram'],['CONTAINER-ROUTES','Маршруты контейнера']]);
const isGroup=k=>Object.hasOwn(logic,k);
const bad=()=>{throw Error('Проверьте структуру условия')};
const isRegex=k=>['DOMAIN-REGEX','PROCESS-NAME-REGEX','PROCESS-PATH-REGEX'].includes(k);
const flag=',no-resolve';
const strip=s=>s.endsWith(flag)?s.slice(0,-flag.length):s;

// Inverse of scenario::pieces and scenario::parse, also used for unsaved JSON.
// Only split a comma between complete sibling conditions.
function parse(match){
 let remaining=128;
 function child(s,depth){
   if(depth>12||--remaining<0||s.length>32768)bad();
   const pos=s.indexOf(','),kind=s.slice(0,pos),value=s.slice(pos+1);
   if(pos<1||!value||!kinds.has(kind))bad();
   if(!isGroup(kind)){
     const v=strip(value);
     if(!v||!isRegex(kind)&&v.includes(','))bad();
     return {kind,value:v,no_resolve:value!==v};
   }
   if(!value.startsWith('((')||!value.endsWith('))'))bad();
   const children=[];
   let level=0,start=1;
   for(let p=1;p<value.length;p++){
     if(level===0&&(value[p]===','||p===value.length-1)){
       if(value[start]!=='('||value[p-1]!==')')bad();
       children.push(child(value.slice(start+1,p-1),depth+1));start=p+1;
     }else if(value[p]==='(')level++;
     else if(value[p]===')'&&--level<0)bad();
   }
   if(level||(kind==='NOT'?children.length!==1:children.length<2))bad();
   return {kind,children};
 }
 try{return child(match,0)}catch{return null}
}
function compile(tree,depth=0,budget={left:128}){
 if(depth>12||--budget.left<0)throw Error('Допустимо до 12 уровней и 128 условий.');
 const {kind,value,children}=tree;
 if(isGroup(kind)){
   if(!Array.isArray(children)||(kind==='NOT'?children.length!==1:children.length<2))bad();
   return kind+',('+children.map(c=>'('+compile(c,depth+1,budget)+')').join(',')+')';
 }
 if(!kind||!value||typeof value!=='string'||/[\r\n]/.test(value)||!isRegex(kind)&&value.includes(','))throw Error('Заполните значения условий. Запятые допустимы только в регулярных выражениях.');
 return kind+','+value+(tree.no_resolve?flag:'');
}
function split(line){
 const raw=strip(line),pos=raw.lastIndexOf(',');
 if(pos<1||pos===raw.length-1)throw Error('Укажите условие и маршрут каждой строки.');
 return {match:raw.slice(0,pos)+(line===raw?'':flag),target:raw.slice(pos+1),enabled:true};
}
const encode=r=>strip(r.match)+','+r.target+(r.match.endsWith(flag)?flag:'');
const dataRows=doc=>doc.rules.map(r=>({match:r.match??compile(r.conditions),target:r.target,enabled:r.enabled,original:r,name:r.name}));
// A 0.7.3 service with several destinations expands to multiple Mihomo
// lines. Preserve that service verbatim until its conditions are changed.
function manualRow(r){
 const matches=[];
 for(const [field,type] of Object.entries({domains:'DOMAIN-SUFFIX',exact_domains:'DOMAIN',keyword_domains:'DOMAIN-KEYWORD',regex_domains:'DOMAIN-REGEX',networks:'IP-CIDR'}))
   for(const v of list(r[field]))matches.push(type+','+v+(field==='networks'&&!v.includes('/')?(v.includes(':')?'/128':'/32'):''));
 for(const ref of list(r.geo_sources)){
   const id=ref.id.replace(/^preset-source:/,'');
   const prepared=ref.id==='preset-source:ru-available-only-inside'&&ref.category===id;
   matches.push(ref.category==='*'||prepared?'RULE-SET,'+id:(id==='meta:geosite'?'GEOSITE,':'GEOIP,')+ref.category);
 }
 if(r.conditions)matches.push(compile(r.conditions));
 const ports=list(r.port_matches).map(p=>'AND,((NETWORK,'+p.protocol+'),(DST-PORT,'+p.ports.split(/[,; ]+/).filter(Boolean).join('/')+'))');
 const terms=ports.length&&matches.length?ports.flatMap(p=>matches.map(m=>'AND,(('+p+'),('+m+'))')):ports.length?ports:matches;
 if(!terms.length)bad();
 return {match:terms.length===1?terms[0]:'OR,('+terms.map(t=>'('+t+')').join(',')+')',
    terms,target:r.target??'SELECTOR',enabled:r.enabled!==false,original:r,name:r.name};
}
const rowName=(r,tree,ctx,i)=>r.name&&!/^Правило \d+$/.test(r.name)?r.name:ruleTitle(tree,ctx,i);
const activeLines=rows=>rows.filter(r=>r.enabled).flatMap(r=>r.terms?r.terms.map(match=>encode({...r,match})):encode(r));
// IDs in the running configuration are scoped by the panel. Local editor keys
// travel with the row, including when its expression changes or it is disabled.
const newKey=()=>Array.from(crypto.getRandomValues(new Uint8Array(16)),b=>b.toString(16).padStart(2,'0')).join('');
const byBook=new WeakMap();
function uidFor(data,origin,scenario,index){
 const book=data?.rule_book;
 if(!book)return;
 let ids=byBook.get(book);
 if(!ids){
   ids=new Map();
   for(const [id,r] of Object.entries(book)){
     ids.set([r.origin,r.scenario||'',r.index??''].join(':'),id);
   }
   byBook.set(book,ids);
 }
 return ids.get([origin,scenario||'',index??''].join(':'));
}
function ruleRef(data,uid){
 if(!/^[a-f0-9]{32}$/.test(uid||''))return;
 const rec=data?.rule_book?.[uid];
 if(!rec)return;
 if(rec.origin==='rule'||rec.origin==='route')return {kind:rec.origin,id:rec.editor,name:rec.name};
 if(['rows','extra','default'].includes(rec.origin))return {kind:'scenarioRule',id:rec.scenario,name:rec.name};
 return {name:rec.name};
}
function totalCell(uid){
 const ref=ruleRef(state,uid),rec=state.rule_book?.[uid];
 const title=ref?.name||window.uiText?.('Правило вне текущей конфигурации')||'Правило вне текущей конфигурации';
 const node=el('span','',title);
 const host=el('div','');
 const owner=list(state.scenarios).find(s=>s.id===rec?.scenario);
 const text=[owner?.name,uid.slice(0,8)].filter(Boolean).join(' · ');
 const code=el('small','dim',text);code.title=uid;code.translate=false;
 const links=window.editorLinks;
 const link=!ref?.kind||!links||state.pending?node:ref.kind==='scenarioRule'?
    links.scenarioRule(ref.id,{rule_uid:uid,scenario_id:ref.id},title,node):links[ref.kind](ref.id,title,node);
 host.append(link,code);
 return host;
}
function bindMeter(node,uid){
 if(!uid)return;
 node.dataset.traffic='rule_ids';
 node.dataset.key=uid;
 node.title='ID · '+uid;
}
window.ruleIdentity={newKey,uidFor,ruleRef,totalCell,bindMeter};
const providerDoc=legacy=>legacy?.document||null;
const exportsToRouter=r=>(r.original||r.metadata)?.routeros_export===true;
const treeSize=c=>c.children?c.children.reduce((sum,k)=>sum+treeSize(k),0):1;
function context(data,key){
 const item=scopedView?.item||list(state.scenarios).find(s=>s.id===key)||{};
 const labels=new Map(sets);
 for(const [id,title] of Object.entries(data.rule_labels||{}))if(title&&!sets.has(id))labels.set(id,title);
 const namesBySet={'blocked-from-ru':'Сайты, заблокированные в России','blocked-for-ru':'Сайты, ограничивающие доступ из России','telegram-ip':'Сети Telegram','geoip-ru':'Сети России','ru-available-only-inside':'Сайты, доступные только из России','ru-whitelist-domain':'Белый список доменов','ru-whitelist-ip':'Белый список сетей'};
 for(const entry of list(data.scenario_geo))if(entry.preset&&namesBySet[entry.key]&&!data.settings?.geo_refs?.[entry.key])labels.set(entry.key,namesBySet[entry.key]);
 const providers=list(data.providers||data.network?.providers).map(id=>[id,labels.get(id)||id]);
 const names=new Map(list(data.targets).map(t=>[t.value,t.label||t.value]));
 for(const [id,title] of Object.entries({PASS:'Продолжить проверку',TRANSIT:'Через роутер',DIRECT:'Напрямую',REJECT:'Заблокировать',SELECTOR:'Основной маршрут',LOADBALANCE:'Общий пул VPN'}))names.set(id,title);
 function target(t){
   if(t==='CHANNEL-'+item.profile&&item.profile){
     return state.profiles_meta?.[item.id]?.group||item.name;
   }
   if(names.has(t))return names.get(t);
   const id=t.match(/^(?:PROFILE-PRIORITY|LAB)-([0-9a-f]{16})-PROFILE-/)?.[1];
   const p=list(state.scenarios).find(s=>id?s.id===id:'CHANNEL-'+s.profile===t&&!s.kind);
   if(!p)return t;
   const meta=state.profiles_meta?.[p.id],out=t.match(/PROFILE-OUT-(\d+)$/);
   if(out){
     const tag=Object.entries(meta?.names||{}).find(([,name])=>name===out[0]||name===t)?.[0];
     return tag||p.name+' · Сервер '+out[1];
   }
   return p.id===key?(meta?.group||p.name):[p.subscription,p.name,meta?.group].filter(Boolean).join(' · ');
 }
 return {item,labels,providers,target};
}
const privateNetworks=new Set('0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 127.0.0.0/8 169.254.0.0/16 172.16.0.0/12 192.168.0.0/16 224.0.0.0/4 240.0.0.0/4 255.255.255.255/32 ::1/128 fc00::/7 fe80::/10 ff00::/8'.split(' '));
function summary(c,ctx,full=false){
 if(!c)return 'Исходное выражение';
 const {kind:k,value:v,children:ch}=c;
 if(ch){
   if(k==='NOT')return 'Кроме ('+summary(ch[0],ctx,full)+')';
   const same=k==='OR'&&ch.every(x=>!x.children&&x.kind===ch[0].kind&&!!x.no_resolve===!!ch[0].no_resolve);
   const vals=full?ch:ch.slice(0,3);
   const more=vals.length<ch.length?' и ещё '+(ch.length-vals.length):'';
   if(same){
     const n=ch[0];
     if(!full&&n.kind==='IP-CIDR'&&ch.length===2&&ch.some(x=>x.value==='0.0.0.0/0')&&ch.some(x=>x.value==='::/0'))return 'Все адреса IPv4 и IPv6'+(n.no_resolve?' · без DNS':'');
     if(!full&&n.kind==='IP-CIDR'&&ch.some(x=>x.value==='10.0.0.0/8')&&ch.every(x=>privateNetworks.has(x.value)))return 'Локальные и служебные сети'+(n.no_resolve?' · без DNS':'');
     const prefix=({'IP-CIDR':'Сети назначения','SRC-IP-CIDR':'Сети источника','RULE-SET':'Наборы','DOMAIN':'Домены','DOMAIN-SUFFIX':'Домены с поддоменами'})[n.kind]||kinds.get(n.kind);
     return prefix+' · '+vals.map(x=>x.kind==='RULE-SET'?ctx.labels.get(x.value)||x.value:x.value).join(', ')+more+(n.no_resolve?' · без DNS':'');
   }
   return vals.map(x=>x.children&&x.kind!=='NOT'?'('+summary(x,ctx,full)+')':summary(x,ctx,full)).join(k==='AND'?' И ':' ИЛИ ')+more;
 }
 const rendered=k==='RULE-SET'?ctx.labels.get(v)||'Набор · '+v:k==='NETWORK'?v.toUpperCase():k==='PROTOCOL'&&v==='bittorrent'?'BitTorrent':
   (k==='IP-CIDR'&&v.includes(':')?'Сеть назначения IPv6':k==='SRC-IP-CIDR'&&v.includes(':')?'Сеть источника IPv6':kinds.get(k)||k)+' · '+v;
 return rendered+(c.no_resolve?' · без DNS':'');
}
// Titles identify the destination. Show the Boolean structure and all
// values in the expandable part instead of making users read a proxy rule.
function ruleTitle(tree,ctx,index){
 if(!tree)return 'Правило '+(index+1);
 if(tree.kind==='RULE-SET')return ctx.labels.get(tree.value)||tree.value;
 if(!tree.children)return summary(tree,ctx);
 const desc=summary(tree,ctx);
 if(desc.startsWith('Локальные и служебные сети'))return 'Локальные и служебные сети';
 if(desc.startsWith('Все адреса IPv4 и IPv6'))return 'Все адреса IPv4 и IPv6';
 const first=tree.children[0];
 if(tree.kind==='OR'&&tree.children.every(n=>n.kind===first.kind)){
   const title={'IP-CIDR':'Сети назначения','IP-CIDR6':'Сети IPv6','SRC-IP-CIDR':'Сети источника','RULE-SET':'Наборы правил','DOMAIN-SUFFIX':'Домены с поддоменами','DOMAIN':'Домены'}[first.kind];
   if(title)return title+' · '+tree.children.length;
 }
 return logic[tree.kind]+' · '+treeSize(tree);
}
function displayCondition(tree,ctx,title){
 const desc=summary(tree,ctx);
 if(tree.children){
   const details=join('details','sr-explain',el('summary','',desc===title?'Показать условия':desc.startsWith(title+' · ')?desc.slice(title.length+3)+' · Подробнее':desc),conditions(tree,ctx));
   return details;
 }
 return hint(desc===title?'':desc);
}
function describe(r,ctx){
 const tree=parse(r.match);
 return {tree,count:tree?treeSize(tree):'—',title:summary(tree,ctx),route:ctx.target(r.target)};
}
function matchInfo(r){
 const tree=parse(r.match);
 const panel=join('details','sr-code',el('summary','','Исходная строка Mihomo'),el('code','',encode(r)));
 if(!tree){panel.open=true;return join('div','stack',hint('Формат условия не поддерживает визуальную правку. Исходная строка сохранится без изменений.'),panel)}
 return panel;
}


// Keep template additions in their original positions in the wire format.
// A moved or edited row is no longer assumed to be a template addition.
function documentRows(data,settings,source){
 const doc=providerDoc(settings.legacy);
 const rows=doc?(doc.profile?doc.rules.map(manualRow):dataRows(doc)):(settings.routing||source).slice(0,-1).map(split);
 if(scopedView&&data===scopedView){
   rows.forEach((row,i)=>{
     const original=scopedView.applied[i];
     row.name=original.name;
     row.metadata=original;
   })
 }
 const before=[],after=[];
 const matches=(r,line)=>r?.enabled&&encode(r)===line&&(!r.original?.name||
   (/^legacy:\d+$/.test(r.original.id||'')&&/^Правило \d+$/.test(r.original.name)));
 if(data.panel_rules?.before&&matches(rows[0],source[0]))before.push(rows.shift());
 if(data.panel_rules?.after&&matches(rows.at(-1),source.at(-2)))after.push(rows.pop());
 return {rows,before,after};
}
function conditions(c,ctx){
 if(!c.children)return el('span','',summary(c,ctx,true));
 const first=c.children[0],simple=c.kind==='OR'&&c.children.every(n=>!n.children&&n.kind===first.kind&&!!n.no_resolve===!!first.no_resolve);
 const group=join('div','sr-group',el('b','',logic[c.kind]));
 if(simple&&first.kind!=='RULE-SET'){
   group.append(hint((kinds.get(first.kind)||first.kind)+(first.no_resolve?' · без DNS':'')));
   const values=el('div','sr-values');
   for(const n of c.children)values.append(el('span','',n.value));
   group.append(values);
 }else{
   const children=el('ul','');
   for(const n of c.children)children.append(join('li','',conditions(n,ctx)));
   group.append(children);
 }
 return group;
}
function appendix(parts,ctx){
 const outside=[...parts.before,...parts.after];
 const box=el('details','sr-appendix');
 box.hidden=!outside.length;
 box.append(el('summary','','Правила панели · '+outside.length));
 for(const r of outside){
   const desc=describe(r,ctx);
   const name=parts.before.includes(r)?'Перед правилами подписки':'Перед маршрутом по умолчанию';
   box.append(join('div','sr-edge',el('b','',name+' · '+desc.route),desc.tree?conditions(desc.tree,ctx):hint(desc.title),matchInfo(r)));
 }
 return box;
}

// Both views use the same validated rows. Only the scenario editor owns
// mutable state, available targets and serialization for the draft.
function ruleView(data,settings,source){
 const legacy=providerDoc(settings.legacy);
 const lines=settings.routing||source;
 const last=split(lines.at(-1)),initial=split(source.at(-1));
 if(last.match!=='MATCH'||initial.match!=='MATCH')throw Error('Завершите список правил строкой MATCH.');
 const parts=documentRows(data,settings,source),{rows}=parts;
 const complete=()=>[...parts.before,...rows,...parts.after];
 if(legacy&&JSON.stringify(activeLines(complete()).concat('MATCH,'+(legacy.profile?legacy.profile.fallback??initial.target:legacy.fallback)))!==JSON.stringify(lines))
   throw Error('Правила расходятся с документом 0.7.3. Измените их в параметрах или JSON.');
 const selected=settings.fallback==='inherit'&&last.target!==initial.target?last.target:settings.fallback;
 return {legacy,last,initial,parts,complete,selected};
}
let editor;
function ruleModel(data,settings,version){
 const {key,source}=version;
 const ctx=context({...data,settings},key),ordinary=!!ctx.item.kind;
 const {legacy,last,initial,parts,complete,selected}=ruleView(data,settings,source);
 const {rows}=parts;
 // A deleted preset stays removed across downloads. Its custom copies still
 // own their provider references, but never inherit the preset identifier.
 const removed=new Set(list(legacy?.profile?.removed_rules));
 // A plain routing row has no document yet. Keep its identity through moves
 // and toggles so that lazy conversion does not recreate names and metadata.
 const initialRows=new WeakSet(complete());
 const keys=settings.rule_keys?.rows?.length?settings.rule_keys:data.rule_keys;
 complete().forEach((row,i)=>{row.localKey=keys?.rows?.[i]});
 function restoreMetadata(document){
   if(!ordinary)return;
   const originals=new Map();
   for(const rule of document.rules){
     const key=manualRow(rule).match;
     if(!originals.has(key))originals.set(key,[]);
     originals.get(key).push(rule);
   }
   for(const row of complete()){
     if(!initialRows.has(row)||row.original)continue;
     const rule=originals.get(row.match)?.shift();
     if(rule)row.original=rule;
   }
 }
 function identifyPresets(listRows){
   if(!ordinary)return;
   const presets=new Set(source.map(s=>/^RULE-SET,([^,]+),/.exec(s)?.[1]).filter(Boolean));
   for(const r of listRows){
     const id=r.original?.id;
     const key=id?.startsWith('preset:')?id.split(':').at(-1):
       (!r.original||id?.startsWith('legacy:'))?/^RULE-SET,([^,]+)$/.exec(r.match)?.[1]:null;
     if(!key||!presets.delete(key))continue;
     r.preset=key;
     if(!r.original)r.metadata={id:'preset:'+key};
   }
 }
 identifyPresets(complete());
 const routes=new Set([...rows.map(r=>r.target),...source.map(s=>split(s).target),...version.targets.map(t=>t.value)]);
 const controls=[...routes].map(t=>[t,ctx.target(t)]);
 function read(selected,defaultEdited,changed){
   const fallback=defaultEdited&&selected!=='inherit'&&!version.targets.some(t=>t.value===selected)?'inherit':
      defaultEdited?selected:settings.fallback;
   const end=defaultEdited?(fallback==='inherit'&&selected!=='inherit'?selected:initial.target):last.target;
   const routing=activeLines(complete()).concat('MATCH,'+end);
   const meta=settings.legacy||version.generated;
   if(ordinary){
     if(!meta)return {routing,fallback};
     if(!changed&&!defaultEdited)return {routing,fallback,legacy:meta};
     const rules=complete().map((r,i)=>{
       if(r.original)return {...r.original,enabled:r.enabled,target:r.target,...(r.name?{name:r.name}:{})};
       const tree=parse(r.match);
       if(!tree)throw Error('Не удалось разобрать правило '+(i+1)+'.');
       const condition=tree.kind==='RULE-SET'&&!tree.no_resolve?
         {geo_sources:[{id:tree.value,category:'*',whole_file:true,file_based:true}]}:{conditions:tree};
       return {...r.metadata,name:rowName(r,tree,ctx,i).slice(0,100),target:r.target,enabled:r.enabled,...condition};
     });
     const doc=meta.document;
     if(!settings.legacy&&version.generated&&!version.originalLegacy&&
        JSON.stringify(rules)===JSON.stringify(doc.rules)&&
        JSON.stringify([...removed])===JSON.stringify(doc.profile.removed_rules)){
       return {routing,fallback};
     }
     return {routing,fallback,legacy:{...meta,document:{...doc,profile:{...doc.profile,fallback:end,removed_rules:[...removed]},rules}}};
   }
   if(!complete().some(r=>!r.enabled||exportsToRouter(r)||r.name||r.metadata?.id||r.original?.id)&&version.generated&&!version.originalLegacy&&
      JSON.stringify(meta?.document.dns_groups)===JSON.stringify(version.generated.document.dns_groups)){
     version.legacy=undefined;
     return {routing,fallback};
   }
   if(!meta)return {routing,fallback};
   if(!changed&&!defaultEdited)return {routing,fallback,legacy:meta};
   const rules=complete().map(r=>{
     // Keep the 0.7.3 condition tree even when switching a target or disabling a rule.
     const flags={target:r.target,enabled:r.enabled,...(r.name?{name:r.name}:{}),...(r.metadata?.id?{id:r.metadata.id}:{}),...(exportsToRouter(r)?{routeros_export:true}:{})};
     if(r.original)return {...r.original,...flags};
     const tree=parse(r.match);
     if(tree&&tree.kind!=='RULE-SET'&&compile(tree)===r.match)return {conditions:tree,...flags};
     return {match:r.match,...flags};
   });
   return {routing,fallback,legacy:{...meta,document:{...meta.document,rules,fallback:end}}};
 }
 async function ensureDocument(){
   if(!legacy&&!version.generated){
     // The 0.7.3 document already supports disabled rules and DNS inheritance.
     // Request its skeleton only on first disable, never write a draft here.
     const base={mode:settings.mode,upstreams:settings.upstreams,rules:[],fallback:'inherit'};
     const result=await window.moduleRun('scenario','legacy',{key,settings:base,internal:true});
     restoreMetadata(result.document);
     version.generated={document:result.document,upstreams:settings.upstreams};
   }
 }
 async function update(index,op,value){
   const r=rows[index];
   if(!r)throw Error('Список правил изменился. Откройте его заново.');
   if(op==='route'){
     if(r.match==='PROTOCOL,bittorrent'&&!['DIRECT','TRANSIT'].includes(value))
       throw Error('Для BitTorrent выберите прямой выход или маршрут через роутер.');
     if(exportsToRouter(r)&&['DIRECT','TRANSIT','PASS'].includes(value))
       throw Error('Сначала отключите передачу в RouterOS в редакторе правила.');
     r.target=value;
   }else if(op==='move'){
     if(!rows[value])throw Error('Соседнее правило недоступно.');
     [rows[index],rows[value]]=[rows[value],r];
   }else if(op==='toggle'){
     await ensureDocument();
     r.enabled=!r.enabled;
   }else if(op==='remove'){
     if(r.preset){await ensureDocument();removed.add(r.preset)}
     rows.splice(index,1);
   }
 }
 return {ctx,ordinary,parts,rows,complete,initial,routes,controls,removed,initialRows,restoreMetadata,
   identifyPresets,ensureDocument,read,update,selected};
}
const inheritedRoute=(ordinary,route)=>(ordinary?'Исходный маршрут · ':'Как у провайдера · ')+route;
function defaultChoices(restored,{ctx,ordinary,initial,controls,routes},t){
   restored.replaceChildren(new Option(inheritedRoute(ordinary,ctx.target(initial.target)),'inherit'),...controls.map(([t,l])=>new Option(l,t)));
   if(t!=='inherit'&&!routes.has(t))restored.add(new Option(ctx.target(t),t));
   restored.value=t;
 }
function ruleHead(){
 const head=el('div','sr-line sr-head');
 for(const name of ['Порядок','Условие','Записей','Маршрут','Статус'])head.append(el('span','',name));
 return head;
}
function ruleLine(card,count,enabled,{order,target,status,discard}){
 const row=join('div','sr-line'+(enabled?'':' sr-off'),order,card,el('span','sr-count',count),target,status);
 if(discard)row.append(discard);
 else row.classList.add('sr-static');
 return row;
}
function profileFields(i,r,model,previous,next,apply){
 const n=i+1;
 const icon=(glyph,name,fn,disabled=false)=>{
   const b=button(glyph,fn,disabled);b.title=name;b.setAttribute('aria-label',name+' · правило '+n);return b
 };
 const order=join('div','sr-move',icon('↑','Выше',()=>apply('move',previous),previous==null),
   icon('↓','Ниже',()=>apply('move',next),next==null));
 const target=select(model.controls,r.target);
 target.setAttribute('aria-label','Маршрут правила '+n);target.title=model.ctx.target(r.target);
 target.onchange=async()=>{
   const before=r.target,value=target.value;
   if(await apply('route',value))target.title=model.ctx.target(value);
   else target.value=before;
 };
 const status=button(r.enabled?'Включено':'Отключено',()=>apply('toggle'));status.className='sr-toggle';
 status.setAttribute('aria-pressed',String(r.enabled));status.setAttribute('aria-label','Правило '+n+' · '+status.textContent);
 const discard=icon('×','Удалить',()=>apply('remove'));discard.className='sr-delete';
 return {order,target,status,discard};
}
function makeEditor(data,settings,version){
 const {key,source}=version;
 const viewer=version.viewer;
 if(!source.length||settings.legacy&&!providerDoc(settings.legacy)){$('sr-geo').replaceChildren();return null}
 const model=ruleModel(data,settings,version);
 const {ctx,ordinary,parts,rows,complete,controls,removed,initialRows,restoreMetadata,identifyPresets}=model;
 async function ensureDocument(){
   const host=$('scenario-editor');
   try{host.inert=true;await model.ensureDocument()}finally{host.inert=false}
 }
 const restored=$('sr-default');
 let changed=false,pageIndex=0;
 const limit=40,valid=()=>editor?.version===version&&$('scenario-editor').open&&!stale(version);
 const refreshDefault=t=>defaultChoices(restored,model,t);
 refreshDefault(model.selected);
 let defaultEdited=false;
 restored.onchange=()=>{if(viewer){refreshDefault(model.selected);requireLogin();return}defaultEdited=true};
 function edit(i,draftCopy){
   const copy=!!draftCopy,prior=draftCopy||rows[i],add=!prior||copy;
   if(viewer&&add)return requireLogin();
   const r=prior||{match:'DOMAIN-SUFFIX,example.org',target:'SELECTOR',enabled:true};
   const tree=!prior?{kind:'DOMAIN-SUFFIX',value:''}:parse(r.match);
   const title=prior?rowName(r,tree,ctx,i):'';
   const d=modal(copy?'Создать копию правила':add?'Создать правило':'Правило '+(i+1)+' · '+title),target=select(controls,r.target);
   d.dialog.classList.add('sr-detail');
   if(version.ruleWarning)d.content.append(el('div','sr-warning',version.ruleWarning));
   const priorAnswer=(r.original||r.metadata)?.dns_answer||'auto';
   const defaults=add&&ordinary&&version.selectiveDNS&&$('dns-mode').value==='fake-ip'&&
     !(r.original||r.metadata)?.dns_answer?{preferred:version.preferred,domains:version.domainProviders}:null;
   const priorExport=exportsToRouter(r);
   const ipSets=new Set(list(data.scenario_geo).filter(s=>s.kind==='ipcidr'&&['mrs','inline'].includes(s.format)).map(s=>s.key));
   const ui=tree&&window.ruleForm.attach({condition:tree,scenarioDNS:ordinary,scenarioExport:true,ipSets,export:priorExport,
     blockedPreset:ctx.item.kind==='blocked',
     dns_answer:priorAnswer==='auto'?'':priorAnswer},ctx.providers,target,true,defaults);
   const name=el('input');name.maxLength=100;name.placeholder='По условиям правила';
   name.value=r.name||'';
   d.content.append(field('Название правила',name));
   if(copy)d.content.append(hint('Копия появится сразу после исходного правила. Проверьте условия и маршрут.'));
   if(ui)d.content.append(ui.root);
   else d.content.append(field('Маршрут',target));
   if(prior)d.content.append(matchInfo(r));
   if(viewer){
     // Keep the native rule form, including its alternate representations.
     // No save, clone, draft or mutation callbacks are installed here.
     window.ruleForm.prepareDialog(d);
     d.buttons.append(button('Закрыть',d.close),button('Изменить',requireLogin));
     viewer.attachEntries(d.content,providerIds(tree),ctx.labels);
     viewer.protectForm(d.content);
     d.open();
     return
   }
   function collect(){
     if(!valid())throw Error('Откройте сценарий повторно.');
     const result=ui?.read(),answer=ui?result.dns_answer||'auto':priorAnswer;
     const match=ui?compile(result.condition):r.match;
     if(tree&&!parse(match))bad();
     if(match==='PROTOCOL,bittorrent'&&!['DIRECT','TRANSIT'].includes(target.value))throw Error('Для BitTorrent выберите прямой выход или маршрут через роутер.');
     return {match,answer,named:name.value.trim(),publish:ui?result.export===true:priorExport};
   }
   function snapshot({match,answer,named,publish}){
     const entry={...(prior&&match===r.match?r:{}),match,target:target.value,enabled:r.enabled,name:named};
     if(prior&&!entry.original){
       const source=r.original||r.metadata||{};
       entry.metadata={};
       for(const k of ['id','dns_answer','routeros_export']){
         if(Object.hasOwn(source,k))entry.metadata[k]=source[k];
       }
     }
     if(ordinary&&r.preset)entry.preset=r.preset;
     const key=entry.original?'original':'metadata';
     const record={...entry[key]};
     if(ordinary&&answer!==priorAnswer)record.dns_answer=answer;
     if(ordinary&&entry.original&&!named)entry.name=ruleTitle(tree,ctx,i).slice(0,100);
     if(!ordinary)delete record.name;
     if(publish)record.routeros_export=true;
     else if(priorExport){
       if(ordinary)record.routeros_export=null;
       else delete record.routeros_export;
     }
     entry.localKey=add?newKey():r.localKey;
     entry[key]=record;
     return entry;
   }
   d.save(add?'Добавить в сценарий':'Готово',async()=>{
     const values=collect();
     const {match,answer,named,publish}=values;
     if(add||publish!==priorExport||match!==r.match||target.value!==r.target||named!==(r.name||'')||answer!==priorAnswer){
       if(add&&complete().length>=2047)throw Error('Достигнут предел правил.');
       if(copy||publish||named||ordinary&&(answer!=='auto'||r.preset))await ensureDocument();
       if(!valid()||!d.dialog.open)throw Error('Откройте сценарий повторно.');
       const entry=snapshot(values);
       if(copy)rows.splice(i+1,0,entry);else rows[i]=entry;
       changed=true;render(copy?i+1:i);
     }
   });
   window.ruleForm.prepareDialog(d,add?null:()=>{
     if(complete().length>=2047)throw Error('Достигнут предел правил.');
     const entry=snapshot(collect());
     const identity=window.ruleForm.identity(entry.name||title);
     entry.name=identity.name;
     entry[entry.original?'original':'metadata'].id=identity.id;
     delete entry.preset;
     edit(i,entry);
     d.close();
   });
   d.open();
 }
 async function applyAt(i,op,value){
   if(viewer){requireLogin();return false}
   if(!valid())return editorError('Откройте сценарий повторно.');
   const host=$('scenario-editor');
   try{
     if(op==='toggle'||op==='remove')host.inert=true;
     await model.update(i,op,value);
     host.inert=false;
     if(!valid())return false;
     changed=true;editorError();
     if(op!=='route')render(op==='move'?value:Math.max(0,Math.min(i,rows.length-1)));
     return true
   }catch(e){if(valid())editorError(e.message);return false}
   finally{host.inert=false}
 }
 function render(focus){
   if(focus!=null)pageIndex=Math.floor(focus/limit);
   pageIndex=Math.max(0,Math.min(pageIndex,Math.ceil(rows.length/limit)-1));
   const start=pageIndex*limit;
   geo.render(complete());
   const body=$('sr-rows');
   body.replaceChildren();
   text('sr-total',rows.filter(r=>r.enabled).length+' из '+rows.length);
   $('sr-add').disabled=complete().length>=2047;
   $('sr-pages').hidden=rows.length<=limit;
   $('sr-prev').disabled=!start;$('sr-next').disabled=start+limit>=rows.length;
   text('sr-position',(start+1)+'–'+Math.min(start+limit,rows.length)+' из '+rows.length);
   if(rows.length)body.append(ruleHead())
   else body.append(empty('Для всего трафика используется маршрут по умолчанию.'));
   rows.slice(start,start+limit).forEach((r,j)=>{
     const i=start+j,n=i+1,{tree,title,count}=describe(r,ctx);
     const name=rowName(r,tree,ctx,i);
     const link=button(n+'. '+name,()=>edit(i));link.className='sr-link';
     if(title!==name)link.append(hint(title));link.title=title;
     if(exportsToRouter(r))link.append(hint(r.enabled?'RouterOS · IPv4':'RouterOS · отключено'));
     const fields=profileFields(i,r,model,i?i-1:null,i+1<rows.length?i+1:null,(op,value)=>applyAt(i,op,value));
     body.append(ruleLine(link,count,r.enabled,fields));
     if(i===focus)link.focus({preventScroll:true});
   });
   if(focus!=null)body.querySelector('.sr-link:focus')?.scrollIntoView({block:'nearest'});
 }
 const geo=window.scenarioGeo(data,settings,version,ctx,viewer?false:ordinary,()=>complete(),r=>{
   if(complete().length>=2047)throw Error('Достигнут предел правил.');
   rows.push(r);changed=true;render(rows.length-1);
 },()=>render());
 $('sr-add').onclick=()=>edit(rows.length);
 $('sr-reset').textContent=ordinary?'Вернуть исходные правила':'Вернуть правила провайдера';
 $('sr-prev').onclick=()=>render((pageIndex-1)*limit);
 $('sr-next').onclick=()=>render((pageIndex+1)*limit);
 $('sr-reset').onclick=()=>{
   if(viewer)return requireLogin();
   const original=documentRows(data,{},source);
   rows.splice(0,rows.length,...original.rows);
   parts.before=original.before;parts.after=original.after;
   removed.clear();identifyPresets(complete());
   if(ordinary&&version.generated){
     for(const r of complete())initialRows.add(r);
     restoreMetadata(version.generated.document);
   }
   $('sr-panel-rules').replaceChildren(appendix(parts,ctx));
   refreshDefault('inherit');defaultEdited=true;changed=true;render(0);
 };
 $('sr-panel-rules').replaceChildren(appendix(parts,ctx));
 render();
 return {version,parts,keys:()=>complete().map(r=>r.localKey??=newKey()),read:()=>({...model.read(restored.value,defaultEdited,changed),...geo.read()}),open(index){
   if(index==='add')edit(rows.length);
   else if(rows[index]){render(index);edit(index)}
   else restored.focus()
 }};
}
function fill(data,settings,version){
 editor=makeEditor(data,settings,version);
 version.ruleSettings=settings;
 $('sr-panel').hidden=!editor;$('sr-raw').hidden=!!editor;
 $('fallback').parentElement.hidden=!!editor;
 $('dns-mode').parentElement.classList.toggle('sr-wide',!!editor);
}

// Mihomo reports compound rules as Logic.Payload(), while the applied view
// stores the original comma-separated expression. Compare the entire tree.
function matchesCondition(match,ref){
 if(!ref?.kind||typeof ref.payload!=='string')return false;
 const kind=strip(match).split(',')[0],payload=strip(match).slice(kind.length+1);
 const normalize=k=>k.replaceAll('-','').toUpperCase().replace(/^IPCIDR6$/,'IPCIDR');
 if(normalize(kind)!==normalize(ref.kind))return false;
 function display(c){
   if(!c.children)return c.kind==='NETWORK'?c.value.toLowerCase():c.value;
   const children=c.children.map(n=>'('+normalize(n.kind)+','+display(n)+')');
   return '('+(c.kind==='NOT'?'!':'')+children.join(c.kind==='AND'?' && ':' || ')+')';
 }
 if(payload!==ref.payload){
   const tree=isGroup(kind)&&parse(match);
   if(tree){
     const canonical=val=>val.replace(/\(([A-Za-z0-9-]+),/g,(_,k)=>'('+normalize(k)+',');
     if(canonical(ref.payload)!==display(tree))return false;
   }else if(!['NETWORK','DOMAIN','DOMAIN-SUFFIX','DOMAIN-KEYWORD'].includes(kind)||payload.toLowerCase()!==ref.payload.toLowerCase())return false;
 }
 return true;
}
function matchesApplied(rule,ref){
 return !!rule&&rule.target===ref.target&&matchesCondition(rule.type+','+(rule.payload??''),ref);
}

// Only undo the exact wrapper added by network/domain.rs. A historical
// decision, personal table or different target must not open another rule.
function scenarioSet(data,ref){
 if(!ref||ref.table||data.pending||ref.scenario_id!==data.active||!Number.isSafeInteger(ref.index))return;
 const net=data.network||{},settings=data.settings||{};
 const pos=ref.index-1-(net.route_start||0)-list(net.route_owners).length-list(settings.rules).length;
 const line=list(settings.routing||data.source_rules)[pos];
 if(typeof line!=='string'||!/^RULE-SET,[^,]+,[^,]+(?:,no-resolve)?$/.test(line))return;
 const {match,target}=split(line);
 if(target!==ref.target)return;
 const applied=list(data.rules)[ref.index-1];
 if(!matchesApplied(applied,ref))return;
 const excluded=applied.type==='AND';
 if(excluded){
   if(applied.payload!=='((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),('+match+'))')return;
 }else if(!matchesCondition(match,ref))return;
 const tree=parse(match);
 if(!tree)return;
 const preset=list(data.scenario_geo).some(s=>s.preset&&s.key===tree.value)&&!settings.geo_refs?.[tree.value];
 return {match,excluded,preset,name:ruleTitle(tree,context(data,data.active),pos)};
}

// A Mihomo row number is not an editor index. Protected and client rules
// precede the main body, disabled rows take no slot, and a legacy service can
// emit several conditions. The personal table already starts at the body.
function locateRule(item,ref){
 const settings=draftEdit.ruleSettings,lines=settings.routing||draftEdit.source;
 const parts=editor?.parts||{rows:lines.slice(0,-1).map(split),before:[],after:[]};
 if(ref.rule_uid){
   const rec=draftEdit.context.rule_book?.[ref.rule_uid];
   if(!rec||rec.scenario!==item.id||ref.scenario_id&&ref.scenario_id!==item.id)return null;
   if(rec.origin==='default')return {index:'default'};
   if(rec.origin==='extra')return list(settings.rules)[rec.index]?{index:rec.index,extra:true}:null;
   const index=rec.index-parts.before.length;
   return rec.origin==='rows'&&parts.rows[index]?{index}:null;
 }
 if(ref.id){
   const hits=parts.rows.flatMap((r,i)=>(r.original||r.metadata)?.id===ref.id?[i]:[]);
   return hits.length===1?{index:hits[0]}:null;
 }
 const mapping=list(settings.rules).map((_,index)=>({index,extra:true}));
 const append=(r,position)=>{
   if(r.enabled)for(let n=0;n<(r.terms?.length??1);n++)mapping.push(position);
 };
 parts.before.forEach(r=>append(r,null));
 parts.rows.forEach((r,index)=>append(r,{index}));
 parts.after.forEach(r=>append(r,null));
 mapping.push({index:'default'});
 const raw=list(settings.rules).map(r=>r.type+','+r.payload+','+r.target+(r.type==='IP-CIDR'?flag:'')).concat(lines);
 if(mapping.length!==raw.length)return null;
 if(ref.line){
   const pos=raw.indexOf(ref.line);
   return pos>=0&&pos===raw.lastIndexOf(ref.line)?mapping[pos]:null;
 }
 if(!Number.isSafeInteger(ref.index)||ref.index<1||!ref.kind||typeof ref.payload!=='string'||!ref.target)return null;
 const net=state.network||{},personal=!!ref.table;
 if(!personal&&selectedKey()!==item.id)return null;
 const pos=ref.index-1-(personal?0:(net.route_start||0)+list(net.route_owners).length);
 if(!mapping[pos])return null;
 const {match,target}=split(raw[pos]);
 const kind=strip(match).split(',')[0];
 if(!matchesCondition(match,ref)){
   // A global domain exclusion wraps one source rule, without adding a row.
   const origin=scenarioSet(state,ref);
   if(personal||!origin?.excluded||origin.match!==match)return null;
 }
 const expected=kind==='MATCH'&&settings.fallback&&settings.fallback!=='inherit'?settings.fallback:target;
 const group=state.personal?.[item.id];
 const rebound=personal&&group&&(expected==='SELECTOR'||group.profile&&expected==='CHANNEL-'+group.profile)
   &&list(group.channels).includes(ref.target);
 return expected===ref.target||rebound?mapping[pos]:null;
}

function openAt(index,extra=false){
 if(extra){
   $('extra-block').open=true;
   $('extra-rules').children[index]?.querySelector('input')?.focus();return
 }
 if(editor?.version===draftEdit)editor.open(index);
 else if(index==='default')$('fallback').focus();
 else if(typeof index==='number'){
   const raw=draftEdit.ruleSettings.routing||draftEdit.source,area=$('scenario-routing');
   $('sr-raw').open=true;area.focus();
   const from=raw.slice(0,index).reduce((n,line)=>n+line.length+1,0);
   area.setSelectionRange(from,from+raw[index].length);
 }
}
let opening=false;
async function openRule(key,ref){
 const item=list(state.scenarios).find(row=>row.id===key),host=$('scenario-editor');
 if(!item?.name||!ref||opening||busy||host.open)return false;
 opening=true;
 try{
   const version=state.revision;
   await openSettings(item);
   if(state.revision!==version||!host.open||draftEdit?.key!==key||stale(draftEdit))return false;
   const position=locateRule(item,ref);
   if(!position){
     editorError('Не удалось однозначно определить правило в текущем сценарии. Проверьте список правил.');
     return false;
   }
   openAt(position.index,position.extra);return true;
 }catch(e){if(host.open)editorError(e.message);else toast(e.message,true);return false}
 finally{opening=false}
}

// The list is built from the editable document, including disabled rows.
// The flattened running config is available separately for diagnostics.
let chosen='',preview=null,epoch='',requestId=0,member='*';
const clientKey=row=>/^SCENARIO:([0-9a-f]{16})(?::|$)/.exec(row?.route)?.[1];
function warning(key){
 const assigned=list(state.network?.clients).filter(c=>clientKey(c)===key);
 if(!assigned.length)return '';
 return 'Изменения правил сценария затронут всех его участников.'+
   (key===selectedKey()?' Сценарий также основной.':'')+' Персональных назначений · '+assigned.length;
}
const selectedKey=()=>state.planned||state.active;
function link(title,fn){
 const b=button(title,fn);b.className='sr-link';b.setAttribute('aria-haspopup','dialog');return b;
}
async function inspect(key){
 const serial=++requestId;
 chosen=key;preview=null;rulePage=0;
 searchToken++;searchView=null;
 const loading=$('sr-loading');
 loading.hidden=true;
 if(key===selectedKey()&&member==='*'){rules();return}
 loading.hidden=false;
 $('sr-rule-body').hidden=true;
 $('sr-new').disabled=true;
 $('sr-add-service').disabled=true;
 $('sr-lookup').disabled=true;
 text('sr-scope','');text('rule-count','');text('sr-result','');
 try{
   const data=await window.moduleRun('scenario','inspect',{key,...(member==='*'?{}:{client:member})});
   if(serial!==requestId)return;
   preview=data;
 }catch(e){
   if(serial!==requestId)return;
   member='*';chosen=selectedKey();toast(e.message,true);
 }
 if(serial===requestId){loading.hidden=true;$('sr-lookup').disabled=false;rules()}
}
function setupPicker(){
 if(scopedView)return true;
 const key=selectedKey(),picker=$('sr-choose');
 const client=$('sr-client');
 const members=window.ruleMembers.choices(state);
 const assignments=new Map(list(state.network?.clients).filter(c=>clientKey(c)).map(c=>[c.id,clientKey(c)]));
 const stamp=JSON.stringify([state.revision,key,state.active,[...members],[...assignments]]);
 if(epoch!==stamp){
   epoch=stamp;requestId++;preview=null;
   const prior=chosen;
   const choices=list(state.scenarios);
   picker.replaceChildren(...choices.map(p=>new Option([p.subscription,p.name].filter(Boolean).join(' · ')+
      (p.id===key&&p.id!==state.active?' · Черновик':p.id===state.active?' · Действует':''),p.id)));
   picker.onchange=()=>inspect(picker.value);
   if(!assignments.has(member))member='*';
   client.replaceChildren(...[...members].map(([id,name])=>new Option(id==='*'?'Общие':name,id)));
   client.onchange=()=>{
     member=client.value;
     picker.disabled=member!=='*';
     picker.value=assignments.get(member)||selectedKey();
     inspect(picker.value);
   };
   client.value=member;
   picker.disabled=member!=='*';
   chosen=key;
   $('sr-loading').hidden=true;
   if(member!=='*'){
     picker.value=assignments.get(member);inspect(picker.value);return false;
   }
   if(prior&&prior!==key&&prior!==state.active&&choices.some(p=>p.id===prior)){
     picker.value=prior;inspect(prior);return false;
   }
 }
 client.value=member;
 picker.disabled=member!=='*';
 picker.value=chosen;
 return member==='*'&&chosen===key||!!preview;
}
let searchToken=0,searchView=null;
function setupLookup(key,version,q,ctx){
 const status=$('sr-result'),b=$('sr-lookup');
 const id=JSON.stringify([member,key,version,q]);
 if(searchView?.id!==id){
   searchToken++;searchView=null;status.textContent='';status.classList.remove('negative');b.disabled=false;
 }
 b.textContent=q?'Искать в наборах':'Размеры наборов';
 b.onclick=async()=>{
   const token=++searchToken;
   b.disabled=true;status.classList.remove('negative');status.textContent='Проверяю локальные наборы…';
   searchView={id,pending:true};
   try{
     const answer=scopedView?await window.guestAccess.api('lookup?'+new URLSearchParams({q})):
       await window.moduleRun('scenario','lookup',{key,query:q});
     if(token!==searchToken||version!==state.revision||key!==chosen)return;
     searchView={id,answer};
     const names=ids=>ids.map(k=>ctx.labels.get(k)||k).join(', ');
     const failed=list(answer.unavailable),matches=list(answer.matches);
     const result=q?(matches.length?'Адрес найден в наборах · '+names(matches):'В проверенных наборах совпадений нет.'):'Проверено наборов · '+Object.keys(answer.counts).length;
     status.textContent=result+(failed.length?' Не удалось проверить · '+names(failed):'');
     rulePage=0;rules();
   }catch(e){if(token===searchToken){searchView={id};status.classList.add('negative');status.textContent=e.message}}
   finally{if(token===searchToken)b.disabled=false}
 };
 $('rule-search').onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();b.click()}};
 return searchView?.answer;
}
function providerIds(c){
 if(!c)return [];
 if(c.children)return c.children.flatMap(providerIds);
 return c.kind==='RULE-SET'?[c.value]:[];
}
function renderRules(q,offset,limit){
 if(!setupPicker())return;
 const key=chosen,personal=member!=='*',external=!scopedView&&(personal||key!==selectedKey());
 const data=scopedView||(external?preview:state);
 const version=state.revision;
 const settings=data.draft||data.settings||{};
 const source=list(data.source_rules),ctx=context({...data,settings},key),item=ctx.item;
 const participants=scopedView?null:window.ruleMembers.choices(state);
 const services=scopedView?[]:list(state.network?.rules).map((row,index)=>({row,index}))
   .filter(({row})=>window.ruleMembers.list(row).includes(member));
 const lookup=setupLookup(key,version,q,ctx);
 const supported=source.length&&(!settings.legacy||providerDoc(settings.legacy));
 const raw=settings.routing||source;
 $('sr-rule-body').hidden=false;
 const serviceUI=scopedView?{create:requireLogin,copy:requireLogin}:state.network&&window.serviceRuleActions?.(state,personal?{id:member,data}:null);
 $('sr-add-service').disabled=!serviceUI;
 $('sr-add-service').classList.toggle('primary',personal);
 $('sr-new').classList.toggle('primary',!personal);
 $('sr-add-service').onclick=()=>serviceUI?.create();
 const owner=member;
 const guard=()=>owner===member&&key===chosen&&state.revision===version&&!busy;
 const open=async(index,extra=false)=>{
   if(scopedView)return openScopedEditor(index);
   if(!guard())return;
   await openSettings(item);
   if(!guard()||!$('scenario-editor').open||draftEdit?.key!==key)return;
   if(index!==undefined)openAt(index,extra);
 };
 $('sr-new').hidden=!supported;$('sr-new').disabled=false;
 $('sr-new').onclick=()=>open('add');
 $('sr-scope').classList.toggle('warning',personal);
 if(scopedView?.fixed){
   text('sr-scope','Показаны правила общего сценария. Для этого IP задан фиксированный маршрут.');
 }else if(personal){
   text('sr-scope',[state.pending&&'Показан черновик.',data.client_effective===false&&'Назначение отключено или полностью перекрыто.',warning(key)].filter(Boolean).join(' '));
 }else if(external||state.pending){
   const prefix=external?'Просмотр без переключения. Сейчас действует':'Показан черновик. Сейчас действует';
   const title=label(current());
   $('sr-scope').replaceChildren(el('span','',prefix),' ',window.editorLinks?.scenario(state.active,title)??title,'.');
 }else text('sr-scope','Первое совпадение определяет маршрут. Для сетей учитываются метрика и длина префикса.');
 if(!stamp('rule-table',[member,key,version,epoch,state.pending,q,offset,settings,source,services,data.rule_labels,data.rules,lookup]))return;
 const blocks=[];
 const scenarioName=[item.subscription,item.name].filter(Boolean).join(' · ');
 const listHost=$('rule-table');
 let view;
 try{
   if(supported)view=ruleView(data,settings,source);
 }catch(e){listHost.replaceChildren(el('div','warning',e.message));$('pager').hidden=true;$('sr-diagnostics').replaceChildren();text('rule-count','');return}
 const parts=view?.parts||{rows:[],before:[],after:[]};
 const fallback=settings.fallback;
 const target=fallback&&fallback!=='inherit'?fallback:view?.last.target||(raw.length?split(raw.at(-1)).target:null);
 const add=(name,rule,origin,index,detail={})=>{
   const fallback=origin==='default';
   const tree=detail.tree||(!fallback&&parse(rule.match));
   const desc=fallback?'Остальной трафик':summary(tree,ctx);
   const full=tree?summary(tree,ctx,true):desc;
   const number=blocks.length+1;
   const matchIds=providerIds(tree);
   const inSet=matchIds.some(k=>lookup?.matches?.includes(k));
   if(origin==='profile')name=rowName(rule,tree,ctx,index);
   const route=personal&&rule.target==='SELECTOR'?'Маршрут клиента':ctx.target(rule.target),count=tree?treeSize(tree):'—';
   const text=[number,name,desc,full,rule.match,route,rule.target,origin==='shared'?(personal?'Личные': 'Общие'):scenarioName,
     rule.enabled?'Включено':'Отключено'].join(' ').toLowerCase();
   blocks.push({number,name,rule,origin,index,detail,fallback,tree,desc,route,count,text,matchIds,inSet});
 };
 services.forEach(({row:v,index},i)=>add(v.name||'Правило '+(i+1),{target:v.target,enabled:v.enabled,match:JSON.stringify(v.condition)},'shared',index,{tree:v.condition,service:v,number:i+1}));
 list(settings.rules).forEach((v,i)=>add('Дополнение '+(i+1),{target:v.target,enabled:true,match:v.type+','+v.payload},'extra',i));
 const rows=supported?parts.rows:raw.slice(0,-1).map(split);
 rows.forEach((r,i)=>add('Правило '+(i+1),r,'profile',i));
 if(target)add('0.0.0.0/0',{target,enabled:true,match:'MATCH'},'default','default');
 const found=blocks.filter(r=>!q||r.text.includes(q)||r.inSet||r.tree&&conditionMatches(r.tree,q));
 const shared=found.filter(r=>r.origin==='shared').map(r=>r.index);
 const pages=Math.max(1,Math.ceil(found.length/limit));
 rulePage=Math.max(0,Math.min(pages-1,Math.floor(offset/limit)));
 const start=rulePage*limit;
 const content=document.createDocumentFragment();
 const labels={shared:personal||scopedView?.personal?'Ручные правила клиента':'Общие правила',extra:'Дополнительные правила',profile:'Правила сценария'};
 let section='';
 for(const r of found.slice(start,start+limit)){
   const {name,rule,origin,index,detail,fallback,tree,desc,route,count}=r;
   const common=origin==='shared';
   const click=common?()=>serviceUI.edit(detail.service):()=>open(index,origin==='extra');
   if(fallback){
     const label=link('Маршрут по умолчанию · остальной трафик',click);
     label.dataset.origin=origin;
     const inherited=view&&view.selected==='inherit';
     const dest=el('span','sr-route',inherited?inheritedRoute(!!item.kind,route):route);
     const preview=join('div','sr-preview',label);
     const uid=uidFor(data,'default',key);
     if(uid){const meter=hint('');bindMeter(meter,uid);preview.append(meter)}
     content.append(join('div','sr-default',preview,dest));
     continue;
   }
   const group=scopedView?scopedGroup(rule):origin;
   if(section!==group){
     section=group;
     content.append(el('h3','sr-section',labels[group]),ruleHead());
   }
   const title=link(common?detail.number+'. '+name:name,click);
   title.title=desc;title.dataset.origin=origin;
   if(common||rule.name)title.classList.add('sr-user-name');
   const card=join('div','sr-preview',title);
   if(tree&&(desc!==name||tree.children))card.append(displayCondition(tree,ctx,name));
   if(!tree&&!common)card.append(matchInfo(rule));
   if(r.inSet)card.append(el('small','positive','Найдено в наборе'));
   const known=r.matchIds.filter(k=>Number.isSafeInteger(lookup?.counts?.[k]));
   if(known.length)card.append(hint('Записей в наборах · '+known.map(k=>fmt(lookup.counts[k])).join(' / ')));
   let fields;
   if(common){
     fields=serviceUI.row(detail.service,index,shared);
     const ids=window.ruleMembers.list(detail.service);
     if(ids.length>1){
       const names=ids.map(id=>participants.get(id)||id);
       const audience=hint('Участники · '+names.slice(0,3).join(', ')+(ids.length>3?' +'+(ids.length-3):''));
       audience.classList.add('sr-audience');audience.title=names.join(', ');card.append(audience);
     }
     if(detail.service.dns_answer)card.append(hint('DNS · '+({auto:'Автоматически','real-ip':'Реальный IP','fake-ip':'FakeIP'})[detail.service.dns_answer]));
     if(fields.router.tagName==='BUTTON')card.append(fields.router);
     card.append(fields.meter);
   }else{
     const uid=uidFor(data,origin==='extra'?'extra':'rows',key,origin==='extra'?index:index+parts.before.length);
     if(uid){const meter=hint('');bindMeter(meter,uid);card.append(meter)}
     const status=badge(rule.enabled?'Включено':'Отключено',rule.enabled?'positive':'dim');
     status.classList.add('sr-status');
     fields={order:el('span','sr-index',index+1),target:el('span','sr-route',route),status};
     if(exportsToRouter(rule))card.append(hint(rule.enabled?'RouterOS · IPv4':'RouterOS · отключено'));
     if(origin==='profile'&&view&&tree&&serviceUI){
       const copy=button(personal||scopedView?.personal?'В ручные':'В общие',()=>serviceUI.copy(tree,rule.target,name));
       copy.className='link';copy.title='Создать отключённое ручное правило по образцу';
       (card.querySelector('.sr-explain')||card).append(copy);
     }
   }
   content.append(ruleLine(card,count,rule.enabled,fields));
 }
 listHost.replaceChildren(found.length?content:empty(q?'По запросу ничего не найдено':'У сценария нет правил.'));
 const manual=scopedView?rows.filter(r=>scopedGroup(r)==='shared').length:services.length;
 text('rule-count',q?'Найдено '+fmt(found.length)+' из '+fmt(blocks.length):'Правил сценария · '+fmt(scopedView?rows.length-manual:rows.length)+'   ·   '+(personal||scopedView?.personal?'Ручных':'Общих')+' · '+fmt(manual));
 $('pager').hidden=pages===1;$('prev').disabled=!rulePage;$('next').disabled=rulePage>=pages-1;
 text('position','Страница '+(rulePage+1)+' из '+pages);
 if(stamp('sr-diagnostics',[member,key,version,data.rules,settings])){
   const run=list(data.rules);
   const extra=appendix(parts,ctx);
   const spec=join('details','sr-appendix',el('summary','','Итоговые правила Mihomo · '+run.length));
   spec.append(el('pre','',run.map(v=>v.type+(v.payload?','+v.payload:'')+','+v.target+(v.no_resolve?flag:'')).join('\n')));
   $('sr-diagnostics').replaceChildren(extra,spec);
 }
}

window.addEventListener('DOMContentLoaded',()=>window.panelI18n?.add({
 'Показаны правила общего сценария. Для этого IP задан фиксированный маршрут.':'Showing shared scenario rules. This IP has a fixed route.',
 'Правила для':'Rules for','Общие':'Shared','Общее':'Shared','Участники':'Participants',
 'Маршрут клиента':'Client route','Убрать':'Remove','Ручных':'Manual','Общих':'Shared',
 'Ручные правила клиента':'Client rules','Общие правила':'Shared rules','Правил сценария':'Scenario rules',
 'Имя или адрес':'Name or address','Показать участников':'Show participants','Нет подходящих участников':'No matching participants',
 'Добавить правило':'Add rule','Создать ручное правило':'Create manual rule','В ручные':'Copy to client rules',
 'Домен, IP или условие':'Domain, IP or condition','Создать отключённое ручное правило по образцу':'Create a disabled manual copy',
 'Изменения правил сценария затронут всех его участников.':'Changes to scenario rules affect everyone using this scenario.',
 'Сценарий также основной.':'This is also the primary scenario.',
 'Персональных назначений':'Personal assignments','Назначение отключено или полностью перекрыто.':'This assignment is disabled or fully shadowed.',
 'Выберите хотя бы одного участника.':'Select at least one participant.',
 'Выберите хотя бы одного участника правила':'Select at least one rule participant',
 'Правило проверяется перед правилами персонального сценария.':'This rule runs before the personal scenario rules.',
 'Изменения этого правила действуют для всех выбранных участников.':'Edits to this rule affect every selected participant.',
 'Общее правило действует для клиентов с общим сценарием.':'Shared rules apply to clients using the shared scenario.',
 'Правило будет удалено у всех выбранных участников.':'This removes the rule for all participants.',
 'Проверьте участников правила':'Check the rule participants',
 'Участник правила указан дважды':'Duplicate rule participant',
 'Ответ DNS определяется отдельно для каждого сценария.':'Each scenario determines its own DNS response.',
 'Для персональных правил используется маршрут клиента. Передача сетей в RouterOS отключена.':'Personal rules use the client route. RouterOS network export is disabled.',
 'Действуют правила и DNS выбранного сценария. Ручные правила применяются только при явном выборе этого клиента.':'The selected scenario supplies rules and DNS. Only manual rules assigned to this client apply.',
 'Клиент указан в правиле. Измените участников правила перед удалением клиента или снятием сценария':'Remove this client from its rules before deleting the client or unassigning the scenario',
 'Передача сетей в RouterOS доступна только при участнике «Общее»':'Include Shared to export networks to RouterOS',
 'Просмотр без переключения. Сейчас действует':'Preview only. Active scenario',
 'Показан черновик. Сейчас действует':'Showing draft. Active scenario',
 'Не удалось однозначно определить правило в текущем сценарии. Проверьте список правил.':'Could not identify the rule in the current scenario. Check the rule list.',
 'Сверху вниз до первого совпадения. Нажмите на условие, чтобы изменить его. Записи — отдельные условия внутри правила.':'Rules run in order until the first match. Select a condition to edit it. Entries count individual conditions.',
 'Вернуть правила провайдера':'Restore provider rules','Записей':'Entries','Порядок':'Order',
 'Маршрут по умолчанию · остальной трафик':'Default route · remaining traffic','Остальной трафик':'Remaining traffic',
 'Создать правило':'Create rule','Добавить в сценарий':'Add to scenario','Исходная строка Mihomo':'Original Mihomo rule',
 'Открыть в сценарии':'Open in scenario','Любое из условий':'Any condition','Все условия':'All conditions',
 'Формат условия не поддерживает визуальную правку. Исходная строка сохранится без изменений.':'Visual editing is unavailable for this expression. Its source will be preserved.'
}));
// Adapt only the server-projected applied rows to the same page and editor.
// The raw diagnostics include system guards. They are never editable rows.
function scopedGroup(rule){
 const origin=rule.metadata?.origin;
 return origin==='rule'||origin==='route'?'shared':origin==='extra'?'extra':'profile'
}
function showScoped(v){
 if(!window.guestAccess||!$('guest-rules')?.open)return;
 const wire=list(v.rules);
 const applied=wire.filter(r=>r.origin!=='system');
 const last=applied.at(-1);
 if(!last||last.condition!=='MATCH')throw Error('Не удалось определить маршрут по умолчанию');
 const source=applied.map(r=>r.condition+','+r.target+(r.no_resolve?flag:''));
 const name=v.scenario||'Без сценария';
 const providers=Object.keys(v.providers||{});
 const geo=providers.map(key=>({...v.providers[key],key,preset:true,available:true}));
 const targets=[...new Set(applied.map(r=>r.target))].map(value=>({value}));
 const settings={fallback:'inherit',rules:[]};
 scopedView={applied,settings,source_rules:source,providers,targets,scenario_geo:geo,
   personal:v.mode==='personal',fixed:v.fixed_route,item:{name,kind:v.kind},
   rules:wire.map(r=>{
     const [type,...rest]=r.condition.split(',');
     return {type,payload:rest.join(','),target:r.target,no_resolve:r.no_resolve}
   })};
 chosen='current';member='*';editor=null;searchView=null;searchToken++;epoch=String(searchToken);
 for(const [id,title] of [['sr-client',v.ip],['sr-choose',name]]){
   const control=$(id);control.replaceChildren(new Option(title,'current'));control.disabled=true;control.title=title
 }
 $('sr-edit').onclick=()=>openScopedEditor();
 $('rule-search').value='';rulePage=0;rules()
}
function openScopedEditor(index){
 if(index==='add')return requireLogin();
 const data=scopedView,host=$('scenario-editor');
 if(!editor){
   const version={key:chosen,source:data.source_rules,targets:data.targets,viewer:window.guestAccess};
   editor=makeEditor(data,data.settings,version);
   $('sr-panel').hidden=false;
   $('sr-geo').hidden=!data.providers.length;
   text('editor-name',data.item.name);
   $('json-pane').value=JSON.stringify(data.applied,null,2);
   $('json-pane').onkeydown=e=>{
     if(!e.ctrlKey&&!e.metaKey&&(e.key.length===1||['Enter','Backspace','Delete'].includes(e.key))){
       e.preventDefault();requireLogin()
     }
   };
   $('editor-cancel').onclick=()=>host.close();
   for(const id of ['options-view','json-view'])$(id).onclick=()=>{
     const json=id==='json-view';
     $('options-view').setAttribute('aria-pressed',String(!json));
     $('json-view').setAttribute('aria-pressed',String(json));
     $('options-pane').hidden=json;$('json-pane').hidden=!json
   };
 }
 if(typeof index==='number')return editor.open(index);
 if(!host.dataset.guestLocked){
   host.dataset.guestLocked='1';
   for(const id of ['sr-prev','sr-next'])$(id).dataset.viewOnly='1';
   window.guestAccess.protectForm($('sr-panel'));
 }
 $('options-view').click();
 host.showModal();host.scrollTop=0;
 if(index==='default')$('sr-default').focus()
}
window.scenarioRules={warning,keys:()=>editor?.keys(),matchesApplied,scenarioSet,fill,read:()=>editor?.read(),renderRules,openRule,showScoped};
})();
