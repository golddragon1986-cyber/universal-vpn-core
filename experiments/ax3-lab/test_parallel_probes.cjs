// Deliberately keep jobs open until the test releases them, out of order.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const nodes=Array.from({length:24},(_,i)=>({name:'node-'+i,label:'Server '+i,enabled:true,
  subscription_id:'one',protocol:'vless',client:'mihomo'}));
const initial={active:'base',revision:4,settings:{mode:'redir-host',upstreams:[],rules:[]},
  preferred:'DIRECT',channel:'DIRECT',scenarios:[],nodes,subs:[{id:'one',name:'Test',count:nodes.length,enabled:nodes.length}],
  traffic:{},network:{},vpn:{},automation:{}};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await b.newPage({offline:true,serviceWorkers:'block'}),errors=[];
  p.setDefaultTimeout(7500);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  const jobs=new Map(),pending=new Set(),requests=[],release=new Set();
  let resolveAll=false,peak=0;
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(initial);
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='queue'){
        const token=args.nonce;
        if(action==='submit'&&args.body.module==='vpn'&&args.body.action==='probe'){
          const name=args.body.args.name;
          requests.push(name);jobs.set(token,name);pending.add(token);peak=Math.max(peak,pending.size);
          return reply({ok:true,key:requests.length})
        }
        if(action==='result'){
          const name=jobs.get(token);
          if(!resolveAll&&!release.has(name))return reply({ok:true,state:'running'});
          pending.delete(token);
          const result=name==='node-5'?{ok:false,message:'Сервер не ответил'}:{ok:true,delay_ms:100+Number(name.split('-')[1])};
          return reply({ok:true,state:'finished',result})
        }
        if(action==='ack')return reply({ok:true})
      }
    }
    errors.push(u);return r.abort()
  });
  const queued=async n=>{
    for(let i=0;i<200&&requests.length<n;i++)await p.waitForTimeout(25);
    assert.equal(requests.length,n);
  };
  await p.goto('https://panel.test/?tab=vpn');
  const root=p.locator('#vpn'),button=name=>root.getByRole('button',{name,exact:true});
  const row=i=>root.locator('.v-test[data-name="node-'+i+'"]');
  const active=()=>root.locator('.v-test').filter({hasText:'Проверяем…'}).count();
  await button('Проверка серверов').click();
  await queued(10);
  assert.equal(await active(),10);
  release.add('node-5');
  await queued(11);
  assert.equal(await row(5).textContent(),'Нет ответа');
  assert.equal(await active(),10);
  release.add('node-10');
  await queued(12);
  assert.equal(await row(10).textContent(),'110 мс');
  await button('Остановить').click();
  resolveAll=true;
  await button('Проверить и выбрать доступные').waitFor();
  assert.equal(requests.length,12);
  assert.equal(pending.size,0);
  assert.equal(await active(),0);
  assert.equal(await row(12).textContent(),'Проверить');
  requests.length=0;
  await button('Проверить и выбрать доступные').click();
  await queued(nodes.length);
  await button('Проверить и выбрать доступные').waitFor();
  assert.equal(new Set(requests).size,nodes.length);
  assert.equal(await root.locator('.v-entry input:checked').count(),nodes.length-1);
  assert.equal(peak,10);
  assert.equal(await active(),0);
  assert.deepEqual(errors,[]);
  console.log('PASS 24 probes, peak 10, sliding window, failure, cancellation and correct selection')
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
