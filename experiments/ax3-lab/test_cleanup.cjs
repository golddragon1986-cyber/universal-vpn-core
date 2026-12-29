// Trusted fixture only. No router, APK manager or GitHub traffic.
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const src=path.join(__dirname,'rust','src');
const MiB=1048576;
async function test(){
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1250,height:940}});
  p.setDefaultTimeout(5500);
  const errors=[],actions=[],prompts=[];
  let shouldAccept=false,stale=false;
  p.on('pageerror',e=>errors.push(e.message));
  p.on('dialog',d=>{prompts.push(d.message());return shouldAccept?d.accept():d.dismiss()});
  const files=[
   {id:'a'.repeat(64),kind:'temporary',volume:'root',name:'mihomo.github-tmp',bytes:MiB,selected:true},
   {id:'b'.repeat(64),kind:'tar',volume:'router',name:'usb1-part1/universal-vpn/universal-vpn-core-arm64.tar',bytes:29*MiB,selected:true},
   {id:'c'.repeat(64),kind:'backup',volume:'data',name:'.uvpnc-before-colo-4b532fb72a3c',bytes:7*MiB,selected:false}];
  const info={ok:true,router:true,partial:false,space:{root:80*MiB,data:80*MiB,container:90*MiB},items:files};
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))return r.fulfill({path:path.join(src,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply({active:'example',revision:4,settings:{},nodes:[],network:{},scenarios:[],traffic:{},subs:[],vpn:{},automation:{}});
    if(u==='/api/native/image-state')return reply({enabled:true,state:'idle',mode:'auto',build:'0.95rc',platform:'arm64'});
    if(u==='/api/native/events')return reply({entries:[]});
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {module,action,args}=r.request().postDataJSON();
      if(module==='components'&&action.startsWith('cleanup_')){
        actions.push([action,args]);
        if(action==='cleanup_scan')return reply(info);
        if(stale)return reply({ok:false,message:'Состав файлов изменился. Повторите поиск'});
        const before={...info.space};
        info.items=info.items.filter(f=>!args.ids.includes(f.id));
        info.space.root=info.space.data=110*MiB;
        return reply({...info,result:{removed:args.ids.length,failed:[],bytes:30*MiB,before}})
      }
      if(module==='system'&&action==='components')return reply({ok:true,names:[],installed:{},github:{job:{running:false},clients:{}}});
      if(module==='upgrade'&&action==='status')return reply({ok:true,items:[]});
      if(module==='components'&&action==='status')return reply({ok:true,clients:{},job:{running:false}})
    }
    errors.push(u);return r.abort()
  });
  await p.goto('https://panel.test/?tab=components');
  const dialog=p.locator('#cleanup-dialog'),button=p.locator('#disk-cleanup');
  await button.click();
  const old=dialog.locator('[data-kind=backup] input');
  await old.waitFor();
  assert(!await old.isChecked());
  assert.equal(await dialog.locator('input:checked').count(),2);
  assert.match(await dialog.locator('.dc-footer').innerText(),/30 МиБ/);
  const remove=dialog.locator('button.danger');
  for(const w of [1250,360,320]){
    await p.setViewportSize({width:w,height:940});
    assert(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1),'width '+w);
    if(process.env.CLEANUP_SHOTS)await p.screenshot({path:path.join(process.env.CLEANUP_SHOTS,'clean-'+w+'.png')})
  }
  await remove.click();
  assert.equal(actions.length,1);
  assert.equal(prompts.length,1);
  await old.check();
  await remove.click();
  assert.match(prompts.at(-1),/Снимки/);
  assert.equal(actions.length,1);
  await old.uncheck();
  shouldAccept=true;
  await remove.click();
  await dialog.getByText('Удалено',{exact:true}).waitFor();
  assert.deepEqual(actions[1],['cleanup_apply',{confirm:true,ids:[files[0].id,files[1].id]}]);
  assert.match(await dialog.innerText(),/\+30 МиБ/);
  assert(await remove.isDisabled());
  await old.check();stale=true;
  await remove.click();await dialog.getByText(/Состав файлов/).waitFor();
  assert(await remove.isDisabled());
  info.items=[];info.router=false;
  await dialog.getByText('Повторить поиск').click();
  await dialog.getByText('Файлов для очистки нет').waitFor();
  assert.match(await dialog.innerText(),/Архивы на роутере не проверены/);
  await p.keyboard.press('Escape');
  await dialog.waitFor({state:'hidden'});
  await p.locator('#language-toggle').click();
  await p.getByRole('button',{name:'Disk cleanup',exact:true}).waitFor();
  await button.click();
  await dialog.getByText('No files to clean up').waitFor();
  assert.deepEqual(errors,[]);
  console.log('PASS cleanup exclusions, selection, cancel, confirmation, volume delta, stale rescan, RouterOS unavailable, 320px and RU/EN')
 }finally{await browser.close()}
}
test().catch(error=>{console.error(error);process.exitCode=1});
