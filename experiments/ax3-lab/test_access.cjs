// Real HTTP and cookies against the Rust test binary, on loopback only.
// UVPNC_TEST_BINARY must point to the binary built by cargo test --no-run.
'use strict';
const fs=require('node:fs'),path=require('node:path'),os=require('node:os');
const {spawn}=require('node:child_process');
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const {randomUUID}=require('node:crypto');
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function run(fresh){
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'uvpnc-auth-ui-'));
  const child=spawn(process.env.UVPNC_TEST_BINARY,['--ignored','--exact','panel::access_tests::browser_listener'],
    {windowsHide:true,env:{...process.env,UVPNC_ACCESS_TEST:dir,UVPNC_ACCESS_FRESH:fresh?'1':'0'},stdio:'inherit'});
  let browser;
  try{
    for(let i=0;i<100&&!fs.existsSync(path.join(dir,'port'));i++)await sleep(100);
    const origin='http://127.0.0.1:'+fs.readFileSync(path.join(dir,'port'),'utf8');
    const errors=[];
    browser=await chromium.launch({executablePath:process.env.CHROME_BIN,headless:true,args:['--disable-background-networking','--no-proxy-server']});
    async function open(width){
      const p=await browser.newPage({serviceWorkers:'block',viewport:{width,height:900}});
      p.setDefaultTimeout(15000);
      p.on('pageerror',e=>{errors.push(e.message);console.error('Panel error',e.message.slice(0,130))});
      await p.route('**/*',r=>new URL(r.request().url()).origin===origin?r.continue():r.abort());
      await p.goto(origin);
      return p
    }
    async function capture(p,name){
      assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'overflow '+name);
      if(process.env.UVPNC_ACCESS_SCREENSHOTS)await p.screenshot({path:path.join(process.env.UVPNC_ACCESS_SCREENSHOTS,name+'.png')})
    }
    async function fill(p,name,pw,repeat=true){
      await p.locator('input[name=name]').fill(name);
      await p.locator('input[name=password]').fill(pw);
      if(repeat)await p.locator('input[name=repeat]').fill(pw);
      await p.locator('.access-form button[type=submit]').click()
    }
    async function checkHeader(p,name){
      const id=name?'access-logout':'guest-login';
      const control=p.locator('header :is(#language-toggle,#access-language) + #'+id+':last-child');
      await control.waitFor();
      assert.equal(await p.locator('#access-logout,#guest-login').count(),1);
      if(name){
        assert.equal(await control.locator('#access-user').textContent(),name);
        assert.equal(await control.getAttribute('title'),name)
      }
      const fits=await control.evaluate(b=>{
        const area=b.getBoundingClientRect(),h=b.closest('header').getBoundingClientRect();
        return area.right<=innerWidth && area.bottom<=h.bottom && h.height<=64 && area.left>=b.previousElementSibling.getBoundingClientRect().right && b.scrollWidth<=b.clientWidth+1
      });
      assert(fits,'header overflow at '+p.viewportSize().width+' '+id)
    }
    const a=await open(390);
    if(!fresh){
      // Serve only the already-loaded updater from the previous release.
      // The 401, session and registration page come from the real Rust server.
      const source=process.env.UVPNC_TEST_UPDATER_SRC||path.join(__dirname,'rust','src');
      const html=fs.readFileSync(path.join(source,'native.html'),'utf8');
      const controls=html.slice(html.indexOf('<section id="release-picker"'),html.indexOf('<div id="packages"'));
      assert(controls.includes('id="image-check"'));
      const key='uvpnc.ax3.image.v1';
      const op={id:'a'.repeat(32),previous:'b'.repeat(64),target:'c'.repeat(64),from:'0.94b',to:'0.95rc',internal:true};
      const seen=[];
      const observe=r=>{
        const path=new URL(r.url()).pathname;
        if(['/api/native/image-state','/api/auth/session'].includes(path))seen.push([path,r.status()]);
      };
      await a.locator('#account-setup input[name=code]').waitFor();
      a.on('response',observe);
      await a.route(origin+'/from-previous',route=>route.fulfill({contentType:'text/html',body:
        '<!doctype html><html lang="ru"><body>'+controls+
        '<script>sessionStorage.setItem("'+key+'",JSON.stringify({...'+JSON.stringify(op)+',started:Date.now()-12000}))</script>'+
        '<script src="/previous-updater.js"></script></body></html>'}));
      await a.route(origin+'/previous-updater.js',route=>route.fulfill({path:path.join(source,'image_update.js')}));
      await a.goto(origin+'/from-previous',{waitUntil:'commit'});
      await a.waitForURL(origin+'/');
      await a.locator('#account-setup .access-command').waitFor();
      a.off('response',observe);
      assert.deepEqual(seen.slice(0,2),[['/api/native/image-state',401],['/api/auth/session',200]]);
      assert.equal(await a.evaluate(k=>JSON.parse(sessionStorage.getItem(k)).id,key),op.id);
      assert.equal(await a.evaluate(k=>sessionStorage.getItem(k+'.result'),key),null);
      // The independent sign-in test below has no live image job.
      await a.evaluate(k=>sessionStorage.removeItem(k),key);
      console.log('PASS waiting tab -> protected status -> real first-administrator page');
    }
    await a.locator((fresh?'#quick-setup':'#account-setup')+' input[name=code]').waitFor();
    assert.equal(new URL(a.url()).search,fresh?'?tab=quick-setup':'');
    await capture(a,fresh?'setup':'setup-upgrade');
    const code=fs.readFileSync(path.join(dir,'code'),'utf8').trim();
    const owner='Aa7'+randomUUID().slice(0,5),reader='Яя8'+randomUUID().slice(0,13);
    await a.locator('input[name=code]').fill(code);
    const account=fresh?'owner':'Administrator-'.padEnd(48,'w');
    let attempts=0;
    a.on('request',r=>{if(r.url()===origin+'/api/auth/setup')attempts++});
    for(const bad of ['Abcdef1','abcdefgh1','ABCDEF12','EightChars','A1234567890abcdef']){
      await fill(a,account,bad);
      assert.match(await a.locator('.access-form .access-error').textContent(),/8.*16/);
      assert.equal(await a.locator('input[name=password]').inputValue(),bad);
      assert.equal(attempts,0);
    }
    await fill(a,account,owner);
    await a.locator(fresh?'#wizard':'#overview').waitFor();
    assert.equal(new URL(a.url()).search,fresh?'?tab=quick-setup':'');
    assert.equal(fs.existsSync(path.join(dir,'.quick-setup-pending')),fresh);
    assert(!fs.existsSync(path.join(dir,'code')));
    const cookies=await a.context().cookies();
    assert(cookies.some(c=>c.name==='uvpnc_session'&&c.httpOnly&&c.sameSite==='Strict'));
    if(!fresh){
      await a.reload();
      await a.locator('#overview').waitFor();
      assert(await a.locator('#quick-setup').isHidden());
      if(process.env.UVPNC_IDLE_TEST==='1'){
        await a.setViewportSize({width:1150,height:840});
        await a.locator('#sections [data-page=security]').click();
        const minutes=a.locator('#access-idle-minutes');
        await minutes.waitFor();
        assert.equal(await minutes.inputValue(),'5');
        for(const value of ['0','1']){
          await minutes.fill(value);
          await a.locator('.access-idle button').click();
          await a.locator('.access-idle .access-success').waitFor();
          await a.reload();
          await minutes.waitFor();
          assert.equal(await minutes.inputValue(),value)
        }
        const session=async()=>await (await a.request.get(origin+'/api/auth/session')).json();
        await sleep(2200);
        const before=await session();
        assert(before.idle_ms>0&&before.idle_ms<59000);
        const pulse=a.waitForResponse(r=>r.url()===origin+'/api/auth/activity'&&r.ok());
        await a.keyboard.press('Tab');await pulse;
        const renewed=await session();
        assert(renewed.idle_ms>before.idle_ms);
        // Keep ordinary status reads running throughout one real idle minute.
        for(let i=0;i<6;i++){
          await sleep(10000);
          await a.request.get(origin+'/api/native/status')
        }
        await a.locator('#guest-login').waitFor();
        assert.equal((await session()).user,null);
        assert.equal((await a.request.get(origin+'/api/native/status')).status(),401);
        assert.deepEqual(errors,[]);
        console.log('PASS 5 minute default, 0 and 1 persisted, trusted activity, real idle expiry despite background traffic');
        return
      }
      for(const width of [1242,926,821,736,621,520,446,390,360,320]){
        await a.setViewportSize({width,height:890});
        await checkHeader(a,account);
      }
      await a.locator('#language-toggle').click();
      await checkHeader(a,account);
      await a.locator('#access-logout').getByText('Sign out',{exact:true}).waitFor();
      await a.locator('#access-logout').click();
      await checkHeader(a,'');
      assert.deepEqual(errors,[]);
      console.log('PASS Existing installation: first administrator, then home, no wizard');
      return
    }
    await a.setViewportSize({width:1320,height:910});
    await checkHeader(a,'owner');
    assert(await a.locator('#sections').isHidden());
    // Simulate dismissal in the disposable access fixture (no live controller).
    fs.unlinkSync(path.join(dir,'.quick-setup-pending'));
    await a.reload();
    await a.locator('#sections').waitFor();
    // The test listener has no real volume. An intentionally invalid
    // revision lets us exercise WASI, TLS ClientHello, CSP and the HTTP guard
    // without initiating an upstream connection even on a configured host.
    for(const streams of [1,4,8,16]){
      const rejected=await a.evaluate(async streams=>{
        try{await window.clientSpeedTest('DIRECT',{active:'invalid',revision:-1},new AbortController().signal,()=>{},{streams,family:4,mib:40,seconds:10});return 'unexpected'}
        catch(e){return e.message}
      },streams);
      assert.match(rejected,/Ошибка чтения конфигурации|Настройки изменились в другой вкладке/);
    }
    const history=async(page,action,args={})=>page.request.post(origin+'/api/native/run',
      {headers:{'X-Uvpnc-Auth':'1'},data:{module:'speed',action,args}});
    for(let i=0;i<11;i++){
      const saved=await history(a,'record',{id:i.toString(16).padStart(32,'0'),
        routes:[{phase:'done',route:'DIRECT',name:'test',colo:'FRA',ip:'192.0.2.1',down:50,up:10,downBytes:4096,upBytes:1024}],
        limits:{mib:10,seconds:0}});
      assert.equal(saved.status(),200)
    }
    const signedEdge=await a.locator('#access-logout').evaluate(b=>b.getBoundingClientRect().right);
    if(process.env.UVPNC_ACCESS_SCREENSHOTS)
      await a.locator('header .toolbar').screenshot({path:path.join(process.env.UVPNC_ACCESS_SCREENSHOTS,'toolbar-owner.png')});
    await capture(a,'owner-overview');
    await a.locator('#sections [data-page=security]').click();
    await a.locator('#security .access-primary').click();
    const modal=a.locator('dialog.access-dialog[open]');
    await modal.waitFor();
    const modalRect=await modal.boundingBox();
    await a.mouse.click(modalRect.x+10,modalRect.y+10);
    assert(await modal.isVisible(),'form padding is not a backdrop');
    const username=modal.locator('input[name=name]');
    await username.fill('temporary');
    const inputRect=await username.boundingBox();
    await a.mouse.move(inputRect.x+12,inputRect.y+12);await a.mouse.down();
    await a.mouse.move(42,122,{steps:5});await a.mouse.up();
    assert(await modal.isVisible(),'selection drag must not dismiss');
    await a.mouse.click(42,122);await modal.waitFor({state:'hidden'});
    await a.locator('#security .access-primary').click();
    assert.equal(await username.inputValue(),'');
    await capture(a,'add-user');
    await fill(a,'viewer',reader);
    await a.locator('#security').getByText('viewer',{exact:true}).waitFor();
    await capture(a,'users');
    await a.setViewportSize({width:370,height:840});
    await checkHeader(a,'owner');
    await capture(a,'users-phone');
    const b=await open(370);
    await checkHeader(b,'');
    assert.equal(await b.locator('#access-networks').count(),0);
    await b.locator('.guest-scenario').waitFor();
    const sent=[];
    b.on('request',req=>{if(req.method()!=='GET')sent.push(new URL(req.url()).pathname)});
    assert(!/192\.0\.2\.34|Действующие правила|DOMAIN-SUFFIX|private-route/.test(await b.locator('body').innerText()));
    assert.equal(await b.locator('nav, #sections, #menu-toggle, #home-routes, #usage-kind, #access-live, .guest-rule, #draft-apply').count(),0);
    for(const id of ['rx','tx','connections','traffic','resources','active','system','usage-table','subscriptions-summary','vpn-count','queue-count','wiki-link']){
      assert(await b.locator('#'+id).isVisible(),id);
    }
    assert.equal(await b.locator('#usage-table tbody tr').count(),1);
    assert.equal(await b.locator('#usage-table tbody td').first().textContent(),'127.0.0.1');
    assert.equal(await b.locator('#guest-scope').textContent(),'Общий · 127.0.0.1');
    assert.equal(await b.locator('#active button').textContent(),'Дом');
    assert.deepEqual(await b.locator('#active-info dd').allTextContents(),['RealIP','По правилам']);
    assert.equal(await b.locator('#brief-subs h3').textContent(),'Demo');
    const overview=await (await b.request.get(origin+'/api/auth/overview')).json();
    assert(!/192\.0\.2\.34|private-route|private\.test|internal-id|rule_book/.test(JSON.stringify(overview)));
    assert.equal(overview.stats.channels,undefined);
    assert.equal(overview.traffic.connections,undefined);
    assert.equal((await b.request.get(origin+'/api/auth/live?tab=logs')).status(),403);
    for(const op of ['home','stats','view']){
      const v=await (await b.request.get(origin+'/api/auth/'+op)).json();
      assert.deepEqual(Object.keys(v.traffic).sort(),['download','upload']);
      assert.equal(v.ip,'127.0.0.1');
      assert.equal(!!v.rules,op==='view');
    }
    await capture(b,'guest');
    await b.locator('.guest-scenario').click();
    const rows=b.locator('#rule-table .sr-link[data-origin=profile]');
    const detail=b.locator('dialog.sr-detail:modal');
    await rows.first().waitFor();
    assert.equal(new URL(b.url()).search,'');
    assert(await b.locator('#guest-rules:modal #sr-main').isVisible());
    assert(await b.locator('#overview').isVisible());
    assert.equal(await b.locator('#sr-client option').count(),1);
    assert.equal(await b.locator('#sr-client option').textContent(),'127.0.0.1');
    assert.equal(await b.locator('output#sr-choose').textContent(),'Дом');
    assert.equal(await b.locator('#draft-apply,#draft-save,.guest-rule').count(),0);
    assert(!/Сохранить|Применить|черновик|192\.0\.2\.34/.test(await b.locator('body').innerText()));
    assert.equal(await rows.count(),2);
    await capture(b,'guest-rules');
    await rows.first().click();
    await detail.locator('.rule-entry textarea').waitFor();
    assert.equal(await detail.locator('.rule-entry textarea').inputValue(),'example.org');
    await detail.locator('.sr-code summary').click();
    await detail.getByText('DOMAIN-SUFFIX,example.org,DIRECT',{exact:true}).waitFor();
    await detail.locator('[data-view-only]').first().selectOption('tree');
    await detail.locator('.condition-ui').first().waitFor();
    await detail.locator('.condition-value').first().click();
    await b.getByText('Для изменения правил войдите с полным доступом.').waitFor();
    await b.keyboard.press('Escape');
    assert(await detail.isVisible());
    assert.equal(await detail.locator('.condition-value').first().inputValue(),'example.org');
    await b.keyboard.press('Escape');
    assert(await b.locator('#guest-rules:modal').isVisible());
    await rows.nth(1).click();
    await detail.locator('.rule-sources summary').click();
    assert(await detail.locator('.rule-picks input').first().isChecked());
    await capture(b,'guest-rule-editor');
    await detail.locator('.guest-set-details summary').click();
    await b.getByText('domain0.example.org',{exact:true}).waitFor();
    await b.getByText('Далее',{exact:true}).click();
    await b.getByText('domain46.example.org',{exact:true}).waitFor();
    await b.locator('input[name=query]').fill('domain4.');
    await b.getByText('Найти',{exact:true}).click();
    await b.getByText('domain4.example.org',{exact:true}).waitFor();
    assert.equal(await b.locator('.guest-entries li').count(),1);
    await capture(b,'guest-set-details');
    await b.keyboard.press('Escape');
    assert.equal((await b.request.get(origin+'/api/auth/entries?set=unrelated')).status(),404);
    await b.locator('#sr-lookup').click();
    await b.getByText('Записей в наборах · 47').waitFor();
    await b.locator('#rule-search').fill('domain4.example.org');
    await b.locator('#sr-lookup').click();
    await b.getByText('Найдено в наборе',{exact:true}).waitFor();
    await b.locator('#rule-search').fill('example.org');
    assert.equal(await rows.count(),1);
    await b.locator('#sr-edit').click();
    await b.locator('#scenario-editor:modal #sr-rows .sr-link').first().waitFor();
    assert.equal(await b.locator('#scenario-editor #sr-assets tbody tr').count(),1);
    assert.equal(await b.locator('#scenario-editor #sr-assets a').count(),0);
    await capture(b,'guest-scenario-editor');
    await b.locator('#json-view').click();
    assert(await b.locator('#json-pane').isVisible());
    assert(await b.locator('#json-pane').evaluate(n=>n.readOnly));
    await b.locator('#options-view').click();
    await b.locator('#sr-rows .sr-link').first().click();
    await detail.locator('.rule-simple').waitFor();
    await b.keyboard.press('Escape');
    await b.locator('#sr-add').click();
    await b.locator('dialog input[name=password]').waitFor();
    await b.keyboard.press('Escape');
    await b.locator('#editor-cancel').click();
    assert.deepEqual(sent,[]);
    await b.locator('#guest-rules .guest-close').click();
    await b.locator('#guest-rules').waitFor({state:'hidden'});
    await b.setViewportSize({width:1242,height:1135});
    await capture(b,'guest-desktop');
    await b.locator('#period').selectOption('60');
    assert.equal(await b.locator('#chart-smooth [aria-pressed=true]').getAttribute('data-seconds'),'4');
    await b.locator('#chart-smooth [data-seconds="8"]').click();
    assert.equal(await b.locator('#chart-smooth [aria-pressed=true]').getAttribute('data-seconds'),'8');
    await b.locator('#chart-smooth [data-seconds="4"]').click();
    await b.locator('#chart-second').selectOption('peer');
    await b.locator('#chart-direction').selectOption('1');
    await b.locator('#language-toggle').click();
    await b.getByText('Current scenario',{exact:true}).waitFor();
    await b.locator('.guest-scenario').click();
    await b.locator('#sr-new').click();
    await b.getByText('Sign in with full access to change rules.').waitFor();
    await b.keyboard.press('Escape');
    await b.keyboard.press('Escape');
    await b.locator('#language-toggle').click();
    assert.equal(await b.locator('#period').inputValue(),'60');
    assert.equal(await b.locator('#chart-direction').inputValue(),'1');
    await b.getByText('Текущий сценарий',{exact:true}).waitFor();
    await b.setViewportSize({width:370,height:900});
    console.log('PASS Guest totals only, rules, local entries, search, login prompts, no draft writes, RU/EN');
    await b.locator('#guest-login').click();
    await capture(b,'login');
    await fill(b,'viewer',reader,false);
    await b.locator('#reader-notice').waitFor();
    await b.locator('#overview').waitFor();
    await checkHeader(b,'viewer');
    await b.setViewportSize({width:320,height:780});
    await checkHeader(b,'viewer');
    await b.setViewportSize({width:370,height:900});
    await b.locator('#access-logout').click();
    await checkHeader(b,'');
    await b.locator('#guest-login').click();
    await fill(b,'viewer',reader,false);
    await b.locator('#reader-notice').waitFor();
    await b.locator('#overview').waitFor();
    const tabs=await b.locator('#sections a[data-page]').evaluateAll(links=>links.map(a=>a.dataset.page));
    assert.deepEqual(tabs,await a.locator('#sections a[data-page]').evaluateAll(links=>links.map(a=>a.dataset.page)));
    assert(tabs.length>=17);
    const readStatus=await (await b.request.get(origin+'/api/native/status')).json();
    assert.equal(readStatus.read_only,true);
    assert.equal(readStatus.account,'viewer');
    assert(!JSON.stringify(readStatus).includes('private.test'));
    assert.equal(readStatus.read_actions.queue.join(','),'events');
    assert(await b.locator('#home-route').isDisabled());
    assert(await b.locator('#home-scenario').isDisabled());
    await b.locator('#period').selectOption('60');
    await b.locator('#menu-toggle').click();
    await b.locator('#sections [data-page=security]').click();
    await b.locator('#security').getByText('viewer (вы)',{exact:true}).waitFor();
    assert.equal(await b.locator('#access-networks').count(),0);
    assert.equal(await b.locator('#security button').count(),0);
    await capture(b,'reader-security-phone');
    await b.setViewportSize({width:1242,height:1135});
    const invalidPosts=[];
    b.on('request',r=>{
      if(r.method()!=='POST')return;
      const {module,action}=r.postDataJSON();
      if(new URL(r.url()).pathname!=='/api/native/run'||!readStatus.read_actions[module]?.includes(action))invalidPosts.push([module,action])
    });
    for(const id of tabs){
      await b.locator('#sections a[data-page="'+id+'"]').click();
      await b.locator('#'+id).waitFor();
      await b.waitForTimeout(100);
      assert.equal(await b.locator('#'+id+' [data-write]:enabled').count(),0,'enabled writer on '+id);
      if(id==='rules'){
        assert(await b.locator('#sr-add-service').isDisabled());
        assert(await b.locator('#sr-new').isDisabled());
        await b.locator('#rule-search').fill('example.org');
        await b.locator('#rule-table .sr-link').first().waitFor();
        await b.locator('#rule-table .sr-link').first().click();
        const view=b.locator('dialog.sr-detail:modal');
        await view.waitFor();
        assert(await view.locator('textarea').first().evaluate(n=>n.readOnly));
        assert(await view.locator('.rule-footer button').first().isDisabled());
        await b.keyboard.press('Escape');
        await b.locator('#json-view').click();
        assert(await b.locator('#json-pane').isVisible());
        assert(await b.locator('#json-pane').evaluate(n=>n.readOnly));
        assert(await b.locator('#draft-save').isHidden());
        await b.locator('#editor-cancel').click();
      }
      if(id==='scenarios')assert(await b.locator('#scenarios-list button.scenario-choice').first().isDisabled());
      if(id==='security')assert.equal(await b.locator('#security button').count(),0);
      if(id==='dns')assert(await b.locator('output#dns-mode-select').isVisible());
      if(id==='clients'){
        await b.locator('.cp-tools input[type=search]').first().fill('192.0.2.34');
        assert(await b.locator('.cp-matrix select').first().isDisabled());
        await b.getByRole('button',{name:'Статистика',exact:true}).first().click()
      }
      if(id==='components'){
        assert(await b.locator('#image-check').isDisabled());
        assert(await b.locator('#disk-cleanup').isDisabled())
      }
      if(id==='backup')assert.equal(await b.locator('#backup button:enabled').count(),0);
      if(id==='logs')assert(await b.locator('#core-log [data-preferences] select').first().isDisabled());
      if(id==='queue')assert(await b.getByRole('button',{name:'Очистить завершённые',exact:true}).isDisabled());
      if(id==='diagnostics'){
        await b.locator('#diag-speed').click();
        await b.locator('#sp-channel').waitFor();
        await b.locator('#sp-records details').nth(9).waitFor();
        const past=(await (await history(b,'history')).json()).history;
        assert.equal(past.length,10);
        assert.equal(past[0].bytes,5120);
        await b.locator('#sp-records summary').first().click();
        await b.locator('#sp-records details[open] tbody').waitFor();
        assert(await b.locator('#sp-channel').isDisabled());
        assert(await b.locator('#sp-launch').isDisabled());
        await b.locator('#sp-router').click();
        assert(await b.locator('#sp-router-server').isDisabled());
        assert(await b.locator('#speed-native button.primary').isDisabled());
      }
      if(id==='quick-setup'){
        await b.locator('#wizard [aria-label="Этапы настройки"] button').nth(2).click();
        assert(await b.locator('#wizard select').first().isDisabled())
      }
      assert.deepEqual(errors,[],'script failure on '+id+': '+errors.join(', '));
    }
    await b.locator('#sections a[data-page=overview]').click();
    assert.deepEqual(invalidPosts,[]);
    assert.equal(await b.locator('#period').inputValue(),'60');
    await capture(b,'reader');
    await b.locator('#language-toggle').click();
    await b.getByText('Read only',{exact:true}).first().waitFor();
    assert(await b.locator('#home-route').isDisabled());
    await b.locator('#language-toggle').click();
    for(const [path,data] of [
      ['native/apply',{}],['native/edit',{module:'vpn',action:'delete'}],
      ['native/run',{module:'queue',action:'submit',args:{path:'native/discard'}}],
      ['native/run',{module:'system',action:'backup',args:{}}],
      ['native/run',{module:'vpn',action:'subscription_address',args:{}}],
      ['native/run',{module:'speed',action:'record',args:{}}],
      ['native/run',{module:'components',action:'cleanup_scan',args:{}}],
      ['native/run',{module:'components',action:'cleanup_apply',args:{confirm:true,ids:[]}}],
      ['speed/open',{}],['speed/send',{}],['speed/path',{}],['speed/close',{}],
      ['auth/update',{name:'viewer',role:'full'}]
    ]){
      const res=await b.request.post(origin+'/api/'+path,{data,headers:{'X-Uvpnc-Auth':'1'}});
      assert.equal(res.status(),403,path)
    }
    console.log('PASS Read only: '+tabs.length+' sections, editors, filters, live status and direct API denials');
    a.on('dialog',d=>d.accept());
    await a.locator('#security').getByText('Удалить',{exact:true}).click();
    await a.getByText('Пользователь удалён',{exact:true}).waitFor();
    await b.reload();
    await b.getByText('Войти',{exact:true}).waitFor();
    await a.locator('#access-logout').click();
    await checkHeader(a,'');
    await a.getByText('Войти',{exact:true}).waitFor();
    await a.setViewportSize({width:1320,height:910});
    assert.equal(await a.locator('#guest-login').evaluate(b=>b.getBoundingClientRect().right),signedEdge);
    if(process.env.UVPNC_ACCESS_SCREENSHOTS)
      await a.locator('header .toolbar').screenshot({path:path.join(process.env.UVPNC_ACCESS_SCREENSHOTS,'toolbar-guest.png')});
    assert.equal((await a.request.get(origin+'/api/native/status')).status(),401);
    assert.deepEqual(errors,[]);
    console.log('PASS Quick setup, administrator, guest, reader, revocation, sign out, desktop and mobile');
  }finally{
    await browser?.close();
    if(child.exitCode===null){const exited=new Promise(r=>child.once('exit',r));child.kill();await exited}
    fs.rmSync(dir,{recursive:true,force:true})
  }
}
run(false).then(()=>run(true)).catch(e=>{console.error(e);process.exitCode=1});
