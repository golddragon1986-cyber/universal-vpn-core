// Simple and compound views of the same network condition. Keep a tree which
// cannot be represented losslessly in the compound editor until the user edits it.
(()=>{
'use strict';
const {field,select,conditionEditor}=window.conditionUI;
const box=(cls,...nodes)=>{const n=el('div',cls);n.append(...nodes);return n};
const test=(kind,value)=>({kind,value});
const join=(kind,items)=>items.length===1?items[0]:{kind,children:items};
const input=(v='',hint='')=>{const n=el('input');n.value=v;n.placeholder=hint;return n};
const prefixes={'DOMAIN-WILDCARD':'wildcard:',DOMAIN:'full:', 'DOMAIN-KEYWORD':'keyword:', 'DOMAIN-REGEX':'regexp:', 'DOMAIN-SUFFIX':'', 'IP-CIDR':''};
const leaves=t=>t.kind==='OR'?t.children:[t];
const dom=k=>['DOMAIN-WILDCARD','DOMAIN','DOMAIN-SUFFIX','DOMAIN-KEYWORD','DOMAIN-REGEX','GEOSITE','RULE-SET'].includes(k);
const is4=c=>c.kind==='IP-CIDR'&&!c.value.includes(':');
// Match network/policy.rs::destinations without flattening the editor's tree.
const destinations=c=>c.kind==='OR'?c.children.flatMap(destinations):[c];
function flags(c,target,providers,ipSets){
 const terms=destinations(c);
 const allowed=terms.every(e=>is4(e)||dom(e.kind)||['IP-CIDR','IP-CIDR6','GEOIP'].includes(e.kind));
 const ip=terms.some(e=>is4(e)||e.kind==='RULE-SET'&&ipSets?.has(e.value));
 const domains=terms.some(e=>dom(e.kind)&&(e.kind!=='RULE-SET'||!(/ipcidr|geoip|^TELEGRAM-IP$|^CONTAINER-ROUTES$/i.test(e.value+' '+(providers.get(e.value)||'')))));
 return {export:allowed&&ip&&!terms.some(e=>is4(e)&&e.value.trim()==='0.0.0.0/0')&&!['DIRECT','TRANSIT','PASS'].includes(target),dns:allowed&&domains};
}
// A row is a conjunction. Distinct rows are alternatives, never separate
// lists of protocols and ports (which would also match the crossed pairs).
function portRow(t){
 const [net,dst]=t.children||[];
 if(t.kind!=='AND'||t.children.length!==2||net.kind!=='NETWORK'||dst.kind!=='DST-PORT'||
   !['tcp','udp'].includes(net.value)||net.no_resolve||dst.no_resolve||!dst.value)return null;
 return [net.value,dst.value];
}
function addresses(t){
 const nodes=leaves(t);
 if(!nodes.length||nodes.some(n=>n.no_resolve||n.kind!=='RULE-SET'&&(!Object.hasOwn(prefixes,n.kind)||n.kind!=='DOMAIN-REGEX'&&n.value.includes(';'))))return null;
 return nodes;
}
function decompose(tree){
 const nodes=addresses(tree);
 if(nodes)return {nodes,rows:[]};
 const alone=leaves(tree).map(portRow);
 if(alone.length&&alone.every(Boolean))return {nodes:[],rows:alone};
 if(tree.kind==='AND'){
   const [first,...rest]=tree.children,base=addresses(first);
   if(base&&rest.length){
     // Preserve the original single-row layout, including an optional
     // transport or a destination port without a specific protocol.
     const net=rest.find(t=>t.kind==='NETWORK'),dst=rest.find(t=>t.kind==='DST-PORT');
     if(rest.length===Number(!!net)+Number(!!dst)&&!rest.some(t=>t.no_resolve)&&
       (!net||['tcp','udp'].includes(net.value))&&(!dst||dst.value)){
       return {nodes:base,rows:[[net?.value||'',dst?.value||'']]};
     }
     if(rest.length===1){
       const rows=leaves(rest[0]).map(portRow);
       if(rows.length&&rows.every(Boolean))return {nodes:base,rows};
     }
   }
 }
 // 0.7.3 expands every transport against every destination. Factor this
 // product only when each transport has exactly the same destinations.
 const groups=new Map();
 for(const term of leaves(tree)){
   if(term.kind!=='AND'||term.children.length!==2)return null;
   const [transport,destination]=term.children,row=portRow(transport),items=addresses(destination);
   if(!row||!items)return null;
   const id=JSON.stringify(row);
   if(!groups.has(id))groups.set(id,{row,items:[]});
   groups.get(id).items.push(...items);
 }
 const entries=[...groups.values()],first=entries[0]?.items;
 if(!first||entries.some(e=>JSON.stringify(e.items)!==JSON.stringify(first)))return null;
 return {nodes:first,rows:entries.map(e=>e.row)};
}
function normalizedPorts(raw){
 if(!raw.trim())return '';
 const parts=raw.replace(/\s*[-–—]\s*/g,'-').split(/[,;/\s]+/).filter(Boolean);
 const result=new Set();
 const message='Укажите порты от 1 до 65535. Диапазон задаётся через дефис.';
 if(!parts.length)throw Error(message);
 for(const part of parts){
   const match=/^(\d{1,5})(?:-(\d{1,5}))?$/.exec(part);
   if(!match)throw Error(message);
   const from=+match[1],to=+(match[2]??match[1]);
   if(from<1||from>to||to>65535)throw Error(message);
   result.add(from===to?String(from):from+'-'+to);
 }
 const value=[...result].join('/');
 if(value.length>256)throw Error('Список портов слишком длинный. Разделите его на несколько строк.');
 return value;
}
// Network masks must start on an address boundary, as in network/policy.rs.
function networkAddress(token){
 const [host,bits,...rest]=token.split('/'),v6=host.includes(':'),width=v6?128:32;
 const length=bits===undefined?width:Number(bits);
 if(rest.length||bits!==undefined&&!/^\d{1,3}$/.test(bits)||length<0||length>width)
   throw Error('Проверьте длину маски IPv'+(v6?'6.':'4.'));
 let address=host,number;
 if(v6){
   if(!/^[\da-f:.]+$/i.test(host))throw Error('Проверьте IPv6 или префикс записи.');
   // Use the browser's IPv6 parser locally, without fetching a URL.
   try{address=new URL('http://['+host+']/').hostname.slice(1,-1)}
   catch{throw Error('Проверьте адрес IPv6.')}
   const [left,right]=address.split('::').map(s=>s?s.split(':'):[]);
   const words=right?[...left,...Array(8-left.length-right.length).fill('0'),...right]:left;
   number=words.reduce((sum,n)=>(sum<<16n)+BigInt('0x'+n),0n);
 }else{
   const octets=host.split('.');
   if(octets.length!==4||octets.some(n=>!/^(0|[1-9]\d{0,2})$/.test(n)||+n>255))throw Error('Проверьте адрес IPv4.');
   number=octets.reduce((sum,n)=>(sum<<8n)+BigInt(n),0n);
 }
 if(number%(1n<<BigInt(width-length)))throw Error('Укажите адрес начала сети для выбранной маски.');
 return test('IP-CIDR',address+'/'+length);
}
function parseAddress(s){
 const m=/^(full|keyword|regexp|domain|wildcard):(.*)$/i.exec(s);
 const kind=m?({full:'DOMAIN',keyword:'DOMAIN-KEYWORD',regexp:'DOMAIN-REGEX',wildcard:'DOMAIN-WILDCARD',domain:'DOMAIN-SUFFIX'})[m[1].toLowerCase()]:'DOMAIN-SUFFIX';
 if(!m&&(/[/:]/.test(s)||/^\d+\.\d+\.\d+\.\d+$/.test(s)))return networkAddress(s);
 const raw=m?m[2].trim():s.replace(/^\*\./,'');
 if(kind==='DOMAIN-REGEX'){
   if(!raw||/[\x00-\x1f\x7f-\x9f]|\(\?[=!<]/.test(raw)||new TextEncoder().encode(raw).length>512)
     throw Error('Укажите регулярное выражение до 512 байт без управляющих символов и проверок вперёд или назад.');
   return test(kind,raw);
 }
 const value=raw.toLowerCase().replace(/\.+$/,'');
 if(kind==='DOMAIN-WILDCARD'){
   if(!/^[a-z0-9_.*?-]{1,253}$/.test(value))throw Error('Проверьте маску домена.');
 }else if(kind==='DOMAIN-KEYWORD'){
   if(!/^[a-z0-9._-]{1,253}$/.test(value))throw Error('Проверьте ключевое слово.');
 }else if(value.length>253||!/[a-z]/.test(value.split('.').at(-1))||
   value.split('.').some(label=>!/^[a-z0-9_][a-z0-9_-]{0,62}$/.test(label)||label.endsWith('-'))){
   throw Error('Проверьте доменное имя.');
 }
 return test(kind,value);
}
function parseAddresses(text){
 const unique=new Map();
 for(const [index,line] of text.split('\n').entries()){
   const raw=line.trim();
   // A regexp occupies the whole line, including spaces and semicolons.
   const tokens=/^regexp:/i.test(raw)?[raw]:raw.split(/[,;\s]+/);
   for(const token of tokens){
     if(!token)continue;
     try{
       const item=parseAddress(token);
       unique.set(item.kind+':'+item.value,item);
       if(unique.size>=128)throw Error('В правиле допустимо до 128 условий вместе с группами. Разделите список на несколько правил.');
     }catch(e){throw Error('Строка '+(index+1)+' · '+e.message)}
   }
 }
 return [...unique.values()];
}
// Match the compiler budgets. Every logical group also consumes a node.
function checkSize(tree,route,profile){
 let remaining=128;
 function expression(n){
   if(--remaining<0)throw Error('В правиле допустимо до 128 условий вместе с группами. Разделите список на несколько правил.');
   if(!n.children)return n.kind+','+n.value+(n.no_resolve?',no-resolve':'');
   return n.kind+',('+n.children.map(c=>'('+expression(c)+')').join(',')+')';
 }
 const text=expression(tree)+','+route;
 const maximum=profile?32768:4096;
 if(new TextEncoder().encode(text).length>maximum)
   throw Error('Размер правила превышает '+maximum+' байт. Разделите список на несколько правил.');
}
function simpleForm(tree,providers,route,profile){
 const model=decompose(tree);
 if(!model)return null;
 const root=box('stack rule-simple');
 const sets=new Set(model.nodes.filter(n=>n.kind==='RULE-SET').map(n=>n.value));
 const names=new Map(providers);
 for(const id of sets)if(!names.has(id))names.set(id,id+' · недоступно');
 const values=el('textarea');
 values.rows=5;values.placeholder='youtube.com; googlevideo.com\n192.0.2.0/24';
 values.value=model.nodes.filter(n=>n.kind!=='RULE-SET').map(n=>prefixes[n.kind]+n.value).join('\n');
 const portRows=box('stack rule-port-rows'),rows=[];
 function appendRow(protocol='',value=''){
   const transport=select([['','Любой'],['tcp','TCP'],['udp','UDP']],protocol);
   const ports=input(value.replaceAll('/',', '),'80, 443, 8000-8100');
   ports.spellcheck=false;
   const pair={transport,ports};
   const remove=button('×',()=>{
     const index=rows.indexOf(pair);
     if(rows.length===1){transport.value='';ports.value='';transport.focus();return}
     rows.splice(index,1);line.remove();
     rows[Math.min(index,rows.length-1)].transport.focus();
   });
   remove.title='Удалить строку';remove.setAttribute('aria-label',remove.title);
   const line=box('rule-port-row',field('Транспорт',transport),field('Порты назначения',ports),remove);
   rows.push(pair);portRows.append(line);
   return ports;
 }
 for(const [protocol,value] of model.rows)appendRow(protocol,value);
 if(!rows.length)appendRow();
 const add=button('Добавить протокол и порты',()=>{
   appendRow(rows.at(-1).transport.value==='tcp'?'udp':'tcp').focus();
 });
 const details=el('details','rule-sources'),cap=el('summary');
 const search=input('','Домен, категория или название набора');search.type='search';search.setAttribute('aria-label','Поиск по наборам GeoDAT');
 const opts=box('rule-picks');
 const caption=()=>{
   cap.textContent=sets.size?'Наборы GeoDAT · '+Array.from(sets,id=>names.get(id)||id).join(', '):'Выбрать наборы GeoDAT · '+names.size;
 };
 const filter=()=>{
   const q=search.value.toLowerCase().trim();
   for(const n of opts.children)n.hidden=!!q&&!n.dataset.query.includes(q);
 };
 for(const [id,title] of names){
   const b=input();b.type='checkbox';b.checked=sets.has(id);
   const item=el('label','flex');item.append(b,el('span','',title));
   item.dataset.query=(id+' '+title).toLowerCase();item.title=id;
   b.onchange=()=>{if(b.checked)sets.add(id);else sets.delete(id);caption()};
   opts.append(item);
 }
 search.oninput=filter;caption();
 details.append(cap,search,opts);
 root.append(field('Домены и IP-сети',values),el('small','hint','Разделяйте адреса пробелами, запятыми, точками с запятой или переносами строк. Домен включает поддомены. Префикс full: задаёт точное имя, keyword: ищет часть имени, wildcard: задаёт маску. Каждую запись regexp: указывайте отдельной строкой.'),details,
   portRows,box('rule-port-actions',add,el('small','hint','Достаточно совпадения с одной строкой. Оставьте адреса пустыми, чтобы проверять только протокол и порты.')));
 const state=()=>JSON.stringify([values.value,rows.map(r=>[r.transport.value,r.ports.value]),[...sets]]);
 const initial=state(),initialAddresses=values.value;
 function read(switching=false){
   if(initial===state()&&(switching||model.nodes.every(n=>n.value)))return tree;
   const a=values.value===initialAddresses?model.nodes.filter(n=>n.kind!=='RULE-SET'&&n.value):parseAddresses(values.value);
   for(const id of sets)a.push(test('RULE-SET',id));
   const parts=a.length?[join('OR',a)]:[];
   const alternatives=new Map();
   for(const {transport,ports} of rows){
     const protocol=transport.value,value=normalizedPorts(ports.value);
     if(rows.length===1&&!protocol&&!value)continue;
     if((rows.length>1||!a.length)&&(!protocol||!value))throw Error('Укажите протокол TCP или UDP и порты для каждой строки.');
     const pair=[];
     if(protocol)pair.push(test('NETWORK',protocol));
     if(value)pair.push(test('DST-PORT',value));
     alternatives.set(protocol+':'+value,pair);
   }
   if(!a.length&&!alternatives.size)throw Error('Добавьте домен, сеть, набор GeoDAT либо протокол и порты.');
   const pairs=[...alternatives.values()];
   if(pairs.length===1)parts.push(...pairs[0]);
   if(pairs.length>1)parts.push(join('OR',pairs.map(pair=>join('AND',pair))));
   const combined=join('AND',parts);
   checkSize(combined,route.value,profile);
   if(combined.children&&a.some(n=>n.kind==='DOMAIN-REGEX'&&/[()]/.test(n.value))){
     throw Error('Регулярное выражение со скобками можно сохранить только отдельным условием без портов.');
   }
   return combined;
 }
 return {root,read};
}
function vpnTarget(target,preferred){
 const route=target==='SELECTOR'?preferred:target;
 return !!route&&!['DIRECT','REJECT','TRANSIT','PASS','BYPASS','RULES'].includes(route);
}
function attach(data,providers,route,profile=false,defaults=null){
 let tree=structuredClone(data.condition);
 const root=box('stack rule-entry'),form=box('stack'),error=el('p','negative');
 const mode=select([['simple','Простые условия'],['tree','Составные условия']],decompose(tree)?'simple':'tree');
 mode.dataset.viewOnly='1';
 const publish=select([['no','Только в контейнере'],['yes','Передать сети в RouterOS']],data.export?'yes':'no');
 const dns=select([['','Как в сценарии'],['auto','Автоматически'],['fake-ip','FakeIP'],['real-ip','Реальный IP']],data.dns_answer||'');
 let manual=!!data.dns_answer;
 dns.onchange=()=>{manual=true};
 function suggest(c,f){
   if(!defaults||manual)return;
   const eligible=(!data.members||data.members.common())&&f.dns&&vpnTarget(route.value,defaults.preferred)&&destinations(c).some(t=>
     dom(t.kind)&&(t.kind!=='RULE-SET'||(defaults.domains?defaults.domains.includes(t.value):!data.ipSets?.has(t.value))));
   dns.value=eligible?'fake-ip':'';
 }
 publish.setAttribute('aria-label','Передача сетей в RouterOS');
 const info=el('small','hint'),ruleHint=el('small','hint'),dnsHint=el('small','hint');
 let simple=null;
 function current(switching=false){return simple?simple.read(switching):tree}
 function policies(){
   let c;try{c=current()}catch{c={kind:'unset'}}
   const f=flags(c,route.value,new Map(providers),data.ipSets);
   suggest(c,f);
   const telegram=data.blockedPreset&&f.export&&c.kind==='RULE-SET'&&c.value==='telegram-ip';
   if(data.blockedPreset)publish.options[0].textContent=telegram?'Автоматически':'Только в контейнере';
   const personal=data.members&&!data.members.common();
   if(personal)publish.value='no';
   publish.disabled=personal||!f.export&&publish.value!=='yes';
   dns.disabled=route.value==='PASS'||!f.dns&&!dns.value;
   dnsHint.hidden=profile||dns.disabled||!f.dns||!['','auto'].includes(dns.value);
   if(!dnsHint.hidden){
     const selected={'fake-ip':'FakeIP','redir-host':'RealIP'}[data.scenarioMode];
     dnsHint.textContent=data.members?.personal()?
       'Ответ DNS определяется отдельно для каждого сценария.':dns.value==='auto'?
       'Общий режим на вкладке DNS'+(selected?' · '+selected:''):
       'Действуют правила DNS и исключения основного сценария.';
   }
   for(const option of dns.options)option.disabled=route.value==='TRANSIT'&&option.value==='real-ip'||route.value==='REJECT'&&option.value==='fake-ip';
   if(route.value==='PASS'){info.textContent='PASS продолжает проверку по списку правил. DNS и маршруты RouterOS не меняются.';return}
   info.textContent=f.export?'При применении IPv4-сети будут доступны для экспорта с метрикой 100.':'Передать в RouterOS можно простые сети IPv4 с маршрутом VPN или блокировкой.';
   if(personal)info.textContent='Для персональных правил используется маршрут клиента. Передача сетей в RouterOS отключена.';
   if(profile&&f.export)info.textContent='При применении активного сценария RouterOS направит выбранные сети IPv4 в контейнер с метрикой 100. Общий предел — 128 маршрутов. При смене сценария лишние маршруты удалятся.';
   if(telegram&&publish.value==='no'){
     info.textContent='При выборочной маршрутизации панель добавит в RouterOS недостающие маршруты Telegram и обратные правила. Существующие ручные маршруты сохранятся.';
     return;
   }
   if(!f.dns)info.textContent+=' Для портов и составных условий действует DNS сценария.';
   else if(profile&&['REJECT','TRANSIT'].includes(route.value))info.textContent+=route.value==='TRANSIT'?' Для транзита нужен FakeIP.':' Для блокировки используется реальный IP.';
 }
 function display(){
   simple=mode.value==='simple'?simpleForm(tree,providers,route,profile):null;
   form.replaceChildren(simple?simple.root:conditionEditor(tree,providers));
   ruleHint.textContent=simple?'Если указаны адреса или наборы GeoDAT, должен совпасть хотя бы один из них. Ограничения портов действуют на весь список.':'Группы «И», «ИЛИ» и исключения проверяются с учётом вложенности.';
   policies();
 }
 mode.onchange=()=>{
   error.hidden=true;
   try{
     tree=current(true);
     if(mode.value==='simple'&&!decompose(tree))throw Error('Эту группу нельзя представить списком без потери условий. Используйте составной режим.');
     display();
   }catch(e){mode.value=simple?'simple':'tree';error.textContent=e.message;error.hidden=false}
 };
 error.hidden=true;
 data.members?.root.addEventListener('memberschange',policies);
 root.append(field('Условия правила',mode),field('Маршрутизация',route),error,ruleHint,form);
 if(!profile)root.append(box('rule-pair',field('RouterOS',publish),field('DNS-ответ для доменов',dns)),dnsHint,info);
 else if(data.scenarioExport){
   const fields=box('rule-pair',field('RouterOS',publish));
   if(data.scenarioDNS){
     dns.options[0].textContent='Автоматически';
     dns.querySelector('option[value="auto"]').remove();
     fields.append(field('DNS-ответ для доменов',dns));
   }
   root.append(fields,info);
 }
 for(const event of ['change','input','click'])root.addEventListener(event,()=>queueMicrotask(policies));
 display();
 return {root,read(){
   const condition=current(),f=flags(condition,route.value,new Map(providers),data.ipSets);
   suggest(condition,f);
   if(publish.value==='yes'&&!f.export)throw Error('Снимите передачу в RouterOS для этого набора условий или маршрута.');
   if(route.value!=='PASS'&&dns.value&&!f.dns)throw Error('Для этих условий выберите ответ DNS «Как в сценарии».');
   const out={condition,target:route.value};
   if(publish.value==='yes'||data.export)out.export=publish.value==='yes';
   if(route.value!=='PASS'&&dns.value)out.dns_answer=dns.selectedOptions[0]?.disabled?'auto':dns.value;
   return out;
 }};
}
// Both editors clone the displayed values, including edits that have not
// yet been saved. A copy never retains a preset or provider identifier.
function identity(title){
 const prefix=window.uiText?.('Копия')||'Копия';
 const name=(prefix+' '+(title||'Правило')).slice(0,100).replace(/[\uD800-\uDBFF]$/,'').trimEnd();
 return {id:window.conditionUI.uid(),name};
}
function prepareDialog(d,clone){
 d.dialog.classList.add('rule-dialog');
 d.dialog.style.setProperty('--dialog-width','920px');
 d.buttons.classList.add('rule-footer');
 if(clone)d.buttons.firstElementChild.after(button('Клонировать',d.guard(clone)));
}
window.ruleForm={attach,flags,identity,prepareDialog,vpnTarget};
})();
