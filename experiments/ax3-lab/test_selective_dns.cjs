// Isolated browser. A selective blocked preset with a VPN as its default route.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const A='0000000000000001',B='0000000000000002';
const targets=['SELECTOR','LOADBALANCE','CHANNEL-vpn','DIRECT','TRANSIT','REJECT'].map(value=>({value,label:value}));
const initial={
  active:A,revision:7,pending:false,preferred:'LOADBALANCE',channel:'LOADBALANCE',selective_dns:true,
  providers:['telegram-ip'],scenario_geo:[{key:'telegram-ip',kind:'ipcidr',format:'mrs',preset:true,label:'Сети Telegram'}],
  published_scenario_capture:false,router_configured:true,
  scenarios:[{id:A,name:'Selective',kind:'blocked',builtin:true},{id:B,name:'Full',kind:'all',builtin:true}],
  nodes:[],network:{targets,clients:[],hosts:[],groups:[],zones:[],routes:[],providers:[],rules:[],scenario_capture:false},
  targets,subs:[],traffic:{},vpn:{},automation:{},source_rules:['DOMAIN-SUFFIX,a.test,DIRECT','RULE-SET,telegram-ip,SELECTOR','MATCH,DIRECT'],
  settings:{fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]}
};
(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1250,height:890}});
  const errors=[],edits=[];
  let capture=true;
  p.setDefaultTimeout(4800);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',async r=>{
    const u=new URL(r.request().url()),k=u.pathname;
    if(u.host!=='panel.test')return r.abort();
    if(k==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(k))return r.fulfill({path:path.join(source,k==='/'?'native.html':path.basename(k))});
    const reply=json=>r.fulfill({json});
    if(k==='/api/native/status')return reply(initial);
    if(k==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(k==='/api/dashboard')return reply({system:{},now:1});
    if(k==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='scenario'&&action==='capture'){
        await new Promise(resolve=>setTimeout(resolve,115));
        return capture===null?r.fulfill({status:400,json:{ok:false}}):reply({scenario_capture:capture});
      }
      if(module==='queue'&&action==='submit'){edits.push(args);return reply({ok:true,key:1})}
      if(module==='queue'&&action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
      if(module==='queue'&&action==='ack')return reply({ok:true});
    }
    errors.push(k);return r.abort()
  });
  const goto=async()=>{await p.goto('https://panel.test/?tab=rules');await p.waitForSelector('#rule-table .sr-link')};
  const dialog=p.locator('dialog.rule-dialog[open]').last();
  const field=label=>dialog.locator('label').filter({hasText:label}).locator('select').first();
  const dns=field('DNS-ответ для доменов'),destination=field('Маршрутизация');
  const input=dialog.locator('.rule-entry textarea').first();
  async function add(){await p.locator('#sr-add-service').click();await input.fill('hermesagent.com')}
  await goto();
  await p.locator('#rule-table .sr-link').filter({hasText:'Сети Telegram'}).first().click();
  const publish=dialog.locator('[aria-label="Передача сетей в RouterOS"]');
  assert.equal(await publish.locator('option:checked').innerText(),'Автоматически');
  assert.match(await dialog.innerText(),/недостающие маршруты Telegram/);
  await destination.selectOption('DIRECT');
  await p.waitForFunction(()=>document.querySelector('dialog[open] [aria-label="Передача сетей в RouterOS"]').disabled);
  assert.equal(await publish.locator('option:checked').innerText(),'Только в контейнере');
  await goto();await add();
  assert.equal(await dns.inputValue(),'fake-ip');
  await destination.selectOption('DIRECT');assert.equal(await dns.inputValue(),'');
  await destination.selectOption('CHANNEL-vpn');assert.equal(await dns.inputValue(),'fake-ip');
  await input.fill('1.1.1.1/32');assert.equal(await dns.inputValue(),'');
  await input.fill('one.test two.test');assert.equal(await dns.inputValue(),'fake-ip');
  await dns.selectOption('real-ip');await input.fill('other.test');
  assert.equal(await dns.inputValue(),'real-ip');
  await dns.selectOption('');
  await dialog.getByText('Действуют правила DNS и исключения основного сценария.').waitFor();
  const raw=dialog.getByLabel('Полный JSON записи');
  const toggle=title=>dialog.getByRole('button',{name:title,exact:true}).click();
  await toggle('JSON');
  assert.equal(JSON.parse(await raw.inputValue()).dns_answer,undefined);
  await toggle('Параметры');
  assert.equal(await dns.inputValue(),'');
  for(const [text,kind,value] of [
    ['regexp:^a[0-9]{1,3}[.]test$','DOMAIN-REGEX','^a[0-9]{1,3}[.]test$'],
    ['wildcard:*.example.org','DOMAIN-WILDCARD','*.example.org'],
    ['0.0.0.0/0','IP-CIDR','0.0.0.0/0'],
    ['::/0','IP-CIDR','::/0']
  ]){
    await input.fill(text);
    if(value.endsWith('/0'))assert(await dialog.locator('[aria-label="Передача сетей в RouterOS"]').isDisabled());
    await toggle('JSON');
    const {condition}=JSON.parse(await raw.inputValue());
    assert.equal(condition.kind,kind);assert.equal(condition.value,value);
    await toggle('Параметры')
  }
  await input.fill('other.test');
  await dns.selectOption('');
  await dialog.locator('input').first().fill('Manual');
  await dialog.getByText('Сохранить в черновик',{exact:true}).click();
  await dialog.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.args.inherit_dns,true);
  assert.equal(edits.at(-1).body.args.row.dns_answer,undefined);
  await add();
  await dialog.locator('input').first().fill('New');
  await dialog.getByText('Сохранить в черновик',{exact:true}).click();
  await dialog.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.args.row.dns_answer,'fake-ip');
  await add();
  await dns.selectOption('auto');
  await dialog.getByText('Общий режим на вкладке DNS · FakeIP').waitFor();
  await toggle('JSON');
  const manual=JSON.parse(await raw.inputValue());
  assert.equal(manual.dns_answer,'auto');
  delete manual.dns_answer;
  await raw.fill(JSON.stringify(manual));
  await toggle('Параметры');
  assert.equal(await dns.inputValue(),'');
  await toggle('JSON');
  await raw.fill(JSON.stringify({...manual,name:'Inherited'}));
  await toggle('Сохранить в черновик');
  await dialog.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.args.inherit_dns,true);
  assert.equal(edits.at(-1).body.args.row.dns_answer,undefined);
  initial.settings.mode='redir-host';
  initial.dns={mode:'fake-ip'};
  initial.selective_dns=false;
  await goto();await add();
  await input.fill('one.test two.test three.test');
  await dns.selectOption('auto');
  await destination.selectOption('TRANSIT');
  await dialog.getByText('Общий режим на вкладке DNS · RealIP').waitFor();
  await destination.selectOption('SELECTOR');
  await dialog.locator('input').first().fill('Auto');
  await toggle('JSON');await toggle('Параметры');
  assert.equal(await dns.inputValue(),'auto');
  await toggle('Сохранить в черновик');
  await dialog.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.args.row.dns_answer,'auto');
  assert.equal(edits.at(-1).body.args.row.condition.children.length,3);
  initial.settings.mode='fake-ip';initial.selective_dns=true;
  await goto();
  await p.locator('#sr-new').click();await input.fill('two.test');
  await destination.selectOption('SELECTOR');assert.equal(await dns.inputValue(),'fake-ip');
  initial.selective_dns=false;
  await goto();await add();assert.equal(await dns.inputValue(),'');
  initial.pending=true;initial.network.scenario_capture=true;initial.changes={sections:['network']};
  await goto();await p.locator('#draft-apply').click();
  const warn=p.locator('#draft-capture');
  assert.match(await warn.innerText(),/Включится перехват всего LAN/);
  await p.locator('#draft-back').click();await p.locator('#draft-discard').click();
  assert.equal(await warn.isVisible(),false);await p.locator('#draft-back').click();
  assert.equal(edits.length,4);
  initial.network.check_ipv4=['91.108.4.0/22'];
  await goto();
  const submit=p.locator('#draft-submit');
  for(const answer of [false,true,null]){
    capture=answer;
    await p.locator('#draft-apply').click();
    assert(await submit.isDisabled());
    await p.waitForSelector('#draft-submit:enabled');
    assert.equal(await warn.isVisible(),answer!==false);
    if(answer===null)assert.match(await warn.innerText(),/Возможен/);
    await p.locator('#draft-back').click()
  }
  capture=false;await p.locator('#draft-apply').click();await submit.click();
  await p.waitForSelector('#draft-confirm:not([open])',{state:'attached'});
  await p.waitForFunction(()=>!document.getElementById('draft-apply').disabled);
  assert.equal(edits.at(-1).body.allow_capture,false);
  initial.pending=false;capture=true;
  await p.goto('https://panel.test/?tab=scenarios');
  await p.locator('#scenarios-list button.scenario-choice').first().click();
  await p.waitForSelector('#apply:enabled');
  assert.match(await p.locator('#switch-capture').innerText(),/перехват всего LAN/);
  await p.locator('#cancel').click();
  assert.deepEqual(errors,[]);
  console.log('PASS selective domain DNS, manual answers, scenario rules, LAN warnings, route verification, cancellation');
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
