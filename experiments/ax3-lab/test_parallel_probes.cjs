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
  let resolveAll=false,peak=0,pauseDraft=false;
  const batches=[];
  await p.route('**/*',async r=>{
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
      if(action==='setup_connections'&&module==='network'){
        const request=r.request().postDataJSON();
        batches.push(request);
        while(pauseDraft)await p.waitForTimeout(20);
        return reply({ok:true,revision:request.revision,results:args.targets.map(n=>
          n.name==='node-5'?{ok:false,message:'Сервер не ответил'}:{ok:true,delay_ms:71})});
      }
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
  // First setup is a server-side draft. No active probes, apply or queue
  // requests may be used, even if the draft has the same connection names.
  initial.quick_setup_id='installation-1';initial.pending=true;
  initial.router_configured=false;initial.peer='192.0.2.35';
  initial.channels=['DIRECT'];initial.health_nodes=[];
  initial.nodes=[...nodes,{name:'new-import',label:'Imported',protocol:'vless',client:'mihomo',enabled:false}];
  nodes[0].enabled=false;
  await p.goto('https://panel.test/?tab=quick-setup');
  const wizard=p.locator('#wizard');
  await wizard.getByRole('button',{name:'VPN',exact:true}).click();
  const box=wizard.locator('[data-vpn-section="subscriptions"]');
  const check=box.getByRole('button',{name:'Проверить и выбрать доступные',exact:true});
  await check.waitFor();
  await p.evaluate(()=>{window.recordDelay=()=>{throw Error('draft leaked into live latency')}});
  const sub=box.locator('.v-sub').first();
  if(!(await sub.evaluate(n=>n.open)))await sub.locator('summary').first().click();
  const node=box.locator('.v-test[data-name="node-0"]').first();
  await node.click();
  await node.filter({hasText:'71 мс'}).waitFor();
  assert.equal(batches.length,1);
  assert.deepEqual(batches[0],{module:'network',action:'setup_connections',id:'base',revision:4,
    args:{installation:'installation-1',targets:[{name:'node-0'}]}});
  await check.click();
  await box.locator('.v-test[data-name="node-5"]').filter({hasText:'Нет ответа'}).waitFor();
  await check.waitFor();
  assert.deepEqual(batches.map(b=>b.args.targets.length),[1,10,10,4]);
  assert.equal(await box.locator('.v-entry input:checked').count(),23);
  pauseDraft=true;
  await box.getByRole('button',{name:'Проверка серверов',exact:true}).click();
  await box.getByRole('button',{name:'Остановить',exact:true}).click();
  pauseDraft=false;
  await check.waitFor();
  assert.equal(batches.length,5,'stop prevents the next batch');
  const singles=wizard.locator('[data-vpn-section="connections"]');
  await singles.locator('summary').first().click();
  const imported=singles.locator('.v-test[data-name="new-import"]');
  await imported.click();
  await imported.filter({hasText:'71 мс'}).waitFor();
  assert.deepEqual(batches.at(-1).args.targets,[{name:'new-import'}]);
  await p.evaluate(()=>{state.revision++;window.renderWizard(state)});
  await imported.filter({hasText:'Проверить'}).waitFor();
  assert.equal(requests.length,nodes.length,'no live checks from wizard');
  assert.deepEqual(errors,[]);
  console.log('PASS live and first-setup checks, imported VPN, subscription batches, cancellation, selection and stale results')
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
