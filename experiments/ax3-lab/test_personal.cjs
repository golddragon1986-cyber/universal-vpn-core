// Offline test of the actual client, lease and scheduler controls and their API payloads.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const base='0000000000000000',builtin='0000000000000001',profile='0000000000000002',custom='0000000000000003',stale='0000000000000004';
const lease={id:'lease',address:'10.0.0.15',server:'dhcp1',mac:'02:00:00:00:00:01',host:'Test',owner:'f'.repeat(64),active:true,dynamic:true};
const status={
  active:base,revision:4,pending:false,preferred:'CHANNEL-good',channel:'CHANNEL-good',
  router_configured:true,settings:{fallback:'inherit',mode:'fake-ip',rules:[],upstreams:['8.8.8.8']},
  scenarios:[{id:base,name:'Без сценария'},{id:builtin,name:'Всё через VPN',builtin:true,kind:'all'},
    {id:profile,name:'EU',subscription:'ISP',profile:'profile-eu'},
    {id:custom,name:'Дом',custom:true,kind:'custom'},{id:stale,name:'Gone',profile:'profile-gone'}],
  nodes:[{name:'profile-eu',profile:true,subscription_id:'s',enabled:false,label:'EU'},
    {name:'profile-gone',profile:true,subscription_id:'s',stale:true,enabled:false,label:'Gone'},
    {name:'good',channel:'CHANNEL-good',label:'Via A',enabled:true},
    {name:'off',channel:'CHANNEL-off',label:'Via B',enabled:false}],
  network:{
    clients:[{id:'one',address:'10.0.0.7',name:'Office',enabled:true,list:'',route:'RULES'}],
    targets:['SELECTOR','DIRECT','TRANSIT','REJECT','LOADBALANCE','CHANNEL-good','CHANNEL-off'].map(value=>
      ({value,label:value==='CHANNEL-good'?'Via A':value})),
    hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]
  },
  vpn:{},traffic:{},subs:[],personal:{[profile]:{name:'EU',channels:['CHANNEL-good'],profile:'profile-eu'}},
  automation:{tasks:{
    personal:{name:'Group job',owner_scenario:profile,owner_scope:'personal',enabled:true,steps:[],interval:300},
    idle:{name:'Inactive group',owner_scenario:base,owner_scope:'personal',enabled:true,steps:[],interval:300}
  }}
};
async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1366,height:840}});
    page.setDefaultTimeout(5500);
    const errors=[],edits=[],receipts=new Set();
    page.on('pageerror',err=>{errors.push(err.message);console.error(err.stack)});
    await page.addInitScript(()=>{window.EventSource=class{close(){}}});
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url()),p=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(p==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(p))
        return r.fulfill({path:path.join(source,p==='/'?'native.html':path.basename(p))});
      const reply=json=>r.fulfill({json});
      if(p==='/api/native/status')return reply(status);
      if(p==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(p==='/api/dashboard')return reply({system:{},now:1});
      if(p==='/api/native/run'){
        const {action,module,args}=r.request().postDataJSON();
        if(module==='network'&&action==='router_clients')return reply({clients:[],lists:{},live:true});
        if(module==='network'&&action==='leases')return reply({leases:[lease]});
        if(module==='network'&&action==='lookup')return reply({client:status.network.clients[0]});
        if(module==='queue'&&action==='submit'){
          const {body,nonce}=args;
          edits.push(body);
          if(args.path!=='native/edit'||body.module!=='network'||body.revision!==status.revision)errors.push('bad edit');
          if(body.action==='client_change'){
            for(const item of body.args.items||[body.args]){
              const idx=status.network.clients.findIndex(row=>row.id===item.key);
              if(idx<0)status.network.clients.push(item.row);else status.network.clients[idx]=item.row
            }
          }else if(body.action==='client_lease'){
            status.network.clients.push({id:'dhcp',address:lease.address,dhcp_owner:lease.owner,enabled:true,route:body.args.route})
          }else errors.push(body.action);
          receipts.add(nonce);status.revision++;status.pending=true;
          return reply({ok:true,key:edits.length})
        }
        if(module==='queue'&&action==='result'&&receipts.has(args.nonce))return reply({ok:true,state:'finished',result:{ok:true}});
        if(module==='queue'&&action==='ack'){receipts.delete(args.nonce);return reply({ok:true})}
        errors.push(module+'/'+action)
      }
      return r.abort()
    });
    await page.goto('https://panel.test/?tab=scheduler');
    const card=name=>page.locator('#scheduler .au-card').filter({hasText:name});
    const btn=(root,name)=>root.getByRole('button',{name,exact:true});
    await card('Group job').locator('.au-personal').waitFor();
    assert.match(await card('Group job').innerText(),/Один запуск на группу/);
    assert(await btn(card('Group job'),'Запустить').isEnabled());
    assert(await btn(card('Inactive group'),'Запустить').isDisabled());
    const task=page.locator('dialog.au-dialog[open]'),owner=task.locator('select:has(option[value="personal:'+profile+'"])');
    await btn(card('Group job'),'Редактировать').click();
    assert.equal(await owner.inputValue(),'personal:'+profile);
    await owner.selectOption(builtin);await btn(task,'JSON').click();
    const taskValue=async()=>JSON.parse(await task.locator('textarea').inputValue());
    assert.equal((await taskValue()).owner_scenario,builtin);
    assert.equal((await taskValue()).owner_scope,undefined);
    await btn(task,'Отмена').click();
    await btn(card('Group job'),'Клонировать').click();
    assert.equal(await owner.inputValue(),'');
    await btn(task,'JSON').click();
    assert.equal((await taskValue()).owner_scenario,undefined);
    assert.equal((await taskValue()).owner_scope,undefined);
    await btn(task,'Отмена').click();
    await btn(card('Inactive group'),'Редактировать').click();
    await owner.selectOption('personal:'+profile);await btn(task,'JSON').click();
    assert.equal((await taskValue()).owner_scenario,profile);
    assert.equal((await taskValue()).owner_scope,'personal');
    await btn(task,'Отмена').click();
    await page.locator('nav a[data-page="clients"]').click();
    const row=page.locator('tr[data-client-id="one"]');
    const route=row.locator('td:nth-child(2) select'),policyName=row.locator('td:nth-child(3) select');
    const dialog=page.locator('dialog[open]'),scenario=dialog.locator('.cp-scenario'),channel=dialog.locator('.cp-channel');
    const save=async(name='Сохранить в черновик')=>{
      await btn(dialog,name).click();
      await dialog.waitFor({state:'hidden'});
      await page.waitForFunction(rev=>state.revision===rev&&!busy&&!pending,status.revision)
    };
    const options=field=>field.locator('option').evaluateAll(items=>items.map(o=>o.value));
    const selected=field=>field.locator('option:checked').textContent();
    const setChoice=async (input,selection)=>{
      const previous=status.revision;
      await input.selectOption(selection);
      await page.waitForFunction(rev=>state.revision>rev&&!busy&&!pending,previous)
    };
    assert.deepEqual(await options(policyName),['RULES',builtin,profile,custom]);
    assert.equal(await route.inputValue(),'RULES');
    assert.equal(await selected(route),'Via A');
    assert.equal(await selected(policyName),"Общий сценарий");
    assert.equal(await row.locator('input').count(),1);
    assert.equal(edits.length,0);
    await setChoice(policyName,profile);
    assert.equal(edits.at(-1).args.row.route,'SCENARIO:'+profile);
    assert.equal(edits.at(-1).args.row.name,'Office');
    assert.equal(await selected(policyName),'EU');
    assert.equal(await row.locator('td:nth-child(3) button,td:nth-child(3) small').count(),0);
    await setChoice(policyName,builtin);
    await setChoice(route,'CHANNEL-good');
    const chosen='SCENARIO:'+builtin+':CHANNEL-good';
    assert.equal(edits.at(-1).args.row.route,chosen);
    assert.equal(await selected(route),'Via A');
    assert.equal(await selected(policyName),status.scenarios[1].name);
    assert.deepEqual(await row.locator('.cp-actions button').allTextContents(),['Включено','Удалить']);
    assert.equal(await page.locator('.cp-matrix').getByRole('button',{name:'JSON',exact:true}).count(),0);
    assert(await page.locator('.cp-tools button').evaluateAll(bs=>bs.every(b=>b.scrollWidth<=b.clientWidth+1)));
    const lookup=page.locator('#clients .cp-more .box').filter({hasText:'Политика по адресу клиента'});
    await lookup.locator('input').fill('10.0.0.7');await btn(lookup,'Проверить').click();
    await lookup.getByText(/Всё через VPN · Via A/).waitFor();
    await setChoice(policyName,'RULES');
    await policyName.locator('option[value="RULES"]:checked').waitFor({state:'attached'});
    assert.equal(await selected(policyName),"Общий сценарий");
    assert.equal(edits.at(-1).args.row.route,'RULES');
    await btn(page.locator('#clients'),'Добавить клиента').click();
    await dialog.locator('input[placeholder*="10.0.0.35"]').fill('10.0.1.0/24');
    const policy=dialog.locator('select:has(option[value="SCENARIO"])');
    await policy.selectOption('SCENARIO');await scenario.selectOption(custom);await channel.selectOption('TRANSIT');
    await btn(dialog,'JSON').click();
    assert.equal(JSON.parse(await dialog.locator('textarea:visible').inputValue()).route,'SCENARIO:'+custom+':TRANSIT');
    await btn(dialog,'Параметры').click();
    assert.equal(await channel.inputValue(),'TRANSIT');
    await save();
    assert.equal(edits.at(-1).args.row.route,'SCENARIO:'+custom+':TRANSIT');
    assert.equal(edits.at(-1).args.row.name,"Контейнер \u00b7 10.0.1.0/24");
    await btn(page.locator('#clients'),'Списком').click();
    await policy.selectOption('SCENARIO');await scenario.selectOption(builtin);await channel.selectOption('DIRECT');
    await dialog.locator('textarea').fill('10.0.2.0/24\n10.0.3.8-10.0.3.10');
    await save('Добавить в черновик');
    assert.deepEqual(edits.at(-1).args.items.map(x=>x.row.route),Array(2).fill('SCENARIO:'+builtin+':DIRECT'));
    assert.deepEqual(edits.at(-1).args.items.map(x=>x.row.name),["Контейнер \u00b7 10.0.2.0/24", "Контейнер \u00b7 10.0.3.8-10.0.3.10"]);
    const dhcp=page.locator('tr[data-lease-id="lease"]');
    await dhcp.locator('select').selectOption('SCENARIO');
    await scenario.selectOption(profile);await save();
    assert.equal(edits.at(-1).action,'client_lease');assert.equal(edits.at(-1).args.route,'SCENARIO:'+profile);
    await page.setViewportSize({width:360,height:800});
    assert(await row.locator('.cp-actions').evaluate(el=>el.children.length===2&&el.scrollWidth<=el.clientWidth+1));
    await page.locator('#language-toggle').click();
    assert.equal(await selected(dhcp.locator('select')),'EU');
    await dhcp.locator('select').selectOption('SCENARIO');
    assert.match(await dialog.innerText(),/Only the selected scenario/);
    assert.equal(await scenario.inputValue(),profile);
    assert(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
    await btn(dialog,'Cancel').click();
    assert.deepEqual(errors,[]);
    console.log('PASS personal client scenarios, DHCP, single and bulk edits, reset, lookup, JSON, scheduler, EN and mobile');
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
