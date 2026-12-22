// Read-only fixtures for applied assignments, including identical scenario titles.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const [main,personal,other,custom]=[1,2,3,4].map(n=>String(n).padStart(16,'0'));
const title='Всё через VPN';
const data={
  active:main,revision:1,preferred:'DIRECT',channel:'DIRECT',network:{blocked_ready:true},
  settings:{mode:'redir-host',upstreams:[],rules:[]},nodes:[],subs:[],traffic:{},vpn:{},automation:{},
  scenarios:[
    {id:personal,name:title,subscription:'Provider',profile:'profile-1'},
    {id:main,name:title,kind:'all',builtin:true},
    {id:other,name:'Всё что заблокировано через VPN',kind:'blocked',builtin:true},
    {id:custom,name:'Other',custom:true,kind:'custom'}],
  scenario_clients:{[personal]:[{address:'192.168.88.0/24',name:'uvpn-main: base'}]}
};
async function mainTest(){
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1325,height:940}});
  const errors=[];
  p.setDefaultTimeout(5800);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test'||r.request().method()!=='GET'){errors.push(u);return r.abort()}
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
    if(u==='/api/native/status')return r.fulfill({json:data});
    if(u==='/api/lab/status')return r.fulfill({json:{status:'ready',mihomo_count:1}});
    if(u==='/api/dashboard')return r.fulfill({json:{system:{},now:1}});
    errors.push(u);return r.abort()
  });
  const shot=async n=>{if(process.env.CAP_SHOTS)await p.screenshot({path:path.join(process.env.CAP_SHOTS,n+'.png')})};
  await p.goto('http://panel.test/?tab=scenarios');
  const rows=p.locator('#scenarios-list .scenario');
  const cell=i=>rows.nth(i).locator('.scenario-clients');
  await cell(0).waitFor();
  assert.equal(await cell(0).innerText(),'192.168.88.0/24');
  assert.equal(await cell(1).innerText(),'Основной');
  assert.equal(await cell(2).innerText(),'');
  const colors=await rows.evaluateAll(rs=>rs.map(r=>getComputedStyle(r).backgroundColor));
  assert.equal(colors[0],colors[1]);assert.notEqual(colors[0],colors[2]);
  assert.equal(await rows.nth(1).locator('.scenario-choice').innerText(),'Активен');
  assert.equal(await rows.nth(0).locator('.scenario-choice').innerText(),'Выбрать');
  assert.equal(await rows.nth(0).locator('.scenario-choice').isEnabled(),true);
  assert.equal(await rows.nth(2).getByText('Обновить GeoDAT').count(),1);
  await shot('scenario-desktop');
  data.pending=true;data.planned=other;data.revision++;
  data.scenario_clients[main]=[{address:'10.0.0.35/32',name:'Основной'}];
  data.scenario_clients[custom]=[
    {address:'10.0.1.1-10.0.1.9',name:'Office'},
    {address:'10.0.2.2/32',name:'Контейнер · 10.0.2.2/32'},
    {address:'10.0.2.3',name:'foo<svg onload=alert(0)>'},
    {address:'10.0.2.4',name:'x'.repeat(100)}];
  await p.evaluate(()=>refresh(true));
  assert.equal(await rows.nth(0).locator('.scenario-choice').isDisabled(),true);
  assert.equal(await p.locator('#scenarios-list .selected').count(),3);
  assert.match(await cell(1).innerText(),/10\.0\.0\.35 · Основной/);
  assert.equal(await cell(2).innerText(),'');
  await cell(3).locator('summary').click();
  assert.match(await cell(3).innerText(),/10\.0\.1\.1-10\.0\.1\.9 · Office/);
  assert.match(await cell(3).innerText(),/10\.0\.2\.3/);
  assert.equal(await cell(3).locator('svg').count(),0);
  for(const width of [1325,1100,970,768,390,320]){
    await p.setViewportSize({width,height:970});
    assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth&&
      [...document.querySelectorAll('.scenario,.scenario-clients,.scenario-actions')].every(e=>e.scrollWidth<=e.clientWidth+1)),String(width));
    if(width===390)await shot('scenario-mobile');
  }
  await p.locator('#language-toggle').click();
  await cell(1).getByText('Primary',{exact:true}).waitFor();
  assert.match(await cell(1).innerText(),/10\.0\.0\.35 · Основной/);
  assert.deepEqual(errors,[]);
  console.log('PASS scenario clients, same-name rows, primary, drafts, controls, RU/EN and mobile');
 }finally{await browser.close()}
}
mainTest().catch(e=>{console.error(e);process.exitCode=1});
