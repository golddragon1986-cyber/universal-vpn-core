// Native UI with an isolated queue. All credentials and operation data are synthetic.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const active='1111111111111111';
const state={active,revision:7,preferred:'DIRECT',channel:'DIRECT',nodes:[],subs:[],traffic:{},vpn:{clients:['mihomo']},
  automation:{},network:{},scenarios:[{id:active,name:'Test',kind:'blocked'}],settings:{mode:'fake-ip',upstreams:[],rules:[]}};
const message=[
  'Первичный сбой RouterOS · шаг 2/2, правила перехвата LAN, добавление правил (PUT ip/firewall/mangle, HTTP 400) — RouterOS отклонил маркировку маршрутов клиентов',
  'Не завершён откат RouterOS · шаг 1/2, маршрут IPv4, удаление (DELETE ip/route, HTTP 403) — Проверьте права пользователя RouterOS',
  'Журнал сохранён'
].join('\n');
const entries=[{key:55,at:1700000000,ms:312,queued:true,edit:true,immediate:true,module:'vpn',action:'import',state:'error',message}];
(async()=>{
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const p=await browser.newPage({offline:true,serviceWorkers:'block'});
    const errors=[];
    p.setDefaultTimeout(5800);
    p.on('pageerror',err=>errors.push(err.message));
    await p.addInitScript(()=>{window.EventSource=class{close(){}}});
    await p.route('**/*',async r=>{
      const u=new URL(r.request().url()),k=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(k==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(k))return r.fulfill({path:path.join(source,k==='/'?'native.html':path.basename(k))});
      const reply=json=>r.fulfill({json});
      if(k==='/api/native/status')return reply(state);
      if(k==='/api/native/events')return reply({entries});
      if(k==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(k==='/api/dashboard')return reply({system:{},now:1});
      if(k==='/api/native/run'){
        const {action,module}=r.request().postDataJSON();
        if(module==='queue'&&action==='submit')return reply({ok:true,key:55});
        if(module==='queue'&&action==='result')return reply({ok:true,state:'finished',result:{ok:false,error:message,message}});
        if(module==='queue'&&action==='report'){
          assert.equal(r.request().postDataJSON().args.key,55);
          return reply({ok:true,entry:entries[0],log:'+1 мс   Запись журнала отката\n+2 мс   PUT ip/firewall/mangle, HTTP 400\n+50 мс   DELETE ip/route, HTTP 403\n'})
        }
        if(module==='queue'&&action==='ack')return reply({ok:true});
        if(module==='system'&&action==='events')return reply({entries});
        if(module==='corelog')return reply({ok:true,rows:[]});
      }
      errors.push(k);return r.abort();
    });
    const check=async locator=>{
      await locator.waitFor();
      assert.equal(await locator.textContent(),message);
      assert(await locator.evaluate(e=>getComputedStyle(e).whiteSpace==='pre-line'&&e.scrollWidth<=e.clientWidth+1));
    };
    for(const width of [1150,390]){
      await p.setViewportSize({width,height:810});
      await p.goto('https://panel.test/?tab=vpn&view=connections');
      await p.getByText('Импорт соединений',{exact:true}).click();
      const dialog=p.getByRole('dialog',{name:'Импорт соединений'});
      const input=dialog.locator('textarea'), value='vless://synthetic@one.example:443\nvless://synthetic@two.example:443';
      await input.fill(value);
      await dialog.getByText('Сохранить и применить',{exact:true}).click();
      await check(dialog.locator('.v-error'));
      assert.equal(await input.inputValue(),value);
      await p.goto('https://panel.test/?tab=queue');
      await p.locator('.job-details[data-key="55"] summary').click();
      await check(p.locator('.job-details[data-key="55"] p.negative'));
      await p.getByRole('button',{name:'Отчёт',exact:true}).click();
      const report=p.locator('#command-report');
      const log=report.locator('pre');
      await log.waitFor();
      assert.match(await log.innerText(),/Запись журнала отката/);
      assert((await log.innerText()).includes(message));
      assert(await log.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
      const [download]=await Promise.all([p.waitForEvent('download'),report.getByText('Скачать журнал').click()]);
      assert.equal(download.suggestedFilename(),'uvpnc-command-55.txt');
      await p.keyboard.press('Escape');
      await report.waitFor({state:'detached'});
      await p.goto('https://panel.test/?tab=logs');
      await p.locator('#action-log-fold summary').click();
      await check(p.locator('#action-log div.negative').filter({hasText:'HTTP 403'}));
    }
    assert.deepEqual(errors,[]);
    console.log('PASS RouterOS initial and rollback reasons in import, queue and action log on desktop and mobile');
  }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
