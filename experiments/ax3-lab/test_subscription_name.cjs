// Isolate the browser and the queue from real subscription providers.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const initial={active:'0000000000000000',revision:4,settings:{mode:'redir-host',upstreams:[],rules:[]},
  preferred:'DIRECT',channel:'DIRECT',scenarios:[],nodes:[],subs:[],traffic:{},network:{},vpn:{},automation:{}};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await b.newPage({offline:true,serviceWorkers:'block'}),saved=[],errors=[];
  p.setDefaultTimeout(5000);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(new URL(p.url()).search.includes('quick-setup')?
      {...initial,quick_setup_id:'77'}:initial);
    if(u==='/api/native/edit'){
      const body=r.request().postDataJSON();
      if(body.setup_draft==='77'&&body.module==='vpn'&&body.action==='subscription'){
        saved.push(body.args);return reply({ok:true,pending:true})
      }
    }
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='queue'){
        if(action==='submit'&&args.body.module==='vpn'&&args.body.action==='subscription'){
          saved.push(args.body.args);return reply({ok:true,key:saved.length})
        }
        if(action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
        if(action==='ack')return reply({ok:true})
      }
    }
    errors.push(u);return r.abort()
  });
  const form=p.locator('.v-dlg[open] form');
  for(const [tab,width,name] of [['vpn',1280,''],['quick-setup',360,'   '],['vpn',360,'  My VPN  ']]){
    await p.setViewportSize({width,height:800});
    await p.goto('https://panel.test/?tab='+tab);
    if(tab==='quick-setup')await p.locator('#wizard').getByRole('button',{name:'VPN',exact:true}).click();
    await p.getByRole('button',{name:'Добавить подписку',exact:true}).click();
    const title=form.getByPlaceholder('Из ответа сервера');
    assert.equal(await form.getByLabel('Профиль запроса').count(),0);
    await title.fill(name);
    assert.equal(await title.evaluate(e=>e.required),false);
    assert.equal(await form.evaluate(f=>f.checkValidity()),false);
    await form.getByLabel('HTTPS-адрес подписки').fill('https://provider.test/sub');
    assert(await form.evaluate(f=>f.checkValidity()));
    const count=saved.length;
    await form.locator('button[type=submit]').click();
    await form.waitFor({state:'hidden'});
    assert.equal(saved.length,count+1);
    assert.equal(saved.at(-1).name,name.trim());
    assert(!Object.hasOwn(saved.at(-1),'profile'));
    assert.equal(saved.at(-1).refresh,true);
  }
  assert.deepEqual(errors,[]);
  console.log('PASS optional subscription name, required URL, manual override and quick setup')
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
