// Run from the repository with Playwright/Chromium. Only local fixtures are served.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const {estimate,speed}=require('./rust/src/capacity.js');
const M=1024**2;
// Cross-check the advice with the live installer rather than an older release.
const installer=require('node:fs').readFileSync(path.join(__dirname,'../../scripts/install-latest.rsc'),'utf8');
const ramLine=installer.match(/^:local ramBytes .+$/m)[0];
function ramFor(arch,upx=false){
  const asset='universal-vpn-core-'+arch+(upx?'-upx':'')+'.tar';
  const bytes=Number(ramLine.split('"'+asset+'"=')[1].split(/[;}]/)[0]);
  assert.ok(bytes>0 && bytes%M===0,asset);
  return bytes/M;
}
function fixture(arm,upx,total=arm?256:1024){
  const base=arm?(upx?85:40):(upx?100:50);
  return {model:arm?'hAP ac^3':'hAP ax^3',architecture:arm?'arm':'arm64',version:'7.25.1',
    cores:'4',cpu_mhz:'864',total_memory:String(total*M),free_memory:String((total-100-base)*M),
    free_disk:'93253632',total_disk:'134217728',cpu_load:'2',
    routes:[{active:true,network:'198.18.0.0/16'}],
    installation:{image:'0.81b'+(upx?'-upx':''),medium:upx?'internal':'external',
      memory:{total:base*M,limit:'max',high:'max'},storage_free:(upx?52:26977)*M,storage_total:(upx?128:29000)*M}};
}
for(const [arm,upx,wants] of [
  [true,false,[[165,185,200],[190,230,260],[240,320,380],[290,410,500]]],
  [true,true,[[210,230,245],[235,275,305],[285,365,425],[335,455,545]]],
  [false,false,[[175,195,210],[200,240,270],[250,330,390],[300,420,510]]],
  [false,true,[[225,245,260],[250,290,320],[300,380,440],[350,470,560]]],
]){
  const info=fixture(arm,upx);
  for(const [i,n] of [5,10,20,30].entries()){
    const q=estimate(info,n);
    assert.deepEqual(q.rows.map(r=>r.used),wants[i]);
    for(const [k,row] of q.rows.entries()){
      assert.equal(row.status,row.used>q.total?'over':row.used+q.reserve>q.total?'low':'ok');
      if(row.max)assert.equal(estimate(info,row.max).rows[k].status,'ok');
      assert.notEqual(estimate(info,row.max+1).rows[k].status,'ok');
    }
  }
}
for(const [model,architecture,cpu_mhz,total] of [
 ['hAP ax³','arm64',864,140],['hAP ax^3','arm64',1800,140],['RB4011iGS+5HacQ2HnD','arm',533,140],
 ['RB5009UG+S+','arm64',350,160],['RB5009UPr+S+IN','arm64',1400,160],['cAP','arm',999,80],
 ['hAP ac³','arm',896,40],['hAP ac^3','arm',864,40],['hAP ac3 LTE6 kit','arm',448,40],
 ['RBD53GR-5HacD2HnD','arm',896,40],['RBD53iG-5HacD2HnD','arm',716,40],['hAP ac30','arm',896,80],
 ['unknown','arm',1000,null],['hAP ax3','arm64',864,140],['Other','arm64',1800,null],
])assert.equal(speed({model,cores:'4',architecture,cpu_mhz}).total,total);
assert.deepEqual(speed({model:'RBD53GR-5HacD2HnD'}),{perCore:null,total:40,measured:true});
const live=fixture(true,false,1024);live.free_memory=804*M;live.installation.memory.total=47*M;
assert.equal(estimate(live,5).rows[0].used,245);
assert.equal(estimate(live,5).installed,'plain');
assert.equal(estimate(fixture(true,true),5).installed,'upx');
live.installation.memory.limit=100*M;
live.installation.memory.high=80*M;
assert.deepEqual(estimate(live,5).rows.map(r=>r.status),['ok','soft','limit']);
assert(!estimate({...live,free_memory:null},10).rows);
assert(!estimate({...live,installation:{}},10).rows);
assert(!estimate({...live,architecture:'mipsbe'},10).rows);
assert(!estimate(live,-1).rows);
assert(!estimate(live,1.5).rows);
const initial={active:'base',revision:4,settings:{mode:'redir-host',upstreams:[],rules:[]},
  preferred:'DIRECT',channel:'DIRECT',scenarios:[],nodes:[],subs:[],traffic:{},network:{},vpn:{},automation:{},
  veth:{ip:'172.31.41.2',cidr:'172.31.41.2/24',network:'172.31.41.0/24',gateway:'172.31.41.1',managed:true},
  router_configured:true,published_scenario_capture:false};
async function main(){
 const b=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await b.newPage({offline:true,serviceWorkers:'block',viewport:{width:1280,height:940}});
  const errors=[];
  let info=fixture(true,false),calls=0,fail=false;
  p.setDefaultTimeout(5200);
  p.on('pageerror',err=>{errors.push(err.message);console.error(err.message)});
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(initial);
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module}=r.request().postDataJSON();
      if(module==='router'&&action==='inspect'){
        calls++;
        return reply(fail?{ok:false,message:'Router offline'}:{ok:true,...info});
      }
    }
    errors.push(u);return r.abort()
  });
  const click=name=>p.locator('#wizard').getByRole('button',{name,exact:true}).click();
  const shot=async n=>{if(process.env.CAP_SHOTS)await p.screenshot({path:path.join(process.env.CAP_SHOTS,n+'.png')})};
  const fit=async()=>assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth&&
     [...document.querySelectorAll('.cap,.cap-grid,.cap-metrics,.cap-picker')].every(e=>e.scrollWidth<=e.clientWidth+1)));
  const go=()=>p.goto('http://panel.test/?tab=quick-setup');
  await go();
  const root=p.locator('#wizard-capacity'),lines=root.locator('.cap-line');
  await root.getByText('190 МиБ',{exact:true}).waitFor();
  assert.equal(calls,1);
  assert.equal(await lines.count(),3);
  assert.match(await root.innerText(),/до 40 Мбит\/с/);
  assert.match(await root.innerText(),/Суммарно для роутера/);
  assert.doesNotMatch(await root.innerText(),/на ядро|80 Мбит/);
  assert.equal(await root.locator('select').count(),0);
  assert.match(await root.locator('.cap-head').innerText(),/Обычный образ/);
  const note=p.locator('#wizard .wizard-reboot-note');
  await note.waitFor({state:'visible'});
  assert.match(await note.innerText(),/перезагрузить роутер.*кеш установки.*Проверить RouterOS/i);
  await fit();await shot('low');
  await click('5');
  await root.getByText('200 МиБ',{exact:true}).waitFor();
  info=fixture(true,true);
  info.model='RBD53GR-5HacD2HnD';info.cpu_mhz='896';
  await click('Проверить RouterOS');
  await root.getByText('245 МиБ',{exact:true}).waitFor();
  assert.match(await root.locator('.cap-head').innerText(),/UPX/);
  assert.match(await root.innerText(),/до 40 Мбит\/с/);
  assert.equal(await root.locator('select').count(),0);
  assert.equal(await p.inputValue('#capacity-count'),'5');
  await p.fill('#capacity-count','0');
  assert.equal(await lines.count(),0);
  await p.fill('#capacity-count','12');
  await p.locator('#language-toggle').click();
  await root.getByText('Active clients',{exact:true}).waitFor();
  assert.match(await root.innerText(),/up to 40 Mbps/);
  assert.match(await root.locator('.cap-details').textContent(),/85 MiB of free disk space for standard or 50 MiB for UPX/);
  assert.ok((await root.locator('.cap-details').textContent()).includes(ramFor('armv7')+' MiB of free RAM for Full or '+ramFor('armv7',true)+' MiB for UPX'));
  assert.doesNotMatch(await root.innerText(),/per core/);
  assert.match(await note.innerText(),/rebooting.*installation cache.*Check RouterOS/i);
  assert(!/[а-яё]/i.test(await root.innerText()));
  assert.equal(await p.inputValue('#capacity-count'),'12');
  for(const width of [320,360,760,1024]){
    await p.setViewportSize({width,height:960});
    await fit();
    if(width===360)await shot('mobile');
  }
  await p.locator('#language-toggle').click();
  await p.setViewportSize({width:1280,height:940});
  // Use plenty of RAM so only the available disk space changes the advice.
  for(const arm of [true,false]){
    info=fixture(arm,true,1024);
    for(const [freeMiB,advice] of [
      [49,/проверьте свободное место/],
      [50,/подойдёт UPX/],
      [85-1/M,/подойдёт UPX/],
      [85,/хватает для обычного образа/],
    ]){
      info.installation.storage_free=freeMiB*M;
      await go();
      assert.match(await root.locator('.cap-advice').innerText(),advice);
      assert.match(await root.locator('.cap-details').textContent(),/85 МиБ для обычного образа или от 50 МиБ для UPX/);
      const arch=arm?'armv7':'arm64';
      assert.ok((await root.locator('.cap-details').textContent()).includes(ramFor(arch)+' МиБ ОЗУ для Full или '+ramFor(arch,true)+' МиБ для UPX'));
    }
  }
  for(const [architecture,full] of [['x86',90],['i386',90],['i686',90],['x86_64',95],['x86-64',95],['amd64',95]]){
    info={...fixture(false,false),architecture,model:'CHR'};
    await go();await root.getByText(/Для x86 и CHR пока нет замеров/).waitFor();
    assert.match(await root.innerText(),/Свободно ОЗУ/);
    assert.doesNotMatch(await root.innerText(),/архитектура ARM|140 Мбит/);
    assert.ok((await root.innerText()).includes(full+' МиБ для обычного образа или от 50 МиБ для UPX'));
    await p.locator('#language-toggle').click();
    await root.getByText(/Scenario capacity measurements for x86/).waitFor();
    assert.ok((await root.innerText()).includes(full+' MiB of free disk space for standard or 50 MiB for UPX'));
    const arch=full===90?'386':'amd64';
    assert.ok((await root.innerText()).includes(ramFor(arch)+' MiB of free RAM for Full or '+ramFor(arch,true)+' MiB for UPX'));
    await p.locator('#language-toggle').click();
  }
  info=fixture(false,false);info.free_memory=310*M;info.installation.memory.total=70*M;
  initial.published_scenario_capture=true;
  await go();await root.getByText('Активных клиентов',{exact:true}).waitFor();
  assert.match(await root.innerText(),/140 Мбит/);
  assert.match(await root.innerText(),/общий перехват/);
  await shot('ax3');
  fail=true;await click('Проверить RouterOS');
  await root.getByText('Router offline').waitFor();
  assert.equal(await lines.count(),0);
  fail=false;await click('Проверить RouterOS');
  await root.getByText('Активных клиентов',{exact:true}).waitFor();
  await click('Далее');
  assert.equal(await note.count(),0);
  await p.locator('#wizard').getByRole('button',{name:'Добавить подписку'}).first().waitFor();
  assert.deepEqual(errors,[]);
  console.log('PASS 48 reference cells, installed variants, caps, CPU, reserve, RU/EN, mobile, retry and navigation');
 }finally{await b.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
