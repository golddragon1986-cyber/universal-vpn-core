// Isolated Chromium and a local API fixture. No router or subscription access.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const A='0000000000000001',B='0000000000000002';
const targets=['SELECTOR','CHANNEL-vpn','DIRECT','REJECT'].map(value=>({value,label:value}));
const client=(id,address,name,route)=>({id,address,name,route,enabled:true});
const rule=(id,name,members)=>({id,name,members,condition:{kind:'DOMAIN-SUFFIX',value:id+'.example.org'},target:'SELECTOR',enabled:true});
const state={
  active:A,revision:7,pending:false,preferred:'CHANNEL-vpn',channel:'CHANNEL-vpn',selective_dns:true,
  published_scenario_capture:false,router_configured:true,
  scenarios:[{id:A,name:'Основной',kind:'blocked',builtin:true},{id:B,name:'Всё через VPN',kind:'all',builtin:true}],
  nodes:[],network:{targets,clients:[
    client('lan','10.0.0.0/24','LAN','RULES'),client('pc','10.0.0.35/32','Ноутбук','SCENARIO:'+B+':CHANNEL-vpn'),
    client('office','192.168.88.0/24','Офис','SCENARIO:'+B+':CHANNEL-vpn'),
    client('bypass','10.0.0.6','Мимо','BYPASS'),client('fixed','10.0.0.4','Фиксированный','DIRECT'),
    client('main','10.0.0.7','Планшет','SCENARIO:'+A+':DIRECT')],
    hosts:[],groups:[],zones:[],routes:[],providers:[],rules:[
      rule('shared','Старое правило'),rule('pc-only','Только ноутбук',['pc']),
      rule('common-pc','Оба режима',['*','pc']),rule('office-only','Только офис',['office'])],scenario_capture:false},
  targets,subs:[],traffic:{},vpn:{},automation:{},source_rules:['DOMAIN-SUFFIX,default.test,DIRECT','MATCH,DIRECT'],
  settings:{fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]}
};
(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1250,height:890}});
  const errors=[],edits=[];
  p.setDefaultTimeout(4500);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',async r=>{
    const u=new URL(r.request().url()),k=u.pathname;
    if(u.host!=='panel.test')return r.abort();
    if(k==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(k))return r.fulfill({path:path.join(source,k==='/'?'native.html':path.basename(k))});
    const reply=json=>r.fulfill({json});
    if(k==='/api/native/status')return reply(state);
    if(k==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(k==='/api/dashboard')return reply({system:{},now:1});
    if(k==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='scenario'&&action==='inspect'){
        if(args.client==='office')await new Promise(resolve=>setTimeout(resolve,80));
        return reply({source_rules:['DOMAIN-SUFFIX,personal.test,SELECTOR','MATCH,DIRECT'],
          settings:state.settings,targets,providers:[],client_effective:true,
          rules:[{type:'DOMAIN',payload:args.client+'.test',target:'DIRECT'}]});
      }
      if(module==='queue'&&action==='submit'){
        edits.push(args.body);
        const item=args.body.args.row;
        if(item){
          const index=state.network.rules.findIndex(v=>v.id===item.id);
          if(index>=0)state.network.rules[index]=item;else state.network.rules.push(item);
        }
        state.revision++;return reply({ok:true,key:1});
      }
      if(module==='queue'&&action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
      if(module==='queue'&&action==='ack')return reply({ok:true});
    }
    errors.push(k);return r.abort();
  });
  const scope=p.locator('#sr-client'),table=p.locator('#rule-table'),picker=p.locator('#sr-choose');
  const dialog=p.locator('dialog.rule-dialog[open]').last();
  const members=()=>dialog.locator('[data-member]').evaluateAll(nodes=>nodes.map(n=>n.dataset.member));
  const search=dialog.getByRole('combobox',{name:'Участники'});
  const dropdown=dialog.getByRole('listbox',{name:'Участники'});
  const click=name=>dialog.getByRole('button',{name,exact:true}).click();
  const manual=()=>table.locator('[data-origin=shared]').allTextContents();
  async function check(values){
    await p.locator('#sr-rule-body').waitFor();
    assert.deepEqual((await manual()).map(s=>s.replace(/^\d+\. /,'')),values);
  }
  await p.goto('https://panel.test/?tab=rules');
  await table.locator('.sr-link').first().waitFor();
  assert.equal(await p.locator('select#sr-choose').count(),0);
  assert.equal(await picker.getAttribute('data-scenario'),A);
  assert.deepEqual(await scope.locator('option').evaluateAll(a=>a.map(v=>v.value)),['*','pc','office','main']);
  await check(['Старое правило','Оба режима']);
  await p.locator('#sr-add-service').click();assert.deepEqual(await members(),['*']);
  await dialog.locator('[data-member="*"]').click();
  await click('Сохранить в черновик');
  assert.match(await dialog.getByRole('alert').last().innerText(),/участника/);
  assert.equal(edits.length,0);
  await click('Отмена');
  await scope.selectOption('pc');await check(['Только ноутбук','Оба режима']);
  assert.equal(await picker.getAttribute('data-scenario'),B);
  assert.equal(await picker.innerText(),'Всё через VPN');
  assert.match(await p.locator('#sr-scope').innerText(),/назначений · 2/);
  assert.match(await p.locator('#sr-diagnostics').textContent(),/pc\.test/);
  await table.locator('[data-origin=profile]').first().click();
  await p.locator('.sr-detail[open] .sr-warning').waitFor();
  assert.equal(await p.locator('.sr-detail[open] .rule-members').count(),0);
  await p.keyboard.press('Escape');await p.keyboard.press('Escape');
  await p.locator('#sr-add-service').click();assert.deepEqual(await members(),['pc']);
  const field=dialog.locator('.rule-entry textarea').first();
  await dialog.locator('input').first().fill('Совместное');
  await field.fill('special.example.org');
  await search.fill('офис');
  assert.equal(await dropdown.getByRole('option').count(),1);
  await search.press('Enter');
  assert.deepEqual(await members(),['pc','office']);
  await search.fill('192.168');
  assert.equal(await dropdown.getByRole('option',{selected:true}).count(),1);
  await search.fill('Общее');
  await dropdown.getByRole('option',{name:'Общее'}).click();
  await search.press('Escape');
  assert(!await dropdown.isVisible());
  assert.equal(await dialog.locator('.rm-control [data-member]').count(),3);
  assert.deepEqual(await members(),['pc','office','*']);
  await click('JSON');
  const raw=dialog.getByLabel('Полный JSON записи');
  assert.deepEqual(JSON.parse(await raw.inputValue()).members,['pc','office','*']);
  await click('Параметры');
  await dialog.locator('[data-member="*"]').click();
  assert(await dialog.getByLabel('Передача сетей в RouterOS').isDisabled());
  await dialog.getByRole('button',{name:'Показать участников'}).click();
  assert.equal(await dropdown.getByRole('option',{selected:true}).count(),2);
  if(process.env.RULE_CAPTURE){
    const box=await dialog.locator('.rule-members').boundingBox();
    const menu=await dropdown.boundingBox();
    const clip={x:box.x-12,y:box.y-10,width:box.width+24,height:menu.y+menu.height-box.y+20};
    await p.screenshot({path:path.join(process.env.RULE_CAPTURE,'list.png'),clip});
  }
  await search.press('Escape');
  if(process.env.RULE_CAPTURE)await p.screenshot({path:path.join(process.env.RULE_CAPTURE,'editor.png')});
  await click('Сохранить в черновик');
  await dialog.waitFor({state:'hidden'});
  assert.deepEqual(edits.at(-1).args.row.members,['pc','office']);
  assert.equal(edits.at(-1).args.row.dns_answer,undefined);
  await check(['Только ноутбук','Оба режима','Совместное']);
  await scope.selectOption('office');await check(['Только офис','Совместное']);
  await table.getByText('2. Совместное',{exact:true}).click();
  assert.deepEqual(await members(),['pc','office']);
  await dialog.locator('[data-member=pc]').click();
  await click('Сохранить в черновик');await dialog.waitFor({state:'hidden'});
  assert.deepEqual(edits.at(-1).args.row.members,['office']);
  assert.equal(edits.at(-1).args.row.id,edits.at(-2).args.row.id);
  await scope.selectOption('pc');await check(['Только ноутбук','Оба режима']);
  if(process.env.RULE_CAPTURE)await p.screenshot({path:path.join(process.env.RULE_CAPTURE,'scope.png')});
  await scope.selectOption('office');await scope.selectOption('main');await check([]);
  assert.equal(await picker.getAttribute('data-scenario'),A);
  await p.waitForFunction(()=>document.querySelector('#sr-diagnostics').textContent.includes('main.test'));
  await scope.selectOption('*');await check(['Старое правило','Оба режима']);
  assert.equal(await picker.getAttribute('data-scenario'),A);
  assert.equal(await picker.innerText(),'Основной · Действует');
  await p.setViewportSize({width:390,height:844});
  assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await p.locator('#sr-add-service').click();
  await search.press('ArrowDown');await search.press('ArrowDown');await search.press('Enter');
  assert.deepEqual(await members(),['*','pc']);
  await search.press('Escape');
  await search.press('Backspace');assert.deepEqual(await members(),['*']);
  await search.fill('неттакого');
  assert.equal(await dropdown.getByRole('option').count(),0);
  await search.press('Escape');
  assert(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth));
  await click('Отмена');
  assert.deepEqual(errors,[]);
  console.log('Rule audience, client preview, inherited defaults, scenario warning and draft edits passed');
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
