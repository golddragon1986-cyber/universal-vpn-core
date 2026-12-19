// Use a clean Chrome context with no live endpoints or device data.
'use strict';
const {chromium}=require('playwright');
const path=require('node:path');
const assert=require('node:assert/strict');
const src=path.join(__dirname,'rust','src');
const now=1797502010;
(async()=>{
 const browser=await chromium.launch({headless:true,...(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:{})});
 try{
  const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1360,height:950}});
  page.setDefaultTimeout(5000);
  const errors=[];page.on('pageerror',err=>errors.push(err.message));
  await page.addInitScript(()=>{window.EventSource=class{constructor(){window.mockFeed=this}close(){}}});
  await page.route('**/*',async r=>{
    const url=new URL(r.request().url()),resource=url.pathname;
    if(url.host!=='lab.test'||r.request().method()!=='GET')return r.abort();
    if(resource==='/')return r.fulfill({path:path.join(src,'native.html'),contentType:'text/html; charset=utf-8'});
    if(/^\/assets\/[\w-]+\.(js|css)$/.test(resource))
     return r.fulfill({path:path.join(src,path.basename(resource)),contentType:resource.endsWith('.js')?'application/javascript; charset=utf-8':'text/css'});
    const api={'/api/native/status':{active:'base',revision:4,scenarios:[{id:'base',name:'test'}],settings:{mode:'redir-host'},network:{},router_configured:true,channel:'DIRECT',channels:['DIRECT'],nodes:[],subs:[]},
    '/api/lab/status':{status:'ready',mihomo_count:1},'/api/dashboard':{now,sampled_at:now,core_online:true,system:{resource_source:'RouterOS',resource_online:true},resources:[],traffic:[],channels:[],connections:[0,0,0]}};
    return r.fulfill({json:api[resource]||{}});
  });
  await page.goto('http://lab.test/?tab=overview');
  await page.waitForFunction(()=>window.mockFeed&&typeof window.mockFeed.onmessage==='function');
  const push=frame=>page.evaluate(f=>window.mockFeed.onmessage({data:JSON.stringify(f)}),frame);
  async function point(t,rate,ram,extra={}){
    const sample=[t,17,300*1048576,1024*1048576,ram*1048576,null,41*1048576];
    await push({now:t,resource:{source:'RouterOS',sample},rate:[t,[rate,0],[11000000,2500000]],...extra});
    return {legend:await page.locator('#legend-a').textContent(),processes:await page.locator('#container-key').textContent()};
  }
  await point(now,84,66);
  const a=await point(now+1,85,67,{channel:[now+1,{test:[97000000,0]}]});
  assert.match(a.legend,/85/);assert.match(a.processes,/67/);
  assert.deepEqual(await point(now-30,1,1),a,'A single late frame rewound the dashboard');
  const next=await point(now+2,86,68);
  assert.match(next.legend,/86/);
  assert.deepEqual(await point(now-299,3,102),next,'Wait for a second frame before trimming history');
  const c=await point(now-297,4,103);
  assert.ok(c.legend.includes('· 4')&&c.processes.includes('103'),'After the clock correction the new samples must replace future samples');
  assert.deepEqual(await page.evaluate(()=>({
    traffic:dash.traffic.map(([at])=>at),resources:dash.resources.map(([at])=>at),
    channels:dash.channels,fastRate:dash.fastRate,fastChannel:dash.fastChannel??null,since:dash.sampled_at??null
  })),{traffic:[now-299,now-297],resources:[now-299,now-297],channels:[],fastRate:now-297,fastChannel:null,since:null});
  // Cached points from before the correction must not poison the new series.
  await push({now:now-296,rate:[now,[80,0],[11000000,2500000]],channel:[now,{test:[97000000,0]}],
    resource:{source:'RouterOS',sample:[now,17,0,0,0,null,0]}});
  assert.equal(await page.locator('#legend-a').textContent(),c.legend);
  assert.equal(await page.locator('#container-key').textContent(),c.processes);
  const d=await point(now-295,5,104,{channel:[now-295,{test:[5000000,0]}]});
  assert.match(d.legend,/· 5/);assert.match(d.processes,/104/);
  assert.deepEqual(await page.evaluate(()=>dash.channels.map(([at])=>at)),[now-295]);
  assert.deepEqual(errors,[]);
  console.log('Clock OK: single late frame, confirmed rollback, traffic, cgroup, channel history, cached future points');
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1})
