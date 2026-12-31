// Run with Node and Playwright installed. All panel and API URLs are fulfilled locally.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const fs=require('node:fs');
const {chromium}=require('playwright');
const root=path.join(__dirname,'rust','src');
const initial={ip:'10.7.6.10',gateway:'10.7.6.9',cidr:'10.7.6.10/29',network:'10.7.6.8/29',bridge:'10.7.6.9/29',managed:true};
const target={ip:'192.168.248.1',gateway:'192.168.248.2',cidr:'192.168.248.1/30',network:'192.168.248.0/30',bridge:'192.168.248.2/30'};
const conflict='Подсеть пересекается с сетью RouterOS. Укажите другой адрес';
const file=name=>path.join(root,name);
const chrome=process.env.CHROME_BIN;
async function main(){
  const browser=await chromium.launch({headless:true,...(chrome?{executablePath:chrome}:{})});
  try{
    const page=await browser.newPage({viewport:{width:1280,height:840}});
    page.setDefaultTimeout(6000);
    const errors=[],calls=[];
    let namesReport;
    page.on('pageerror',e=>{errors.push(e.message);console.error(e.stack)});
    await page.addInitScript(()=>{window.EventSource=undefined});
    let veth={...initial,change:{state:'idle',id:''}},offline=false,applyMode='accepted';
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url()),resource=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(resource==='/')return r.fulfill({path:file('native.html'),contentType:'text/html; charset=utf-8'});
      if(/^\/assets\/[\w-]+\.(js|css)$/.test(resource)){
        const src=file(path.basename(resource));
        assert.ok(fs.existsSync(src),src);
        return r.fulfill({path:src,contentType:resource.endsWith('.js')?'application/javascript; charset=utf-8':'text/css'});
      }
      const reply=json=>r.fulfill({json});
      if(resource==='/api/native/status'){
        if(offline)return r.abort('failed');
        return reply({veth,active:'one',revision:4,settings:{mode:'redir-host'},scenarios:[{id:'one',name:'test'}],network:{groups:[],zones:[],clients:[],hosts:[],routes:[],targets:[]},router_configured:true,published_scenario_capture:true})
      }
      if(resource==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(resource==='/api/dashboard')return reply({system:{},resources:[]});
      if(resource==='/api/native/run'){
        const {action,module,args}=r.request().postDataJSON();
        if(action.startsWith('profile-')){
          calls.push({action,module,args});
          if(action==='profile-check')return reply({ok:true,phase:'preview',token:'snapshot',manual:true,version:'0.97b'});
          if(action==='profile-prepare'){
            assert.deepEqual(args,{confirm:true,token:'snapshot'});
            veth.profile_pending=true;
          }
          return reply({ok:true,phase:'ready',command:'confirmed-job'});
        }
        if(action==='router_audit')return reply({ok:true,checked:4,changes:[],profile:namesReport});
        if(action.startsWith('veth-')){
          calls.push({action,module,args});
          if(action==='veth-check'){
            if(args.cidr.startsWith('10.1.1.'))return reply({ok:false,message:conflict});
            const candidate=args.cidr===veth.cidr?veth:target;
            return reply({current:veth,target:{...candidate,gateway:args.gateway||candidate.gateway},before_profile:veth.profile,profile:args.profile,token:'check-only',manual:applyMode==='manual'})
          }
          if(action==='veth-apply'){
            if(applyMode==='reject')return reply({ok:false,message:conflict});
            veth={...veth,change:{id:'job-'+calls.length,state:'pending',manual:applyMode==='manual'}};
            if(applyMode==='lost')return r.abort('failed');
            return reply({pending:true,id:veth.change.id,manual:veth.change.manual})
          }
          if(action==='veth-cancel'){
            assert.equal(args.id,veth.change.id);
            veth={...initial};
            return reply({ok:true})
          }
        }
        return reply({zones:[],rows:[],total:0,results:[],entries:[]})
      }
      return reply({})
    });
    const text=async (selector,value)=>page.locator(selector).filter({hasText:value}).first().waitFor({state:'visible'});
    const click=(selector,label)=>page.locator(selector).getByRole('button',{name:label,exact:true}).click();
    const modal='#veth-editor';
    const fill=async(cidr,gateway='')=>{
      await page.locator(modal+' [name=cidr]').fill(cidr);
      await page.locator(modal+' [name=gateway]').fill(gateway);
      await click(modal,'Проверить сеть')
    };
    const activate=()=>click(modal,'Подтвердить смену сети');
    const sync=()=>page.evaluate(()=>refresh(true));
    const show=()=>click('#core-veth','Изменить сеть');
    const jobs=()=>calls.filter(x=>x.action==='veth-apply');
    await page.goto('http://panel.test/?tab=quick-setup');
    await text('#wizard',initial.network);await text('#wizard-topology',initial.ip);
    await click('#wizard','Изменить сеть');
    for(const [cidr,gw] of [['1.2.3.4/24',''],['172.16.0.1/11',''],['10.1.1.2/31',''],['192.168.0.0/16',''],['192.168.1.3/30',''],['10.0.0.1/24','10.0.0.1'],['10.0.0.1/24','10.0.2.3'],['10.0.0.1/24','10.0.0.0'],['10.1.2.3/24','not an IP']]){
      await fill(cidr,gw);
      await page.locator(modal+' [role=alert]').waitFor({state:'visible'});
    }
    assert.equal(calls.length,0);
    await fill('10.1.1.12/24');await text(modal,conflict);
    await fill(target.cidr);await text(modal,target.gateway);await text(modal,'временно недоступны');
    await click(modal,'Назад');assert.equal(jobs().length,0);
    await fill(target.cidr);await text(modal,target.network);
    await sync();assert.equal(await page.locator(modal+'[open]').count(),1);
    applyMode='reject';await activate();await text(modal,conflict);
    assert.deepEqual(jobs()[0],{module:'system',action:'veth-apply',args:{cidr:target.cidr,gateway:target.gateway,token:'check-only'}});
    await click(modal,'Отмена');
    await page.locator('#sections [data-page=core]').click();
    await text('#core-veth',initial.cidr);await show();
    applyMode='accepted';await fill(target.cidr);
    await activate();await text('#veth-progress','Ожидаем подтверждения');
    assert.ok(await page.locator('#core-veth button').isDisabled());
    assert.equal(await page.evaluate(()=>JSON.stringify(sessionStorage).includes('check-only')),false);
    const pending=veth;
    veth={...initial,change:{id:'stale',state:'applied'}};
    await sync();await text('#veth-progress','Ожидаем подтверждения');
    offline=true;await page.reload();await text('#veth-progress','восстановления связи');
    veth={...pending,...target,change:{...pending.change,state:'applied'}};offline=false;
    await text('#veth-progress','Сеть VETH изменена');await text('#core-veth',target.cidr);
    assert.equal(jobs().length,2);
    await page.locator('#sections [data-page=quick-setup]').click();
    await text('#wizard-topology',target.ip);await text('#wizard-topology',target.gateway);
    await page.locator('#sections [data-page=dns]').click();await text('#dns-extra','Локальные зоны RouterOS');
    assert.ok((await page.locator('#dns-extra').textContent()).includes(target.gateway));
    await page.locator('#sections [data-page=routes]').click();await text('#routes',target.ip);
    await page.locator('#sections [data-page=core]').click();
    veth={...initial};await sync();await show();
    applyMode='lost';await fill(target.cidr,target.gateway);await activate();
    await text('#veth-progress','Ожидаем подтверждения');
    veth.change={...veth.change,state:'failed',message:conflict};
    await text('#veth-progress',conflict);await text('#core-veth',initial.cidr);
    assert.equal(jobs().length,3);
    await show();
    await fill(initial.cidr,'10.7.6.11');
    await text(modal,'10.7.6.9 → 10.7.6.11');
    assert.deepEqual(calls.at(-1).args,{cidr:initial.cidr,gateway:'10.7.6.11'});
    await click(modal,'Отмена');
    assert.equal(jobs().length,3);
    const saved=veth;
    applyMode='manual';veth={...initial};await sync();await show();
    await fill(target.cidr);await text(modal,'Планировщик RouterOS отключён');
    await activate();
    await text('#veth-progress','/system script run uvpn-main-veth-change');
    await click('#veth-progress','Отменить заявку');
    await page.locator('#veth-progress').waitFor({state:'hidden'});
    assert.equal(calls.filter(x=>x.action==='veth-cancel').length,1);
    await text('#core-veth',initial.cidr);
    const profile={container:'office-vpn',veth:'vpn-eth',bridge:'office-br',mount:'files',env:'config',lan:'users',user:'panel-rest'};
    veth={...initial,profile,profile_managed:true};await sync();
    await click('#core-veth','Настройки контейнера');
    await page.locator(modal+' [name=bridge]').fill('new-bridge');
    await click(modal,'Проверить и настроить');
    await text(modal,'office-br → new-bridge');
    assert.equal(calls.at(-1).action,'veth-check');
    await click(modal,'Отмена');
    veth=saved;await sync();
    await page.locator('#language-toggle').click();
    await text('#core-veth','The subnet overlaps');
    await page.setViewportSize({width:375,height:720});
    await click('#core-veth','Change network');await text(modal,'Container IPv4 / prefix');
    assert.equal(await page.locator(modal).evaluate(e=>e.scrollWidth<=e.clientWidth),true);
    await page.keyboard.press('Escape');
    veth={...initial,managed:false};await sync();
    await text('#core-veth','read-only');assert.equal(await page.locator('#core-veth button').count(),0);
    veth={...initial,profile,profile_managed:true};applyMode='accepted';await sync();
    await click('#core-veth','Container settings');
    assert.equal(await page.locator(modal+' input').count(),9);
    assert.equal(await page.locator(modal).evaluate(e=>e.scrollWidth<=e.clientWidth),true);
    const type=(name,value)=>page.locator(modal+' input[name="'+name+'"]').fill(value);
    const before=calls.length;
    await type('mount','bad name');await click(modal,'Check and configure');
    await text(modal,'Check the names');assert.equal(calls.length,before);
    await type('mount','new-mount');await type('veth','office-br');await click(modal,'Check and configure');
    await text(modal,'must differ');assert.equal(calls.length,before);
    await type('veth','vpn-eth');await type('container','');
    await click(modal,'Check and configure');
    await text(modal,'office-vpn → universal-vpn-core');
    await text(modal,'files → new-mount');
    assert.equal(await page.locator(modal+' .veth-preview .spread').count(),2);
    const proposed={...profile,container:'universal-vpn-core',mount:'new-mount'};
    assert.deepEqual(calls.at(-1).args.profile,proposed);
    await click(modal,'Apply and restart');
    assert.deepEqual(jobs().at(-1).args.profile,proposed);
    veth={...veth,profile:proposed,change:{...veth.change,state:'applied'}};
    await sync();await text('#veth-progress','Container settings changed');
    namesReport={matches:true,rows:[{key:'bridge',expected:'office-br',actual:'office-br',match:true}]};
    await page.click('#router-audit');await text('#core-router-check','Names match the installation profile');
    namesReport={matches:false,repairable:false,rows:[{key:'bridge',expected:'office-br',actual:null,match:false}]};
    await page.click('#router-audit');await text('#core-router-check','Missing or ambiguous');
    assert.ok(await page.locator('#router-repair').isDisabled());
    namesReport={matches:false,repairable:true,token:'server-side-proof',
      rows:[{key:'bridge',expected:'office-br',actual:'drift-br',match:false}]};
    await page.click('#router-audit');await text('#core-router-check','drift-br');
    await page.click('#router-repair');await text('dialog[open]','drift-br → office-br');
    await click('dialog[open]','Restore names');
    await page.locator('dialog[open]').waitFor({state:'hidden'});
    assert.deepEqual(jobs().at(-1).args,{repair_token:'server-side-proof'});
    veth={...veth,change:{...veth.change,state:'applied'}};await sync();
    veth={...initial,profile,profile_managed:false};await sync();
    await click('#core-veth','Container settings');
    assert.equal(await page.locator(modal+' input[name=env]').evaluate(n=>n.readOnly),true);
    assert.equal(await page.locator(modal+' input[name=cidr]').evaluate(n=>n.readOnly),false);
    await click(modal,'Update RouterOS components');
    await click(modal,'Prepare command');
    const command=page.locator(modal+' .profile-terminal');
    assert.equal(await command.inputValue(),'confirmed-job');
    await click(modal,'Copy command');
    assert.equal(await command.inputValue(),'confirmed-job');
    await page.keyboard.press('Escape');
    await sync();
    await click('#core-veth','Container settings');
    assert.equal(await command.inputValue(),'confirmed-job');
    assert.equal(calls.filter(x=>x.action==='profile-prepare').length,1);
    await page.keyboard.press('Escape');
    veth={...initial,profile,profile_managed:true};await sync();
    await click('#core-veth','Container settings');
    assert.equal(await command.count(),0);
    assert.deepEqual(errors,[]);
    console.log('VETH UI OK: shared editor, validation, conflict retry, confirmation, canonical gateway, reconnect, failed change, dynamic addresses, mobile, RU/EN, legacy');
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
