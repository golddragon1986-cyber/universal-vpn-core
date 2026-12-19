// Isolate the browser and queue. No requests reach a router or provider.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const profile={label:'EU',profile:true,dynamic:true,enabled:false,is_balanced:true};
const state={active:'base',revision:4,settings:{mode:'redir-host',upstreams:[],rules:[]},
  preferred:'DIRECT',channel:'DIRECT',scenarios:[],nodes:[
    {...profile,name:'profile-a',subscription_id:'s'},
    {...profile,name:'profile-b',subscription_id:''},
    {name:'node-1',subscription_id:'s',label:'FR',enabled:true},
    {name:'manual',label:'Manual',enabled:false}],
  subs:[{name:'Provider',id:'s',count:2,enabled:1}],traffic:{},network:{},vpn:{},automation:{}};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await b.newPage({offline:true,serviceWorkers:'block'}),saved=[],errors=[];
  let blocked=true;
  p.setDefaultTimeout(5800);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(state);
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='vpn'&&action==='delete_preview'&&args.subscription==='s')
        return reply({ok:true,count:1,scenarios:1,balancers:1,tasks:2,blocked:blocked?['Сначала выберите другой сценарий']:[],references:[]});
      if(module==='queue'){
        if(action==='submit'&&args.body.module==='vpn'&&args.body.action==='delete'){
          saved.push(args.body.args);return reply({ok:true,key:saved.length})
        }
        if(action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
        if(action==='ack')return reply({ok:true})
      }
    }
    errors.push(u);return r.abort()
  });
  await p.goto('https://panel.test/?tab=quick-setup');
  const wizard=p.locator('#wizard');
  await wizard.getByRole('button',{name:'VPN',exact:true}).click();
  const flat=wizard.locator('[data-vpn-section=connections]');
  await flat.locator('summary').click();
  await flat.getByText('Manual',{exact:true}).waitFor();
  assert.equal(await flat.locator('.v-profile').count(),0);
  const remove=wizard.locator('[data-vpn-section=subscriptions] .v-sub summary button.negative');
  const dialog=p.locator('dialog.v-dlg[open]');
  await remove.click();
  await dialog.getByText('Сначала выберите другой сценарий').waitFor();
  assert(!await dialog.locator('[type=submit]').isVisible());
  assert.match(await dialog.innerText(),/сценариями и балансировщиками/);
  assert.deepEqual(await dialog.locator('.hint b').allTextContents(),['1','1','1','2']);
  await p.keyboard.press('Escape');
  assert.equal(saved.length,0);
  blocked=false;
  await p.locator('#language-toggle').click();
  await remove.click();
  await dialog.getByText(/along with its connections, scenarios and load balancers/).waitFor();
  await dialog.locator('[type=submit]').click();
  await dialog.waitFor({state:'detached'});
  assert.deepEqual(saved,[{subscription:'s'}]);
  assert.deepEqual(errors,[]);
  console.log('PASS isolated profiles, ownership counts, blocked dependency and confirmed queue submission');
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
