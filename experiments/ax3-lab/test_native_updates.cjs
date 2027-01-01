// UI exercises use an isolated origin. Transfer and supervisor are separate.
'use strict';
const {chromium}=require('playwright');
const assert=require('node:assert/strict');
const path=require('node:path');
const src=path.join(__dirname,'rust','src');
const a='a'.repeat(64),b='b'.repeat(64),c='c'.repeat(64),d='d'.repeat(64);
const release={version:'0.81b',tag:'v0.81b',panel:c,mihomo:d,core:'v1.19.35',upx:true,sizes:{panel:4000000,mihomo:57000000},
  component_updates:true,patched_core:true,manifest:'7'.repeat(64)};
const state={active:'base',revision:7,version:'0.8b',traffic:{source:'core'},settings:{mode:'fake-ip'},nodes:[],network:{},scenarios:[]};
const catalog={installed:{panel:'0.8b',mihomo:'v1.19.35'},names:[],cache:{},github:{
  supported:true,platform:'Linux ARM64',job:{running:false},clients:{},mihomo:{tags:['v1.19.36']}}};
const supervisor={ok:true,supervised:true,can_restart:true,busy:false,disk_budget:5000000,ram_updates:true,items:[{component:'panel',current:a},{component:'mihomo',current:b}]};
async function main(){
 const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
   args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
 try{
  const p=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1165,height:940}});
  p.setDefaultTimeout(7500);
  const errors=[],calls=[];
  let fail=false;
  p.on('pageerror',err=>errors.push(err.message));
  const prompts=[];
  const history={tag:'v0.92b',manifest:'9'.repeat(64)};
  let changed=false,checks=0,hubRejected=false;
  p.on('dialog',dlg=>{prompts.push(dlg.message());return dlg.accept()});
  await p.addInitScript(()=>{window.EventSource=class{close(){}}});
  await p.route('**/*',r=>{
    const url=new URL(r.request().url()),u=url.pathname;
    if(url.host!=='panel.test')return r.abort();
    if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
      return r.fulfill({path:path.join(src,u==='/'?'native.html':path.basename(u))});
    const reply=json=>r.fulfill({json});
    if(u==='/api/native/status')return reply(state);
    if(u==='/api/native/image-state')return reply({enabled:true,state:'idle',mode:'auto',build:'0.93b',panel:'0.94b',platform:'arm64'});
    if(u==='/api/native/events')return reply({entries:[
      {key:2,at:1,action:'versions',module:'system',state:'partial',message:'Не удалось проверить Universal VPN Core'},
      {key:1,at:1,action:'versions',module:'system',state:'done'}
    ]});
    if(u==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
    if(u==='/api/dashboard')return reply({system:{},now:1});
    if(u==='/api/native/run'){
      const {action,module,args}=r.request().postDataJSON();
      if(module==='image'&&action==='diagnose'){
        checks++;
        const blocked=checks===1;
        const issue={code:'ROS_REGISTRY',message:'Реестр занят',action:'Выберите GitHub TAR',blocking:true,token:'secret'};
        return reply({ok:true,schema:1,panel:'0.93b',base:'0.92b',platform:'arm64',image_ready:!blocked,
          issues:blocked?[issue]:[],components:[],token:'secret',job:{id:'e'.repeat(32),stage:'trial',password:'secret'},
          capacity:{ram:128*1048576,disk:100*1048576,data:10*1048576}});
      }
      if(module==='upgrade'&&action==='versions')return reply({ok:true,platform:'arm64',base:'0.93b',panel:'0.93b',
        items:[{release:history,lower:true},{release:{tag:'v0.91b',manifest:'1'.repeat(64)},lower:true}]});
      if(module==='upgrade'&&action==='preview')return reply({ok:true,item:{...release,...args,
        version:args.tag.slice(1),downgrade:true,manifest:changed?b:args.manifest},
        base:'0.93b',lower:true,github_only:args.tag==='v0.91b'});
      if(module==='image'&&action==='check'){
        if(!args.release)return reply({ok:true,current:'0.93b',candidate:null,mode:'ram'});
        calls.push({action,args});
        return reply({ok:true,current:'0.93b',previous:a,source:'Docker Hub',mode:'internal',
          location:'internal|/universal-vpn/rootfs-093',disk_mib:110,
          candidate:{id:b,build:'0.92b',size:26000000,downgrade:true,legacy_health:true,release:history}});
      }
      if(module==='image'&&action==='install'){
        calls.push({action,args});
        if(hubRejected)return r.fulfill({status:400,json:{ok:false,message:'CDN range failure',issue:{
          code:'IMG_HUB_RANGE',blocking:true,scope:'registry',message:'Неверный диапазон',action:'Выберите GitHub TAR',url:'private-signed-url'
        }}});
        return reply({ok:true,terminal:{name:'uvpn-test.rsc',script:'{ :put "check" }',command:':put "test"'}});
      }
      if(module==='system'&&action==='components')return reply(catalog);
      if(module==='queue'){
        if(action==='submit'&&args.body.module==='system'&&args.body.action==='versions'){
          catalog.cache={uvpnc:release,checked:1};return reply({ok:true,key:1})
        }
        if(action==='result')return reply({ok:true,state:'finished',result:{ok:true}});
        if(action==='ack')return reply({ok:true})
      }
      if(module==='upgrade'&&action==='status')return reply(supervisor);
      if(module==='upgrade'){
        calls.push({action,args});
        if(action==='isolate'){
          supervisor.items.find(i=>i.component===args.component).stages=[];
          supervisor.issues=[];
          return reply({ok:true,held:'/tmp/held-panel-123'});
        }
        if(action==='restart'){
          supervisor.result={component:'mihomo',result:'restarted',request:'55'};
          return reply({ok:true,request:'55'})
        }
        const item=supervisor.items.find(i=>i.component===args.component);
        if(fail){
          supervisor.transfer={action,key:123,digest:args.digest,running:false,success:false,phase:'Invalid checksum'};
          return reply({ok:true,key:123})
        }
        item.previous=item.current;item.current=args.digest;delete item.next;
        supervisor.result={component:item.component,rollback:action==='rollback',result:'ready',digest:args.digest};
        supervisor.transfer=null;
        if(item.component==='panel')catalog.installed.panel=args.digest===c?release.version:'0.8b';
        return reply({ok:true,key:124})
      }
    }
    errors.push(u);return r.abort()
  });
  const row=key=>p.locator('#pkg-list tbody tr').filter({has:p.locator('select[data-component="'+key+'"]')});
  const op=(key,id)=>row(key).locator('[data-operation="'+id+'"]');
  const panel=row('panel'),core=row('mihomo');
  Object.assign(catalog,{apk:true,names:['busybox','apk-tools','ca-certificates']});
  Object.assign(catalog.installed,{busybox:'1.38.0-r9','apk-tools':'3.0.12-r0','ca-certificates':'20261020-r0'});
  catalog.cache.apk={busybox:['1.38.0-r9','1.38.0-r13','1.38.0-r8','1.38.0-r10'],
    'apk-tools':['3.0.15-r0','3.0.9-r0'],'ca-certificates':['20261020-r0'],openvpn:['2.7.10-r0']};
  catalog.github.clients.xray={installed:'v26.9.2',present:true,
    entries:[{version:'v26.12.2',asset:'xray.zip',size:1200,sha256:d}]};
  const actionLabel=async(key,label,primary=false)=>{
    const b=row(key).getByRole('button',{name:label,exact:true});
    await b.waitFor();
    assert.equal(await b.evaluate(el=>el.classList.contains('primary')),primary);
    if(primary)assert.equal(await b.evaluate(el=>getComputedStyle(el).backgroundColor),'rgb(49, 95, 227)')
  };
  await p.goto('https://panel.test/?tab=components');
  await panel.waitFor();await core.waitFor();
  assert.equal(await row('busybox').locator('select').inputValue(),'apk:1.38.0-r13');
  for(const key of ['busybox','apk-tools','xray'])await actionLabel(key,'Обновиться',true);
  await actionLabel('ca-certificates','Переустановить');
  await actionLabel('openvpn','Установить');
  await row('busybox').locator('select').selectOption('apk:1.38.0-r9');
  await actionLabel('busybox','Переустановить');
  await row('busybox').locator('select').selectOption('apk:1.38.0-r8');
  await actionLabel('busybox','Понизить версию');
  await row('busybox').locator('select').selectOption('apk:1.38.0-r13');
  await actionLabel('busybox','Обновиться',true);
  await p.locator('#language-toggle').click();
  await actionLabel('apk-tools','Update',true);
  await p.locator('#language-toggle').click();
  await actionLabel('apk-tools','Обновиться',true);
  await p.locator('#update-diagnose').click();
  await p.locator('[data-update-code="ROS_REGISTRY"]').waitFor();
  const report=decodeURIComponent((await p.locator('#update-report').getAttribute('href')).split(',')[1]);
  assert.doesNotMatch(report,/secret|password|token/);
  assert.equal(JSON.parse(report).issues[0].code,'ROS_REGISTRY');
  await p.locator('#update-diagnose').click();
  await p.locator('#update-issues').filter({hasText:'Локальные проверки пройдены'}).waitFor();
  assert.equal(checks,2);assert.equal(calls.length,0);assert.equal(prompts.length,0);
  assert.equal(await p.locator('[data-update-code="ROS_REGISTRY"]').count(),0);
  await p.locator('#image-check').click();
  await p.locator('#image-info').filter({hasText:'Новых образов нет'}).waitFor();
  await p.locator('#release-list').click();
  const choose=p.locator('#release-target');
  await choose.selectOption('v0.91b');
  await p.locator('#image-check').filter({hasText:'Откатить образ до 0.91b'}).waitFor();
  assert(await p.locator('#image-archive').isChecked());
  assert(await p.locator('#image-archive').isDisabled());
  changed=true;
  await choose.selectOption('v0.92b');
  await p.locator('#release-info').filter({hasText:'Выпуск изменился'}).waitFor();
  assert(await p.locator('#image-check').isDisabled());
  assert.equal(await op('panel','github').count(),0);
  changed=false;
  await choose.selectOption('');
  await choose.selectOption('v0.92b');
  await p.locator('#image-check').filter({hasText:'Откатить образ до 0.92b'}).waitFor();
  assert.match(await op('panel','github').innerText(),/Понизить версию/);
  await actionLabel('panel','Понизить версию');
  hubRejected=true;
  await p.locator('#image-check').click();
  await p.locator('[data-update-code="IMG_HUB_RANGE"]').waitFor();
  assert.match(await p.locator('#update-issues').innerText(),/После подтверждения.*Docker Hub/);
  const savedError=decodeURIComponent((await p.locator('#update-report').getAttribute('href')).split(',')[1]);
  assert.doesNotMatch(savedError,/private-signed-url/);
  const detail=JSON.parse(savedError);
  assert.equal(detail.operation,'install');assert.equal(detail.source,'docker');
  assert.equal(detail.panel,'0.94b');assert.equal(detail.target,'0.92b');
  assert.equal(detail.issues[0].code,'IMG_HUB_RANGE');
  const beforeRetry=calls.length;
  await p.locator('#update-archive').click();
  assert.equal(calls.length,beforeRetry);
  assert(await p.locator('#image-archive').isChecked());
  await p.locator('#image-archive').uncheck();
  hubRejected=false;
  await p.locator('#image-check').click();
  await p.locator('a[download="uvpn-test.rsc"]').waitFor();
  assert.match(prompts.at(-1),/Откатить образ контейнера.*\n0\.93b → 0\.92b/);
  assert.deepEqual(calls.at(-2),{action:'check',args:{verify_source:true,release:history}});
  const accepted=calls.at(-1).args;
  assert.equal(accepted.downgrade,true);assert.equal(accepted.previous,a);assert.equal(accepted.target,b);
  assert.deepEqual(accepted.release,history);
  assert.equal(await p.evaluate(()=>sessionStorage.getItem('uvpnc.ax3.image.v1')),null);
  await p.setViewportSize({width:360,height:800});
  assert(await p.locator('#components').evaluate(root=>root.scrollWidth<=root.clientWidth+1));
  await p.setViewportSize({width:1165,height:940});
  await choose.selectOption('');
  calls.length=0;
  assert.equal(await p.locator('#pkg-upgrades').count(),0);
  assert(!/Локальные обновления|Других сборок нет|uvpnc-updates/.test(await p.locator('#components').innerText()));
  assert(await op('mihomo','restart').isEnabled());
  await op('mihomo','restart').click();
  await p.getByText('Ядро перезапущено без смены версии',{exact:true}).waitFor();
  await p.getByRole('button',{name:'Проверить доступные версии'}).click();
  await op('panel','github').waitFor();
  assert.match(await core.locator('select option:checked').innerText(),/0.81b.*UPX/);
  catalog.cache.errors={uvpnc:'DNS не вернул доступный публичный адрес GitHub'};
  catalog.cache.verified_at={uvpnc:1};
  await p.reload();
  await op('panel','github').waitFor();
  assert.match(await panel.locator('select option:checked').innerText(),/Сохранённые данные/);
  assert.match(await p.locator('#components .warn').first().innerText(),/Universal VPN Core.*DNS/);
  assert(await op('panel','github').isEnabled());
  catalog.cache.errors={};
  catalog.cache.uvpnc={...release,component_updates:false};
  await p.reload();
  await panel.waitFor();
  assert.match(await panel.locator('select option:checked').innerText(),/Только образ/);
  assert.equal(await op('panel','github').count(),0);
  assert.equal(await op('mihomo','github').count(),0);
  catalog.cache.uvpnc=release;
  await p.reload();
  await op('panel','github').waitFor();
  assert.doesNotMatch(await panel.locator('select option:checked').innerText(),/Сохранённые данные/);
  await actionLabel('panel','Обновиться',true);
  await actionLabel('mihomo','Обновиться',true);
  assert.equal(await core.locator('option[value^="git:"]').count(),0);
  assert.equal(await core.locator('option').count(),1);
  // The same upstream version can represent different patched binaries.
  const older={...release,version:'0.8b',tag:'v0.8b',downgrade:true,mihomo:'8'.repeat(64),manifest:'6'.repeat(64)};
  catalog.mihomo_builds=[{...release,tag:'v0.805b',version:'0.805b'},older,
    {...older,tag:'v0.801b',version:'0.801b',patched_core:false,mihomo:'1'.repeat(64)},
    {...older,tag:'v0.802b',version:'0.802b',component_updates:false,mihomo:'2'.repeat(64)}];
  await p.reload();
  await op('mihomo','github').waitFor();
  assert.deepEqual(await core.locator('option').evaluateAll(opts=>opts.map(o=>o.value)),['uvpnc:v0.81b','uvpnc:v0.8b']);
  await core.locator('select').selectOption('uvpnc:v0.8b');
  await actionLabel('mihomo','Понизить версию');
  await op('mihomo','github').click();
  await op('mihomo','rollback').waitFor();
  assert.deepEqual(calls.at(-1),{action:'github',args:{component:'mihomo',tag:older.tag,current:b,digest:older.mihomo,manifest:older.manifest,downgrade:true}});
  assert.equal(await op('mihomo','github').count(),0);
  assert.match(await core.locator('option:checked').innerText(),/Установлено/);
  await op('mihomo','rollback').click();
  await op('mihomo','github').waitFor();
  delete supervisor.items[1].previous;
  await p.reload();
  await op('mihomo','github').waitFor();
  await core.locator('select').selectOption('uvpnc:v0.81b');
  fail=true;await op('mihomo','github').click();
  await p.getByText('Invalid checksum',{exact:true}).waitFor();
  assert.equal(await op('mihomo','rollback').count(),0);
  assert.match(prompts.at(-1),/RAM-диск.*питание/);
  fail=false;await op('mihomo','github').click();
  await op('mihomo','rollback').waitFor();
  assert.deepEqual(calls.at(-1),{action:'github',args:{component:'mihomo',tag:release.tag,current:b,digest:d,manifest:release.manifest}});
  assert.equal(await op('panel','rollback').count(),0);
  await op('mihomo','rollback').click();
  await op('mihomo','github').waitFor();
  assert.deepEqual(calls.at(-1),{action:'rollback',args:{component:'mihomo',rollback:true,current:d,digest:b}});
  await Promise.all([p.waitForEvent('load'),op('panel','github').click()]);
  await op('panel','rollback').waitFor();
  assert.deepEqual(calls.at(-1),{action:'github',args:{component:'panel',tag:release.tag,current:a,digest:c,manifest:release.manifest}});
  await p.setViewportSize({width:360,height:800});
  assert(await p.locator('#components').evaluate(root=>root.scrollWidth<=root.clientWidth+1));
  await Promise.all([p.waitForEvent('load'),op('panel','rollback').click()]);
  await op('panel','github').waitFor();
  assert.equal(calls.at(-1).args.digest,a);
  // The RouterOS script finished after the catalog was rendered.
  const count=calls.length;
  supervisor.items[0].next='e'.repeat(64);
  await op('panel','github').click();
  await p.getByText('Подготовлена другая сборка. Сверьте SHA-256 перед установкой.',{exact:true}).first().waitFor();
  assert.equal(calls.length,count);
  await op('panel','install').waitFor();
  assert.match(await panel.locator('select option:checked').innerText(),/SHA-256 e{12}/);
  delete supervisor.items[0].next;
  await p.reload();
  await op('panel','github').waitFor();
  supervisor.items[0].next=c;
  await Promise.all([p.waitForEvent('load'),op('panel','github').click()]);
  assert.equal(calls.length,count+1);
  assert.deepEqual(calls.at(-1),{action:'install',args:{component:'panel',rollback:false,current:a,digest:c}});
  assert.match(prompts.at(-1),/Установить подготовленную сборку.*\n.*0\.81b/);
  await op('panel','rollback').waitFor();
  await Promise.all([p.waitForEvent('load'),op('panel','rollback').click()]);
  await op('panel','github').waitFor();
  supervisor.items[0].next=c;
  catalog.cache.errors={apk:'Превышено время ожидания APK'};
  await p.reload();
  await op('panel','install').waitFor();
  assert(await op('panel','install').isEnabled());
  assert.equal(await panel.locator('select option').count(),1);
  assert.match(await panel.locator('select option:checked').innerText(),/Подготовленная сборка · 0\.81b/);
  await p.getByText(/Можно установить подготовленную сборку панели без обновления пакетов Alpine/).first().waitFor();
  assert.equal(await op('panel','github').count(),0);
  // A partial .next pair must not silently block later GitHub downloads.
  delete supervisor.items[0].next;
  supervisor.items[0].stages=[{scope:'disk',token:d,digest:b}];
  supervisor.issues=[{code:'CMP_INCOMPLETE',scope:'disk',component:'panel',blocking:true,
    message:'Нет контрольной суммы.',action:'Завершите копирование.',message_en:'Checksum missing.',action_en:'Finish copying.'}];
  await p.reload();
  await op('panel','isolate').waitFor();
  assert(await op('panel','github').isDisabled());
  assert.match(await panel.innerText(),/CMP_INCOMPLETE.*Нет контрольной суммы/);
  const repairs=calls.length;
  // The error text appears before nativeChange's final catalog read.
  // Wait for that second status response before changing the fixture or
  // retrying, so the simulated file swap happens against a stable UI.
  async function checkAndRefresh(action){
    let remaining=2;
    const refreshed=p.waitForResponse(r=>{
      if(!r.url().endsWith('/api/native/run')||r.request().method()!=='POST')return false;
      const body=r.request().postDataJSON();
      return body.module==='upgrade'&&body.action==='status'&&--remaining===0;
    });
    await op('panel',action).click();
    await (await refreshed).finished();
  }
  await checkAndRefresh('recheck');
  await p.locator('#packages .negative').filter({hasText:'CMP_INCOMPLETE'}).waitFor();
  assert.equal(calls.length,repairs);
  supervisor.items[0].stages[0].token=c;
  await checkAndRefresh('isolate');
  await p.locator('#packages .negative').filter({hasText:'CMP_CHANGED'}).waitFor();
  assert.equal(calls.length,repairs);
  await op('panel','isolate').click();
  await p.getByText(/Файлы отложены.*held-panel-123/).waitFor();
  assert.match(prompts.at(-1),/Место не освободится/);
  assert.deepEqual(calls.at(-1),{action:'isolate',args:{component:'panel',scope:'disk',token:c,current:a,confirm:true}});
  assert.equal(calls.length,repairs+1);
  // Return a locally modified panel to the exact official build, only after
  // verification of the manifest and explicit confirmation of both hashes.
  catalog.installed.panel=release.version;
  catalog.cache.uvpnc={...release,manifest:d};
  await p.reload();
  await op('panel','github').waitFor();
  assert.match(await panel.innerText(),/Локальная сборка.*SHA-256 отличается/);
  assert.match(await op('panel','github').innerText(),/Вернуть официальную/);
  await actionLabel('panel','Вернуть официальную');
  fail=true;
  await op('panel','github').click();
  await p.getByText('Invalid checksum',{exact:true}).waitFor();
  assert.equal(calls.at(-1).args.reinstall,true);
  assert.equal(calls.at(-1).args.manifest,d);
  assert(prompts.at(-1).includes(a)&&prompts.at(-1).includes(c));
  fail=false;catalog.installed.panel='0.8b';catalog.cache.uvpnc=release;
  assert(await op('panel','github').isEnabled());
  assert.equal(await op('panel','isolate').count(),0);
  await p.goto('https://panel.test/?tab=queue');
  await p.locator('#queue tbody tr').filter({hasText:'Частично'}).waitFor();
  await p.locator('#queue select[aria-label="Состояние операций"]').selectOption('partial');
  assert.equal(await p.locator('#queue tbody tr').count(),1);
  await p.locator('#queue tbody details summary').click();
  await p.getByText('Не удалось проверить Universal VPN Core',{exact:true}).waitFor();
  await p.locator('#language-toggle').click();
  const memoryError='Xray · Недостаточно ОЗУ для установки компонента. Нужно 27 МиБ с резервом 12 МиБ, доступно 23 МиБ. Операция остановлена.';
  assert.match(await p.evaluate(w=>window.uiText(w),memoryError),/Xray · Not enough memory.*27 MiB.*12 MiB.*23 MiB/);
  assert.equal(await p.evaluate(()=>window.uiText('Загрузка архива на RAM-диск')),'Downloading archive to RAM disk');
  assert.deepEqual(errors,[]);
  console.log('PASS native GitHub, hidden local block, separate installs and rollback, restart, bad transfer, local staging and mobile')
 }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
