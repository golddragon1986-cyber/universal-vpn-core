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
      p.on('pageerror',e=>errors.push(e.message));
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
    const a=await open(390);
    await a.locator((fresh?'#quick-setup':'#account-setup')+' input[name=code]').waitFor();
    assert.equal(new URL(a.url()).search,fresh?'?tab=quick-setup':'');
    await capture(a,fresh?'setup':'setup-upgrade');
    const code=fs.readFileSync(path.join(dir,'code'),'utf8').trim();
    const owner=randomUUID(),reader=randomUUID();
    await a.locator('input[name=code]').fill(code);
    await fill(a,'owner',owner);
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
      assert.deepEqual(errors,[]);
      console.log('PASS Existing installation: first administrator, then home, no wizard');
      return
    }
    await a.setViewportSize({width:1320,height:910});
    assert.equal(await a.locator('#access-user').textContent(),'owner');
    assert.equal(await a.locator('#access-logout').getAttribute('title'),'owner');
    await capture(a,'owner-overview');
    await a.locator('#sections [data-page=security]').click();
    await a.locator('#security .access-primary').click();
    await capture(a,'add-user');
    await fill(a,'viewer',reader);
    await a.locator('#security').getByText('viewer',{exact:true}).waitFor();
    await capture(a,'users');
    await a.setViewportSize({width:370,height:840});
    await capture(a,'users-phone');
    const b=await open(370);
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
    await b.locator('.guest-rule').first().waitFor();
    assert.equal(new URL(b.url()).search,'');
    assert(await b.locator('#guest-rules:modal').isVisible());
    assert(await b.locator('#overview').isVisible());
    assert(!/Сохранить|Применить|черновик|192\.0\.2\.34/.test(await b.locator('body').innerText()));
    await b.locator('.guest-rule').first().locator('summary').click();
    await b.getByText('DOMAIN-SUFFIX,example.org,DIRECT',{exact:true}).waitFor();
    await b.getByText('Изменить',{exact:true}).click();
    await b.getByText('Для изменения правил войдите с полным доступом.').waitFor();
    await b.keyboard.press('Escape');
    assert(await b.locator('#guest-rules:modal').isVisible());
    await b.locator('.guest-rule').nth(1).locator('summary').click();
    await b.getByText('domain0.example.org',{exact:true}).waitFor();
    await b.getByText('Далее',{exact:true}).click();
    await b.getByText('domain46.example.org',{exact:true}).waitFor();
    await b.locator('input[name=query]').fill('domain4.');
    await b.getByText('Найти',{exact:true}).click();
    await b.getByText('domain4.example.org',{exact:true}).waitFor();
    assert.equal(await b.locator('.guest-entries li').count(),1);
    await capture(b,'guest-rules');
    assert.equal((await b.request.get(origin+'/api/auth/entries?set=unrelated')).status(),404);
    await b.locator('input[name=filter]').fill('example.org');
    assert.equal(await b.locator('.guest-rule').count(),1);
    await b.getByText('Изменить правила',{exact:true}).click();
    await b.locator('dialog input[name=password]').waitFor();
    await b.keyboard.press('Escape');
    assert.deepEqual(sent,[]);
    await b.locator('#guest-rules .access-close').click();
    await b.locator('#guest-rules').waitFor({state:'detached'});
    await b.setViewportSize({width:1242,height:1135});
    await capture(b,'guest-desktop');
    await b.locator('#period').selectOption('60');
    await b.locator('#chart-second').selectOption('peer');
    await b.locator('#chart-direction').selectOption('1');
    await b.locator('#language-toggle').click();
    await b.getByText('Current scenario',{exact:true}).waitFor();
    await b.locator('.guest-scenario').click();
    await b.getByText('Edit rules',{exact:true}).click();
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
    await b.getByText('Обзор сети').waitFor();
    await b.getByText('Назначения клиентов').click();
    await b.getByText('Другой клиент').waitFor();
    await capture(b,'reader');
    const denied=await b.evaluate(async()=>[
      (await fetch('/api/native/status')).status,
      (await fetch('/api/native/run',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'})).status
    ]);
    assert.deepEqual(denied,[403,403]);
    await b.locator('input[name=ip]').fill('192.0.2.34');
    await b.getByText('Показать',{exact:true}).click();
    await b.locator('h1').getByText('192.0.2.34',{exact:true}).waitFor();
    a.on('dialog',d=>d.accept());
    await a.locator('#security').getByText('Удалить',{exact:true}).click();
    await a.getByText('Пользователь удалён',{exact:true}).waitFor();
    await b.reload();
    await b.getByText('Войти',{exact:true}).waitFor();
    await a.locator('#security').getByText('Выйти из панели',{exact:true}).click();
    await a.getByText('Войти',{exact:true}).waitFor();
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
