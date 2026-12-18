// Playwright. Isolated native panel, no genuine subscription or network I/O.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const A='0000000000000001',B='0000000000000002';
const targets=['SELECTOR','DIRECT','TRANSIT','REJECT'].map(value=>({value,label:value}));
const settings={fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]};
const initial={
  active:A,revision:7,pending:false,preferred:'DIRECT',channel:'DIRECT',
  scenarios:[{id:A,name:'Same name',kind:'blocked',custom:true},
    {id:B,name:'Same name',profile:'profile-b',subscription:'Provider'}],
  personal:{[B]:{name:'Same name',channels:['CHANNEL-red'],profile:'profile-b'}},
  nodes:[{name:'profile-b',profile:true,subscription_id:'sub',label:'Provider',enabled:true,scenario_id:B}],
  network:{route_start:1,route_owners:[0,1,-1],targets,clients:[],hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]},
  targets,subs:[],traffic:{},vpn:{},automation:{},
  source_rules:['DOMAIN-SUFFIX,a.test,DIRECT','DOMAIN-SUFFIX,b.test,DIRECT','MATCH,TRANSIT'],
  settings:{...settings,rules:[{type:'DOMAIN',payload:'extra.test',target:'SELECTOR'}],
    legacy:{document:{profile:{fallback:'TRANSIT'},rules:[
      {id:'disabled',name:'Disabled',enabled:false,domains:['off.test'],target:'DIRECT'},
      {id:'news',name:'News',enabled:true,domains:['a.test','b.test'],target:'DIRECT'}
    ]}}}
};
const preview={targets,panel_rules:{before:true,after:true},settings,
  source_rules:['DOMAIN,first.test,DIRECT',...Array.from({length:44},(_,i)=>'DOMAIN,news'+i+'.test,SELECTOR'),
    'AND,((NETWORK,tcp),(DST-PORT,443)),SELECTOR','DOMAIN,last.test,DIRECT','MATCH,SELECTOR']};

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1366,height:840}});
    page.setDefaultTimeout(5000);
    const errors=[];
    page.on('pageerror',err=>errors.push(err.message));
    await page.addInitScript(()=>{window.EventSource=class{close(){}}});
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url()),p=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(p==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(p))
        return r.fulfill({path:path.join(source,p==='/'?'native.html':path.basename(p))});
      const reply=json=>r.fulfill({json});
      if(p==='/api/native/status')return reply(initial);
      if(p==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(p==='/api/dashboard')return reply({system:{},now:1});
      if(p==='/api/native/run'){
        const {action,module,args}=r.request().postDataJSON();
        if(module==='scenario'&&action==='inspect'&&args.key===B)return reply(preview);
      }
      errors.push(p);return r.abort()
    });
    const panel=page.locator('#scenario-editor'),detail=page.locator('.sr-detail[open]');
    const open=(id,ref)=>page.evaluate(([id,ref])=>window.scenarioRules.openRule(id,ref),[id,ref]);
    const close=async()=>{
      await page.evaluate(()=>{document.querySelector('.sr-detail[open]')?.close();document.querySelector('#scenario-editor').close()});
    };
    await page.goto('https://panel.test/?tab=rules');
    await page.waitForSelector('#rule-table .sr-link');
    assert(await open(A,{index:7,kind:'DomainSuffix',payload:'b.test',target:'DIRECT',table:''}));
    assert.equal(await detail.locator('input').first().inputValue(),'News');
    await detail.locator('input').first().fill('Unsaved');
    assert.equal(await open(B,{line:preview.source_rules[1]}),false);
    assert.equal(await detail.locator('input').first().inputValue(),'Unsaved');
    await close();
    assert(await open(A,{id:'disabled'}));
    assert.equal(await detail.locator('input').first().inputValue(),'Disabled');
    await close();
    assert(await open(A,{index:5,kind:'Domain',payload:'extra.test',target:'SELECTOR',table:''}));
    assert.equal(await page.evaluate(()=>document.activeElement.value),'extra.test');
    await close();
    assert(await open(A,{index:8,kind:'Match',payload:'',target:'TRANSIT',table:''}));
    assert.equal(await page.evaluate(()=>document.activeElement.id),'sr-default');
    await close();
    const ref={index:45,kind:'Domain',payload:'news43.test',target:'CHANNEL-red',table:'uvpn-personal'};
    await page.evaluate(({id,ref})=>{
      document.body.append(window.editorLinks.scenarioRule(id,ref,'Test rule'));
    },{id:B,ref});
    await page.getByRole('button',{name:'Test rule'}).click();
    await detail.waitFor();
    assert.equal(await page.evaluate(()=>draftEdit.key),B);
    assert.equal(await page.locator('#draft-save').textContent(),'Сохранить и применить');
    assert.match(await detail.locator('h2,h3').first().textContent(),/44/);
    await close();
    assert(await open(B,{...ref,index:46,kind:'AND',payload:'((Network,tcp) && (DstPort,443))'}));
    assert.match(await detail.locator('h2,h3').first().textContent(),/45/);
    await close();
    for(const bad of [{...ref,index:44},{...ref,index:1,payload:'first.test',target:'DIRECT'},
      {...ref,target:'REJECT'},{...ref,payload:'changed.test'},{index:45}]){
      assert.equal(await open(B,bad),false);
      assert(await panel.isVisible());
      assert.equal(await detail.count(),0);
      assert(await page.locator('#editor-error').isVisible());
      await close();
    }
    await page.locator('#sr-choose').selectOption(B);
    await page.locator('#sr-scope .editor-link').waitFor();
    assert.equal(await page.locator('#sr-scope .editor-link').getAttribute('data-editor-id'),A);
    await page.locator('#rule-table .sr-link[data-origin=profile]').first().click();
    await detail.waitFor();
    assert.equal(await page.evaluate(()=>draftEdit.key),B);
    assert.equal(await page.evaluate(()=>state.revision),7);
    assert.deepEqual(errors,[]);
    console.log('PASS scenario rule links, disabled + expanded rows, services, personal paths, fallback, stale and unsaved guards');
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
