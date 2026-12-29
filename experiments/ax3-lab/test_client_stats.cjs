// Real page with local, read-only fixtures. No router or VPN required.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const M=1024**2,base='0000000000000000',personal='0000000000000002';
const target='10.0.0.35',other='10.0.0.8';
const clients=[
 {id:'net',name:'LAN',address:'10.0.0.0/24',route:'RULES',enabled:true},
 {id:'one',name:'Office',address:target+'/32',route:'SCENARIO:'+personal,enabled:true},
 {id:'two',name:'Printer',address:'10.0.0.21',enabled:true,route:'RULES'}
];
const traffic={online:true,source:'core',sampled:1700000060,since:1700000000,
 clients:{[target]:{download:12*M,upload:3*M},[other]:{download:M,upload:0},
  '2001:db8::1':{download:0,upload:2*M},__other__:{download:M,upload:M}},
 live:{[target]:4,'10.0.0.7':2}};
const snapshot={active:base,revision:7,preferred:'DIRECT',channel:'DIRECT',router_configured:true,
 settings:{mode:'redir-host',rules:[],upstreams:[]},nodes:[],subs:[],vpn:{},automation:{},traffic,
 scenarios:[{id:base,name:'Default'},{id:personal,name:'Work VPN',custom:true}],
 network:{clients,targets:[],hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]}};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
   const p=await b.newPage({offline:true,serviceWorkers:'block',viewport:{width:1270,height:835}});
   p.setDefaultTimeout(4500);
   const errors=[],lookups=[];
   p.on('pageerror',e=>{errors.push(e.message);console.error(e.message)});
   await p.addInitScript(()=>{window.EventSource=class{close(){}}});
   await p.route('**/*',r=>{
     const url=new URL(r.request().url()),u=url.pathname;
     if(url.host!=='panel.test')return r.abort();
     if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
       return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
     const reply=json=>r.fulfill({json});
     if(u==='/api/native/status')return reply(snapshot);
     if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
     if(u==='/api/dashboard')return reply({system:{},now:1700000060});
     if(u==='/api/native/run'){
       const {module,action,args}=r.request().postDataJSON();
       if(module==='network'&&action==='router_clients')return reply({clients:[],lists:{},live:true});
       if(module==='network'&&action==='leases')return reply({leases:[
         {address:target,mac:'02:00:00:01:02:03',host:'Station 35',active:true,server:'dhcp1',dynamic:true},
         {address:other,host:'<b>Office</b>',mac:'02:00:00:01:02:04',active:true}
       ]});
       if(module==='network'&&action==='lookup'){
         lookups.push(args);return reply({client:args.address===target?clients[1]:clients[0]})
       }
       if(module==='diagnostics'&&action==='connections')return reply({items:[],rows:[],total:0});
       errors.push({module,action})
     }else errors.push(u);
     return r.abort()
   });
   const stats=p.locator('#client-stats'),rows=stats.locator('tbody tr[data-ip]');
   const shot=async n=>{if(process.env.CLIENT_REPORT)await p.screenshot({path:path.join(process.env.CLIENT_REPORT,n+'.png')})};
   const update=t=>p.evaluate(traffic=>ingest({state:{revision:7,traffic}}),t);
   const go=tab=>p.goto('http://panel.test/?tab='+tab);
   const byIP=ip=>rows.filter({has:p.getByText(ip,{exact:true})});
   const fit=()=>p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth&&
     [...document.querySelectorAll('#client-stats,.cs-summary,.cs-tools')].every(e=>e.scrollWidth<=e.clientWidth+1));
   await go('clients');
   await p.locator('#clients .cp-matrix').waitFor();
   assert.ok(await stats.isHidden());
   await p.locator('#clients .segments button').last().click();
   await stats.getByText('Station 35').waitFor();
   assert.match(p.url(),/view=stats/);
   assert.equal(await rows.count(),6);
   assert.equal(await rows.first().getAttribute('data-ip'),target);
   assert.doesNotMatch(await stats.innerText(),/10\.0\.0\.0\/24/);
   assert.equal(await stats.locator('.cs-name b').count(),0);
   assert.match(await byIP(target).innerText(),/75\s*%/);
   assert.match(await stats.locator('.cs-summary').innerText(),/14 МиБ/);
   assert.equal(lookups.length,0);
   await byIP(target).getByRole('button').click();
   await stats.getByText('Work VPN',{exact:true}).waitFor();
   assert.ok(await stats.locator('a.editor-link').count());
   assert.deepEqual(lookups,[{address:target,applied:true}]);
   const next={...traffic,sampled:1700000090,clients:{...traffic.clients,[target]:{download:15*M,upload:3*M}}};
   await update(next);
   assert.match(await stats.locator('.cs-extra').innerText(),/0,839 Мбит\/с/);
   assert.equal(lookups.length,1);
   await shot('desktop');
   for(const width of [860,620,375,320]){
     await p.setViewportSize({width,height:880});assert.ok(await fit(),'overflow '+width);
     if(width===375)await shot('mobile')
   }
   await p.setViewportSize({width:1270,height:835});
   await stats.getByText('Открыть соединения').click();
   await p.locator('#diag-client').waitFor();
   assert.equal(await p.inputValue('#diag-client'),target);
   assert.ok(await p.locator('#diagnostics .dg-table').count());
   assert.equal(await p.locator('#diagnostics .segments button').last().getAttribute('aria-pressed'),'true');
   assert.ok(!p.url().includes(target));
   await p.goBack();await stats.waitFor();
   const q=stats.getByRole('searchbox');
   await q.fill('10.0.0.0/24');assert.equal(await rows.count(),4);
   await q.fill('02:00:00:01:02:03');assert.equal(await rows.count(),1);
   await q.fill('station');assert.equal(await rows.count(),1);
   await q.fill('10.0.0.35-10.0.0.36');assert.equal(await rows.count(),1);
   await q.fill('10.0.0.100');assert.equal(await rows.count(),0);
   const active=stats.getByRole('button',{name:'Активные',exact:true});
   const all=stats.getByRole('button',{name:'Все',exact:true});
   assert.equal(await all.getAttribute('aria-pressed'),'true');
   await q.fill('');await active.click();assert.equal(await rows.count(),2);
   assert.equal(await active.getAttribute('aria-pressed'),'true');
   await q.fill('station');await all.click();
   assert.equal(await q.inputValue(),'station');assert.equal(await rows.count(),1);
   await q.fill('');assert.equal(await rows.count(),6);
   await stats.locator('select').selectOption('ip');
   assert.equal(await rows.first().getAttribute('data-ip'),'10.0.0.7');
   await p.locator('#language-toggle').click();
   await stats.getByText('Client statistics').waitFor();
   assert.doesNotMatch(await stats.innerText(),/[а-яё]/i);
   await stats.getByRole('button',{name:'Active',exact:true}).click();
   await update({...traffic,live:null});
   assert(await stats.getByRole('button',{name:'Active',exact:true}).isDisabled());
   assert.equal(await stats.getByRole('button',{name:'All',exact:true}).getAttribute('aria-pressed'),'true');
   assert.equal(await byIP(target).locator('td').nth(1).innerText(),'—');
   await update({...traffic,online:false});
   assert.equal(await byIP(target).locator('td').nth(1).innerText(),'—');
   await update({...traffic,live_capped:true});
   assert.equal(await byIP(other).locator('td').nth(1).innerText(),'—');
   const many=Object.fromEntries(Array.from({length:61},(_,i)=>['192.0.2.'+(i+1),{download:100+i,upload:0}]));
   await update({...traffic,clients:many,live:{}});
   assert.equal(await rows.count(),25);
   await stats.getByRole('button',{name:'Next',exact:true}).click();
   assert.equal(await rows.count(),25);
   await update({...traffic,clients:{},live:{}});
   assert.equal(await rows.count(),2);
   await p.locator('#language-toggle').click();
   await go('overview');await p.locator('#usage-kind').selectOption('clients');
   await p.locator('#usage-table').getByText(target).click();
   await stats.locator('.cs-extra').waitFor();assert.equal(await q.inputValue(),target);
   assert.ok(!p.url().includes(target));
   await p.goBack();await p.locator('#usage-clients').click();await stats.waitFor();
   assert.equal(await q.inputValue(),'');
   await p.locator('#clients .segments button').first().click();
   assert.ok(await stats.isHidden());
   assert.ok(await p.locator('#clients .cp-matrix').isVisible());
   snapshot.network.clients=[];snapshot.traffic={};snapshot.router_configured=false;
   await go('clients&view=stats');await stats.getByText('Нет замеров по клиентам').waitFor();
   assert.ok(await p.locator('#clients .cp-matrix').isHidden());
   await update(traffic);assert.equal(await rows.count(),5);
   await stats.locator('select').selectOption('upload');
   assert.equal(await rows.first().getAttribute('data-ip'),target);
   await stats.locator('select').selectOption('live');
   assert.equal(await rows.nth(1).getAttribute('data-ip'),'10.0.0.7');
   assert.deepEqual(errors,[]);
   console.log('PASS client statistics, totals, live samples, filters, DHCP, policy, diagnostics, navigation, mobile and EN');
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
