// Isolated browser. Only generated placeholders enter the mock transport.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const id='2222222222222222',active='1111111111111111';
const initial={active,revision:7,preferred:'DIRECT',channel:'DIRECT',nodes:[],subs:[],traffic:{},vpn:{clients:['mihomo','xray']},
  automation:{},network:{},scenarios:[{id:active,name:'Existing',kind:'blocked'}],settings:{mode:'fake-ip',upstreams:[],rules:[]}};
(async()=>{
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1170,height:934}});
  const errors=[],edits=[];
  const awg={name:'vpn-peer',type:'wireguard',ip:'172.16.0.2','private-key':Buffer.alloc(32,17).toString('base64'),
    peers:[{server:'192.0.2.77',port:2408,'public-key':Buffer.alloc(32,23).toString('base64'),'allowed-ips':['0.0.0.0/0']}],
    'persistent-keepalive':25,'amnezia-wg-option':{jc:6,jmin:10,jmax:50}};
  let ordinary=false;
  p.setDefaultTimeout(6400);
  p.on('pageerror',err=>errors.push(err.message));
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',async r=>{
    const u=new URL(r.request().url()),k=u.pathname;
    if(u.host!=='panel.test')return r.abort();
    if(k==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(k))return r.fulfill({path:path.join(source,k==='/'?'native.html':path.basename(k))});
    const reply=json=>r.fulfill({json});
    if(k==='/api/native/status')return reply(initial);
    if(k==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(k==='/api/dashboard')return reply({system:{},now:1});
    if(k==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='vpn'&&action==='connection'&&args.name===awg.name)return reply({proxy:awg,client:'mihomo'});
      if(module==='queue'&&action==='submit'){
        edits.push(args);
        initial.revision++;
        if(ordinary){
          initial.nodes=[{name:awg.name,label:'AWG WARP',client:'mihomo',protocol:'AmneziaWG 2',enabled:false}];
          return reply({ok:true,key:edits.length})
        }
        initial.nodes=[{name:'profile-warp',label:'WARP group',scenario_id:id,profile:true,warp:true,dynamic:true,client:'mihomo',protocol:'AmneziaWG 3',enabled:false}];
        initial.scenarios.push({id,name:'WARP group',profile:'profile-warp',native:true});
        return reply({ok:true,key:1})
      }
      if(module==='queue'&&action==='result')return reply({ok:true,state:'finished',result:{ok:true,report:ordinary?{added:1}:{compiled:1,warp:'Clash',members:3,rules:1,scenario:id}}});
      if(module==='queue'&&action==='ack')return reply({ok:true});
      if(module==='vpn'&&action==='profile')return reply({members:[{tag:'Test member',in_pool:true,editable:true,protocol:'WireGuard'}]});
    }
    errors.push(k);return r.abort();
  });
  await p.goto('https://panel.test/?tab=vpn&view=connections');
  const dialog=p.getByRole('dialog',{name:'Импорт соединений'});
  await p.getByText('Импорт соединений',{exact:true}).click();
  const file=dialog.locator('input[type=file]'),enabled=dialog.locator('input[type=checkbox]').last(),client=dialog.locator('select').first();
  await enabled.check();await client.selectOption('xray');
  const input=async(name,text)=>file.setInputFiles({name,mimeType:'text/plain',buffer:Buffer.from(text)});
  const submit=dialog.getByText('Создать сценарий WARP',{exact:true});
  await input('WARPv1_30.conf','[Interface]\nJc = 6\nI1 = <b 0xaaff>');
  await submit.waitFor();
  assert(await enabled.isDisabled());assert(!await enabled.isChecked());assert.equal(await client.inputValue(),'mihomo');
  await dialog.locator('textarea').fill('vless://test');
  assert(await enabled.isEnabled());
  await input('WARPw_77.conf','[Interface]\nId = example.org\nIp = quic\nIb = curl');
  await dialog.getByText(/WireSock будет/).waitFor();
  await input('ClashWARP_12.yaml','warp-common: &warp-common\nproxies: []');
  await submit.click();
  await dialog.waitFor({state:'hidden'});
  await p.getByText('Создан неактивный сценарий WARP',{exact:true}).waitFor();
  assert.equal(edits.length,1);
  assert.equal(edits[0].body.args.warp_file,true);
  assert.equal(edits[0].body.args.enabled,false);
  assert.equal(initial.active,active);
  await p.getByText('Сценарии WARP',{exact:true}).waitFor();
  const heading=p.locator('#vpn-extra .v-warp-heading'),panel=p.locator('#vpn-extra .v-index');
  const report=p.locator('#vpn-extra .v-warp-report');
  assert.equal(await report.evaluate(n=>getComputedStyle(n).marginBottom),'0px');
  const layout=async()=>{
    const pad=await heading.evaluate(n=>[getComputedStyle(n).paddingLeft,getComputedStyle(n).paddingTop].map(parseFloat));
    assert(pad[0]>=12&&pad[1]>=8);
    assert(await panel.evaluate(n=>n.scrollWidth<=n.clientWidth+1));
  };
  await layout();
  await p.getByRole('button',{name:'Состав профиля WARP group'}).click();
  await p.getByText('Удалить сценарий WARP',{exact:true}).waitFor();
  for(const width of [1223,390,320]){
    await p.setViewportSize({width,height:950});
    await layout();
    assert(await panel.locator('.v-warp-actions').evaluate(n=>n.scrollWidth<=n.clientWidth+1));
    if(process.env.CAP_SHOTS)await p.locator('#vpn-extra').screenshot({path:path.join(process.env.CAP_SHOTS,'warp-'+width+'.png')});
  }
  await p.getByRole('button',{name:'Состав профиля WARP group'}).click();
  assert.equal(await p.locator('#vpn-extra .v-members').isVisible(),false);
  await layout();
  ordinary=true;
  await p.setViewportSize({width:1170,height:934});
  await p.getByText('Импорт соединений',{exact:true}).click();
  const text='proxies:\n  - '+JSON.stringify({...awg,name:'AWG WARP'});
  await input('awg-warp.conf',text);
  await p.waitForFunction(()=>document.querySelector('dialog[open] textarea')?.value.startsWith('proxies:'));
  await dialog.getByText('Сохранить и применить',{exact:true}).click();
  await dialog.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.args.text,text);
  assert.equal(edits.at(-1).body.args.warp_file,undefined);
  await p.locator('button.v-link').filter({hasText:'AWG WARP'}).first().click();
  const editor=p.getByRole('dialog',{name:'Изменить соединение'});
  await editor.waitFor();
  const inputFor=title=>editor.locator('label').filter({has: p.getByText(title,{exact:true})}).locator('input').first();
  assert(await inputFor('Порт').isHidden());
  assert.equal(await inputFor('Jc').inputValue(),'6');
  await editor.getByRole('button',{name:'JSON',exact:true}).click();
  assert.deepEqual(JSON.parse(await editor.getByLabel('Полный JSON соединения').inputValue()),awg);
  await editor.getByRole('button',{name:'Параметры',exact:true}).click();
  await editor.getByRole('button',{name:'Сохранить и применить'}).click();
  await editor.waitFor({state:'hidden'});
  assert.equal(edits.at(-1).body.action,'connection');
  assert.deepEqual(edits.at(-1).body.args.proxy,awg);
  assert.deepEqual(errors,[]);
  console.log('PASS WARP file detection, inactive profile, AWG peer import, editing and JSON round trip');
 }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});
