// Dashboard RAM contract on the real HTML and JS, with all HTTP and SSE responses mocked.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const root=path.join(__dirname,'rust','src');
const MiB=1024**2;
const pss='ОЗУ процессов (PSS)',cgroup='ОЗУ контейнера (cgroup)';
const now=Math.floor(Date.now()/1000);
const bytes=n=>n==null?null:n*MiB;
const sample=(at,container,online=true)=>[at,online?13:null,online?312:null,online?512:null,container,192,72]
  .map((v,i)=>i<2?v:bytes(v));
const initialLab={status:'ready',mihomo_count:1,pss_bytes:bytes(55),memory:{total:bytes(91)}};
const nativeState={active:'base',revision:1,scenarios:[{id:'base',name:'test'}],settings:{mode:'redir-host'},
  network:{},router_configured:true,channel:'DIRECT',channels:['DIRECT'],nodes:[],subs:[]};

async function run(){
  const browser=await chromium.launch({headless:true,...(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:{})});
  try{
    const page=await browser.newPage({viewport:{width:1360,height:1000},deviceScaleFactor:1,serviceWorkers:'block'});
    page.setDefaultTimeout(5000);
    const errors=[];
    page.on('pageerror',err=>{errors.push(err.message);console.error(err.stack)});
    await page.addInitScript(()=>{
      window.EventSource=class {
        constructor(url){this.url=url;window.mockFeed=this}
        close(){if(window.mockFeed===this)window.mockFeed=null}
      }
    });
    let rows=[sample(now-30,64),sample(now,128)];
    await page.route('**/*',async r=>{
      const url=new URL(r.request().url()),resource=url.pathname;
      if(url.host!=='ram.test'||r.request().method()!=='GET')return r.abort();
      if(resource==='/')return r.fulfill({path:path.join(root,'native.html'),contentType:'text/html; charset=utf-8'});
      if(/^\/assets\/[\w-]+\.(js|css)$/.test(resource))
        return r.fulfill({path:path.join(root,path.basename(resource)),contentType:resource.endsWith('.js')?'application/javascript; charset=utf-8':'text/css'});
      const data={
        '/api/native/status':nativeState,
        '/api/lab/status':initialLab,
        '/api/dashboard':{now,sampled_at:now,core_online:true,system:{resource_source:'RouterOS',resource_online:true},
          resources:rows,traffic:[],channels:[],connections:[0,0,0]}
      };
      return r.fulfill({json:data[resource]||{}})
    });
    const load=async()=>{
      await page.goto('http://ram.test/?tab=overview');
      await page.waitForFunction(()=>window.mockFeed?.url?.includes('tab=overview')&&typeof window.mockFeed.onmessage==='function');
      await page.locator('#resources').waitFor({state:'visible'})
    };
    const push=frame=>page.evaluate(f=>window.mockFeed.onmessage({data:JSON.stringify(f)}),frame);
    const live=row=>push({now:row[0],resource:{sample:row,source:'RouterOS'}});
    const label=()=>page.locator('#container-key').innerText();
    const checkLegend=async value=>{
      const text=await label();
      assert.ok(text.includes(cgroup),text);
      if(value===null)assert.ok(text.includes('—')&&!/\d+\s*МиБ/.test(text),text);
      else if(value===0)assert.match(text,/\b0 (?:Б|МиБ)/);
      else assert.ok(text.includes(value+' МиБ'),text);
      assert.doesNotMatch(text,/PSS|процессов|72 МиБ|91 МиБ|192 МиБ/i);
      assert.doesNotMatch(await page.locator('#container-key').getAttribute('title')||'',/лимит/i)
    };
    const chart=page.locator('#resources');
    const tip=page.locator('#resources + .tooltip');
    // Read actual green pixels instead of reusing the implementation's percentage helper.
    // The rightmost marker is 12 px from the edge and the plot has 11/23 px vertical insets.
    async function green(){
      return chart.evaluate(c=>{
        const w=c.width,h=c.height,ctx=c.getContext('2d'),pixels=ctx.getImageData(0,0,w,h).data;
        let xMax=-1,ys=[];
        for(let i=0;i<pixels.length;i+=4){
          if(pixels[i]!==0x57||pixels[i+1]!==0xdf||pixels[i+2]!==0xaf)continue;
          const x=(i/4)%w;
          if(x>xMax){xMax=x;ys=[]}
          if(x===xMax)ys.push(Math.floor(i/4/w)+0.5)
        }
        if(!ys.length)return null;
        const y=(Math.min(...ys)+Math.max(...ys))/2;
        return {x:xMax,percent:100*(h-23-y)/(h-34)}
      })
    }
    const plot=async pct=>{
      const dot=await green();
      assert.ok(dot&&Math.abs(dot.percent-pct)<1,JSON.stringify({dot,expected:pct}))
    };
    async function hover(secondsAgo,expected=true){
      await chart.scrollIntoViewIfNeeded();
      const bounds=await chart.boundingBox(),period=Number(await page.locator('#period').inputValue())*60;
      await chart.hover({position:{x:bounds.width-12-(bounds.width-51)*secondsAgo/period,y:40}});
      await tip.waitFor({state:expected?'visible':'hidden'});
      if(!expected){await page.mouse.move(1,1);return}
      const text=(await tip.innerText()).replace(/\s+/g,' ');
      await page.mouse.move(1,1);
      return text
    }
    // A missing value between two good samples must not be joined by a green line.
    async function gap(secondsAgo){
      const period=Number(await page.locator('#period').inputValue())*60;
      const hasLine=await chart.evaluate((c,dt)=>{
        const x=Math.round(c.width-12-(c.width-51)*dt);
        const pixels=c.getContext('2d').getImageData(x-1,0,3,c.height).data;
        for(let i=0;i<pixels.length;i+=4)
          if(pixels[i+1]>175&&pixels[i+1]-pixels[i]>70&&pixels[i+1]>pixels[i+2])return true;
        return false
      },secondsAgo/period);
      assert.equal(hasLine,false,'green line crosses a gap in cgroup samples')
    }
    await load();
    await checkLegend(128);
    await plot(25);
    for(const [age,used] of [[30,64],[0,128]]){
      const text=await hover(age);
      assert.ok(text.includes(cgroup+' '+used+' МиБ')&&text.includes('312 МиБ'),text);
      assert.doesNotMatch(text,/72 МиБ|91 МиБ|192 МиБ|PSS/i)
    }
    // A fresh SSE point must replace the initial snapshot and stay independent of lab.memory.
    await live(sample(now+2,96));
    await checkLegend(96);await plot(18.75);
    await live(sample(now+4,null));
    await checkLegend(null);
    const missing=await hover(0);
    assert.ok(!missing.includes('72 МиБ')&&!missing.includes('91 МиБ')&&!missing.includes('96 МиБ'),missing);
    await live(sample(now+6,0));
    await checkLegend(0);await plot(0);
    rows=[sample(now-30,128),sample(now-15,null),sample(now,128)];
    await load();await plot(25);await gap(15);
    assert.ok((await hover(15)).includes(cgroup+' —'));
    // A gap longer than the sampling window invalidates the legend but keeps history accessible.
    await push({now:now+95,rate:[now+95,[0,0],[0,0]]});
    await checkLegend(null);await hover(0,false);
    assert.ok((await hover(95)).includes(cgroup+' 128 МиБ'));
    await live(sample(now+180,112));
    await checkLegend(112);await gap(90);await hover(90,false);
    // Older, coarser history from the dashboard must not overwrite live telemetry.
    await push({now:now+181,stats:{resources:[sample(now+165,null,false)],
      system:{resource_source:'RouterOS',resource_online:false}}});
    await checkLegend(112);await plot(21.875);
    assert.match(await page.locator('#ram-key').innerText(),/312 МиБ/);
    rows=[sample(now,116).slice(0,6)];
    await load();await checkLegend(116);await plot(116/512*100);
    // Missing cgroup data must leave a gap even when PSS is available.
    rows=[sample(now,null)];
    await load();await checkLegend(null);
    assert.equal(await green(),null,'PSS was substituted for missing cgroup usage');
    await live(sample(now+2,77.5,false));
    await checkLegend('77,5');
    assert.doesNotMatch(await label(),/%/);
    assert.equal(await green(),null,'router is offline: no denominator for cgroup');
    assert.match(await page.locator('#ram-key').innerText(),/—/);
    const restored=sample(now+4,128);
    restored[6]=restored[5]=null;
    await live(restored);
    await checkLegend(128);await plot(25);
    const smaller=sample(now+6,128);
    smaller[2]=bytes(170);smaller[3]=bytes(256);
    await live(smaller);
    await checkLegend(128);await plot(50);
    await page.locator('#sections [data-page=core]').click();
    await page.waitForFunction(()=>window.mockFeed?.url?.includes('tab=core'));
    const memory=()=>page.locator('#capacity>div').evaluateAll(nodes=>Object.fromEntries(nodes.map(r=>[
        r.querySelector('dt').textContent,r.querySelector('dd').textContent])));
    const assertCore=async(cg,proc)=>{
      const data=await memory();
      assert.equal(data[cgroup],cg+' МиБ',JSON.stringify(data));
      assert.equal(data[pss],proc+' МиБ',JSON.stringify(data))
    };
    await assertCore(91,55);
    await push({now:now+7,lab:{...initialLab,memory:{total:bytes(144)},pss_bytes:bytes(93)}});
    await assertCore(144,93);
    await push({now:now+8,lab:{...initialLab,pss_bytes:null},resource:{source:'RouterOS',sample:sample(now+8,null)}});
    assert.equal((await memory())[pss],'—');
    assert.equal((await memory())[cgroup],'91 МиБ');
    await page.locator('#sections [data-page=overview]').click();
    await page.waitForFunction(()=>window.mockFeed?.url?.includes('tab=overview'));
    await checkLegend(null);
    await live(sample(now+10,80));await checkLegend(80);await plot(15.625);
    await push({now:now+12,resource:{source:'Linux',sample:sample(now+12,64)}});
    await checkLegend(64);await plot(12.5);
    assert.match(await page.locator('#ram-key').innerText(),/ОЗУ Linux/);
    assert.ok((await hover(0)).includes('ОЗУ Linux'));
    await page.locator('#language-toggle').click();
    await page.waitForFunction(()=>document.querySelector('#container-key').textContent.includes('Container RAM (cgroup)'));
    assert.match(await label(),/Container RAM \(cgroup\)\s+64 MiB/);
    assert.match(await page.locator('#ram-key').innerText(),/Linux RAM\s+312 MiB of 512 MiB/);
    assert.match(await hover(0),/Container RAM \(cgroup\)\s+64 MiB/);
    assert.deepEqual(errors,[]);
    console.log('RAM OK: dashboard/SSE cgroup, host denominator, hover, gaps and expiry, late stats, null/legacy/zero, offline and recovery, core / overview transitions, Linux');
  }finally{await browser.close()}
}
run().catch(e=>{console.error(e);process.exitCode=1});
