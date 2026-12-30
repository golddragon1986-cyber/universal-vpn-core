// Run with node test_image_auth_transition.cjs. All requests are intercepted
// in an offline context. Only the image updater and access forms are loaded.
'use strict';
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const src=path.join(__dirname,'rust','src');
// The 0.94b bridge has no login assets. When testing that branch point
// UVPNC_TEST_AUTH_SRC at the 0.95rc panel's rust/src directory.
const access=process.env.UVPNC_TEST_AUTH_SRC||src;
const origin='https://panel.test';
const entry=origin+'/?tab=components';
const key='uvpnc.ax3.image.v1';
const previous='a'.repeat(64),target='b'.repeat(64);
const native=fs.readFileSync(path.join(src,'native.html'),'utf8');
const controls=native.slice(native.indexOf('<section id="release-picker"'),native.indexOf('<div id="packages"'));
assert(controls.includes('id="image-check"'));
const panel='<!doctype html><html lang="ru"><meta charset="utf-8"><body>'+controls+
  '<script>window.moduleRun=(module,action,args)=>fetch("/api/native/run",{method:"POST",body:JSON.stringify({module,action,args})}).then(r=>r.json());</script>'+
  '<script src="/assets/image_update.js"></script></body></html>';
const guest='<!doctype html><html lang="ru"><meta charset="utf-8"><body><button id="language-toggle">EN</button><main id="guest-home"></main>'+
  '<script>window.panelI18n={language:"ru"}</script><script src="/assets/access.js"></script></body></html>';
const session=setup=>({ok:true,setup,wizard:false,user:null,peer:'192.0.2.35'});
const unauthorized={status:401,json:{ok:false,message:'401 Unauthorized'}};
const snapshot=page=>page.evaluate(k=>({
  op:JSON.parse(sessionStorage.getItem(k)),receipt:sessionStorage.getItem(k+'.result')
}),key);

async function scenario(browser,setup,build){
  const page=await browser.newPage({offline:true,serviceWorkers:'block'});
  page.setDefaultTimeout(5000);
  let signedIn=false,op,stateReply=unauthorized,sessionReply={json:session(setup)};
  const calls=[],documents=[],errors=[];
  let sessions=0;
  page.on('pageerror',err=>errors.push(err.message));
  page.on('dialog',dlg=>dlg.accept());
  await page.route('**/*',route=>{
    const req=route.request(),url=new URL(req.url()),u=url.pathname;
    const respond=options=>route.fulfill(options);
    if(url.origin===origin){
      if(u==='/'&&req.method()==='GET'){
        documents.push(url.href);
        if(documents.length===1||signedIn)return respond({contentType:'text/html',body:panel});
        return setup?respond({path:path.join(access,'access.html')}):respond({contentType:'text/html',body:guest});
      }
      if(['/assets/image_update.js','/assets/access.js','/assets/access.css'].includes(u))
        return respond({path:path.join(u.endsWith('/image_update.js')?src:access,path.basename(u))});
      if(u==='/api/native/run'&&req.method()==='POST'){
        const {module,action,args}=JSON.parse(req.postData());
        calls.push(module+'/'+action);
        if(module==='image'&&action==='check')return respond({json:{
          ok:true,current:'0.94b',previous,mode:'internal',source:'Docker Hub',disk_mib:101,
          location:'internal|/universal-vpn/rootfs-usb-b',candidate:{id:target,build,size:29122560}
        }});
        if(module==='image'&&action==='install'){
          op=args;
          return respond({json:{ok:true,job:'*1'}});
        }
      }
      if(u==='/api/native/image-state'&&req.method()==='GET')return respond(stateReply);
      if(u==='/api/auth/session'&&req.method()==='GET'){
        sessions++;
        return respond(sessionReply);
      }
    }
    errors.push(req.method()+' '+u);
    return route.abort();
  });
  try {
    await page.goto(entry);
    await page.locator('#image-check').evaluate(node=>node.click());
    const check=page.locator('dialog[open] button:enabled');
    await check.waitFor();
    const before=await snapshot(page);
    assert.equal(before.op.id,op.id);
    assert.equal(before.op.target,target);
    assert.equal(before.op.from,'0.94b');
    assert.equal(before.op.to,build);
    assert.equal(before.receipt,null);
    assert.deepEqual(calls,['image/check','image/install']);
    const history=await page.evaluate(()=>window.history.length);
    // Finish one polling attempt without relying on fixed sleeps.
    async function poll(){
      await Promise.all([
        page.waitForResponse(r=>r.url()===origin+'/api/native/image-state'),
        check.click()
      ]);
      await check.waitFor();
    }
    if(setup){
      const guestSession={json:session(true)};
      for(const [state,reply] of [
        [{status:503,body:'temporarily unavailable'},guestSession],
        [{status:403,json:{ok:false,message:'403 Forbidden'}},guestSession],
        [{status:200,json:{ok:false,message:'401 Unauthorized'}},guestSession],
        [{status:200,json:{needsAccess:true}},guestSession],
        [unauthorized,{status:404,body:'no such endpoint'}],
        [unauthorized,{status:401,body:'authentication required'}],
        [unauthorized,{status:503,...guestSession}],
        [unauthorized,{body:'<html>external gateway</html>',contentType:'text/html'}],
        [unauthorized,{json:{ok:false,user:null,setup:true,wizard:false}}],
        [unauthorized,{json:{ok:true,user:null,setup:true}}],
        [unauthorized,{json:{ok:true,wizard:false,setup:false}}],
        [unauthorized,{json:{...session(false),user:{name:'already-in',role:'full'}}}],
        [unauthorized,{json:{...session(false),setup:'false'}}],
        [unauthorized,{json:{...session(false),wizard:true}}],
        [unauthorized,{json:{...session(true),wizard:1}}]
      ]){
        stateReply=state;sessionReply=reply;
        const prior=sessions;
        await poll();
        assert.equal(sessions-prior,state.status===401?1:0);
        assert.deepEqual(documents,[entry]);
        assert.deepEqual(await snapshot(page),before);
      }
    }
    stateReply=unauthorized;sessionReply={json:session(setup)};
    await Promise.all([page.waitForURL(origin+'/'),check.click()]);
    if(setup)await page.locator('#account-setup input[name=code]').waitFor();
    else{
      await page.locator('#guest-login').click();
      await page.locator('dialog input[name=password]').waitFor();
    }
    assert.deepEqual(documents,[entry,origin+'/']);
    assert.equal(await page.evaluate(()=>window.history.length),history,'replace the waiting page');
    const saved=await snapshot(page);
    assert(Number.isFinite(saved.op.accessAt)&&saved.op.accessAt>=saved.op.started);
    assert.deepEqual(saved,{op:{...before.op,accessAt:saved.op.accessAt},receipt:null},'login is not an update receipt');
    // Simulate the authenticated page returned by the server, without
    // sending credentials. A previous job cannot confirm the new image.
    signedIn=true;
    if(setup){
      // Another rejected probe during the same handoff must not cause a
      // redirect loop even if the server still reports the anonymous session.
      await page.reload();
      await poll();
      assert.equal(await check.textContent(),'Открыть панель');
      assert.deepEqual(documents,[entry,origin+'/',origin+'/']);
      assert.deepEqual(await snapshot(page),saved);
    }
    stateReply={json:{state:'ready',healthy:true,digest:target,id:'c'.repeat(32)}};
    await page.reload();
    await poll();
    assert.deepEqual(await snapshot(page),saved);
    stateReply={json:{state:'ready',healthy:true,digest:target,id:op.id}};
    await check.click();
    await page.waitForFunction(k=>!!sessionStorage.getItem(k+'.result'),key);
    const after=await snapshot(page);
    assert.equal(after.op,null);
    assert.equal(JSON.parse(after.receipt).title,'Образ обновлён');
    assert.deepEqual(calls,['image/check','image/install'],'never replay an installation after authentication');
    assert.deepEqual(errors,[]);
  } finally {await page.close()}
}

async function restartLogin(browser){
  const page=await browser.newPage({offline:true,serviceWorkers:'block'});
  page.setDefaultTimeout(5000);
  const errors=[],calls=[],documents=[];
  let signedIn=true,confirmed=0;
  const core=panel.replace('<body>','<body><button id="container-restart">Restart</button><output id="result"></output>'+
    '<script>window.state={router_configured:true,container_start:20};window.toast=t=>document.getElementById("result").textContent=t;</script>');
  page.on('pageerror',err=>errors.push(err.message));
  page.on('dialog',dlg=>{confirmed++;return dlg.accept()});
  await page.addInitScript(()=>{
    const show=HTMLDialogElement.prototype.showModal;
    window.shown=0;
    HTMLDialogElement.prototype.showModal=function(){window.shown++;return show.call(this)}
  });
  await page.route('**/*',async r=>{
    const req=r.request(),url=new URL(req.url()),p=url.pathname;
    if(url.origin!==origin)return r.abort();
    if(p==='/'){
      documents.push(signedIn?'panel':'guest');
      return r.fulfill({contentType:'text/html',body:signedIn?core:guest})
    }
    if(p==='/assets/image_update.js'||p==='/assets/access.js')return r.fulfill({path:path.join(src,path.basename(p))});
    if(p==='/api/native/run'&&req.method()==='POST'){
      const data=req.postDataJSON();
      calls.push(data.action);
      assert.deepEqual(data.args,{confirm:true,before:20});
      signedIn=false;
      return r.fulfill({json:{ok:true,submitted:true}})
    }
    if(p==='/api/native/upgrade-check'&&req.method()==='GET'){
      calls.push('status');
      return r.fulfill(signedIn?{json:{ready:true,trial:false,container_start:21}}:unauthorized)
    }
    if(p==='/api/auth/session')return r.fulfill({json:session(false)});
    if(p==='/api/auth/login'&&req.method()==='POST'){
      calls.push('login');signedIn=true;return r.fulfill({json:{ok:true}})
    }
    errors.push(p);return r.abort()
  });
  try {
    await page.goto(origin+'/?tab=core');
    await Promise.all([page.waitForResponse(r=>r.url().endsWith('/api/native/run')),page.locator('#container-restart').click()]);
    await page.getByText('Проверить сейчас').click();
    await page.locator('#guest-login').click();
    await page.locator('dialog input[name=name]').fill('lab');
    await page.locator('dialog input[name=password]').fill('Synthetic1');
    await page.locator('dialog button[type=submit]').click();
    await page.locator('#result').waitFor({state:'attached'});
    assert.equal(await page.evaluate(()=>window.shown),0,'login reopened the restart dialog');
    await page.locator('#result').getByText(/Контейнер перезапущен/).waitFor();
    assert.equal(await page.evaluate(()=>sessionStorage.getItem('uvpnc.container.restart')),null);
    await page.reload();await page.locator('#container-restart').waitFor();
    assert.equal(await page.evaluate(()=>window.shown),0);
    assert.deepEqual(calls,['container-restart','status','login','status']);
    assert.equal(confirmed,1);
    assert.deepEqual(documents,['panel','guest','panel','panel']);
    assert.deepEqual(errors,[]);
  }finally{await page.close()}
}

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    await restartLogin(browser);
    console.log('PASS container restart, login, silent readiness check and no replay');
    for (const build of ['0.95rc','0.95b']) {
      await scenario(browser,true,build);
      await scenario(browser,false,build);
      console.log('PASS',build,'image auth handoff, first administrator, login, rejected probes, verified resume and no replay');
    }
  } finally {await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
