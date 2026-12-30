// Run with node --test test_image_update.cjs. No RouterOS access required.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const vm=require('node:vm');
const source=fs.readFileSync(path.join(__dirname,'rust/src/image_update.js'),'utf8');
const code=source.slice(source.indexOf('function waitForContainer'),source.indexOf('const button=document.'));
const op={started:1000,id:'123',previous:'old',target:'new'};
const ready={id:op.id,state:'ready',healthy:true,digest:op.target};
test('a panel-only update opens access on a verified session change without repeating install',async()=>{
 const actions=[],redirects=[];
 const window={
   addEventListener(){},updateNeedsAccess:async()=>true,
   async moduleRun(module,action){
    actions.push(action);
    if(actions.length===1)return {busy:false};
    if(action==='install')return {ok:true};
    if(actions.length===3)throw Object.assign(Error('Unauthorized'),{status:401});
    throw Error('unexpected replay');
   }
 };
 vm.runInNewContext(fs.readFileSync(path.join(__dirname,'rust/src/upgrade.js'),'utf8'),
  {window,location:{replace:p=>redirects.push(p)},confirm:()=>true,setTimeout:fn=>fn()});
 const result=await window.nativeComponents.change({component:'panel',current:'a'.repeat(64)},
  {op:'install',digest:'b'.repeat(64)},()=>{});
 assert.equal(result,undefined);
 assert.deepEqual(actions,['status','install','status']);
 assert.deepEqual(redirects,['/']);
});
test('block impossible plans and keep NAND separate from the USB volume',async()=>{
 const snippet=source.slice(source.indexOf('function power()'),source.indexOf('const saved=read(key)'));
 const button={disabled:false},note={style:{}},actions=[];
 const resources={free_ram:29*1048576,disk:120*1048576,flash:384*1024,usb:true,volume:'usb1',
  start_lack:3,capacity_lack:0,blocked:true};
 const window={moduleRun:async(name,action)=>{actions.push(action);return {resources,mode:'usb',candidate:{build:'target'}}}};
 vm.runInNewContext(snippet,{window,button,note,watcher:null,tr:x=>x,key:'image',store:()=>{},confirm:()=>{throw Error('must not confirm')}});
 await button.onclick();
 assert.match(note.textContent,/120\.00 МиБ/);assert.match(note.textContent,/0\.38 МиБ/);
 assert.match(note.textContent,/Не хватает 3 МиБ/);assert.match(note.textContent,/перезагрузить/);
 assert.deepEqual(actions,['check']);assert.equal(button.disabled,false);
 resources.capacity_lack=32;
 await button.onclick();assert.doesNotMatch(note.textContent,/перезагрузить/);
});
test('USB plan shows space for a second root and confirms the same location',async()=>{
 const snippet=source.slice(source.indexOf('function power()'),source.indexOf('const saved=read(key)'));
 for(const lang of ['ru','en']){
  const button={disabled:false}, note={}, calls=[], waited=[];
  const location='*A|/Media/universal-vpn/rootfs';
  let prompt='';
  const window={moduleRun:async(name,action,args)=>{
   if(action==='install'){calls.push(args);return {ok:true}}
   return {mode:'usb',location,volume:'Media',disk_mib:111,free_disk_mib:600,
    previous:'old',current:'old',source:'Docker Hub',candidate:{id:'next',build:'new',size:26000000}};
  }};
  vm.runInNewContext(snippet,{window,button,note,watcher:null,tr:(a,b)=>lang==='en'?b:a,key:'image',crypto:require('node:crypto').webcrypto,
    confirm:msg=>{prompt=msg;return true},store:()=>{},wait:x=>waited.push(x)});
  await button.onclick();
  assert.match(prompt,/USB Media/);
  assert.match(prompt,/111/);assert.match(prompt,/600/);
  assert.match(prompt,/5 мин|5 min/);
  assert.doesNotMatch(prompt,/RAM|ОЗУ/);
  assert.equal(calls.length,1);assert.equal(calls[0].mode,'usb');
  assert.equal(calls[0].location,location);assert.equal(calls[0].stream,false);
  assert.equal(waited[0].usb,true);assert.equal(waited[0].ram,false);
 }
});
test('RB4011 keeps the previous root on internal storage and pulls into RAM',async()=>{
 const snippet=source.slice(source.indexOf('function power()'),source.indexOf('const saved=read(key)'));
 const button={disabled:false},note={style:{}},calls=[],waited=[];
 const location='internal|/universal-vpn/rootfs-09';
 const resources={volume:'internal',disk:207*1048576,free_ram:499*1048576,start_mib:96,blocked:false};
 let message='',accept=false;
 const window={moduleRun:async(name,action,args)=>{
   if(action==='install'){calls.push(args);return {ok:true}}
   return {mode:'internal',location,volume:'internal',disk_mib:110,free_disk_mib:207,resources,
    previous:'old',current:'0.9b',source:'Docker Hub',candidate:{id:'next',build:'0.93b',size:26839040}};
 }};
 vm.runInNewContext(snippet,{window,button,note,watcher:null,tr:x=>x,key:'image',crypto:require('node:crypto').webcrypto,
    confirm:msg=>{message=msg;return accept},store:()=>{},wait:x=>waited.push(x)});
 await button.onclick();
 assert.match(message,/0\.9b → 0\.93b/);
 assert.match(message,/110 МиБ на внутреннем диске/);
 assert.match(message,/Архив загрузится в ОЗУ/);
 assert.doesNotMatch(message,/USB/);
 assert.equal(calls.length,0);
 resources.blocked=true;resources.start_lack=8;accept=true;
 await button.onclick();
 assert.match(note.textContent,/96 МиБ/);
 assert.equal(calls.length,0);
 resources.blocked=false;resources.start_lack=0;
 await button.onclick();
 assert.equal(calls.length,1);assert.equal(calls[0].mode,'internal');
 assert.equal(calls[0].location,location);assert.equal(calls[0].stream,false);
 assert.equal(waited[0].internal,true);assert.equal(waited[0].ram,false);
});
test('stream confirmation reports the RAM threshold and binds the selected strategy',async()=>{
 const snippet=source.slice(source.indexOf('function power()'),source.indexOf('const saved=read(key)'));
 const button={disabled:false},calls=[],waited=[];
 let message='',accept=false;
 const window={moduleRun:async(name,action,args)=>{
   calls.push({name,action,args});
   return {mode:'ram',stream:true,ram_mib:80,current:'old',source:'Docker Hub',previous:'prev',
    candidate:{build:'new',size:26000000,id:'target'}};
 }};
 vm.runInNewContext(snippet,{window,button,note:{},watcher:null,tr:x=>x,key:'image',crypto:require('node:crypto').webcrypto,
   confirm:msg=>{message=msg;return accept},store:()=>{},wait:x=>waited.push(x)});
 await button.onclick();
 assert.match(message,/Потоковая запись/);
 assert.match(message,/80 МиБ/);
 assert.match(message,/минимум 5 минут/);
 assert.doesNotMatch(message,/пробная распаковка/);
 assert.equal(calls.length,1);
 accept=true;
 await button.onclick();
 assert.equal(calls[2].action,'install');
 assert.equal(calls[2].args.stream,true);
 assert.equal(calls[2].args.id,waited[0].id);
 assert.equal(waited[0].target,'target');
});
function setup(probe,operation=op){
 let now=op.started;
 let last;
 const finished=[];
 const document=new EventTarget(),window=new EventTarget();
 const wait=vm.runInNewContext(code+'\nwaitForContainer',{document,window,AbortController,setTimeout,clearTimeout});
 const w=wait({op:operation,probe,render:v=>last=v,done:v=>finished.push(v),now:()=>now});
 return {...w,finished,view:()=>last,advance:ms=>{now+=ms;window.dispatchEvent(new Event('online'))}};
}
test('older target reports sustained health without inventing a job receipt',async()=>{
 const good={legacy:true,version:'0.92b',ready:true,trial:false};
 const pending=[good,{...good,trial:true},{...good,version:'0.91b'},good,good,good];
 const w=setup(async()=>pending.shift(),{...op,legacy:true,to:'0.92b'});
 for(let i=0;i<5;i++){await w.check();assert.equal(w.finished.length,0)}
 w.advance(16000);await new Promise(r=>setImmediate(r));
 assert.deepEqual(w.finished,['legacy']);
});
test('both waits start at ten seconds and keep a ten-second interval',async()=>{
 for(const operation of [op,{restart:true,before:100,started:op.started}]){
  let hits=0;
  const w=setup(async()=>{hits++;return null},operation);
  try{
   assert.equal(w.view().left,10);
   w.advance(9999);assert.equal(hits,0);
   w.advance(1);await new Promise(r=>setImmediate(r));assert.equal(hits,1);
   assert.equal(w.view().left,10);
   w.advance(9000);assert.equal(hits,1);
   w.advance(1000);await new Promise(r=>setImmediate(r));assert.equal(hits,2);
   w.advance(200000);await new Promise(r=>setImmediate(r));assert.equal(w.view().left,10)
  }finally{w.dispose()}
 }
});
test('restart needs a new container instance and a healthy core',async()=>{
 const ready={container_start:21,ready:true,trial:false};
 const replies=[null,{...ready,container_start:20},{...ready,ready:false},{...ready,trial:true},ready];
 const w=setup(async()=>replies.shift(),{restart:true,before:20,started:op.started});
 for(let i=0;i<4;i++){await w.check();assert.equal(w.finished.length,0)}
 await w.check();assert.deepEqual(w.finished,['restarted']);
});
test('ignore stale receipts, wrong image and unconfirmed core',async()=>{
 const pending=[{...ready,id:'other'},{...ready,digest:'old'},{...ready,healthy:false},ready];
 const w=setup(async()=>pending.shift());
 assert.equal(w.view().left,10);
 for(let i=0;i<3;i++){await w.check();assert.equal(w.finished.length,0)}
 await w.check();await w.check();assert.deepEqual(w.finished,['ready']);
});
test('timeout preserves polling and distinguishes rollback',async()=>{
 const pending=[null,{...ready,state:'rollback'},{...ready,state:'rollback',digest:'old'}];
 const w=setup(async()=>pending.shift());
 w.advance(121000);await new Promise(r=>setImmediate(r));
 assert.equal(w.view().state,'slow');assert.equal(w.view().left,10);
 await w.check();assert.equal(w.finished.length,0);
 await w.check();assert.deepEqual(w.finished,['rollback']);
});
test('no simultaneous polls or stale notifications after disposal',async()=>{
 let count=0,finish;
 const w=setup(()=>{count++;return new Promise(r=>finish=r)});
 const task=w.check();await w.check();w.advance(20000);
 assert.equal(count,1);w.dispose();finish(ready);await task;
 assert.deepEqual(w.finished,[]);
});
test('only a failure for the requested operation may terminate polling',async()=>{
 const pending=[{id:'expired',state:'failed'},{id:op.id,state:'failed'}];
 const w=setup(async()=>pending.shift());
 await w.check();assert.equal(w.finished.length,0);
 await w.check();assert.deepEqual(w.finished,['failed']);
});
test('a lost operation eventually leaves the waiting dialog without replay',()=>{
 const w=setup(async()=>{throw Error('offline')});
 w.advance(2400001);
 assert.deepEqual(w.finished,['unknown']);
});
test('a live idle panel with no matching job reports an unknown outcome',async()=>{
 const w=setup(async()=>({state:'idle',busy:false}));
 w.advance(92000);await new Promise(r=>setImmediate(r));
 assert.deepEqual(w.finished,['unknown']);
});
test('a saved root can have a new image ID only for the confirmed recovery of this job',async()=>{
 const restored='d'.repeat(64);
 const ack={...ready,state:'rollback',previous:op.previous,target:op.target,
   restored_digest:restored,digest:restored};
 const pending=[{...ack,target:'stale'},{...ack,previous:'other'},{...ack,digest:'wrong'},
    {...ack,healthy:false},{...ack,id:'other'},ack];
 const w=setup(async()=>pending.shift());
 for(let i=0;i<5;i++){await w.check();assert.equal(w.finished.length,0)}
 await w.check();assert.deepEqual(w.finished,['rollback']);
});
