// Standalone offline checks for the native Universal VPN Core panel.
// Run with Node.js, Playwright and optionally CHROME_BIN as in test_ram.cjs.
// Exit codes: 0 = passed, 1 = regressions, 2 = runner or fixture errors.
'use strict';

const fs = require('node:fs');
const assert = require('node:assert/strict');
const path = require('node:path');
const {chromium} = require('playwright');
const {isDeepStrictEqual} = require('node:util');

const src = path.join(__dirname, 'rust', 'src');
const origin = 'https://panel.invalid';
const A = '0000000000000001';
const B = '0000000000000002';
const saveLabel = 'Сохранить в черновик';

function status() {
  return {
    active:A, revision:4, pending:false,
    settings:{fallback:'inherit', mode:'fake-ip', rules:[], upstreams:['8.8.8.8']},
    scenarios:[{id:A, name:'A', custom:true}, {id:B, name:'B', custom:true}],
    network:{
      targets:[{value:'DIRECT', label:'Direct'}, {value:'SELECTOR', label:'Selector'}],
      clients:[], hosts:[], groups:[], zones:[], routes:[], rules:[], providers:[]
    },
    vpn:{}, automation:{}, traffic:{}, nodes:[], subs:[]
  };
}

// Installed before the real HTML and scripts. Capture requests at the transport
// boundary, including the native/edit message wrapped in a queue submission.
function installMocks(initial) {
  const receipts = new Map();
  const api = window.testAPI = {status:initial, submissions:[], unexpected:[]};
  const reply = data => new Response(JSON.stringify(data), {headers:{'Content-Type':'application/json'}});
  // Every read-back issues fresh choices. A checkbox from an old preview
  // must never select the new row at the same position.
  let auditNumber=0, repairable=true;
  const ports=[1101,1102,9091];
  function conflictReport(){
    const token='audit-'+(++auditNumber);
    const conflicts=ports.map(port=>({
      path:'ip/firewall/filter',key:'tcp · '+port,problem:'conflict',
      fields:['chain=forward','protocol=tcp','dst-port='+port,...(port===9091?['ipsec-policy=in,ipsec']:[])],
      choice:port===9091?null:token+'-choice-'+port,reason:port===9091?'protected':''
    }));
    const changes=conflicts.map(({path,key,problem})=>({path,key,problem,fields:[],repairable:false}));
    if(repairable)changes.unshift({path:'ip/route',key:'198.18.0.0/16',problem:'disabled',fields:['disabled'],repairable:true});
    return {ok:true,checked:42,token,can_restore:repairable,changes,conflicts};
  }
  window.EventSource = class {
    constructor(url) {
      this.url = url;
      api.stream = this;
    }
    close() {
      if (api.stream === this) api.stream = null;
    }
  };
  api.emit = frame => api.stream.onmessage({data:JSON.stringify(frame)});
  window.confirm = () => true;
  window.fetch = async (url, opts={}) => {
    const {status} = api;
    if(status.networkAccess){
      if(url==='/api/auth/users')return reply({ok:true,idle_minutes:api.idle??5,users:[{name:status.account,role:'full'}]});
      if(url==='/api/auth/idle'){
        api.idle=JSON.parse(opts.body).minutes;
        return reply({ok:true,idle_minutes:api.idle})
      }
      if(url==='/api/auth/activity')return reply({ok:true,idle_ms:300000});
      if(url==='/api/auth/session')return reply({ok:true,user:{name:status.account,role:'full'}});
      if(url==='/api/auth/networks'){
        if(opts.method==='POST'){
          const change=JSON.parse(opts.body);
          if(opts.headers['X-Uvpnc-Auth']!=='1'||change.revision!==status.networkAccess.revision)
            throw Error('Missing authorization header or stale access list');
          (api.networkWrites??=[]).push(change);
          Object.assign(status.networkAccess,change,{revision:change.revision+1})
        }
        return reply(status.networkAccess);
      }
    }
    if(status.guardFiles?.[url])return new Response(status.guardFiles[url]);
    if (url === '/api/native/status') return reply(status);
    if(url==='/api/native/quick-setup'){
      const body=JSON.parse(opts.body);
      if(body.installation!==status.quick_setup_id||body.revision!==status.revision)
        return reply({ok:false,message:'stale'});
      api.dismissed=body.action;
      status.quick_setup_id=null;
      return reply({ok:true});
    }
    if (url === '/api/lab/status') return reply({status:'ready'});
    if (url === '/api/dashboard') return reply({core_online:true, system:{}, now:1});
    const {module, action, args} = JSON.parse(opts.body || '{}');
    if(status.backupTest&&module==='scenario'&&action==='capture'){
      api.captureChecks=(api.captureChecks||0)+1;
      return reply({ok:true,scenario_capture:true});
    }
    if (status.quick_setup_id && (url==='/api/native/edit'||url==='/api/native/draft')) {
      const body=JSON.parse(opts.body);
      if(body.setup_draft!==status.quick_setup_id||body.revision!==status.revision)return reply({ok:false,message:'stale'});
      if(module==='channel')status.preferred=args.name;
      if(module==='scenario')status.planned=args.key;
      if(body.settings)status.draft=body.settings;
      status.revision++;status.pending=true;
      return reply({ok:true,pending:true});
    }
    if(status.quick_setup_id && module==='router' && action==='inspect')return reply({ok:true,routes:[]});
    if(status.quick_setup_id && module==='network' && (action==='domains'||action==='router_diff'))return reply({ok:true,total:0,enabled:0,changes:[]});
    if(module==='network'&&action==='setup_review')return reply({ok:true,revision:status.revision});
    if(module==='network'&&action==='setup_probe'){
      api.checked=status.revision;
      return reply({ok:true,peer:status.peer,revision:status.revision,scenario:status.planned,
        policy:'RULES',path:{chains:['example','SELECTOR'],rule:'Match'},bytes:1024,ms:123});
    }
    if(module==='scenario'&&action==='export_file'&&status.scenarioFile){
      if(args.key!==status.scenarioFile.id)throw Error('wrong scenario');
      return reply({ok:true,document:status.scenarioFile})
    }
    if (module === 'scenario' && action === 'capture' && status.scenarios.some(x => x.id === args.key))
      return reply({ok:true, scenario_capture:false});
    if (module === 'speed' && action === 'status') return reply({ok:true,running:false});
    if (module === 'vpn' && action === 'subscription') return reply({ok:true});
    if (module==='network' && action==='guard_status'){
      if(api.guardPolls?.length)api.guard=api.guardPolls.shift();
      return reply(api.guard??={ok:true,state:'normal',mode:'individual',locks:['10.0.0.35'],dns:'router',token:'guard-id'});
    }
    if (module === 'network' && action === 'router_audit' && status.router_pending) return reply({
      ok:true,recovery:true,checked:2,remaining:1,token:'undo-preview',can_restore:!status.conflict,
      changes:[{path:'Маршрут IPv4',key:'2/2',problem:'restored',fields:[],repairable:true},
        {path:'Правила клиентов',key:'1/2',problem:status.conflict?'conflict':'undo',fields:[],repairable:!status.conflict}]});
    if(module==='network' && action==='router_audit' && status.routerConflicts)return reply(conflictReport());
    if (module === 'network' && action === 'router_audit') return reply({ok:true,checked:42,token:'preview',can_restore:true,
      changes:[{path:'ip/route',key:'198.18.0.0/16',problem:'disabled',fields:['disabled'],repairable:true}]});
    if (module === 'scenario' && action === 'inspect' && status.domainTest){
      if(api.deferDNS)await new Promise(ready=>{api.answerDNS=ready});
      return reply({settings:{...status.settings,mode:'redir-host',upstreams:['9.9.9.9']},targets:status.network.targets,client_effective:true});
    }
    if (module === 'network' && action === 'domains' && status.domainTest) {
      (api.domains??=[]).push(args);
      const domain=(args.client!=='*'?'laptop':args.key===status.active?'common':'preview')+'.example.org';
      return reply({ok:true,total:1,source:1,direct:0,filtered:0,local:0,deleted:0,found:1,rows:[
        {domain,origin:'source',from_set:true,service:'test-mrs',mode:'inherit',enabled:true,valid:true,editable:true}
      ]});
    }
    if (module === 'network' && action === 'routes_page') return reply({ok:true, page:1, size:40, count:0, rows:[]});
    if (module === 'network' && action === 'router_zones')
      return reply({rows:[],router_dns:{servers:['192.168.99.1']}});
    if (module === 'router' && action === 'inspect' && status.fixtureRoutes)
      return reply({ok:true, routes:status.fixtureRoutes});
    if (module === 'queue') {
      if (action === 'submit') {
        const {path, body, nonce} = args;
        api.submissions.push({path, body});
        let result = {ok:true};
        if(path==='native/apply'&&status.quick_setup_id&&body.finish_setup===status.quick_setup_id){
          if(status.failFirst){
            status.failFirst=false;result={ok:false,message:'Apply failed'};
          }else{
            status.pending=false;status.revision++;status.quick_setup_id=null;
            result={ok:true,setup_finished:true};
          }
        } else if (path === 'native/switch') {
          api.switchLocked = [...document.querySelectorAll('#scenarios-list .scenario-choice')]
            .filter(row => row.tagName === 'BUTTON').every(row => row.disabled);
          status.active = body.id;
          status.revision++;
          result.active = body.id;
        } else if(status.backupTest&&['native/apply','native/discard'].includes(path)){
          if(body.id!==status.active||body.revision!==status.revision||!status.pending)
            throw Error('Unbound restore');
          status.revision++;
          if(path==='native/apply'&&status.backupTest==='partial'&&!status.restore_info?.finish_only){
            status.restore_info.finish_only=true;
            result={ok:false,message:'Настройки применены. Завершите восстановление RouterOS'};
          }else{
            status.pending=false;
            delete status.restore_info;
            delete status.changes
          }
        } else if (path !== 'native/edit') {
          api.unexpected.push(path);
        } else if (body.id !== status.active || body.revision !== status.revision) {
          result = {ok:false, message:'Настройки изменились в другой вкладке. Откройте редактор заново'};
        } else if(status.scenarioFile&&body.module==='library'&&body.action==='import_file'){
          status.scenarios.push({id:'0000000000000003',custom:true,name:body.args.name});
          status.pending=true;status.revision++;
        } else if(status.backupTest&&body.module==='system'&&body.action==='restore'){
          status.pending=true;status.revision++;
          status.changes={sections:['restore'],scenarios:[]};
          status.restore_info={managed:true,finish_only:false,incomplete:false,guard:'open',dns:'router',protected:0};
          result={ok:true,pending:true};
        } else if (body.module === 'network' && body.action === 'guard_install') {
          const {confirm,mode,locks,dns}=body.args;
          if(!confirm||api.guard.state!=='off')throw Error('Unconfirmed or repeated guard installation');
          const normal={ok:true,state:'normal',mode,locks,dns};
          result=api.guard={...normal,state:'check'};
          api.guardPolls=[normal,{...normal,token:'installed-id'}];
        } else if (body.module === 'network' && body.action === 'guard_update') {
          const {confirm,token,mode,locks,dns}=body.args;
          if(confirm!==true||token!==api.guard.token)throw Error('Missing guard confirmation');
          result=api.guard={ok:true,state:'normal',mode,locks,dns,token:'next-id'};
        } else if(body.module==='network' && status.routerConflicts && body.action==='router_restore'){
          repairable=false;
          result={...conflictReport(),restored:1};
        } else if(body.module==='network' && status.routerConflicts && body.action==='router_disable'){
          const {confirm,token,choices}=body.args;
          if(confirm!==true || token!=='audit-'+auditNumber || choices?.length!==1 || choices[0]!==token+'-choice-1102')
            throw Error('Unexpected or stale firewall rule selection');
          ports.splice(ports.indexOf(1102),1);
          result={...conflictReport(),disabled:1};
        } else if (body.module === 'network' && body.action === 'router_restore') {
          result = {ok:true,recovered:!!status.router_pending,checked:42,restored:1,changes:[],can_restore:false};
          status.router_pending=false;
        } else if (body.module === 'network' && body.action === 'upsert') {
          const rows = status.network[body.args.kind];
          const i = rows.findIndex(row => row.id === body.args.row.id);
          if (i < 0) rows.push(body.args.row);
          else rows[i] = body.args.row;
          status.revision++;
          status.pending = true;
        } else if (body.module === 'network' && body.args.kind === 'groups' && ['up','down'].includes(body.action)) {
          const order = status.network.groups.slice();
          order.splice(status.network.router_dns_position || 0, 0, null);
          const i = order.findIndex(g => g?.id === body.args.key);
          const j = i + (body.action === 'up' ? -1 : 1);
          if (i < 0 || j < 0 || j >= order.length) throw Error('Invalid DNS move');
          [order[i],order[j]] = [order[j],order[i]];
          status.network.router_dns_position = order.indexOf(null);
          status.network.groups = order.filter(Boolean);
          status.revision++;
          status.pending = true;
        } else if (body.module === 'automation' && body.action === 'save_balancer') {
          status.automation.balancers[body.args.key]=body.args.group;
          status.pending=true;status.revision++;
        } else if (body.module === 'automation' && body.action === 'save_task') {
          status.automation.profiles[body.args.scenario].task = body.args.task;
          status.revision++;
          status.pending = true;
        } else if (body.module === 'vpn' && body.action === 'set_enabled') {
          for (const n of status.nodes) if (body.args.names.includes(n.name)) n.enabled = body.args.enabled;
          status.revision++;
        } else {
          api.unexpected.push([body.module, body.action]);
        }
        receipts.set(nonce, result);
        return reply({ok:true, key:api.submissions.length});
      }
      if (action === 'result' && receipts.has(args.nonce)) {
        return reply({ok:true, state:'finished', result:receipts.get(args.nonce)});
      }
      if (action === 'ack') {
        receipts.delete(args.nonce);
        return reply({ok:true});
      }
    }
    api.unexpected.push([url,module,action]);
    return reply({ok:false, message:'Unexpected request in offline fixture'});
  };
}

// The browser has no network access. Fulfill the synthetic page and each
// static asset directly from disk. All other browser requests are rejected.
async function openPanel(browser, tab, initial, errors) {
  const context = await browser.newContext({
    offline:true, serviceWorkers:'block', viewport:{width:1440, height:900}, locale:'ru-RU'
  });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  page.on('pageerror', err => errors.push(err.message));
  await page.addInitScript(installMocks, initial);
  await page.route('**/*', async route => {
    const url = new URL(route.request().url());
    const asset = /^\/assets\/([a-z0-9_-]+\.(?:css|js))$/i.exec(url.pathname);
    if (url.origin === origin && (url.pathname === '/' || asset)) {
      return route.fulfill({path:path.join(src, asset ? asset[1] : 'native.html')});
    }
    if (url.pathname !== '/favicon.ico') errors.push('Unexpected request ' + url.pathname);
    return route.abort();
  });
  await page.goto(origin + '/?tab=' + tab);
  await page.waitForFunction(() => loaded && !pending && !!testAPI.stream?.onmessage);
  return page;
}

const button = (root, name) => root.getByRole('button', {name, exact:true});
const navigate = (page, tab) => page.locator('nav a[data-page="' + tab + '"]').click();

async function restoreRouterOS(browser,errors){
  const data={...status(),backupTest:'partial'};
  data.network.check_ipv4=['192.0.2.1'];
  const p=await openPanel(browser,'backup',data,errors);
  const store=p.locator('#backup');
  const dialog=p.locator('#draft-confirm[open]');
  const actions=()=>p.evaluate(()=>testAPI.submissions);
  const archive={format:'uvpnc.rust/1',created:120,nonce:'fixture',data:'opaque'};
  await store.locator('input[type=file]').setInputFiles({
    name:'local.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify({...archive,routeros:{script:'never send'}}))
  });
  await store.getByText('Локальная копия для исходного тома',{exact:true}).waitFor();
  assert.deepEqual(await actions(),[]);
  assert(await dialog.isHidden());
  await button(store,'Загрузить и восстановить').click();
  await dialog.waitFor();
  await p.locator('#draft-capture').getByText('Включится перехват всего LAN',{exact:true}).waitFor();
  assert.equal((await actions()).length,1);
  assert.deepEqual((await actions())[0],{path:'native/edit',body:{
    module:'system',action:'restore',args:archive,id:A,revision:4
  }});
  const summary=await dialog.locator('#draft-restore').innerText();
  assert.match(summary,/Fail-open/);
  assert.match(summary,/DNS роутера/);
  assert.match(summary,/в обход VPN/);
  assert(!/never send|opaque|fixture/.test(await dialog.innerText()));
  await p.locator('#draft-submit').click();
  await p.getByText('Восстановление RouterOS не завершено',{exact:true}).waitFor();
  assert.equal((await actions())[1].body.allow_capture,true);
  assert.equal(await p.evaluate(()=>testAPI.captureChecks),1);
  await p.locator('#draft-discard').click();
  assert.match(await dialog.locator('#draft-question').innerText(),/Настройки ядра уже применены/);
  await p.locator('#draft-back').click();
  assert.equal((await actions()).length,2);
  await p.locator('#draft-apply').click();
  await dialog.waitFor();
  assert(await p.locator('#draft-capture').isHidden());
  assert.equal(await p.locator('#draft-submit').innerText(),'Завершить восстановление');
  await p.locator('#draft-submit').click();
  await p.locator('#draft-bar').waitFor({state:'hidden'});
  const sent=await actions();
  assert.deepEqual(sent.map(r=>r.path),['native/edit','native/apply','native/apply']);
  assert.deepEqual(sent[2].body,{id:A,revision:6});
  assert.equal(await p.evaluate(()=>testAPI.captureChecks),1);
  return {ok:true};
}

async function networkAccess(browser,errors){
  const networkAccess={ok:true,configured:true,enabled:false,peer:'192.168.53.7',port:19091,
    defaults:['192.168.53.0/24','10.20.0.0/16'],revision:12};
  networkAccess.rules=networkAccess.defaults.map(source=>({source,port:19091,access:'login'}));
  const p=await openPanel(browser,'security',{...status(),account:'owner',networkAccess},errors);
  const form=p.locator('#access-networks'),rows=form.locator('.access-net-rule');
  const sent=()=>p.evaluate(()=>testAPI.networkWrites||[]);
  const save=p.locator('#access-net-save');
  await p.locator('#access-net-peer').waitFor();
  assert.equal(await form.locator('h2').innerText(),'Доступ к панели по IP и порту');
  const idle=p.locator('#access-idle-minutes');
  assert.equal(await idle.inputValue(),'5');
  await idle.fill('-1');
  assert(await p.locator('.access-idle button').isDisabled());
  await idle.fill('0');
  await p.locator('.access-idle button').click();
  await p.waitForFunction(()=>testAPI.idle===0);
  assert.deepEqual(await sent(),[]);
  assert.equal(await p.locator('#access-net-peer').innerText(),'192.168.53.7:19091');
  assert.deepEqual(await rows.locator('[name=source]').evaluateAll(list=>list.map(i=>i.value)),networkAccess.defaults);
  assert.equal(await rows.first().locator('[name=port]').inputValue(),'19091');
  assert.equal(await rows.first().locator('select').inputValue(),'login');
  assert.deepEqual(await rows.first().locator('select option').allTextContents(),['Вход в панель','Только своя статистика','Нет доступа']);
  assert(!(await p.locator('#access-net-enabled').isChecked()));
  await p.locator('#access-net-enabled').check();
  await p.locator('#access-net-add').click();
  await rows.last().locator('[name=source]').fill(networkAccess.peer);
  await rows.last().locator('select').selectOption('stats');
  await save.click();
  await p.locator('#access-net-error').waitFor();
  assert.match(await p.locator('#access-net-error').innerText(),/192\.168\.53\.7:19091/);
  assert.deepEqual(await sent(),[]);
  await rows.last().locator('select').selectOption('deny');
  await save.click();
  assert.match(await p.locator('#access-net-error').innerText(),/192\.168\.53\.7:19091/);
  assert.deepEqual(await sent(),[]);
  const toggle=rows.last().locator('.access-net-state');
  await toggle.click();
  assert.equal(await toggle.getAttribute('aria-pressed'),'false');
  assert.equal(await toggle.innerText(),'Отключено');
  await rows.first().locator('.access-net-state').click();
  await save.click();
  assert.match(await p.locator('#access-net-error').innerText(),/192\.168\.53\.7:19091/);
  await rows.first().locator('.access-net-state').click();
  await toggle.click();
  await rows.last().locator('select').selectOption('stats');
  await rows.last().locator('[name=port]').fill('19123');
  await p.evaluate(()=>{window.confirm=message=>{testAPI.accessPrompt=message;return false}});
  await save.click();
  assert.match(await p.evaluate(()=>testAPI.accessPrompt),/RouterOS/);
  assert.deepEqual(await sent(),[]);
  await p.evaluate(()=>{window.confirm=()=>true});
  await save.click();
  await p.waitForFunction(()=>testAPI.networkWrites?.length===1&&!document.querySelector('#access-networks').inert);
  assert.deepEqual(await sent(),[{enabled:true,revision:12,rules:[
    ...networkAccess.rules,{source:'192.168.53.7',port:19123,access:'stats'}
  ]}]);
  await rows.last().locator('select').selectOption('deny');
  await toggle.click();
  await save.click();
  await p.waitForFunction(()=>testAPI.networkWrites?.length===2&&!document.querySelector('#access-networks').inert);
  assert.deepEqual((await sent())[1].rules.at(-1),{source:'192.168.53.7',port:19123,access:'deny',disabled:true});
  assert.equal(await toggle.getAttribute('aria-pressed'),'false');
  await toggle.click();
  await save.click();
  await p.waitForFunction(()=>testAPI.networkWrites?.length===3&&!document.querySelector('#access-networks').inert);
  assert.deepEqual((await sent())[2].rules.at(-1),{source:'192.168.53.7',port:19123,access:'deny'});
  const nav=p.locator('#sections');
  await p.setViewportSize({width:961,height:540});
  await p.waitForFunction(()=>getComputedStyle(document.getElementById('sections')).position==='static');
  assert(await nav.evaluate(n=>n.scrollHeight<=n.clientHeight+1&&!['auto','scroll'].includes(getComputedStyle(n).overflowY)));
  await p.evaluate(()=>scrollTo(0,0));
  const top=(await nav.boundingBox()).y;
  await p.mouse.move(80,240);
  await p.mouse.wheel(0,130);
  await p.waitForFunction(()=>scrollY>0);
  assert((await nav.boundingBox()).y<top);
  await p.setViewportSize({width:961,height:1100});
  await p.waitForFunction(()=>getComputedStyle(document.getElementById('sections')).position==='sticky');
  for(const width of [1340,1024,896,796,720,540,360,320]){
    await p.setViewportSize({width,height:800});
    assert(await form.evaluate(f=>f.scrollWidth<=f.clientWidth+1&&f.getBoundingClientRect().right<=innerWidth+1),String(width));
    assert(await rows.first().locator('.access-net-actions button').evaluateAll(bs=>bs.every(b=>b.scrollWidth<=b.clientWidth+1)));
    if(process.env.ACL_SHOTS&&[896,360].includes(width))await form.screenshot({path:path.join(process.env.ACL_SHOTS,'acl-'+width+'.png')})
  }
  assert.equal(await rows.last().locator('.access-net-remove').innerText(),'Удалить');
  await rows.last().locator('.access-net-remove').click();
  await rows.first().locator('[name=source]').fill('10.0.0.0/8');
  await p.locator('#access-net-defaults').click();
  assert.deepEqual(await rows.locator('[name=source]').evaluateAll(list=>list.map(i=>i.value)),networkAccess.defaults);
  assert.equal((await sent()).length,3);
  await p.locator('#language-toggle').click();
  await button(form,'Restore LAN list').waitFor();
  assert(await form.locator('option[value=stats]').first().evaluate(o=>o.textContent==='Own statistics only'));
  return {ok:true};
}

async function sharedPool(browser,errors){
  const pool={name:'LOADBALANCE',strategy:'round-robin',failure:'REJECT',members:['enabled'],
    default:true,effective:['live'],conditions:{include:[],exclude:[],enabled_only:true,interval:120,timeout:5000}};
  const data={...status(),preferred:'LOADBALANCE',channel:'LOADBALANCE',channels:['LOADBALANCE','BAL-test','DIRECT'],
    targets:[{value:'LOADBALANCE',label:'LOADBALANCE'}],
    automation:{tasks:{},balancers:{LOADBALANCE:pool,'BAL-test':{...pool,default:false,name:'Custom',failure:'LOADBALANCE'}}}};
  const page=await openPanel(browser,'overview',data,errors);
  const option=page.locator('#home-route option[value="LOADBALANCE"]');
  assert.match(await option.textContent(),/^⚖︎ Общий пул( · Сейчас)?$/);
  assert.equal(await page.locator('#home-route option[value="BAL-test"]').textContent(),'⚖︎ Custom');
  await page.locator('nav [data-page=balancers]').click();
  const group=name=>page.locator('#balancers .au-card').filter({has:page.getByRole('heading',{name,exact:true})});
  const modal=page.locator('dialog.au-dialog[open]');
  await button(group('Custom'),'Изменить').click();
  assert.equal(await modal.locator('option[value="LOADBALANCE"]').textContent(),'⚖︎ Общий пул');
  await button(modal,'Отмена').click();
  await button(group('Общий пул'),'Изменить').click();
  assert.equal(await modal.locator('input:disabled').first().inputValue(),'Общий пул');
  await button(modal,saveLabel).click();
  await modal.waitFor({state:'hidden'});
  const request=await page.evaluate(()=>testAPI.submissions.at(-1).body);
  assert.equal(request.args.key,'LOADBALANCE');
  assert.equal(request.args.group.name,'LOADBALANCE');
  assert.equal(request.args.group.strategy,pool.strategy);
  await page.locator('#language-toggle').click();
  await page.locator('#balancers').getByRole('heading',{name:'Shared pool',exact:true}).waitFor();
  return {ok:true}
}

async function setupStart(browser,errors){
  const fresh={...status(),quick_setup_id:'12345',router_configured:false,peer:'192.0.2.35',preferred:'DIRECT',channels:['DIRECT','LOADBALANCE'],
    source_rules:['MATCH,DIRECT'],targets:[{value:'DIRECT',label:'Direct'},{value:'SELECTOR',label:'Selector'}]};
  for(const action of ['later','finish','apply']){
    const page=await openPanel(browser,'quick-setup',{...fresh,pending:action==='apply',failFirst:action==='apply'},errors);
    const wizard=page.locator('#wizard');
    await button(wizard,'Настроить позже').waitFor();
    assert(await page.locator('#sections').isHidden());
    assert(await page.locator('#draft-bar').isHidden());
    if(action==='apply'){
      await button(wizard,'Основной маршрут').click();
      assert.equal(await button(wizard,'Сохранить выбор').count(),0);
      assert.equal(await wizard.locator('option[value="LOADBALANCE"]').first().textContent(),'⚖︎ Общий пул');
      await wizard.locator('select').first().selectOption('LOADBALANCE');
      await page.waitForFunction(()=>state.preferred==='LOADBALANCE');
      await button(wizard,'Сценарии').click();
      assert.equal(await button(wizard,'Сохранить выбор').count(),0);
      await wizard.locator('select').first().selectOption(B);
      await page.waitForFunction(()=>state.planned==='0000000000000002');
      await button(wizard,'DNS').click();
      await wizard.locator('#wizard-dns-client').waitFor();
      assert.equal(await wizard.locator('#wizard-dns-scenario').getAttribute('data-scenario'),B);
      assert.equal(await wizard.locator('#wizard-dns-workspace .dns-toolbar button').count(),3);
      assert.equal(await button(wizard,'Очистить кеш DNS').count(),0);
      await wizard.locator('#wizard-dns-diagnostics-open').click();
      await wizard.locator('#wizard-dns-diagnostics[open]').waitFor();
      await page.keyboard.press('Escape');
      await button(wizard,'Редактировать сценарий').click();
      await page.locator('#dns-mode').selectOption('redir-host');
      await page.locator('#draft-save').click();
      await page.waitForFunction(()=>state.draft?.mode==='redir-host');
      await wizard.locator('#wizard-dns-mode-select').filter({hasText:'RealIP'}).waitFor();
      assert(await page.locator('#draft-bar').isHidden());
      await page.setViewportSize({width:360,height:720});
      assert(await page.locator('#menu-toggle').isHidden());
      await page.setViewportSize({width:1440,height:900});
    }
    if(action==='later'){
      await button(wizard,'Настроить позже').click();
    }else{
      await button(wizard,'Проверка и применение').click();
      if(action==='finish')await button(wizard,'Завершить настройку').click();
      else{
        await button(wizard,'Проверить это устройство').click();
        await page.waitForFunction(()=>document.querySelector('#setup-result').textContent.includes('HTTPS 200'));
        assert.equal(await page.evaluate(()=>testAPI.checked),7);
        assert.equal(await page.evaluate(()=>testAPI.submissions.length),0);
        for(let attempt=0;attempt<2;attempt++){
          await button(wizard,'Завершить настройку').click();
          await page.waitForFunction(()=>!document.querySelector('#wizard').inert&&!pending);
          if(!attempt){
            assert(await wizard.isVisible());
            assert(await button(wizard,'Настроить позже').isVisible());
          }
        }
      }
    }
    await page.locator('#overview').waitFor();
    assert(page.url().endsWith('?tab=overview'));
    assert.equal(await page.evaluate(()=>testAPI.status.quick_setup_id),null);
    assert(await page.locator('#sections').isVisible());
    if(action==='later')assert.equal(await page.evaluate(()=>testAPI.dismissed),action);
    const jobs=await page.evaluate(()=>testAPI.submissions);
    assert.deepEqual(jobs.map(j=>j.path),Array(action==='apply'?2:action==='later'?0:1).fill('native/apply'));
    if(action==='apply')assert(jobs.every(j=>j.body.revision===7&&j.body.finish_setup==='12345'));
    await navigate(page,'quick-setup');
    assert.equal(await button(wizard,'Настроить позже').count(),0);
    assert.equal(await wizard.locator('[aria-current=step]').textContent(),'RouterOS');
  }
  const upgraded=await openPanel(browser,'overview',status(),errors);
  assert(await upgraded.locator('#overview').isVisible());
  await navigate(upgraded,'quick-setup');
  assert.equal(await button(upgraded.locator('#wizard'),'Настроить позже').count(),0);
  return {ok:true};
}
async function scenarioFiles(browser,errors){
  const scenarioFile={id:B,revision:'r1',rules:[],profile:{name:'B',base:'custom',fallback:'DIRECT',
    dns:{fake_ip:false,groups:[]},geodata:{included:[],excluded:[],names:{},sources:{},route:null},removed_rules:[]}};
  const page=await openPanel(browser,'scenarios',{...status(),scenarioFile},errors);
  const tools=page.locator('#scenarios-extra'),dialog=page.locator('#scenario-file-dialog');
  await button(tools,'Экспорт сценария').click();
  await dialog.locator('select').selectOption(B);
  const received=page.waitForEvent('download');
  await button(dialog,'Скачать JSON').click();
  const download=await received;
  assert.equal(download.suggestedFilename(),'uvpnc-scenario-'+B+'.json');
  assert.deepEqual(JSON.parse(fs.readFileSync(await download.path(),'utf8')),scenarioFile);
  await button(tools,'Импорт сценария').click();
  const file=dialog.locator('input[type=file]');
  await file.setInputFiles({name:'invalid.json',mimeType:'application/json',buffer:Buffer.from('{')});
  await dialog.getByRole('alert').filter({hasText:'Ошибка синтаксиса'}).waitFor();
  assert(await button(dialog,saveLabel).isDisabled());
  await file.setInputFiles(await download.path());
  const name=dialog.locator('input[type=text]');
  await page.waitForFunction(()=>document.querySelector('#scenario-file-dialog input[type=text]').value==='B (2)');
  await name.fill('Новый из файла');
  await page.setViewportSize({width:360,height:720});
  assert(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  await button(dialog,saveLabel).click();
  await dialog.waitFor({state:'hidden'});
  const result=await page.evaluate(()=>({writes:testAPI.submissions,active:state.active,pending:state.pending}));
  assert.equal(result.active,A);assert(result.pending);
  assert.equal(result.writes.length,1);
  const {path,body}=result.writes[0];
  assert.equal(path,'native/edit');assert.equal(body.module,'library');assert.equal(body.action,'import_file');
  assert.equal(body.args.name,'Новый из файла');
  assert.deepEqual(body.args.document,scenarioFile);
  return {ok:true}
}
async function scenarios(browser, errors) {
  const page = await openPanel(browser, 'scenarios', status(), errors);
  const choice = button(page.locator('#scenarios-list'), 'Выбрать');
  await choice.click();
  await page.locator('#apply').click();
  await page.waitForFunction(id => state.active === id && !busy && !pending && !state.pending, B);
  const afterSwitch = await choice.isEnabled();
  await navigate(page, 'vpn');
  await navigate(page, 'scenarios');
  const afterReturn = await choice.isEnabled();
  await page.evaluate(() => refresh(true));
  const afterRefresh = await choice.isEnabled();
  if (afterRefresh) {
    await choice.click();
    await page.locator('#apply').click();
    await page.waitForFunction(id => state.active === id && !busy && !pending, A);
  }
  const {locked,switches} = await page.evaluate(() => ({
    locked:testAPI.switchLocked,switches:testAPI.submissions.map(item => item.body.id)
  }));
  const ok = afterSwitch && afterReturn && afterRefresh && locked && isDeepStrictEqual(switches, [B,A]);
  return {ok, afterSwitch, afterReturn, afterRefresh, locked, switches};
}

async function dns(browser, errors) {
  const page = await openPanel(browser, 'dns', status(), errors);
  const scope=page.locator('#dns-workspace');
  const dialog=page.locator('dialog[open]:not(.dns-tool-dialog)');
  const hosts=page.locator('#dns-hosts');
  async function openHosts(){
    if(!await hosts.isVisible())await page.locator('#dns-hosts-open').click();
    await hosts.waitFor();
  }
  async function add(name) {
    await openHosts();
    const before = await page.evaluate(() => testAPI.submissions.length);
    await button(hosts, 'Добавить запись').click();
    await dialog.locator('input').first().fill(name);
    await dialog.locator('textarea:visible').fill('192.0.2.1');
    await button(dialog, saveLabel).click();
    await dialog.waitFor({state:'hidden'});
    assert(await hosts.isVisible());
    assert(await hosts.getByText(name,{exact:true}).isVisible());
    await button(hosts,'Закрыть').click();
    return page.evaluate(({before,name}) => {
      const row = testAPI.submissions[before]?.body.args.row;
      return {saved:row?.name === name && state.network.hosts.some(h => h.name === name)};
    }, {before,name});
  }
  assert.equal(await page.locator('#dns .box:visible').count(),2);
  assert.equal(await scope.locator(':scope > details').count(),2);
  assert.equal(await scope.locator('.dns-toolbar button').count(),3);
  await page.locator('#dns-groups > summary').click();
  assert(!await page.locator('#dns-groups').evaluate(d=>d.open));
  for (const id of ['zones','diagnostics']) {
    await page.locator('#dns-'+id+'-open').click();
    const popup=page.locator('#dns-'+id);
    assert(await popup.evaluate(d=>d.matches(':modal')));
    if(id==='diagnostics'){
      await button(popup,'Проверить DNS').click();
      await popup.getByText('Введите доменное имя.').waitFor();
    }
    await page.keyboard.press('Escape');
    await popup.waitFor({state:'hidden'});
    assert(!await page.locator('#dns-groups').evaluate(d=>d.open));
  }
  const control = await add('control.example.org');
  if (!control.saved) throw Error('DNS control failed: ' + JSON.stringify(control));
  await navigate(page, 'clients');
  await navigate(page, 'dns');
  const back = await add('example.org');
  if (!back.saved) return {ok:false, control:control.saved, afterReturn:false, error:back.error};
  await navigate(page, 'rules');
  await navigate(page, 'dns');
  await openHosts();
  await button(hosts, 'Изменить').first().click();
  await dialog.locator('textarea:visible').fill('192.0.2.2');
  await button(dialog, saveLabel).click();
  await dialog.waitFor({state:'hidden'});
  assert(await hosts.isVisible());
  assert.equal(await page.locator('#dns-hosts-open .dns-tool-count').innerText(),'2');
  const edited = await page.evaluate(() => testAPI.submissions.length === 3 &&
    state.network.hosts.length === 2 && state.network.hosts[0].addresses[0] === '192.0.2.2');
  await button(page.locator('#dns-hosts'), 'Изменить').first().click();
  await page.evaluate(() => {
    testAPI.status.network.hosts[0].addresses = ['192.0.2.3'];
    testAPI.emit({now:4,state:{revision:++testAPI.status.revision}});
  });
  await page.waitForFunction(() => state.revision === testAPI.status.revision && !pending);
  await button(dialog, saveLabel).click();
  const conflict = await dialog.locator('[role=alert]').isVisible() &&
    await page.evaluate(() => testAPI.submissions.length === 3 && state.network.hosts[0].addresses[0] === '192.0.2.3');
  return {ok:edited && conflict, control:control.saved, afterReturn:back.saved, edited, conflict};
}

async function dnsGroupOrder(browser, errors) {
  const data = status();
  data.router_configured = true;
  const page = await openPanel(browser, 'dns', data, errors);
  const fold = page.locator('#dns-groups');
  if(!await fold.evaluate(d=>d.open))await fold.locator('summary').click();
  await button(fold,'Добавить локальную группу').click();
  const dialog = page.locator('dialog[open]');
  await dialog.locator('input').first().fill('Test DNS');
  await dialog.locator('textarea:visible').first().fill('9.9.9.9');
  await dialog.locator('textarea:visible').last().fill('example.org');
  await button(dialog,saveLabel).click();
  await dialog.waitFor({state:'hidden'});
  const up = button(fold,'Поднять Test DNS'), down = button(fold,'Опустить Test DNS');
  const order = () => fold.locator('tbody tr').evaluateAll(rows => rows.map(row =>
    [row.querySelector('.dns-position').textContent,row.cells[1].textContent]));
  const before = await order();
  if (!await up.isEnabled() || !await down.isDisabled()) return {ok:false,before};
  await up.click();
  await page.waitForFunction(() => state.network.router_dns_position === 1);
  const above = await order();
  const top = await up.isDisabled() && await down.isEnabled();
  await page.evaluate(() => refresh(true));
  const stable = isDeepStrictEqual(above,await order());
  const router = fold.locator('.dns-router-group');
  const readOnly = !await router.locator('button').count() && (await router.innerText()).includes('192.168.99.1');
  await page.setViewportSize({width:360,height:800});
  await down.click();
  await page.waitForFunction(() => state.network.router_dns_position === 0);
  const restored = isDeepStrictEqual(before,await order());
  const moves = await page.evaluate(() => testAPI.submissions.slice(1).map(s => s.body));
  const testKey = await page.evaluate(() => testAPI.submissions[0].body.args.row.id);
  const onlyLocal = moves.length === 2 && moves.every(m => m.args.kind === 'groups' &&
    m.args.key === testKey && Object.keys(m.args).length === 2);
  const ok = top && stable && readOnly && restored && onlyLocal &&
    isDeepStrictEqual(before,[['1','Основная группа'],['2','DNS RouterOS'],['3','Test DNS']]) &&
    isDeepStrictEqual(above,[['1','Основная группа'],['2','Test DNS'],['3','DNS RouterOS']]);
  return {ok,before,above,top,stable,readOnly,restored,onlyLocal};
}

async function routeScope(browser, errors) {
  const data = status();
  data.router_configured=true;
  const route={network:'0.0.0.0/0',active:true,table:'uvpn-rc-1234',distance:1};
  data.fixtureRoutes=[
    {...route,scope:{general:false,clients:['192.168.88.0/24']}},
    {...route,table:'uvpn-rc-5678',scope:{general:true,clients:['10.0.0.35/32']}},
    {...route,table:'main',network:'91.108.4.0/22',scenario_export:true}
  ];
  data.network.clients=[{id:'pc',address:'10.0.0.35',name:'Ноутбук',route:'SCENARIO:'+B+':DIRECT',enabled:true}];
  const page=await openPanel(browser,'routes',data,errors);
  const area=page.locator('#routes');
  const toolbar=area.locator('.route-toolbar');
  const picker=toolbar.getByRole('combobox',{name:'Маршруты для'});
  assert.equal(await toolbar.getByText('Маршруты для',{exact:true}).count(),0);
  await picker.selectOption('pc');
  for(const width of [1337,926,600,390,320]){
    await page.setViewportSize({width,height:900});
    const tabs=await toolbar.locator('.segments').boundingBox();
    const select=await picker.boundingBox();
    assert(await toolbar.evaluate(el=>el.scrollWidth<=el.clientWidth+1),'route toolbar width '+width);
    if(width>520){
      assert(Math.abs(tabs.y-select.y)<1&&Math.abs(tabs.height-select.height)<1,'aligned controls '+width);
    }else{
      assert(select.y>=tabs.y+tabs.height&&Math.abs(tabs.width-select.width)<1,'stacked controls '+width)
    }
    if(process.env.ROUTE_CAPTURE)await toolbar.screenshot({path:path.join(process.env.ROUTE_CAPTURE,'routes-'+width+'.png')})
  }
  await page.setViewportSize({width:1337,height:900});
  await button(area,'RouterOS').click();
  assert(await area.locator('#route-client').isHidden());
  assert(await toolbar.isVisible());
  const table=area.locator('#network-observed-routes-table');
  await table.getByText('Только отдельные клиенты',{exact:true}).waitFor();
  const body=await table.innerText();
  const exact=body.includes('192.168.88.0/24')&&body.includes('Общий сценарий и отдельные клиенты')&&body.includes('Маршрут сценария');
  await area.getByPlaceholder('Сеть, таблица, название или комментарий').fill('192.168.88');
  const filtered=await table.innerText();
  await button(area,'В контейнере').click();
  assert.equal(await picker.inputValue(),'pc');
  return {ok:exact&&filtered.includes('192.168.88.0/24')&&!filtered.includes('10.0.0.35/32'),exact};
}

async function domainScope(browser,errors) {
  const snapshot=status();
  snapshot.domainTest=true;
  snapshot.network.clients=[{id:'pc',address:'10.0.0.35',route:'SCENARIO:'+B+':DIRECT',enabled:true,name:'Laptop'}];
  const page=await openPanel(browser,'dns',snapshot,errors);
  const panel=page.locator('#dns details').filter({has:page.locator('#network-domains-dns')});
  await panel.locator('summary').first().click();
  await panel.getByText('common.example.org').waitFor();
  const selected=page.locator('output#dns-scenario'),mode=page.locator('output#dns-mode-select');
  assert.equal(await page.locator('#dns-params select').count(),1);
  assert.equal(await selected.getAttribute('data-scenario'),A);
  assert.equal(await mode.innerText(),'FakeIP');
  await page.locator('#dns-client').selectOption('pc');
  await mode.getByText('RealIP (redir-host)',{exact:true}).waitFor();
  assert.equal(await selected.getAttribute('data-scenario'),B);
  assert.equal(await selected.innerText(),'B');
  await page.locator('#dns-scenario-groups').getByText('9.9.9.9',{exact:true}).waitFor();
  await button(page.locator('#dns-params'),'Редактировать сценарий').click();
  await page.locator('#scenario-editor[open]').waitFor();
  assert.equal(await page.evaluate(()=>draftEdit.key),B);
  await page.keyboard.press('Escape');
  await page.locator('#scenario-editor[open]').waitFor({state:'hidden'});
  assert.equal(await page.locator('#dns-workspace .dns-toolbar button').count(),1);
  assert.equal(await page.locator('#dns-hosts,#dns-zones').count(),0);
  await page.locator('#dns-diagnostics-open').click();
  await page.locator('#dns-diagnostics[open]').waitFor();
  await page.keyboard.press('Escape');
  await panel.getByText('laptop.example.org').waitFor();
  assert.equal(await panel.getByText('Добавить домены').count(),0);
  assert.equal(await panel.getByText('Обновить источник').count(),0);
  assert.equal(await panel.getByText('Очистить источник').count(),0);
  await button(panel,'Обновить').click();
  await panel.getByText('Список обновлён из правил и локальных наборов.').waitFor();
  const last=await page.evaluate(()=>testAPI.domains.at(-1));
  assert.equal(last.key,B);
  assert.equal(last.client,'pc');
  assert.equal(last.refresh,true);
  await page.locator('#dns-client').selectOption('*');
  await panel.getByText('common.example.org').waitFor();
  assert.equal(await selected.getAttribute('data-scenario'),A);
  assert.equal(await mode.innerText(),'FakeIP');
  await page.locator('#dns-scenario-groups').getByText('8.8.8.8',{exact:true}).waitFor();
  await page.evaluate(()=>{testAPI.deferDNS=true});
  await page.locator('#dns-client').selectOption('pc');
  await page.waitForFunction(()=>!!testAPI.answerDNS);
  assert.equal(await mode.innerText(),'—');
  await page.locator('#dns-client').selectOption('*');
  await page.evaluate(()=>{testAPI.answerDNS();testAPI.deferDNS=false});
  await panel.getByText('common.example.org').waitFor();
  assert.equal(await selected.getAttribute('data-scenario'),A);
  assert.equal(await mode.innerText(),'FakeIP');
  await page.evaluate(async planned=>{
    const v=testAPI.status;
    Object.assign(v,{planned,pending:true,draft:{...v.settings,mode:'redir-host'},revision:v.revision+1});
    await refresh(true);
  },B);
  await page.locator('#dns-scenario[data-scenario="'+B+'"]').waitFor();
  assert.equal(await selected.innerText(),'B · Черновик');
  assert.equal(await mode.innerText(),'RealIP (redir-host)');
  assert.equal(await page.evaluate(()=>testAPI.submissions.length),0);
  return {ok:true};
}
async function emergencyRouter(browser,errors){
  const guardFiles={};
  for(const name of ['guard.rsc','guard-remove.rsc','guard-usb.rsc'])
    guardFiles['/assets/'+name]=fs.readFileSync(path.join(__dirname,'veth',name),'utf8');
  const veth={managed:true,cidr:'172.31.41.2/24',gateway:'172.31.41.1',network:'172.31.41.0/24'};
  const page=await openPanel(browser,'core',{...status(),router_configured:true,veth,guardFiles},errors);
  const host=page.locator('#router-guard');
  const router=page.locator('#core-routeros');
  assert.equal(await router.locator(':scope > h2').textContent(),'RouterOS');
  assert.deepEqual(await router.locator(':scope > section').evaluateAll(nodes=>nodes.map(el=>el.id)),
    ['core-veth','core-router-check','router-guard']);
  assert.equal(await router.locator('section.box').count(),0);
  assert.deepEqual(await router.locator('section h3').allTextContents(),['Сеть контейнера VETH','Правила и маршруты','Аварийный режим']);
  const alignment=await router.evaluate(root=>{
    const rect=sel=>root.querySelector(sel).getBoundingClientRect();
    const [net,audit,repair,check,toggle]=['#core-veth button','#router-audit','#router-repair','#guard-status','#guard-toggle'].map(rect);
    return Math.max(Math.abs(net.right-repair.right),Math.abs(repair.left-toggle.left),
      Math.abs(check.left-audit.left),Math.abs(check.top-toggle.top),Math.abs(audit.top-repair.top))
  });
  assert(alignment<1,'align RouterOS actions across sections');
  if(process.env.HEALTH_SHOTS)await router.screenshot({path:path.join(process.env.HEALTH_SHOTS,'core-routeros.png')});
  await host.locator('#guard-status').click();
  await host.getByText(/Штатный режим/).waitFor();
  const control=host.locator('#guard-toggle');
  assert.equal(await control.getAttribute('aria-controls'),'guard-options');
  assert.equal(await control.getAttribute('aria-expanded'),'false');
  const checkSize=async()=>{
    const [toggle,check]=await Promise.all([control.boundingBox(),host.locator('#guard-status').boundingBox()]);
    assert(toggle.height>=36 && Math.abs(toggle.height-check.height)<1);
    const bounds=await host.boundingBox();
    assert(toggle.x>=bounds.x&&toggle.x+toggle.width<=bounds.x+bounds.width+1);
    assert(toggle.x>=check.x+check.width||toggle.y>=check.y+check.height,'guard actions must not overlap');
    await control.click({position:{x:toggle.width-5,y:toggle.height-5}});
  };
  await checkSize();
  await host.locator('#guard-task').waitFor();
  await control.press('Enter');
  await host.locator('#guard-task').waitFor({state:'hidden'});
  await control.press('Space');
  await host.locator('#guard-task').waitFor();
  assert.equal(await control.getAttribute('aria-expanded'),'true');
  assert.equal(await host.locator('#guard-task').inputValue(),'policy');
  assert.equal(await host.locator('#guard-locks').inputValue(),'10.0.0.35');
  const save=host.locator('#guard-download');
  const download=async()=>{
    const pending=page.waitForEvent('download');await save.click();
    return fs.readFileSync(await (await pending).path(),'utf8')
  };
  const apply=host.locator('#guard-apply');
  assert(await save.isHidden());
  assert(await apply.isEnabled());
  await host.locator('#guard-locks').fill('10.0.0.1";:error "bad');
  await apply.click();await host.locator('.negative').waitFor();
  assert.equal(await page.evaluate(()=>testAPI.submissions.length),0);
  await host.locator('#guard-locks').fill('192.168.88.10\n192.168.88.64/26');
  await host.locator('#guard-dns').selectOption('custom');
  await host.locator('#guard-server').fill('1.1.1.1');
  await apply.click();
  await host.getByText('Параметры аварийного режима сохранены.').waitFor();
  const [submitted]=await page.evaluate(()=>testAPI.submissions);
  assert.equal(submitted.path,'native/edit');
  assert.equal(submitted.body.action,'guard_update');
  assert.deepEqual(submitted.body.args,{confirm:true,mode:'individual',dns:'1.1.1.1',
    locks:['192.168.88.10','192.168.88.64/26'],token:'guard-id'});
  assert.equal(await host.locator('#guard-server').inputValue(),'1.1.1.1');
  assert(await page.locator('#draft-bar').isHidden());
  await host.locator('#guard-mode').selectOption('closed');
  await apply.click();
  await page.waitForFunction(()=>testAPI.submissions.length===2);
  assert.deepEqual(await page.evaluate(()=>testAPI.submissions[1].body.args),{
    mode:'closed',token:'next-id',locks:[],dns:'1.1.1.1',confirm:true});
  await host.getByText('Параметры аварийного режима сохранены.').waitFor();
  await page.evaluate(()=>{testAPI.guard={ok:true,state:'emergency',mode:'closed',dns:'router'}});
  await host.locator('#guard-status').click();
  await host.getByText(/Аварийный режим · Fail-closed/).waitFor();
  assert(await apply.isDisabled());
  await page.evaluate(()=>{testAPI.guard={ok:true,state:'off'}});
  await host.locator('#guard-status').click();
  await host.getByText('Контроль не установлен',{exact:true}).waitFor();
  assert(await apply.isEnabled());
  assert(await save.isHidden());
  assert.equal(await apply.innerText(),'Установить контроль');
  assert.equal(await host.locator('#guard-task').inputValue(),'install');
  await page.evaluate(()=>{window.confirm=text=>{testAPI.guardConfirm=text;return false}});
  await apply.click();
  assert.match(await page.evaluate(()=>testAPI.guardConfirm),/Fail-open.*напрямую через провайдера/);
  assert.equal(await page.evaluate(()=>testAPI.submissions.length),2);
  await page.evaluate(()=>{window.confirm=()=>true});
  await host.locator('#guard-task').selectOption('manual');
  assert(await apply.isHidden());
  await host.locator('#guard-mode').selectOption('individual');
  await host.locator('#guard-locks').fill('192.168.88.10\n192.168.88.64/26');
  await host.locator('#guard-dns').selectOption('custom');
  await host.locator('#guard-server').fill('1.1.1.1');
  const manual=await download();
  assert(manual.includes(':local ugMode "individual"')&&manual.includes(':local ugDNS "1.1.1.1"'));
  assert(manual.includes(':local ugLocks "192.168.88.10,192.168.88.64/26"'));
  await page.setViewportSize({width:360,height:800});
  await checkSize();
  await host.locator('#guard-task').waitFor({state:'hidden'});
  await control.click({position:{x:8,y:8}});
  await host.locator('#guard-task').waitFor();
  await host.locator('#guard-mode').selectOption('closed');
  assert((await download()).includes(':local ugMode "closed"'));
  await host.locator('#guard-mode').selectOption('open');
  await host.locator('#guard-dns').selectOption('router');
  assert.equal(await download(),guardFiles['/assets/guard.rsc']);
  await host.locator('#guard-task').selectOption('install');
  assert(await save.isHidden());
  await apply.click();
  await host.getByText('Ожидаем первые проверки Netwatch…').waitFor();
  assert(await apply.isDisabled());
  assert(await host.locator('#guard-status').isDisabled());
  await host.getByText('Контроль установлен. Netwatch работает.').waitFor({timeout:8000});
  const installs=await page.evaluate(()=>testAPI.submissions.filter(s=>s.body.action==='guard_install'));
  assert.equal(installs.length,1);
  assert.equal(installs[0].path,'native/edit');
  assert.deepEqual(installs[0].body.args,{mode:'open',locks:[],dns:'router',confirm:true});
  assert.equal(await host.locator('#guard-task').inputValue(),'policy');
  assert.equal(await host.locator('#guard-task option[value=manual]').count(),0);
  assert.equal(await apply.innerText(),'Применить изменения');
  assert(await apply.isEnabled());
  assert(await save.isHidden());
  assert(await page.locator('#draft-bar').isHidden());
  await host.locator('#guard-task').selectOption('remove');
  assert.equal(await download(),guardFiles['/assets/guard-remove.rsc']);
  await host.locator('#guard-task').selectOption('usb');
  assert.equal(await download(),guardFiles['/assets/guard-usb.rsc']);
  assert.equal(await page.evaluate(()=>testAPI.submissions.length),3);
  assert(await host.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
  await page.close();
  const reader=await openPanel(browser,'core',{...status(),router_configured:true,read_only:true},errors);
  assert(await reader.locator('#router-guard').isHidden());
  await reader.close();
  return {ok:true};
}
async function auditRouter(browser,errors) {
  const page=await openPanel(browser,'core',{...status(),router_configured:true},errors);
  const repair=page.locator('#router-repair');
  assert(await repair.isDisabled());
  await page.locator('#router-audit').click();
  await page.locator('#router-repair:enabled').waitFor();
  assert.equal(await page.evaluate(()=>testAPI.submissions.length),0);
  await repair.click();
  await page.locator('#core-router-check .positive').waitFor();
  assert(await repair.isDisabled());
  const sent=await page.evaluate(()=>testAPI.submissions);
  assert.equal(sent.length,1);
  assert.equal(sent[0].body.action,'router_restore');
  assert.deepEqual(sent[0].body.args,{token:'preview'});
  for(const conflict of [true,false]){
    const p=await openPanel(browser,'core',{...status(),router_configured:true,router_pending:true,conflict},errors);
    await p.locator('#router-recovery').waitFor();
    const fix=p.locator('#router-repair');
    assert(await fix.isDisabled());
    await p.locator('#router-audit').click();
    await p.locator('#core-router-diff').getByText('Уже восстановлено',{exact:true}).waitFor();
    assert(await p.locator('#router-conflicts').isHidden());
    assert.equal(await fix.isDisabled(),conflict);
    assert.equal(await p.evaluate(()=>testAPI.submissions.length),0);
    if(!conflict){
      await fix.click();
      const dialog=p.locator('dialog[open]');
      await button(dialog,'Завершить восстановление').click();
      await p.locator('#router-recovery').waitFor({state:'hidden'});
      const edits=await p.evaluate(()=>testAPI.submissions);
      assert.equal(edits.length,1);
      assert.deepEqual(edits[0].body.args,{token:'undo-preview'});
    }
    await p.close()
  }
  return {ok:true};
}
async function routerConflicts(browser,errors){
  for(const width of [1440,360]){
    const page=await openPanel(browser,'core',{...status(),router_configured:true,routerConflicts:true},errors);
    await page.setViewportSize({width,height:800});
    const audit=page.locator('#router-audit'),repair=page.locator('#router-repair');
    const show=page.locator('#router-conflicts');
    const dialog=page.locator('dialog#router-conflict-dialog[open]');
    const choices=dialog.locator('input[type=checkbox]');
    const disable=dialog.locator('#router-disable');
    const submitted=()=>page.evaluate(()=>testAPI.submissions);
    async function freshDialog(){
      await dialog.waitFor();
      assert.equal(await choices.count(),3);
      assert.equal(await dialog.locator('input[type=checkbox]:visible').count(),3);
      assert.equal(await dialog.locator('input:checked').count(),0);
      assert.equal(await dialog.locator('input[type=checkbox]:disabled').count(),1);
      assert(await disable.isDisabled());
      assert.match(await dialog.innerText(),/in,ipsec/);
      assert.match(await dialog.innerText(),/доступ к управлению/);
      assert.match(await dialog.innerText(),/1102/);
      assert(!/audit-\d/.test(await dialog.innerText()));
      assert(await dialog.evaluate(el=>{
        const r=el.getBoundingClientRect();
        return r.left>=-1 && r.right<=innerWidth+1 && el.scrollWidth<=el.clientWidth+1;
      }),'conflict window must fit viewport '+width);
    }
    await audit.click();
    await show.waitFor();
    assert.match(await show.innerText(),/3/);
    assert.equal(await page.locator('#core-router-diff tbody tr').count(),1);
    assert.doesNotMatch(await page.locator('#core-router-check').innerText(),/1102|in,ipsec/);
    assert(await dialog.isHidden());
    assert(await repair.isEnabled());
    await show.click();
    await freshDialog();
    await choices.first().check();
    await button(dialog,'Отмена').click();
    await dialog.waitFor({state:'hidden'});
    await audit.click();
    await show.click();
    await freshDialog();
    await page.keyboard.press('Escape');
    await dialog.waitFor({state:'hidden'});
    assert.deepEqual(await submitted(),[]);
    await repair.click();
    await freshDialog();
    const [restore]=await submitted();
    assert.equal(restore.path,'native/edit');
    assert.equal(restore.body.action,'router_restore');
    assert.deepEqual(restore.body.args,{token:'audit-2'});
    assert(await repair.isDisabled());
    await choices.nth(1).check();
    assert(await disable.isEnabled());
    await page.evaluate(()=>{window.confirm=text=>{testAPI.disablePrompt=text;return false}});
    await disable.click();
    assert(await page.evaluate(()=>!!testAPI.disablePrompt));
    assert.equal((await submitted()).length,1);
    assert(await dialog.isVisible());
    await page.evaluate(()=>{window.confirm=()=>true});
    await disable.click();
    await dialog.waitFor({state:'hidden'});
    await show.waitFor();
    const edits=await submitted();
    assert.equal(edits.length,2);
    assert.equal(edits[1].path,'native/edit');
    assert.equal(edits[1].body.module,'network');
    assert.equal(edits[1].body.action,'router_disable');
    assert.deepEqual(edits[1].body.args,{token:'audit-3',choices:['audit-3-choice-1102'],confirm:true});
    assert.match(await show.innerText(),/2/);
    await show.click();
    await dialog.waitFor();
    assert.equal(await choices.count(),2);
    assert.equal(await dialog.locator('input:checked').count(),0);
    assert(await disable.isDisabled());
    assert.doesNotMatch(await dialog.innerText(),/1102/);
    assert.match(await dialog.innerText(),/1101/);
    await choices.first().check();
    await page.evaluate(()=>testAPI.emit({now:4,state:{revision:++testAPI.status.revision}}));
    await page.waitForFunction(()=>state.revision===testAPI.status.revision&&!pending);
    if(await dialog.isVisible())await disable.click();
    await dialog.waitFor({state:'hidden'});
    assert.deepEqual(await submitted(),edits,'stale conflict selection must not enqueue another edit');
    assert(await show.isHidden());
    assert.deepEqual(await page.evaluate(()=>testAPI.unexpected),[]);
    await page.close();
  }
  return {ok:true};
}
async function routes(browser, errors) {
  const page = await openPanel(browser, 'routes', status(), errors);
  assert.equal(await page.locator('#routes .segments button').filter({hasText:/Ручные/}).count(),0);
  await page.locator('#route-client').waitFor();
  await navigate(page, 'clients');
  await navigate(page, 'routes');
  await button(page.locator('#routes'), 'Добавить маршрут').click();
  const dialog = page.locator('dialog[open]');
  await dialog.getByPlaceholder('9.9.9.0/24').fill('9.9.9.0/24');
  await button(dialog, saveLabel).click();
  await page.waitForFunction(() => !document.querySelector('dialog[open]') ||
    !!document.querySelector('dialog[open] [role=alert]')?.textContent);
  const afterReturn = await page.evaluate(() => testAPI.submissions.length === 1 &&
    state.network.routes[0]?.network === '9.9.9.0/24');
  return {ok:afterReturn,afterReturn};
}

function vpnProfile() {
  const data = status();
  // Shape of automation/tasks.rs::standard, with only the template metadata
  // needed by the task name and interval controls.
  const task = {name:'Отбор серверов профиля', enabled:true, interval:120, steps:[
    {id:'probe', next:'rank', template:'profile_probe', conditions:[], inputs:{
      sources:['group:active'], mode:'simple', address:'', parallel:4, sampling:1, timeout_ms:5000
    }},
    {id:'rank', next:'', template:'profile_rank', conditions:[], inputs:{
      probe_step:'probe', expected:1, fallback:'', max_rtt_ms:0, tolerance:0, costs:{}, baselines:[]
    }}
  ]};
  data.scenarios = [{id:A, name:'Profile A', subscription_id:'1', profile:'profile-a'}];
  data.nodes = [{name:'profile-a', label:'Frankfurt', enabled:true, subscription_id:'1', profile:true, scenario_id:A}];
  data.subs = [{id:'1', name:'Provider', count:1, enabled:1}];
  data.automation = {profiles:{[A]:{task, balance_strategy:'provider'}},
    templates:{profile_probe:{name:'Check', inputs:{}}, profile_rank:{name:'Rank', inputs:{}}}};
  data.profiles_meta = {[A]:{tags:['A','B']}};
  return data;
}

async function staleTask(browser, errors) {
  const page = await openPanel(browser, 'vpn', vpnProfile(), errors);
  await button(page.locator('#vpn-extra'), 'Балансировка').click();
  await button(page.locator('dialog.v-dlg'), 'Настроить отбор').click();
  const dialog = page.locator('dialog.au-dialog');
  await dialog.locator('input[type=text]').first().fill('My task');
  await page.evaluate(() => {
    const {status} = testAPI;
    status.revision = 5;
    status.pending = true;
    status.automation.profiles[status.active].task.interval = 600;
    testAPI.emit({now:4,state:{revision:5}});
  });
  await page.waitForFunction(() => state.revision === 5 && !pending &&
    state.automation.profiles[state.active].task.interval === 600);
  await button(dialog, saveLabel).click();
  await page.waitForFunction(() => !document.querySelector('dialog.au-dialog[open]') ||
    !!document.querySelector('dialog.au-dialog .au-error')?.textContent);
  const result = await page.evaluate(() => {
    const {status,submissions} = testAPI;
    const body = submissions[0]?.body;
    return {
      submittedRevision:body?.revision ?? null,
      submittedInterval:body?.args.task.interval ?? null,
      finalInterval:status.automation.profiles[status.active].task.interval
    };
  });
  if (result.finalInterval !== 600 || result.submittedRevision !== null) return {ok:false, ...result};
  const preserved = await dialog.locator('input[type=text]').first().inputValue() === 'My task' &&
    (await dialog.locator('.au-error').innerText()).includes('Откройте редактор заново');
  await button(dialog, 'Отмена').click();
  await button(page.locator('dialog.v-dlg'), 'Настроить отбор').click();
  await dialog.locator('input[type=text]').first().fill('My task');
  await button(dialog, saveLabel).click();
  await dialog.waitFor({state:'hidden'});
  const reopened = await page.evaluate(() => {
    const body = testAPI.submissions[0]?.body;
    return body?.revision === 5 && body.id === state.active && body.args.task.interval === 600 &&
      body.args.task.name === 'My task';
  });
  return {ok:preserved && reopened, ...result, preserved, reopened};
}

function health(checked_at, a, b) {
  const reading = time_ms => ({time_ms,success:time_ms > 0});
  const results = {a:reading(a),b:reading(b)};
  return {latest:{'vpn-health':{checked_at,trace:[{output:{results}}]}}};
}

async function availability(browser, errors) {
  const data = status();
  data.nodes = [
    {name:'a', label:'Frankfurt', enabled:true, subscription_id:'1', protocol:'vless'},
    {name:'b', label:'Paris', enabled:true, subscription_id:'1', protocol:'vless'}
  ];
  data.subs = [{id:'1', name:'Provider', count:2, enabled:2}];
  data.automation.runtime = health(1,100,-1);
  const page = await openPanel(browser, 'vpn', data, errors);
  await page.locator('#vpn [aria-label="Статус"]').selectOption('down');
  const displayed = () => page.locator('#vpn .v-test').evaluateAll(nodes =>
    nodes.map(n => [n.dataset.name,n.textContent]));
  const before = await displayed();
  if (before.length !== 1 || before[0][0] !== 'b') throw Error('VPN control failed: ' + JSON.stringify(before));
  await page.locator('#vpn .v-entry input').check();
  await page.evaluate(runtime => testAPI.emit({now:2,state:{revision:4,runtime}}), health(2,-1,125));
  const after = await displayed();
  const picked = await page.locator('#vpn .v-picked .v-link').allTextContents();
  await button(page.locator('#vpn'), 'Отключить показанные').click();
  await page.waitForFunction(() => testAPI.submissions.length > 0);
  const command = await page.evaluate(() => testAPI.submissions[0].body);
  const disabled = command.args.names;
  const ok = command.action === 'set_enabled' && command.args.enabled === false &&
    isDeepStrictEqual(disabled, ['a']) && !picked.length && after.length === 1 && after[0][0] === 'a';
  return {ok, before, after, picked, expectedDisabled:['a'], disabled};
}

async function nestedOr(browser, errors) {
  const data = status();
  // Same union as network/policy.rs::union_projects_dns_and_router_destinations_separately.
  const condition = {kind:'OR',children:[
    {kind:'DOMAIN-SUFFIX',value:'test.example'},
    {kind:'IP-CIDR',value:'9.9.9.9',no_resolve:true},
    {kind:'OR',children:[
      {kind:'RULE-SET',value:'news'}, {kind:'RULE-SET',value:'nets',no_resolve:true}
    ]}
  ]};
  data.network.providers = ['news','nets'];
  data.network.rules = [{id:'a123455fff111', name:'Custom', enabled:true, target:'SELECTOR',
    export:true, dns_answer:'auto', condition}];
  const page = await openPanel(browser, 'rules', data, errors);
  const protectedConditions = await page.evaluate(condition => {
    const [domain,network] = condition.children;
    return [{kind:'AND',children:[domain,network]},{kind:'NOT',children:[domain]}].every(child => {
      const flags = ruleForm.flags({kind:'OR',children:[condition,child]}, 'SELECTOR', new Map());
      return !flags.export && !flags.dns;
    });
  }, condition);
  await page.locator('#rule-table .sr-user-name').click();
  const dialog = page.locator('dialog[open]');
  await dialog.locator('input').first().fill('Test');
  const submit = async () => {
    await button(dialog, saveLabel).click();
    await page.waitForFunction(() => testAPI.submissions.length ||
      !!document.querySelector('dialog[open] [role=alert]:not([hidden])')?.textContent);
    return page.evaluate(() => document.querySelector('dialog[open] [role=alert]:not([hidden])')?.textContent || '');
  };
  const error = await submit();
  const row = await page.evaluate(() => testAPI.submissions[0]?.body.args.row);
  let afterDisablingExport = '';
  if (error && !row) {
    await dialog.locator('[aria-label="Передача сетей в RouterOS"]').selectOption('no');
    afterDisablingExport = await submit();
  }
  const ok = protectedConditions && row?.name === 'Test' && row.export === true && row.dns_answer === 'auto' &&
    isDeepStrictEqual(row.condition, condition);
  return {ok, renameSubmitted:!!row, protectedConditions, error, afterDisablingExport};
}

async function main() {
  fs.accessSync(path.join(src, 'native.html'));
  const executablePath = process.env.CHROME_BIN || undefined;
  const browser = await chromium.launch({executablePath, headless:true, args:[
    '--disable-background-networking', '--disable-sync', '--no-first-run',
    '--disable-component-update', '--host-resolver-rules=MAP * ~NOTFOUND'
  ]});
  const tests = [setupStart, sharedPool, scenarios, scenarioFiles, dns, dnsGroupOrder, domainScope, routes, auditRouter, routerConflicts, emergencyRouter, restoreRouterOS, networkAccess, routeScope, staleTask, availability, nestedOr];
  let failed = 0, broken = 0;
  try {
    for (const test of tests) {
      const errors = [];
      try {
        const {ok,...details} = await test(browser, errors);
        for (const ctx of browser.contexts()) {
          for (const p of ctx.pages()) errors.push(...await p.evaluate(() => testAPI.unexpected));
        }
        if (errors.length) throw Error(JSON.stringify(errors));
        if (!ok) failed++;
        console.log((ok ? 'PASS ' : 'FAIL ') + test.name + ' ' + JSON.stringify(details));
      } catch (error) {
        broken++;
        console.error('ERROR ' + test.name + ' ' + error.message);
      } finally {
        for (const ctx of browser.contexts()) await ctx.close();
      }
    }
  } finally {
    await browser.close();
  }
  console.log('passed=' + (tests.length-failed-broken) + ' failed=' + failed + ' errors=' + broken);
  process.exitCode = broken ? 2 : failed ? 1 : 0;
}

main().catch(error => {console.error(error); process.exitCode = 2});
