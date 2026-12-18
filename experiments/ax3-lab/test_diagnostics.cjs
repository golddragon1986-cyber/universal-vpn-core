// Offline browser checks against local UI assets and synthetic data only.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const status={active:'0000000000000000',revision:4,pending:false,preferred:'DIRECT',channel:'DIRECT',scenarios:[],
  router_configured:true,settings:{fallback:'inherit',mode:'fake-ip',rules:[],upstreams:[]},nodes:[],network:{},vpn:{},traffic:{},subs:[]};
const fakeLabel='<img src=x onerror=alert(1)> · Test';
const start=Date.UTC(2026,0,1)/1000;
const pathTrace=[
  {table:'',index:2,kind:'SubRules',payload:'(SRC-IP-CIDR,10.0.0.35/32)',target:'personal-a'},
  {table:'personal-a',index:15,kind:'DomainSuffix',payload:'example.test',target:'SELECTOR',rule_name:fakeLabel}
];
const client={id:'flow',host:'service.example.test',source:'10.0.0.35',source_port:52701,ip:'192.0.2.6',port:'443',network:'tcp',
  start:new Date(start*1000).toISOString(),download:1234,upload:456,scenario:'Группа А',rule:'SubRules',route:'SELECTOR',
  path:pathTrace,inbound:'Meta',dns_mode:'fake-ip',chain:['SELECTOR','Pool','Test-1']};
const cases=Array.from({length:48},(_,index)=>({...client,id:'n'+index,network:'udp',start:new Date((start+index+2)*1000).toISOString(),
  host:'site'+index+'.example.test',ip:'2001:db8:0::'+(index+1),port:index===0?53:443,source:'2001:db8:17::1',payload:'',
  path:[],path_truncated:true,chain:[],rule:'Match',route:'DIRECT'}));
let snapshot={ok:true,rows:[client,...cases],total:49};
function trace(q){
  if(q.client==='10.0.0.2')return {ok:true,ingress:{mode:'bypass',certain:true},steps:[]};
  const known=q.client==='10.0.0.35';
  return {ok:true,pending:true,ingress:{mode:known?'personal':'conditional',client:q.client,scenario:client.scenario,channel:'Test',dns:'FakeIP',
    router_path:['prerouting','uvpn-rc-1','172.31.41.2'],sources:known?[]:['10.0.0.0/24','10.0.1.0/24'],certain:known},
    steps:[{index:1,kind:'IPCIDR',payload:'10.0.0.0/8',target:'TRANSIT',state:'miss'},
      {...pathTrace[0],state:'branch',depth:0,missing:known?[]:['client']},
      {...pathTrace[1],state:known?'match':'possible',missing:known?[]:['host','ip'],depth:1,chain:['SELECTOR','Pool','Test-1'],dynamic:true}
    ],truncated:!known}
}
async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1366,height:840}});
    page.setDefaultTimeout(4500);
    const errors=[],queries=[];
    page.on('pageerror',err=>{errors.push(err.message);console.error(err.stack)});
    await page.addInitScript(()=>{window.EventSource=class{constructor(url){window.stream=this;this.url=url}close(){}}});
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url()),p=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(p==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(p))
        return r.fulfill({path:path.join(source,p==='/'?'native.html':path.basename(p))});
      const reply=json=>r.fulfill({json});
      if(p==='/api/native/status')return reply(status);
      if(p==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(p==='/api/dashboard')return reply({system:{},now:1});
      if(p==='/api/native/run'){
        const {action,module,args}=r.request().postDataJSON();
        if(module==='diagnostics'&&action==='connections')return reply(snapshot);
        if(module==='diagnostics'&&action==='trace'){queries.push(args);return reply(trace(args))}
      }
      errors.push(p);
      return r.abort()
    });
    const ui=id=>page.locator('#diag-'+id);
    const root=page.locator('#diagnostics');
    const text=async needle=>root.getByText(needle,{exact:true}).first().waitFor();
    const rows=root.locator('tbody tr');
    const noOverflow=async()=>assert.deepEqual(await root.evaluate(el=>{
      const {right}=el.getBoundingClientRect();
      if(el.scrollWidth>el.clientWidth+1)return [el,...el.querySelectorAll('*')].filter(n=>n.scrollWidth>n.clientWidth+1&&n.clientWidth>0)
        .map(n=>n.tagName+'.'+n.className+' '+n.scrollWidth+' > '+n.clientWidth+' '+n.textContent.slice(0,45)).slice(-8);
      return [...el.querySelectorAll('*')].filter(n=>n.getBoundingClientRect().right>right+1).slice(0,7)
        .map(n=>n.tagName+'.'+n.className+' '+n.getBoundingClientRect().right+' > '+right+' '+n.textContent.slice(0,45))
    }),[]);
    const push=frame=>page.evaluate(data=>window.stream.onmessage({data:JSON.stringify({now:Date.now()/1000,monitor:data})}),frame);
    await page.goto('https://panel.test/?tab=diagnostics');
    await ui('run').waitFor();
    await ui('port').fill('65536');
    await ui('run').click();await text('Номер порта должен быть от 1 до 65535.');
    assert.equal(queries.length,0);
    await ui('port').fill('443');
    await ui('run').click();
    await text('Возможно');
    assert.equal(queries.at(-1).port,'443');
    assert.equal(queries.at(-1).client,'');
    await text('10.0.1.0/24');await text('uvpn-rc-1');await text(fakeLabel);
    await text('Есть неприменённые изменения. Расчёт выполнен по действующей конфигурации.');
    await text('Часть проверок не показана. Уточните запрос.');
    await ui('all-steps').check();await text('Не совпало');
    assert.equal(await root.locator('img').count(),0);
    await noOverflow();
    await ui('reset').click();await ui('run').click();await text('Возможно');
    assert(!Object.values(queries.at(-1)).some(Boolean));
    await ui('client').fill('10.0.0.2');await ui('run').click();await text('Правила Mihomo не применяются.');
    await ui('reset').click();await ui('monitor').click();await rows.first().waitFor();
    assert.equal(await rows.count(),25);
    assert.match(await rows.first().innerText(),/site47\.example\.test/);
    assert.match(await page.evaluate(()=>window.stream.url),/monitor=1/);
    await root.getByRole('button',{name:'Далее'}).click();assert.equal(await rows.count(),24);
    await ui('client').fill('2001:db8:17::/64');
    await ui('destination').fill('2001:db8::1');await ui('port').fill('53');
    assert.equal(await rows.count(),1);
    await ui('network').selectOption('tcp');assert.equal(await rows.count(),0);
    await ui('reset').click();
    await ui('client').fill('10.0.0.0/24');await ui('destination').fill('example.test');
    await ui('port').fill('443');await ui('network').selectOption('tcp');
    assert.equal(await rows.count(),1);
    await rows.getByRole('button',{name:'Путь'}).click();
    await text('personal-a');await text('Путь соединения');
    const details=ui('detail');
    assert.match(await details.innerText(),/52701/);
    assert.match(await details.innerText(),/service.example.test:443/);
    assert.match(await details.innerText(),/192\.0\.2\.6/);
    assert.equal(await details.locator('img').count(),0);
    await noOverflow();
    await push({...snapshot,rows:[...cases,{...client,download:1048576}]});
    assert.match(await details.innerText(),/1 МиБ/);
    await ui('pause').click();
    assert.doesNotMatch(await page.evaluate(()=>window.stream.url),/monitor=1/);
    await page.evaluate(()=>window.dispatchEvent(new CustomEvent('uvpnc-diagnostics',{detail:{rows:[],total:0}})));
    assert.equal(await rows.count(),1);
    await ui('pause').click();await ui('refresh').isEnabled();
    await push({rows:[],total:0});
    await text('В последнем снимке этого соединения нет. Показаны последние полученные данные.');
    await details.getByRole('button',{name:'Проверить в трассировщике'}).click();
    await text('Совпало');await text('Результат в Mihomo');
    const q=queries.at(-1);
    assert.deepEqual([q.client,q.destination,q.ip,q.network,q.source_port,q.port],
      [client.source,client.host,client.ip,'tcp','52701','443']);
    await page.setViewportSize({width:360,height:800});await noOverflow();
    await page.locator('#language-toggle').click();
    await text('Mihomo result');await text('Matched');
    await noOverflow();
    await ui('monitor').click();
    assert.equal(await ui('client').inputValue(),'10.0.0.0/24');
    await rows.first().waitFor();
    await push({...snapshot,total:60,truncated:true});
    await text('Snapshot incomplete. Filters apply to received connections.');
    await noOverflow();
    await page.setViewportSize({width:1366,height:840});
    await page.locator('nav a[data-page="core"]').click();
    assert.doesNotMatch(await page.evaluate(()=>window.stream.url),/monitor=1/);
    assert.deepEqual(errors,[]);
    console.log('PASS diagnostics, empty and partial trace, detail path, SSE, CIDR, pause, EN, mobile and navigation')
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
