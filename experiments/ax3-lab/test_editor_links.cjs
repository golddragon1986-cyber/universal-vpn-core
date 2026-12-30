// Read-only editor navigation. All API requests stay within the test fixture.
'use strict';
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const path=require('node:path');
const src=path.join(__dirname,'rust','src');
const A='0000000000000001',B='0000000000000002';
const targets=['SELECTOR','DIRECT','TRANSIT','REJECT'].map(value=>({value,label:value}));
const settings={fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]};
const initial={active:A,revision:7,pending:false,preferred:'DIRECT',channel:'DIRECT',
  scenarios:[A,B].map(id=>({id,name:'Duplicate',custom:true})),settings,targets,
  source_rules:['DOMAIN,example.org,DIRECT','MATCH,TRANSIT'],nodes:[],subs:[],traffic:{},vpn:{},automation:{},
  network:{route_start:1,route_owners:[0,1,-1],targets,clients:[],hosts:[],groups:[],zones:[],providers:[],
    rules:[{id:'one',name:'Shared',enabled:true,condition:{kind:'DOMAIN',value:'shared.test'},target:'DIRECT'}],
    routes:[{id:'route1',name:'Local route',enabled:true,network:'192.0.2.0/24',metric:1,target:'DIRECT'}]},
  rules:[{},{},{type:'DOMAIN',payload:'shared.test',target:'DIRECT'}]};
const personal={table:'personal',index:1,kind:'Domain',payload:'personal.test',target:'DIRECT',scenario:'Duplicate',scenario_id:B};
const shared={table:'',index:3,kind:'Domain',payload:'shared.test',target:'DIRECT',scenario:'Duplicate',scenario_id:A};
const client={id:'1',source:'10.0.0.35',host:'personal.test',port:443,source_port:1200,network:'tcp',scenario:'Duplicate',scenario_id:B,path:[personal],chain:['DIRECT']};
const snapshot={ok:true,rows:[client,{...client,id:'2',source:'10.0.0.36',path:[shared],scenario_id:A},
  {...client,id:'3',source:'10.0.0.37',path:[{...shared,payload:'old.test'}],scenario_id:A}]};
const trace={ok:true,ingress:{mode:'personal',certain:true,scenario_id:B,scenario:'Duplicate',
  sources:['10.0.0.35 → Duplicate'],source_refs:[{address:'10.0.0.35',scenario_id:B,name:'Duplicate'}]},
  steps:[{...personal,state:'match'},{...shared,rule_id:'one',rule_name:'Shared',state:'possible'},
    {...shared,index:4,route_id:'route1',rule_name:'Local route',state:'possible'}]};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await b.newPage({offline:true,serviceWorkers:'block'}),errors=[];
  p.setDefaultTimeout(5000);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(src,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(initial);
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='scenario'&&action==='inspect'&&args.key===B)
        return reply({targets,settings,source_rules:['DOMAIN,personal.test,DIRECT','MATCH,DIRECT']});
      if(module==='diagnostics'&&args.stage==='last')return reply({report:null});
      if(module==='diagnostics'&&action==='trace')return reply(trace);
      if(module==='diagnostics'&&action==='connections')return reply(snapshot);
    }
    errors.push(u);return r.abort()
  });
  const scene=p.locator('#scenario-editor[open]'),detail=p.locator('.sr-detail[open]');
  const check=async(id,nested=false)=>{
    await scene.waitFor();
    assert.equal(await p.evaluate(()=>draftEdit.key),id);
    if(nested){await detail.waitFor();await p.keyboard.press('Escape');await detail.waitFor({state:'hidden'})}
    await p.locator('#editor-cancel').click()
  };
  await p.goto('https://panel.test/?tab=overview');
  await p.locator('#active .editor-link').click();await check(A);
  await p.locator('nav [data-page=scenarios]').click();
  const link=p.locator('#scenarios-list h3 .editor-link').last();
  const deep=await link.getAttribute('href');
  await link.click();await check(B);
  await p.goto(new URL(deep,p.url()).href);await check(B);
  await p.locator('nav [data-page=diagnostics]').click();
  await p.locator('#diag-trace').click();
  await p.locator('#diag-run').click();
  const root=p.locator('#diagnostics');
  await root.locator('.dg-sources .editor-link').click();await check(B);
  await root.locator('.dg-steps [data-editor=scenarioRule]').first().click();await check(B,true);
  for(const kind of ['rule','route']){
    await root.locator('.dg-steps [data-editor='+kind+']').click();
    const modal=p.locator('dialog[open][aria-labelledby^=network-title]');
    await modal.waitFor();
    assert.equal(await modal.locator('input').first().inputValue(),kind==='rule'?'Shared':'Local route');
    await p.keyboard.press('Escape');await modal.waitFor({state:'hidden'})
  }
  await p.locator('#diag-monitor').click();
  await root.locator('tbody [data-editor=rule]').waitFor();
  assert.equal(await root.locator('tbody [data-editor=rule]').count(),1);
  await p.locator('#diag-client').fill('10.0.0.35');
  const row=root.locator('tbody tr');
  await row.locator('[data-editor=scenario]').click();await check(B);
  await row.locator('[data-editor=scenarioRule]').click();await check(B,true);
  assert.equal(await p.locator('#diag-client').inputValue(),'10.0.0.35');
  await row.getByRole('button',{name:'Путь'}).click();
  await p.locator('#diag-detail [data-editor=scenario]').first().click();await check(B);
  assert.equal(await p.locator('button .editor-link, a .editor-link, select .editor-link').count(),0);
  assert.deepEqual(errors,[]);
  console.log('PASS overview, duplicate IDs, deep link, policy, shared and scenario rules, route, monitor, stale path and filter preservation')
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
