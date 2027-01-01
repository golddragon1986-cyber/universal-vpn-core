// Offline diagnostics test. No browser request leaves the synthetic panel.
'use strict';
const assert = require('node:assert/strict');
const path = require('node:path');
const {chromium} = require('playwright');
const src = path.join(__dirname, 'rust', 'src');
// Expose the private parser only inside this offline fixture. The public
// speed test remains a single fixed destination with no header API.
{
  const js=require('node:fs').readFileSync(path.join(src,'speed_client.js'),'utf8');
  const scope={window:{},TextDecoder,TextEncoder};
  require('node:vm').runInNewContext(js.replace('window.clientSpeedTest=one;', 'window.parse=parseHeader;'),scope);
  const parse=scope.window.parse;
  const paths={trace:'/cdn-cgi/trace',ping:'/__down?bytes=0',down:'/__down?bytes=65536',up:'/__up?bytes=1024'};
  for(const [phase,url] of Object.entries(paths)){
    for(const [header,seconds] of [
      ['Retry-After: 37',37],['Retry-After: invalid',120],['',120],
      ['Date: Wed, 30 Dec 2026 10:00:00 GMT\r\nRetry-After: Wed, 30 Dec 2026 10:03:00 GMT',180]
    ]){
      const response='HTTP/1.1 429 Too Many Requests\r\n'+header+'\r\n\r\n';
      assert.throws(()=>parse(response+'private response',url),e=>e.message==='Cloudflare · HTTP 429 · '+phase+' · '+seconds);
    }
    for(const challenge of [false,true]){
      const head='HTTP/1.1 403 Forbidden\r\n'+(challenge?'Cf-Mitigated: challenge\r\n':'')+'Content-Type: text/html\r\n\r\n';
      assert.equal(parse(head.slice(0,-1),url),undefined);
      assert.throws(()=>parse(head+'private response',url),e=>
        e.message==='Cloudflare · HTTP 403 · '+phase+(challenge?' · challenge':''));
    }
  }
  assert.equal(parse('HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n',paths.ping).length,0);
  assert.throws(()=>parse('HTTP/1.1 503 Service Unavailable\r\n\r\n',paths.ping),/HTTP 503/);
}
const active = '0000000000000000';
const channels = ['WARP · AmneziaWG','WARP · WireSock','WARP · Clash','WARP · AmneziaWG (2)','WARP · AmneziaWG (3)']
  .map((label,i)=>({name:'profile-'+i,channel:'CHANNEL-profile-'+i,label,enabled:true,profile:true}));
const state = {active,channel:'BAL-warp',preferred:'BAL-warp',revision:4,pending:true,
  health_nodes:channels, nodes:[...channels.slice(1),{name:'draft',channel:'CHANNEL-draft',enabled:true}],
  scenarios:[{id:active,name:'Demo'}],targets:[{value:'BAL-warp',label:'Warp'}],
  network:{},settings:{},traffic:{},subs:[],vpn:{},automation:{}};

(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try {
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1180,height:950}});
    page.setDefaultTimeout(5500);
    const errors=[],calls=[];
    page.on('pageerror',err=>errors.push(err.message));
    await page.addInitScript(()=>{
      window.EventSource=class{constructor(url){window.stream=this;this.url=url}close(){}};
      sessionStorage.setItem('uvpn-lab-wizard-step','6');
    });
    const saved=[];
    let report={ok:true,running:false,status:'idle',routes:[]};
    await page.route('**/*',async r=>{
      const {host,pathname:k}=new URL(r.request().url());
      if(host!=='panel.test')return r.abort();
      if(k==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(k))
        return r.fulfill({path:path.join(src,k==='/'?'native.html':path.basename(k))});
      const reply=json=>r.fulfill({json});
      if(k==='/api/native/status')return reply(state);
      if(k==='/api/dashboard')return reply({system:{},now:1});
      if(k==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(k==='/api/native/run'){
        const {module,action,args}=r.request().postDataJSON();
        if(module==='diagnostics'&&args.stage==='last')return reply({report:null});
        if(module==='speed'){
          if(action==='history')return reply({ok:true,history:saved,version:saved.length});
          if(action==='record'){
            saved.unshift({...args,streams:args.limits.streams,id:'c-'+args.id,source:'client',at:Date.now(),status:args.canceled?'canceled':'done',bytes:4096});
            return reply({ok:true,version:saved.length})
          }
          if(action==='start'){
            assert.deepEqual(args.limits,{seconds:20,mib:160});
            assert.equal(args.server,args.route==='channels'?'wtnet':'cloudflare');
            calls.push(args.route);
            const nodes=channels.filter(n=>args.route==='channels'||args.route===n.channel);
            const colos=args.server==='cloudflare'?['HEL']:null;
            const routes=nodes.map(n=>({route:n.channel,label:n.label,
              results:[1,4].map(streams=>({streams,passes:[{mbps:21.5,colos},{mbps:23,colos:colos&&streams===4?['AMS','HEL']:colos}]}))}));
            report={ok:true,server:args.server,run_id:42,running:true,status:'running',routes,done:1,total:4*routes.length,
              current:{route:routes[0].route,streams:1,pass:2}};
          }
          if(action==='stop'){
            calls.push(args.run_id);
            report={...report,running:false,status:'canceled',current:null};
          }
          return reply(report);
        }
      }
      errors.push(k);return r.abort();
    });
    await page.goto('https://panel.test/?tab=quick-setup');
    await page.locator('#wizard [aria-current=step]').waitFor();
    assert.equal(await page.locator('#quick-setup').getByText('Скорость соединения').count(),0);
    await page.locator('nav [data-page=diagnostics]').click();
    await page.locator('#diag-health[aria-pressed=true]').waitFor();
    const box=page.locator('#speed-native'),select=box.locator('.flex select'),button=box.locator('.flex button');
    assert(await box.isHidden());
    const modes=page.locator('#diag-speed-modes');
    assert(await modes.isHidden());
    await page.locator('#diag-speed').click();
    await page.locator('#sp-launch').waitFor();
    assert(await modes.isVisible());
    assert(await page.locator('#diag-check').isHidden());
    assert.equal(await page.locator('#diagnostics').getByText('Скорость соединения',{exact:true}).count(),0);
    const client=page.locator('#speed-browser');
    const start=client.locator('#sp-launch');
    assert.equal(await page.locator('#sp-channel').inputValue(),'selected');
    const seconds=client.locator('#sp-client-seconds'),mib=client.locator('#sp-client-mib');
    assert.deepEqual(await seconds.locator('option').evaluateAll(nodes=>nodes.map(o=>+o.value)),[0,5,10,20]);
    assert.deepEqual(await mib.locator('option').evaluateAll(nodes=>nodes.map(o=>+o.value)),[0,5,10,20,40,80,160]);
    assert.match(await client.innerText(),/24 МиБ.*16 МиБ/);
    const streams=client.locator('#sp-client-streams');
    assert.equal(await streams.inputValue(),'4');
    assert.deepEqual(await streams.locator('option').allTextContents(),['1','4','8','16','Авто']);
    const family=client.locator('#sp-client-family');
    assert.equal(await family.inputValue(),'0');
    assert.deepEqual(await family.locator('option').allTextContents(),['Авто','IPv4','IPv6']);
    await family.selectOption('4');
    await streams.selectOption('16');
    await streams.selectOption('0');
    assert.match(await client.innerText(),/Число потоков зависит/);
    await streams.selectOption('1');
    await seconds.selectOption('0'); await mib.selectOption('0');
    assert(await start.isDisabled());
    await seconds.selectOption('5');assert(await start.isEnabled());
    await mib.selectOption('80');assert.match(await client.innerText(),/48 МиБ.*32 МиБ/);
    await seconds.selectOption('10');await mib.selectOption('40');
    for(const width of [1422,1325,1180,960,840,735,640,540,390,320]){
      await page.setViewportSize({width,height:950});
      assert(await page.locator('#diag-trace').evaluate(e=>{
        const range=document.createRange();range.selectNodeContents(e);
        return range.getClientRects().length===1
      }),'trace label on one line '+width);
      assert(await page.locator('.dg-toolbar').evaluate(e=>{
        const [tabs,mode]=[...e.children].map(c=>c.getBoundingClientRect());
        const fits=e.scrollWidth<=e.clientWidth+1&&mode.right<=e.getBoundingClientRect().right+1;
        return fits&&(e.clientWidth>640?Math.abs(tabs.y-mode.y)<1&&tabs.right<mode.left&&Math.abs(mode.right-e.getBoundingClientRect().right)<1:
          mode.top>=tabs.bottom&&Math.abs(tabs.width-mode.width)<1)
      }),'diagnostics controls aligned '+width);
      assert(await client.evaluate(e=>{
        const top=e.querySelector('.sp-limit-help').getBoundingClientRect().top;
        return [...e.querySelectorAll('.sp-limits select')].every(c=>c.getBoundingClientRect().bottom<=top)
      }),'limits help below controls '+width);
      assert(await client.evaluate(e=>e.scrollWidth<=e.clientWidth+1),'client width '+width);
      assert(await client.evaluate(e=>{
        const dial=e.querySelector('.sp-gauge').getBoundingClientRect();
        const [route,server]=[...e.querySelectorAll('.sp-side')].map(el=>el.getBoundingClientRect());
        return route.top>=dial.bottom-1&&server.top>=dial.bottom-1&&
          (e.clientWidth>460?Math.abs(route.top-server.top)<1:server.top>=route.bottom);
      }),'route and server below the gauge '+width);
      if(process.env.SPEED_SCREENSHOTS)await page.locator('#diagnostics').screenshot({path:path.join(process.env.SPEED_SCREENSHOTS,'client-'+width+'.png')});
    }
    await page.setViewportSize({width:1180,height:950});
    await page.evaluate(()=>{
      window.testRoutes=[];
      window.clientSpeedTest=async(route,view,signal,emit)=>{
        window.testRoutes.push(route);
        emit({phase:'ping',ip:route.endsWith('-1')?'2001:db8::3':'192.0.2.3',colo:'HEL',hops:[route,'LAB-SPEED-CHANNEL']});
        emit({phase:'down',rate:34.5,ping:40,jitter:5});
        if(route==='DIRECT'){
          const animate=()=>{if(!signal.aborted){emit({rate:performance.now()%200});requestAnimationFrame(animate)}};
          animate();
          await new Promise((ok,no)=>signal.addEventListener('abort',()=>no(Error('stop'))))
        }
        if(route==='CHANNEL-profile-1')throw Error('Cloudflare · HTTP 403');
        if(route==='CHANNEL-profile-2')throw Error('Cloudflare · HTTP 503');
        if(route==='CHANNEL-profile-3')throw Error('Cloudflare · HTTP 403 · ping');
        if(route==='CHANNEL-profile-4')throw Error('Cloudflare · HTTP 403 · up · challenge');
        emit({phase:'done',down:108.4,up:35.8})
      }
    });
    await page.locator('#sp-channel').selectOption('DIRECT');
    await start.click();
    await client.getByText('Остановить',{exact:true}).waitFor();
    assert(await streams.isDisabled());assert(await family.isDisabled());
    await start.click({delay:130});
    await page.locator('#sp-phase').getByText('Тест остановлен').waitFor();
    await family.selectOption('0');
    await streams.selectOption('4');
    await page.locator('#sp-channel').selectOption('channels');
    await start.click();
    const newest=page.locator('#sp-records details').first();
    await newest.locator('tbody tr').nth(4).waitFor();
    assert.equal(saved.length,2);
    assert.equal(saved[0].routes.length,5);
    assert.equal(saved[0].routes[0].ip,'192.0.2.3');
    assert(saved[0].routes[0].hops.includes('LAB-SPEED-CHANNEL'));
    async function checkServer(table){
      assert.equal(await table.locator('th').nth(1).innerText(),'Сервер измерения');
      assert.deepEqual(await table.locator('tbody td:nth-child(2)').allTextContents(),channels.map(()=>'HEL · Helsinki'));
      assert.doesNotMatch(await table.locator('tbody').textContent(),/192\.0\.2\.3|2001:db8::3|LAB-SPEED-CHANNEL|CHANNEL-profile-/)
    }
    await checkServer(newest);
    assert.deepEqual(saved[0].limits,{seconds:10,mib:40,streams:4,family:0});
    assert.equal(saved[1].streams,1);assert.equal(saved[1].limits.family,4);
    assert.match(await newest.locator('.sp-meta').innerText(),/Потоки\s*·\s*4/);
    assert.deepEqual(await newest.locator('.sp-failed').allTextContents(),[
      'Cloudflare отклонил запрос (HTTP 403). Повторите замер позже.',
      'Cloudflare · HTTP 503',
      'Пинг · Cloudflare отклонил запрос (HTTP 403). Повторите замер позже.',
      'Отдача · Cloudflare запросил проверку браузера (HTTP 403). Замер остановлен.'
    ]);
    await newest.locator('tbody button').nth(3).click();
    assert.match(await page.locator('#sp-error').innerText(),/Пинг .*HTTP 403/);
    assert.match(await newest.locator('time').innerText(),/\d{2}\.\d{2}\.\d{4}.*\d{2}:\d{2}:\d{2}/);
    assert.deepEqual(await page.evaluate(()=>window.testRoutes),['DIRECT',...channels.map(n=>n.channel)]);
    assert.match(await client.innerText(),/HEL · Helsinki/);
    await newest.locator('tbody button').first().click();
    assert.equal(await page.locator('#sp-channel').inputValue(),channels[0].channel);
    if(process.env.SPEED_SCREENSHOTS)await page.locator('#diagnostics').screenshot({path:path.join(process.env.SPEED_SCREENSHOTS,'results.png')});
    assert.deepEqual(await page.locator('#sp-channel option[value^="CHANNEL-"]').allTextContents(),channels.map(n=>n.label));
    await page.locator('#sp-router').click();
    await select.waitFor();
    assert(page.url().endsWith('?tab=diagnostics&view=speed'));
    assert(await page.locator('#diag-result').isHidden());
    assert.match(await page.evaluate(()=>window.stream.url),/diagnostics&speed=1/);
    await page.reload();
    await page.locator('#sp-records details').nth(1).waitFor();
    assert.equal(await page.locator('#sp-records details[open]').count(),0);
    await newest.locator('summary').click();
    await newest.locator('tbody tr').nth(4).waitFor();
    await checkServer(newest);
    await page.locator('#sp-router').click();
    await select.waitFor();
    assert(await box.getByText(/Измерение использует действующую конфигурацию/).isVisible());
    assert.equal(await select.inputValue(),'basic');
    const server=box.locator('#sp-router-server');
    assert.equal(await server.inputValue(),'cloudflare');
    assert.match(await box.innerText(),/Cloudflare выбирает ближайший/);
    assert.doesNotMatch(await box.innerText(),/speedtest\.wtnet/);
    await server.selectOption('wtnet');
    assert.match(await box.innerText(),/speedtest\.wtnet/);
    await server.selectOption('cloudflare');
    assert.deepEqual(await select.locator('optgroup option').allTextContents(),channels.map(n=>n.label));
    await select.selectOption('all');
    assert.match(await box.innerText(),/1280 МиБ/);
    await select.selectOption(channels[0].channel);
    assert.match(await box.innerText(),/160 МиБ/);
    await button.click();
    await box.getByText('Остановить измерение',{exact:true}).waitFor();
    assert(await select.isDisabled());
    assert(await server.isDisabled());
    assert.equal(await server.inputValue(),'cloudflare');
    assert.match(await box.locator('tbody').innerText(),/HEL · Helsinki/);
    assert.match(await box.locator('tbody').innerText(),/AMS · Amsterdam, HEL · Helsinki/);
    assert.equal(await box.locator('tbody tr').count(),1);
    await page.locator('#diag-trace').click();
    assert(await box.isHidden());
    assert.doesNotMatch(await page.evaluate(()=>stream.url),/speed=1/);
    await page.locator('#diag-speed').click();
    await page.evaluate(speed=>stream.onmessage({data:JSON.stringify({speed,now:Date.now()/1000})}),
      {...report,done:2});
    await box.getByText(/2 из 4/).waitFor();
    assert.equal(await select.inputValue(),channels[0].channel);
    await button.click();
    await box.getByText(/Завершённые проходы сохранены/).waitFor();
    assert(await server.isEnabled());
    saved.unshift({...report,source:'router',at:Date.now(),id:'r-cf'},
      {...report,source:'router',server:undefined,at:Date.now(),id:'r-old',routes:[{route:'DIRECT',results:[]}]});
    await page.evaluate(version=>window.speedHistory.watch({history_version:version,history_id:'r-cf'}),saved.length);
    const cf=page.locator('#sp-records [data-run=r-cf]');
    await cf.locator('tbody').waitFor();
    assert.match(await cf.locator('.sp-meta').innerText(),/Сервер измерения · Cloudflare/);
    assert.match(await cf.locator('tbody').innerText(),/HEL · Helsinki/);
    assert.match(await page.locator('#sp-records [data-run=r-old] summary').innerText(),/WTnet/);
    await server.selectOption('wtnet');
    await select.selectOption('channels');
    assert.match(await box.innerText(),/800 МиБ/);
    await button.click();
    await box.locator('tbody tr').nth(4).waitFor();
    assert.equal(await box.locator('tbody strong').count(),20);
    assert.doesNotMatch(await box.locator('tbody').innerText(),/Helsinki/);
    assert.deepEqual(await box.locator('tbody td:first-child').allTextContents(),channels.map(n=>n.label));
    await button.click();
    await box.getByText(/Завершённые проходы сохранены/).waitFor();
    assert.deepEqual(calls,['CHANNEL-profile-0',42,'channels',42]);
    for(const width of [1422,1325,1180,960,840,735,640,540,390,320]){
      await page.setViewportSize({width,height:900});
      assert(await box.evaluate(e=>e.scrollWidth<=e.clientWidth+1),'width '+width);
      assert(await page.locator('#diagnostics').evaluate(e=>e.scrollWidth<=e.clientWidth+1),'diagnostics '+width);
      if(process.env.SPEED_SCREENSHOTS)await box.screenshot({path:path.join(process.env.SPEED_SCREENSHOTS,width+'.png')});
    }
    // A provider rate limit ends a batch even if more routes are enabled.
    await page.locator('#sp-browser').click();
    await page.locator('#sp-channel').selectOption('channels');
    await page.evaluate(()=>{
      window.testRoutes=[];
      window.clientSpeedTest=async route=>{window.testRoutes.push(route);throw Error('Cloudflare · HTTP 429 · down · 90')}
    });
    await start.click();
    await page.locator('#sp-error').getByText(/HTTP 429/).waitFor();
    assert.deepEqual(await page.evaluate(()=>window.testRoutes),[channels[0].channel]);
    assert.match(await start.innerText(),/Пауза/);
    assert(await start.isDisabled());
    await page.locator('#sp-router').click();
    await page.evaluate(()=>window.panelI18n.setLanguage('en'));
    await modes.getByRole('button',{name:'From router',exact:true}).waitFor();
    assert(await modes.getByRole('button',{name:'From client',exact:true}).isVisible());
    assert.equal(await page.locator('#diagnostics').getByText('Connection speed',{exact:true}).count(),0);
    assert.equal(await select.inputValue(),'channels');
    assert.equal(await server.inputValue(),'wtnet');
    assert.equal(await server.locator('option[value=cloudflare]').innerText(),'Cloudflare · nearest');
    assert.equal(await select.locator('option[value=channels]').innerText(),'All enabled channels');
    await page.evaluate(v=>window.renderSpeed({...v,health_nodes:[],channel:'DIRECT'}),state);
    assert.equal(await select.inputValue(),'basic');
    assert.equal(await select.locator('optgroup option').count(),0);
    assert.equal(await select.locator('option[value=channels]').count(),0);
    assert.deepEqual(await box.locator('tbody td:first-child').allTextContents(),channels.map(n=>n.label));
    await page.locator('#diag-trace').click();
    assert(await box.isHidden());
    assert(await page.locator('#diag-result').isVisible());
    assert(await modes.isHidden());
    assert.equal(new URL(page.url()).search,'?tab=diagnostics&view=trace');
    await page.locator('#diag-speed').click();
    await page.reload();
    await start.waitFor();
    await page.locator('#sp-error').getByText(/HTTP 429/).waitFor();
    assert.match(await start.innerText(),/Пауза|Paused/);
    assert(await start.isDisabled());
    await page.evaluate(()=>{
      const now=Date.now();
      Date.now=()=>now+95000
    });
    await page.waitForFunction(()=>!document.getElementById('sp-launch').disabled);
    assert.equal(saved.filter(r=>r.source==='client').length,3,'no timed restart after cooldown');
    await page.locator('#sp-router').click();
    assert.equal(await server.inputValue(),'wtnet','remember the chosen server after reload');
    assert.deepEqual(errors,[]);
    console.log('PASS individual and batch speed tests, applied channels, cancel, RU/EN and 320–1422 px');
  }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
