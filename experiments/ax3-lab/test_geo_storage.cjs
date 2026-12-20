// Isolated browser. No real network, disk pressure or package operations.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const state={active:'base',revision:1,settings:{},nodes:[],scenarios:[],network:{},geodata:[],subs:[]};
const warning='Недостаточно места на носителе. Нужно 26 МиБ с резервом 8 МиБ, свободно 14 МиБ. Операция остановлена.';
(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1165,height:940}});
  const calls=[],errors=[];
  p.setDefaultTimeout(6000);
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
      if(module==='geo'&&action==='catalog')return reply({rows:[],builtins:[],online:true});
      if(module==='geo'&&action==='index_search'){
        calls.push(args);
        if(args.index_storage==='disk')return r.fulfill({status:400,json:{ok:false,error:warning,message:warning}});
        return reply({results:[{name:'news',kind:'geosite',match:'test',count:11}]});
      }
    }
    errors.push(u);return r.abort();
  });
  await p.goto('http://panel.test/?tab=geodata');
  const summary=p.locator('#geodata summary').filter({hasText:'Каталог MetaCubeX'});
  await summary.click();
  const box=summary.locator('..');
  const storage=box.getByLabel('Хранение индекса');
  const q=box.getByLabel('Категория или домен');
  assert.equal(await storage.inputValue(),'disk');
  await q.fill('news');await q.press('Enter');
  await box.getByText(warning).waitFor();
  await storage.selectOption('ram');
  await box.getByRole('button',{name:'Обновить индекс и найти'}).click();
  await box.getByText('Найдено категорий · 1').waitFor();
  assert.equal(calls.length,2);
  assert.equal(calls[1].index_storage,'ram');assert.equal(calls[1].refresh,true);
  const saved=await p.evaluate(()=>window.metaCubePicker({value:'DIRECT'}).root.querySelector('select').value);
  assert.equal(saved,'ram');
  await storage.selectOption('disk');
  assert.equal(await box.getByText('Найдено категорий · 1').count(),0);
  await p.locator('#language-toggle').click();
  assert.match(await p.evaluate(w=>window.uiText(w),warning),/26 MiB.*14 MiB/);
  assert.deepEqual(errors,[]);
  console.log('PASS disk warning, RAM search, storage selection, reset, RU/EN');
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
