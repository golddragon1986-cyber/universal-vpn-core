// An isolated browser. No request is forwarded to a live router.
'use strict';
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const path=require('node:path');
const src=path.join(__dirname,'rust','src'),MB=1024**2;
const now=Math.floor(Date.now()/1000);
const sys={panel:'0.8b',architecture:'arm64',core:'v1.19.35',resource_source:'RouterOS',resource_online:true,cores:4};
const state={active:'base',revision:7,version:sys.panel,router_configured:true,container_start:20,uptime:3240,scenarios:[{id:'base',name:'test'}],settings:{mode:'redir-host'},network:{},channel:'DIRECT',channels:['DIRECT'],nodes:[],subs:[]};
const mem={total:44*MB,max:'max',high:'max',limit:'max',peak:58*MB,sampled_peak:true,anon:30*MB,file:6*MB,shmem:0,events:{oom_kill:0}};
const lab={memory:mem,status:'ready',mihomo_count:1,pss_bytes:64*MB};
const net={download:4120*MB,upload:639*MB,tcp_download:230*MB,tcp_upload:45*MB,udp_download:71298,udp_upload:2903};
const dash={now,sampled_at:now,system:sys,core_online:true,resources:[[now,19,521*MB,1024*MB,44*MB,null,64*MB]],traffic:[],channels:[],connections:[22,16,5],network:net};
const bytes=n=>n===0?'max':n*MB;
(async()=>{
 const browser=await chromium.launch({headless:true,...(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:{})});
 try{
  const page=await browser.newPage({viewport:{width:1241,height:1135},serviceWorkers:'block'});
  const errors=[];
  page.on('pageerror',err=>{errors.push(err.message);console.error(err.stack)});
  page.setDefaultTimeout(7500);
  const el=id=>page.locator('#'+id);
  await page.addInitScript(()=>{window.EventSource=class{constructor(url){this.url=url;window.feed=this}close(){}}});
  let values={high:0,max:0},writes=0,stale=false,restarts=0,checks=0,resume;
  const verification=new Promise(resolve=>resume=resolve);
  await page.route('**/*',async r=>{
    const url=new URL(r.request().url()),p=url.pathname;
    if(url.host!=='core.test')return r.abort();
    if(p==='/')return r.fulfill({path:path.join(src,'native.html'),contentType:'text/html; charset=utf-8'});
    if(/^\/assets\/[\w-]+\.(js|css)$/.test(p))return r.fulfill({path:path.join(src,path.basename(p)),contentType:p.endsWith('.js')?'application/javascript; charset=utf-8':'text/css'});
    if(p==='/api/native/upgrade-check'){
      checks++;
      if(checks===2)await verification;
      return r.fulfill({json:{ready:true,trial:false,container_start:checks>1?21:20}});
    }
    if(p==='/api/native/run'){
      const req=r.request().postDataJSON();
      if(req.module==='system'&&req.action==='container-restart'){
        restarts++;
        assert.deepEqual(req.args,{confirm:true,before:20});
        return r.abort('connectionreset')
      }
      if(req.module==='system'&&req.action==='memory-read')return r.fulfill({json:{ok:true,...values,current:44}});
      if(req.module==='system'&&req.action==='memory-apply'){
        writes++;
        if(stale)return r.fulfill({status:400,json:{ok:false,message:'Лимиты уже изменились. Откройте настройки заново'}});
        const {high,max,before,confirm}=req.args;
        assert.deepEqual(before,values);assert.equal(confirm,true);
        values={high,max};mem.high=bytes(high);mem.limit=bytes(max);
        // RouterOS can close the connection before responding.
        if(writes===1)return r.abort('connectionreset');
        return r.fulfill({json:{ok:true,submitted:true}});
      }
    }
    const api={'/api/native/status':state,'/api/lab/status':lab,'/api/dashboard':dash};
    return r.fulfill({json:api[p]||{}});
  });
  const image=async name=>{if(process.env.UI_CAPTURE)await page.screenshot({path:path.join(process.env.UI_CAPTURE,name+'.png')})};
  await page.goto('http://core.test/?tab=core');
  await el('memory-edit').waitFor();
  assert.equal(await page.locator('#core-container #network').count(),1);
  assert.equal(await page.locator('#core > .box #network').count(),0);
  assert.deepEqual(await page.locator('#core-links dd').allTextContents(),['22','16','5']);
  await image('core');
  const push=frame=>page.evaluate(f=>window.feed.onmessage({data:JSON.stringify(f)}),{now:now+5,...frame});
  await push({stats:{connections:[0,0,0],network:net}});
  assert.deepEqual(await page.locator('#core-links dd').allTextContents(),['0','0','0']);
  await push({rate:[now+6,[1,2],[8*MB,16*MB],{tcp_download:6*MB,tcp_upload:9*MB,udp_download:2*MB,udp_upload:7*MB}]});
  assert.equal(await el('core-download').innerText(),'8 МиБ');
  assert.equal(await el('core-upload').innerText(),'16 МиБ');
  assert.equal(await el('core-tcp-download').innerText(),'6 МиБ');
  assert.equal(await el('core-tcp-upload').innerText(),'9 МиБ');
  assert.equal(await el('core-udp-download').innerText(),'2 МиБ');
  assert.equal(await el('core-udp-upload').innerText(),'7 МиБ');
  await push({rate:[now+7,[0,0],[0,0]]});
  assert.equal(await el('core-udp-download').innerText(),'—');
  const open=async()=>{await el('memory-edit').click();await el('memory-fields').waitFor()};
  const fill=async(h,m)=>{await el('memory-high').fill(String(h));await el('memory-max').fill(String(m))};
  await open();assert.ok(await el('memory-save').isDisabled());
  await fill(256,128);assert.ok(await el('memory-save').isDisabled());
  await fill(0,12);assert.ok(await el('memory-save').isDisabled());
  await fill(128.5,256);assert.ok(await el('memory-save').isDisabled());
  await fill(128,256);await push({lab});
  assert.equal(await el('memory-high').inputValue(),'128');
  await image('limits');
  await el('memory-close').click();assert.equal(writes,0);
  await open();await fill(128,256);
  await el('memory-save').click();await el('memory-editor').waitFor({state:'hidden'});
  assert.equal(writes,1);
  assert.match(await el('capacity').innerText(),/256 МиБ/);
  await open();await fill(0,0);await el('memory-save').click();
  await el('memory-editor').waitFor({state:'hidden'});
  assert.equal(writes,2);
  assert.deepEqual(values,{high:0,max:0});
  stale=true;
  await open();await fill(0,256);await el('memory-save').click();
  await el('memory-retry').waitFor();assert.equal(writes,3);
  assert.match(await el('memory-status').innerText(),/изменились/);
  await el('memory-retry').click();await el('memory-fields').waitFor();
  assert.equal(await el('memory-max').inputValue(),'0');
  await el('memory-close').click();
  await page.setViewportSize({width:390,height:844});
  await image('core-mobile');await open();await image('limits-mobile');
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth&&document.querySelector('#memory-editor').scrollWidth<=innerWidth));
  await el('memory-close').click();
  const restart=el('container-restart');
  page.once('dialog',dlg=>dlg.dismiss());await restart.click();assert.equal(restarts,0);
  page.once('dialog',dlg=>dlg.accept());await restart.click();
  const waiting=page.getByRole('dialog',{name:'Перезапуск контейнера'});
  await waiting.getByText('Перезапускаем контейнер').waitFor();
  assert.match(await waiting.getByRole('timer').innerText(),/Проверка через 10 с/);
  assert(!((await waiting.locator('p').innerText()).includes('5 минут')));
  await image('restart');
  const check=waiting.getByRole('button',{name:'Проверить сейчас'});
  await check.click();await waiting.getByText('Проверка через 10 с').waitFor();
  assert.equal(checks,1);
  assert.equal(restarts,1);
  await page.reload();
  await restart.waitFor();assert(await restart.isDisabled());
  assert.equal(await waiting.count(),0);
  resume();
  await el('toast').getByText(/Контейнер перезапущен/).waitFor();
  assert(await restart.isEnabled());
  assert.equal(await waiting.count(),0);
  assert.equal(checks,2);
  assert.equal(restarts,1);
  assert.equal(await page.evaluate(()=>sessionStorage.getItem('uvpnc.container.restart')),null);
  await page.evaluate(()=>localStorage.setItem('uvpnc.language','en'));
  await page.reload();await open();
  assert.equal(await el('memory-title').innerText(),'Container memory limits');
  assert.doesNotMatch(await el('memory-fields').innerText(),/[а-яё]/i);
  assert.deepEqual(errors,[]);
  console.log('Core UI OK — counters, rate, editing, stream, validation, cancel, interrupted response, unlimited, stale change, mobile, English');
 }finally{await browser.close()}
})().catch(err=>{console.error(err.stack);process.exitCode=1});
