// A built-in scenario borrows a provider profile. Links are independent;
// task ownership must not follow the link to the original profile.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const original='000000000000001a',builtin='000000000000001b',profile='profile-1234';
const originalName='Всё что в блоке через VPN';
const builtinName='Всё что заблокировано через VPN';
const targets=['SELECTOR','DIRECT','TRANSIT','REJECT'].map(value=>({value,label:value}));
const settings={fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]};
const source_rules=['DOMAIN,example.test,DIRECT','MATCH,SELECTOR'];
function automationProfile(interval){
  return {strategy_owner:original,can_choose_strategy:interval===120,balance_strategy:'provider',
    task:{name:'Отбор серверов профиля',enabled:true,interval,steps:[
      {id:'probe',next:'rank',template:'profile_probe',conditions:[],
        inputs:{sources:['group:active'],mode:'simple',address:'',parallel:4,sampling:1,timeout_ms:5000}},
      {id:'rank',next:'',template:'profile_rank',conditions:[],
        inputs:{probe_step:'probe',expected:1,fallback:'',max_rtt_ms:0,tolerance:0,costs:{},baselines:[]}}
    ]}}
}
const meta={tags:['A','B'],group:'auto',interval:120};
const initial={
  active:builtin,revision:7,pending:false,preferred:'DIRECT',channel:'DIRECT',
  scenarios:[
    {id:builtin,name:builtinName,builtin:true,kind:'blocked',subscription:'т2',profile},
    {id:original,name:originalName,profile,subscription:'т2',subscription_id:'1'}
  ],
  nodes:[{name:profile,profile:true,subscription_id:'1',label:originalName,enabled:true,scenario_id:original}],
  network:{targets,clients:[],hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]},
  targets,settings,source_rules,subs:[{id:'1',name:'т2',count:1,enabled:1}],traffic:{},vpn:{},
  automation:{profiles:{[builtin]:automationProfile(240),[original]:automationProfile(120)},
    templates:{profile_probe:{name:'Check',inputs:{}},profile_rank:{name:'Rank',inputs:{}}}},
  profiles_meta:{[builtin]:meta,[original]:meta},pool:{servers:['A','B'],selected:['A']}
};

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1366,height:840}});
    page.setDefaultTimeout(5000);
    const errors=[],saved=[];
    page.on('pageerror',err=>errors.push(err.message));
    await page.addInitScript(()=>{window.EventSource=class{close(){}}});
    await page.route('**/*',r=>{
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
          if(action==='submit'&&args.path==='native/edit'&&args.body.module==='automation'&&args.body.action==='save_task'){
            saved.push(args.body.args);
            return reply({ok:true,key:1})
          }
          if(action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
          if(action==='ack')return reply({ok:true})
        }
        if(module==='scenario'&&action==='inspect'&&args.key===original)
          return reply({targets,settings,source_rules})
      }
      errors.push(u);return r.abort()
    });
    await page.goto('https://panel.test/?tab=balancers');
    const titles=page.locator('#balancers-extra .au-profile-title');
    await titles.first().waitFor();
    assert.equal(await titles.count(),2);
    const links=titles.first().locator('[data-editor=scenario]');
    assert.equal(await links.count(),2,'Original profile and built-in scenario need separate links');
    const originalLink=links.first(),builtinLink=links.last();
    assert.equal(await originalLink.getAttribute('data-editor-id'),original);
    assert.equal(await builtinLink.getAttribute('data-editor-id'),builtin);
    assert.equal(await originalLink.textContent(),'т2 · '+originalName);
    assert.equal(await titles.first().locator('.au-profile-context [data-editor=scenario]').count(),1);
    assert.equal(await builtinLink.textContent(),builtinName);
    const single=titles.last().locator('[data-editor=scenario]');
    assert.equal(await single.count(),1,'Original profile does not link to itself twice');
    assert.equal(await single.getAttribute('data-editor-id'),original);
    const dialog=page.locator('#scenario-editor[open]');
    for(const width of [1366,360]){
      await page.setViewportSize({width,height:840});
      const top=await originalLink.boundingBox(),bottom=await builtinLink.boundingBox();
      assert(bottom.y>=top.y+top.height-1,'Built-in scenario is below the original profile');
      assert(await page.evaluate(()=>document.documentElement.scrollWidth<=document.documentElement.clientWidth+1));
      for(const [link,id] of [[originalLink,original],[builtinLink,builtin]]){
        await link.click();
        await dialog.waitFor();
        assert.equal(await page.evaluate(()=>draftEdit.key),id);
        await page.locator('#editor-cancel').click();
        await dialog.waitFor({state:'hidden'})
      }
    }
    assert.equal(saved.length,0);
    const card=page.locator('#balancers-extra .au-card').filter({has:page.locator('.au-profile-title [data-editor-id="'+builtin+'"]')});
    await card.getByRole('button',{name:'Настроить задачу',exact:true}).click();
    const task=page.locator('.au-dialog[open]');
    await task.getByRole('button',{name:'Сохранить в черновик',exact:true}).click();
    await task.waitFor({state:'hidden'});
    assert.equal(saved.length,1);
    assert.equal(saved[0].scenario,builtin);
    assert.equal(saved[0].task.interval,240);
    assert.equal(saved[0].key,'profile');
    assert.equal(await page.evaluate(()=>state.active),builtin);
    assert.deepEqual(errors,[]);
    console.log('PASS profile links, original and built-in editors, narrow layout, independent task owner')
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
