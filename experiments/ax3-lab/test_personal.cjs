// Offline test of the actual client, lease and scheduler controls and their API payloads.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const base='0000000000000000',builtin='0000000000000001',profile='0000000000000002',custom='0000000000000003',stale='0000000000000004';
const lease={id:'lease',address:'10.0.0.15',server:'dhcp1',mac:'02:00:00:00:00:01',host:'Test',owner:'f'.repeat(64),active:true,dynamic:true};
const leases=[lease,
  {...lease,id:'fixed',owner:'a'.repeat(64),address:'192.168.88.254',host:'Offline',active:false,dynamic:false},
  {...lease,id:'idle',owner:'b'.repeat(64),address:'10.0.0.9',active:false},
  {...lease,id:'manual',owner:'c'.repeat(64),address:'10.0.0.7'}];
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
    targets:['SELECTOR','DIRECT','TRANSIT','REJECT','LOADBALANCE','BAL-test','BAL-off','CHANNEL-good','CHANNEL-off','CHANNEL-profile-gone'].map(value=>
      ({value,label:value==='CHANNEL-good'?'Via A':value==='BAL-test'?'Office VPN':value})),
    hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]
  },
  vpn:{},traffic:{},subs:[],personal:{[profile]:{name:'EU',channels:['CHANNEL-good'],profile:'profile-eu'}},
  automation:{balancers:{'BAL-off':{enabled:false}},tasks:{
    'vpn-health':{name:'Probe all',enabled:true,steps:[],interval:120},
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
    const errors=[],edits=[],receipts=new Map();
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
        if(module==='network'&&action==='leases')return reply({leases});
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
          }else if(body.action==='client_sync'){
            receipts.set(nonce,{ok:true,lan_sync:{added:['192.168.88.0/24'],removed:['172.22.1.0/24'],unchanged:['10.0.0.0/24'],
              panel_added:['192.168.88.1'],panel_removed:['172.22.1.1'],panel_unchanged:['10.0.0.253'],panel_conflicts:['10.0.0.8']}});
            status.revision++;
            return reply({ok:true,key:edits.length})
          }else if(body.action==='client_lease'){
            const {id,owner,address,action,route}=body.args;
            const l=leases.find(x=>x.id===id);
            assert.equal(l.owner,owner);assert.equal(l.address,address);
            const rows=status.network.clients,existing=rows.find(c=>c.dhcp_owner===owner);
            if(action==='add'){
              assert(!existing&&!route);
              rows.push({id:'lease-'+owner,address,dhcp_owner:owner,list:'DHCP',enabled:true,route:'RULES',name:'Контейнер · '+address});
              if(l.dynamic)status.network.dhcp=[{id,action:'pin'}]
            }else if(action==='route')existing.route=route;
            else if(action==='cancel'){
              rows.splice(rows.indexOf(existing),1);status.network.dhcp=[]
            }else errors.push(action)
          }else if(body.action==='remove'){
            status.network.clients=status.network.clients.filter(c=>c.id!==body.args.key)
          }else errors.push(body.action);
          if(!status.pending)status.applied_clients=[{id:'one',address:'10.0.0.7',name:'Office',enabled:true,list:'',route:'RULES'}];
          receipts.set(nonce,{ok:true});status.revision++;status.pending=true;
          return reply({ok:true,key:edits.length})
        }
        if(module==='queue'&&action==='result'&&receipts.has(args.nonce))return reply({ok:true,state:'finished',result:receipts.get(args.nonce)});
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
    for(const width of [1366,1073,820,390]){
      await page.setViewportSize({width,height:840});
      for(const [name,n] of [['Probe all',4],['Group job',5]]){
        const info=await card(name).evaluate(c=>{
          const b=c.querySelectorAll('.au-actions button');
          const edge=c.getBoundingClientRect().right-1-parseFloat(getComputedStyle(c).paddingRight);
          return [b.length,Math.round(edge-b[b.length-1].getBoundingClientRect().right),c.scrollWidth-c.clientWidth];
        });
        assert.deepEqual(info,[n,0,0]);
      }
    }
    await page.setViewportSize({width:1366,height:840});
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
    assert.deepEqual(await options(policyName),['RULES',builtin,custom]);
    assert.equal(await route.locator('option.is-current').getAttribute('value'),'RULES');
    assert.equal(await policyName.locator('option.is-current').getAttribute('value'),'RULES');
    assert(await route.evaluate(n=>n.classList.contains('is-current')));
    assert(await policyName.evaluate(n=>n.classList.contains('is-current')));
    // The closed select is green, but its popup must not inherit that color
    // for other choices or group labels. Check computed styles, not just classes.
    for(const field of [route,policyName]){
      const palette=await field.evaluate(select=>{
        const color=node=>getComputedStyle(node).color;
        const entries=[...select.querySelectorAll('option,optgroup')];
        const probe=document.createElement('span');
        probe.style.color='var(--green)';
        select.parentElement.append(probe);
        const current=color(probe);
        probe.remove();
        return {closed:color(select),current,green:entries.filter(n=>color(n)===current).map(n=>n.value),
          ordinary:[...new Set(entries.filter(n=>!n.disabled&&!n.classList.contains('is-current')).map(color))]}
      });
      assert.equal(palette.closed,palette.current);
      assert.deepEqual(palette.green,['RULES']);
      assert.deepEqual(palette.ordinary,[await page.locator('body').evaluate(n=>getComputedStyle(n).color)]);
    }
    assert.equal(await route.inputValue(),'RULES');
    assert.equal(await selected(route),'Основной маршрут · Сейчас');
    assert.equal(await route.getAttribute('title'),'Основной маршрут · Via A');
    const disabledTargets=['SELECTOR','CHANNEL-off','CHANNEL-profile-gone','SCENARIO:'+profile,'BAL-off'];
    assert(!(await options(route)).some(key=>disabledTargets.includes(key)));
    const pools=route.locator('optgroup[label="Балансировщики"]');
    assert.deepEqual(await pools.locator('option').allTextContents(),['⚖︎ Общий пул','⚖︎ Office VPN']);
    assert.equal(await route.locator('optgroup[label="Фиксированный маршрут"] option[value="LOADBALANCE"]').count(),0);
    for(const action of ['Добавить клиента','Списком']){
      await btn(page.locator('#clients'),action).click();
      const chooser=dialog.locator('select:has(option[value="SCENARIO"])');
      assert(!(await options(chooser)).some(key=>disabledTargets.includes(key)));
      await chooser.selectOption('SCENARIO');
      assert(!(await options(scenario)).includes(profile));
      assert(!(await options(channel)).includes('CHANNEL-off'));
      await btn(dialog,'Отмена').click()
    }
    assert.equal(await selected(policyName),"Общий сценарий · Сейчас");
    const filterRoute=page.locator('#clients .cp-tools select').first();
    const filterScenario=page.locator('#clients .cp-tools select').last();
    assert.deepEqual(await options(filterRoute),['','MAIN','CHANNEL-good']);
    assert.deepEqual(await options(filterScenario),['','RULES']);
    if(process.env.CLIENT_SHOTS)await page.locator('#clients .cp-card').first().screenshot({path:path.join(process.env.CLIENT_SHOTS,'clients.png')});
    assert.equal(await row.locator('input').count(),1);
    assert.equal(edits.length,0);
    await page.locator('#dhcp-refresh').click();
    await page.locator('#dhcp-refresh:enabled').waitFor();
    assert.equal(edits.length,0);
    await btn(page.locator('.cp-header-tools'),'Обновить').click();
    await page.locator('.cp-sync').getByText(/Сети LAN обновлены/).waitFor();
    assert.equal(edits.at(-1).action,'client_sync');
    assert.match(await page.locator('.cp-sync').innerText(),/192\.168\.88\.0\/24/);
    assert.match(await page.locator('.cp-sync').innerText(),/172\.22\.1\.0\/24/);
    assert.deepEqual(await page.locator('.cp-sync a').evaluateAll(nodes=>nodes.map(a=>a.href)),
      ['http://192.168.88.1:19091/','http://10.0.0.253:19091/']);
    assert.match(await page.locator('.cp-sync').innerText(),/172\.22\.1\.1:19091/);
    assert.match(await page.locator('.cp-sync').innerText(),/Конфликт порта 19091/);
    assert.equal(status.pending,false);
    status.nodes[0].enabled=status.nodes[0].independent=true;
    status.revision++;
    await page.evaluate(v=>{state=v;window.renderNetwork(v,'clients')},status);
    await setChoice(route,'SCENARIO:'+profile);
    assert.equal(edits.at(-1).args.row.route,'SCENARIO:'+profile);
    assert.equal(edits.at(-1).args.row.name,'Office');
    assert.equal(await selected(policyName),'EU');
    assert(!(await policyName.evaluate(n=>n.classList.contains('is-current'))));
    assert.equal(await policyName.locator('option.is-current').getAttribute('value'),'RULES');
    assert.deepEqual(await options(policyName),['RULES',builtin,profile,custom]);
    assert.equal(await row.locator('td:nth-child(3) button,td:nth-child(3) small').count(),0);
    await setChoice(policyName,builtin);
    assert.equal(await selected(route),'Основной маршрут');
    await setChoice(route,'LOADBALANCE');
    assert.equal(await selected(route),'⚖︎ Общий пул');
    assert.equal(edits.at(-1).args.row.route,'SCENARIO:'+builtin+':LOADBALANCE');
    await setChoice(route,'CHANNEL-good');
    assert(!(await options(policyName)).includes(profile));
    const chosen='SCENARIO:'+builtin+':CHANNEL-good';
    assert.equal(edits.at(-1).args.row.route,chosen);
    assert.equal(await selected(route),'Via A');
    assert.equal(await route.locator('option[value="LOADBALANCE"]').textContent(),'⚖︎ Общий пул');
    assert.equal(await selected(policyName),status.scenarios[1].name);
    assert.deepEqual(await row.locator('.cp-actions button').allTextContents(),['Включено','Удалить']);
    assert.equal(await page.locator('.cp-matrix').getByRole('button',{name:'JSON',exact:true}).count(),0);
    assert(await page.locator('.cp-tools button').evaluateAll(bs=>bs.every(b=>b.scrollWidth<=b.clientWidth+1)));
    const lookup=page.locator('#clients .cp-more .box').filter({hasText:'Политика по адресу клиента'});
    await lookup.locator('input').fill('10.0.0.7');await btn(lookup,'Проверить').click();
    await lookup.getByText(/Всё через VPN · Via A/).waitFor();
    await setChoice(policyName,'RULES');
    await policyName.locator('option[value="RULES"]:checked').waitFor({state:'attached'});
    assert.equal(await selected(policyName),"Общий сценарий · Сейчас");
    assert.equal(edits.at(-1).args.row.route,'RULES');
    assert.equal(await selected(route),'Основной маршрут · Сейчас');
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
    const beforeFilter=edits.length;
    await filterScenario.selectOption(builtin);
    assert.equal(await page.locator('.cp-matrix tbody tr').count(),2);
    assert.equal(await page.locator('.cp-matrix select.is-current').count(),0);
    await filterRoute.selectOption('TRANSIT');
    assert.deepEqual(await options(filterScenario),['',custom]);
    assert.equal(await filterScenario.inputValue(),'');
    assert.equal(await page.locator('.cp-matrix tbody tr').count(),1);
    await filterScenario.selectOption(custom);
    assert.equal(new URL(page.url()).searchParams.get('client_scenario'),custom);
    await btn(page.locator('.cp-tools'),'Сбросить поиск').click();
    assert.equal(await page.locator('.cp-matrix tbody tr').count(),4);
    assert.equal(edits.length,beforeFilter);
    const dhcpRow=id=>page.locator('tr[data-lease-id="'+id+'"]');
    const clientRow=l=>page.locator('tr[data-client-id="lease-'+l.owner+'"]');
    const dhcp=dhcpRow('lease'),fixed=dhcpRow('fixed');
    assert.equal(await page.locator('.dl-table select').count(),0);
    assert.deepEqual(await page.locator('.dl-table th').allTextContents(),['Устройство','IP-адрес','MAC','Статус','Действия']);
    assert(await btn(dhcpRow('idle'),'Добавить в клиенты').isDisabled());
    assert(await btn(dhcpRow('manual'),'В клиентах').isEnabled());
    await page.locator('.cp-tools input').fill('does-not-match');
    await btn(dhcp,'Добавить в клиенты').click();
    const linked=clientRow(lease);
    await linked.locator('select:enabled').first().waitFor();
    assert.equal(edits.at(-1).args.action,'add');
    assert.equal(status.network.dhcp[0].action,'pin');
    assert.equal(await linked.locator('input').count(),0);
    const count=edits.length;
    await btn(dhcp,'В клиентах').click();
    assert.equal(edits.length,count);
    await setChoice(linked.locator('td:nth-child(2) select'),'SCENARIO:'+profile);
    assert.equal(edits.at(-1).args.route,'SCENARIO:'+profile);
    await btn(linked,'Удалить').click();
    await linked.waitFor({state:'detached'});
    assert.equal(edits.at(-1).args.action,'cancel');
    assert.deepEqual(status.network.dhcp,[]);
    await btn(fixed,'Добавить в клиенты').click();
    await clientRow(leases[1]).waitFor();
    assert.deepEqual(status.network.dhcp,[]);
    await btn(clientRow(leases[1]),'Удалить').click();
    await clientRow(leases[1]).waitFor({state:'detached'});
    assert.equal(edits.at(-1).action,'remove');
    assert.equal(await btn(fixed,'Добавить в клиенты').count(),1);
    await page.setViewportSize({width:360,height:800});
    assert(await row.locator('.cp-actions').evaluate(el=>el.children.length===2&&el.scrollWidth<=el.clientWidth+1));
    await page.locator('#language-toggle').click();
    await btn(dhcp,'Add to clients').waitFor();
    assert.equal(await route.locator('option[value="LOADBALANCE"]').innerText(),'⚖︎ Shared pool');
    assert(await dhcp.locator('.dl-actions').evaluate(el=>el.scrollWidth<=el.clientWidth+1));
    assert.match(await selected(route),/Current$/);
    assert.match(await selected(policyName),/Current$/);
    assert.equal(await selected(filterScenario),'All scenarios');
    await page.evaluate(({data,id})=>{
      data.pending=false;data.router_configured=false;data.revision++;
      data.preferred=data.channel='CHANNEL-profile-eu';
      data.network.clients=[
        {id:'one',enabled:true,address:'10.0.0.7',route:'RULES'},
        {id:'two',enabled:true,address:'10.0.0.8',route:'SCENARIO:'+id},
        {id:'fixed',enabled:true,address:'10.0.0.9',route:'CHANNEL-good'},
        {id:'inactive',enabled:false,address:'10.0.0.10',route:'RULES'},
        {id:'bypass',enabled:true,address:'10.0.0.12',route:'BYPASS'},
        {id:'legacy',enabled:true,address:'10.0.0.13',route:'SELECTOR'},
        {id:'off',enabled:true,address:'10.0.0.14',route:'CHANNEL-off'}
      ];
      window.renderNetwork(data,'clients')
    },{data:status,id:profile});
    const assigned=page.locator('tr[data-client-id="two"]');
    assert((await options(policyName)).includes(profile));
    assert.equal(await assigned.locator('select.is-current').count(),2);
    assert.equal(await assigned.locator('td:nth-child(3) option:checked').innerText(),'EU · Current');
    assert.equal(await page.locator('tr[data-client-id="inactive"] .is-current').count(),0);
    assert(!(await options(page.locator('tr[data-client-id="fixed"] td:nth-child(3) select'))).includes(profile));
    assert.deepEqual(await options(page.locator('tr[data-client-id="bypass"] td:nth-child(3) select')),['RULES','']);
    for(const id of ['legacy','off']){
      const missing=page.locator('tr[data-client-id="'+id+'"] td:nth-child(2) option:checked');
      assert(await missing.evaluate(o=>o.disabled&&o.hidden));
    }
    await filterRoute.selectOption('CHANNEL-profile-eu');
    assert.deepEqual(await options(filterScenario),['','RULES',profile,'NONE']);
    await filterScenario.selectOption(profile);
    assert.equal(await page.locator('.cp-matrix tbody tr').count(),1);
    assert(await assigned.isVisible());
    assert.equal(edits.filter(e=>e.action==='client_sync').length,1);
    assert.deepEqual(errors,[]);
    console.log('PASS personal client scenarios, DHCP, single and bulk edits, reset, lookup, JSON, scheduler, EN and mobile');
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
