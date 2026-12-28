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
test('stream confirmation reports the RAM threshold and binds the selected strategy',async()=>{
 const snippet=source.slice(source.indexOf('button.onclick=async()=>'),source.indexOf('const saved=read(key)'));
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
 assert.doesNotMatch(message,/пробная распаковка/);
 assert.equal(calls.length,1);
 accept=true;
 await button.onclick();
 assert.equal(calls[2].action,'install');
 assert.equal(calls[2].args.stream,true);
 assert.equal(calls[2].args.id,waited[0].id);
 assert.equal(waited[0].target,'target');
});
function setup(probe){
 let now=op.started;
 let last;
 const finished=[];
 const document=new EventTarget(),window=new EventTarget();
 const wait=vm.runInNewContext(code+'\nwaitForContainer',{document,window,AbortController,setTimeout,clearTimeout});
 const w=wait({op,probe,render:v=>last=v,done:v=>finished.push(v),now:()=>now});
 return {...w,finished,view:()=>last,advance:ms=>{now+=ms;window.dispatchEvent(new Event('online'))}};
}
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
 assert.equal(w.view().state,'slow');assert.equal(w.view().left,15);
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
