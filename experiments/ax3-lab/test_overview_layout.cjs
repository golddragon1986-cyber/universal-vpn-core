// Real overview and stream handler against local, synthetic data.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const id='0000000000000001';
const initial={active:id,revision:1,version:'0.8b',settings:{mode:'redir-host'},dns:{mode:'fake-ip'},channel:'DIRECT',preferred:'DIRECT',
  scenarios:[{id,name:'Всё кроме России через VPN',subscription:'Провайдер'}],
  subs:[],nodes:[],network:{summary:{fake_default:false}},traffic:{},pool:{servers:['a','b','c'],selected:['a','b']}};
const system={model:'hAP ax³',architecture:'arm64',firmware:'7.25.1',core:'v1.19.35',
  image:'0.77b-upx',container_size:104857600,storage_total:2**35,storage_free:2**34};
const subscriptions=Array.from({length:5},(_,i)=>({id:String(i),name:'Тариф '+(i+1),
  enabled:i,count:10,used_bytes:2**30,total_bytes:i===2?0:2**34,expire:i===3?0:2100000000}));
const rows=n=>Object.fromEntries(Array.from({length:n},(_,i)=>['VPN '+(i+1),{download:2**24+i,upload:2**19}]));
const traffic={online:true,source:'core',sampled:1,nodes:rows(60),clients:rows(120)};

async function checkTraffic(p){
  const graph=p.locator('#traffic'),tip=p.locator('#traffic + .tooltip');
  const select=n=>p.locator('#chart-smooth [data-seconds="'+n+'"]').click();
  const seconds=()=>p.locator('#chart-smooth [aria-pressed=true]').getAttribute('data-seconds');
  const hover=async()=>{
    const box=await graph.boundingBox();
    await graph.hover({position:{x:box.width-12,y:42}});
    await tip.waitFor();return tip.textContent()
  };
  assert.equal(await seconds(),'4');
  assert.deepEqual(await p.evaluate(()=>{
    const last=(rows,cadence=1)=>trafficAverage(rows,4,cadence).at(-1);
    return [last([[0,40],[1,80],[2,40],[3,80]]),last([[0,20],[2,60]],2),
      last([[0,10],[1,20],[2.5,60],[4,100]]),last([[0,10,5],[1,null,10],[2,20,15]]),
      last([[0,90],[60,2],[61,4]]),last([[0,90],[15,5],[30,7]])]
  }),[[3,60],[2,40],[4,65],[2,20,10],[61,3],[30,7]]);
  assert.deepEqual(await p.evaluate(()=>{
    const canvas={};
    const scale=(now,x,key='A')=>trafficScale(canvas,[[[now,x]]],now,key);
    return [scale(0,0),scale(1,80),scale(2,0),scale(16,0),scale(17,0),scale(18,80),scale(19,0,'B')]
  }),[1,80,80,80,1,80,1]);
  await p.setViewportSize({width:1280,height:900});
  await p.locator('#period').selectOption('5');
  await p.evaluate(()=>{
    const now=Math.floor(Date.now()/1000);
    dash.traffic=Array.from({length:300},(_,i)=>{
      const base=i<22||i>=212&&i<245?0:i<130?20:i<212?70:40;
      return [now-300+i,[[i===157?135:base*(i%2?2:1),base*(i%2?.15:.25)]]]
    });
    dash.channels=[[now-2,{A:[20e6,0],B:[30e6,0]}],[now,{A:[60e6,0],B:[20e6,0]}]];
    window.stream.onmessage({data:JSON.stringify({now,rate:[now,[40,10],[100,20]]})});
    window.beforePlot={stream:window.stream,traffic:JSON.stringify(dash.traffic),cpu:$('resources').toDataURL()}
  });
  assert.match(await p.locator('#rx b').textContent(),/^40/);
  assert.equal(await p.locator('#legend-a').textContent(),'Приём · 40');
  assert.match(await hover(),/Замер 40 Мбит\/с · Среднее за 4 с 60 Мбит\/с/);
  for(const n of [1,2,8,4]){
    await select(n);assert.equal(await seconds(),String(n));
    assert.equal(await p.locator('#chart-peaks').isDisabled(),n===1);
    assert.equal((await hover()).includes('Среднее за'),n!==1)
  }
  assert(await p.evaluate(()=>beforePlot.stream===window.stream&&beforePlot.traffic===JSON.stringify(dash.traffic)&&
    beforePlot.cpu===$('resources').toDataURL()));
  await p.mouse.move(0,0);
  for(const width of [1280,768,360]){
    await p.setViewportSize({width,height:900});
    assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    if(process.env.UVPNC_CHART_SHOTS)await p.locator('.box:has(#traffic)').screenshot({
      path:path.join(process.env.UVPNC_CHART_SHOTS,'chart-'+width+'.png'),scale:'css'})
  }
  await p.locator('#chart-second').selectOption('B');
  await p.locator('#chart-first').selectOption('A');
  assert.match(await hover(),/Замер 60 Мбит\/с · Среднее за 4 с 40 Мбит\/с/);
  assert.match(await hover(),/Замер 20 Мбит\/с · Среднее за 4 с 25 Мбит\/с/);
  await p.locator('#language-toggle').click();
  assert.match(await hover(),/Sample 60 Mbps · Average over 4 s 40 Mbps/);
  await p.locator('#language-toggle').click();
  await select(8);
  await p.locator('#chart-peaks').uncheck();
  await p.evaluate(()=>{
    const key='uvpnc.trafficChart';
    localStorage.setItem(key,JSON.stringify({...JSON.parse(localStorage.getItem(key)),floor:false}))
  });
  await p.reload();
  await graph.waitFor();
  assert.equal(await seconds(),'8');
  assert(!await p.locator('#chart-peaks').isChecked());
  assert.equal(await p.locator('#chart-floor').count(),0);
  assert.equal(await graph.evaluate(c=>c._scale.ceiling),1);
  console.log('PASS traffic windows, live values, peaks, gaps, held scale, channel comparison, language and persistence')
}

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const p=await browser.newPage({offline:true,serviceWorkers:'block',deviceScaleFactor:2}),errors=[];
    p.setDefaultTimeout(5000);
    p.on('pageerror',err=>errors.push(err.message));
    await p.addInitScript(()=>{window.EventSource=class{constructor(){window.stream=this}close(){}}});
    await p.route('**/*',r=>{
      const url=new URL(r.request().url()),u=url.pathname;
      if(url.host!=='panel.test')return r.abort();
      if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
        return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
      if(u==='/api/native/status')return r.fulfill({json:initial});
      if(u==='/api/lab/status')return r.fulfill({json:{status:'ready',mihomo_count:1}});
      if(u==='/api/dashboard')return r.fulfill({json:{now:1,system}});
      errors.push(u);return r.abort()
    });
    const ui=name=>p.locator('#'+name);
    const send=state=>p.evaluate(state=>window.stream.onmessage({
      data:JSON.stringify({now:Math.floor(Date.now()/1000),state})}),{revision:1,...state});
    const names=p.locator('#brief-subs .subrow h3');
    const card=ui('usage-card'),table=p.locator('#usage-table tbody tr');
    async function checkLayout(width){
      const size=await p.evaluate(()=>{
        const rect=id=>document.getElementById(id).getBoundingClientRect().toJSON();
        return {overflow:document.documentElement.scrollWidth-document.documentElement.clientWidth,
          active:rect('active-card'),system:rect('system-card'),subs:rect('subscriptions-summary'),usage:rect('usage-card')}
      });
      assert(size.overflow<=1,'Horizontal overflow at '+width+'px');
      const {active,system,subs,usage}=size;
      for(const r of [active,system,subs,usage])assert(r.width>0&&r.left>=-1&&r.right<=width+1);
      if(width>=1024){
        assert(system.y>=active.bottom&&Math.abs(system.x-active.x)<1,'System below active scenario');
        assert(usage.right<=subs.x&&subs.y>=system.bottom&&Math.abs(subs.x-system.x)<1,'Subscriptions below system');
        assert(Math.abs(usage.y-subs.y)<1&&Math.abs(usage.bottom-subs.bottom)<1,'Aligned bottom cards')
      }
    }
    // 4K at 200%, with and without room taken up by browser chrome.
    initial.pending=true;
    initial.changes={sections:['main_channel']};
    await p.goto('https://panel.test/?tab=overview');
    await ui('draft-bar').waitFor();
    for(const [width,height] of [[1920,1080],[1920,850],[1422,1135],[1366,720],[390,760]]){
      await p.setViewportSize({width,height});
      const result=await p.evaluate(async()=>{
        const nav=document.getElementById('sections'),draft=document.getElementById('draft-bar');
        const end=nav.querySelector('a:last-child').getBoundingClientRect().bottom;
        const overflow=nav.scrollHeight-nav.clientHeight;
        const pad=document.createElement('div');
        pad.style.height='200vh';
        document.querySelector('main').append(pad);
        window.scrollTo(0,innerHeight);
        await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
        const sticky=draft.getBoundingClientRect(),apply=document.getElementById('draft-apply').getBoundingClientRect();
        const header=document.querySelector('header').getBoundingClientRect();
        const ok=scrollY>0&&Math.abs(sticky.top-header.bottom)<1&&apply.bottom<=sticky.bottom+1&&
          document.elementFromPoint(apply.x+4,apply.y+4)?.closest('#draft-bar')===draft;
        window.scrollTo(0,0);pad.remove();
        return {ok,overflow,end};
      });
      assert(result.ok,'draft actions visible under header '+width);
      if(width>925)assert(result.overflow<=1&&result.end<=height,'menu clipped '+JSON.stringify({width,height,...result}));
    }
    initial.pending=false;
    await p.reload();
    await ui('draft-bar').waitFor({state:'hidden'});
    await ui('system').waitFor();
    await p.waitForFunction(()=>window.stream?.onmessage!==undefined);
    const dnsRows=()=>p.locator('#active-info>div').evaluateAll(rows=>rows
      .filter(row=>/DNS|FakeIP/.test(row.firstElementChild.textContent))
      .map(row=>[row.firstElementChild.textContent,row.lastElementChild.textContent]));
    const mixed=[['DNS сценария','RealIP'],['Ответы FakeIP','По правилам']];
    assert.deepEqual(await dnsRows(),mixed);
    const project='https://github.com/golddragon1986-cyber/universal-vpn-core';
    const wiki=ui('wiki-link');
    const panelLink=p.locator('#system>div').filter({hasText:'Панель'}).locator('a');
    const imageLink=p.locator('#system>div').filter({hasText:'Образ'}).locator('a');
    for(const [a,path] of [[panelLink,'/releases/tag/v0.8b'],[imageLink,'/releases/tag/v0.77b'],[wiki,'/wiki']]){
      assert.equal(await a.getAttribute('href'),project+path);
      assert.equal(await a.getAttribute('target'),'_blank');
      assert.equal(await a.getAttribute('rel'),'noopener noreferrer');
    }
    assert.equal(await imageLink.innerText(),'0.77b-upx');
    assert.equal(await wiki.innerText(),'Вики');
    await ui('language-toggle').click();
    await p.getByRole('link',{name:'Wiki',exact:true}).waitFor();
    assert.deepEqual(await dnsRows(),[['Scenario DNS','RealIP'],['FakeIP answers','By rule']]);
    for(const width of [1388,621,420,360,320]){
      await p.setViewportSize({width,height:900});
      const [queue,help,lang]=await Promise.all([ui('queue-count'),wiki,ui('language-toggle')].map(a=>a.boundingBox()));
      assert(queue.x+queue.width<=help.x&&help.x+help.width<=lang.x&&lang.x+lang.width<=width);
      assert.equal(help.y,lang.y);
    }
    await ui('language-toggle').click();
    await p.getByRole('link',{name:'Вики',exact:true}).waitFor();
    await send({traffic});
    for(const width of [1366,1024,640,360]){
      await p.setViewportSize({width,height:900});
      for(const n of [0,1,2,3,5]){
        const subs=subscriptions.slice(0,n);
        await send({subs});
        assert.equal(await ui('subs-pages').isVisible(),n>2);
        if(!n)await p.locator('#brief-subs .empty').waitFor();
        for(let i=0;i<Math.max(n,1);i+=2){
          if(i)await ui('subs-next').click();
          assert.deepEqual(await names.allTextContents(),subs.slice(i,i+2).map(s=>s.name));
          if(n>2){
            assert.equal(await ui('subs-prev').isDisabled(),!i);
            assert.equal(await ui('subs-next').isDisabled(),i+2>=n);
            assert.equal(await ui('subs-range').textContent(),(i+1)+'–'+Math.min(i+2,n)+' из '+n)
          }
          await checkLayout(width)
        }
        if(n>2){
          await ui('subs-prev').click();
          if(n===5)await ui('subs-prev').click();
          assert.deepEqual(await names.allTextContents(),subs.slice(0,2).map(s=>s.name))
        }
      }
      assert.equal(await table.count(),60);
      if(width===360){
        const viewport=await ui('usage-table').boundingBox();
        const second=await table.nth(1).boundingBox();
        assert(second.y+second.height<=viewport.y+viewport.height+1,
          'Two short traffic records should fit on a phone without scrolling');
      }
      const before=await card.boundingBox();
      await ui('usage-kind').selectOption('clients');
      assert.equal(await table.count(),120);
      const after=await card.boundingBox();
      assert(Math.abs(after.height-before.height)<=1,'Long accounting tables must fit a bounded card');
      const last=table.last();
      await last.scrollIntoViewIfNeeded();
      assert(await last.evaluate(e=>{
        const row=e.getBoundingClientRect(),card=e.closest('#usage-card').getBoundingClientRect();
        return row.top>=card.top-1&&row.bottom<=card.bottom+1
      }),'Last row is accessible inside the card');
      await ui('usage-kind').selectOption('nodes');
      await ui('subs-next').click();await ui('subs-next').click();
      await send({subs:subscriptions.slice(0,1)});
      assert.deepEqual(await names.allTextContents(),['Тариф 1']);
      assert(await ui('subs-pages').isHidden())
    }
    await checkTraffic(p);
    initial.scenarios=[{id,name:'Всё через VPN',kind:'all',builtin:true}];
    initial.pool={};
    async function checkDns(settings,mode,defaultFake,expected,extra={}){
      Object.assign(initial,{settings:{mode:settings},dns:{mode},network:{summary:{fake_default:defaultFake}},
        pending:false,applied_dns:null,...extra});
      await p.reload();
      await p.locator('#active-info dd').first().waitFor();
      assert.deepEqual(await dnsRows(),expected)
    }
    await checkDns('redir-host','fake-ip',false,mixed);
    await checkDns('redir-host','redir-host',false,[mixed[0]]);
    await checkDns('fake-ip','fake-ip',true,[['DNS сценария','FakeIP']]);
    await checkDns('fake-ip','fake-ip',false,[['DNS сценария','FakeIP'],mixed[1]]);
    await checkDns('redir-host','fake-ip',true,[mixed[0],['Ответы FakeIP','По умолчанию']]);
    await checkDns('fake-ip','fake-ip',true,mixed,{pending:true,
      applied_dns:{scenario:'redir-host',effective:'fake-ip',fake_default:false}});
    assert.deepEqual(errors,[]);
    console.log('PASS overview, 0/1/2/3/5 subscriptions, two per page, live shrink, scrolling, 1366/1024/640/360px')
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
