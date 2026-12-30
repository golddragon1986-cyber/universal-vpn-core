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
  network:{route_start:1,route_owners:[0,1,-1],targets,clients:[{id:'pc',address:'10.0.0.35',route:'SCENARIO:'+B+':DIRECT',enabled:true}],hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]},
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
const sets=['blocked-from-ru','blocked-for-ru'];
function blocked(withExclusions){
  const rules=sets.map(name=>withExclusions
    ?{type:'AND',payload:'((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(RULE-SET,'+name+'))',target:'SELECTOR'}
    :{type:'RULE-SET',payload:name,target:'SELECTOR'});
  return {...initial,settings:{...settings,fallback:'DIRECT'},scenarios:[{id:A,builtin:true,kind:'blocked',name:'Blocked'}],
    scenario_geo:sets.map(key=>({key,preset:true,kind:'domain'})),
    network:{...initial.network,route_start:3,route_owners:[2,3,4,5,6],providers:sets},
    source_rules:sets.map(k=>'RULE-SET,'+k+',SELECTOR').concat('MATCH,DIRECT'),
    rules:[...Array(8).fill({type:'MATCH',payload:'',target:'DIRECT'}),...rules,{type:'MATCH',payload:'',target:'DIRECT'}]};
}
const step=(key,index,guard=true)=>({index,table:'',scenario_id:A,target:'SELECTOR',
  kind:guard?'AND':'RuleSet',payload:guard?'((NOT,(!(RuleSet,RU-BLOCKED-EXCLUDED))) && (RuleSet,'+key+'))':key});
const flows={total:2,rows:sets.map((key,i)=>({id:'c'+i,network:'tcp',source:'192.0.2.1',source_port:4000+i,
  host:'site'+i+'.test',port:443,download:42,upload:14,chain:['SELECTOR'],path:[step(key,i+9)]}))};

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width:1366,height:840}});
    page.setDefaultTimeout(5000);
    const errors=[];
    let current=initial;
    page.on('pageerror',err=>errors.push(err.message));
    await page.addInitScript(()=>{window.EventSource=class{close(){}}});
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url()),p=u.pathname;
      if(u.host!=='panel.test')return r.abort();
      if(p==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(p))
        return r.fulfill({path:path.join(source,p==='/'?'native.html':path.basename(p))});
      const reply=json=>r.fulfill({json});
      if(p==='/api/native/status')return reply(current);
      if(p==='/api/lab/status')return reply({status:'ready',mihomo_count:1});
      if(p==='/api/dashboard')return reply({system:{},now:1});
      if(p==='/api/native/run'){
        const {action,module,args}=r.request().postDataJSON();
        if(module==='diagnostics'&&args.stage==='last')return reply({report:null});
        if(module==='diagnostics'&&action==='connections')return reply(flows);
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
    assert.equal(await page.locator('output#sr-choose').getAttribute('data-scenario'),A);
    await page.locator('#sr-client').selectOption('pc');
    await page.locator('#sr-rule-body').waitFor();
    assert.equal(await page.locator('#sr-choose').getAttribute('data-scenario'),B);
    assert.equal(await page.locator('#sr-choose').innerText(),'Provider · Same name');
    await page.locator('#rule-table .sr-link[data-origin=profile]').first().click();
    await detail.waitFor();
    assert.equal(await page.evaluate(()=>draftEdit.key),B);
    assert.equal(await page.evaluate(()=>state.revision),7);
    await close();
    current=blocked(true);
    await page.goto('https://panel.test/?tab=diagnostics');
    await page.locator('#diag-monitor').click();
    for(let i=0;i<sets.length;i++){
      const row=page.locator('tr[data-flow="c'+i+'"]');
      const rule=row.locator('td').nth(2);
      const title=i?'Сайты, ограничивающие доступ из России':'Сайты, заблокированные в России';
      await rule.locator('button.editor-link').waitFor();
      assert.match(await rule.innerText(),new RegExp(title));
      assert.doesNotMatch(await rule.innerText(),/RU-BLOCKED-EXCLUDED/);
      await row.getByRole('button',{name:'Путь'}).click();
      assert.match(await page.locator('#diag-detail').innerText(),/RU-BLOCKED-EXCLUDED/);
      await rule.locator('button.editor-link').click();
      await detail.waitFor();
      assert.match(await detail.locator('h2,h3').first().textContent(),new RegExp(String(i+1)));
      assert(!await page.locator('#editor-error').isVisible());
      await close();
    }
    for(const bad of [step(sets[1],9),step(sets[0],10),{...step(sets[0],9),target:'DIRECT'},
      {...step(sets[0],9),payload:step(sets[0],9).payload.replace('EXCLUDED','OTHER')}]){
      assert.equal(await open(A,bad),false);
      await close();
    }
    current=blocked(false);
    flows.rows[1].path=[step(sets[1],10,false)];
    flows.rows.push({...flows.rows[1],id:'short-or',path:[{scenario_id:A,table:'',index:5,kind:'OR',
      payload:'((DomainSuffix,service.test) || (DomainSuffix,another.test) || …',target:'SELECTOR'}]});
    flows.total=flows.rows.length;
    await page.reload();
    await page.locator('#diag-monitor').click();
    const stale=page.locator('tr[data-flow="c0"] td:nth-child(3)');
    await stale.waitFor();
    assert.equal(await stale.locator('.editor-link').count(),0);
    assert.match(await stale.innerText(),/blocked-from-ru · С исключениями/);
    const partial=page.locator('tr[data-flow="short-or"] td:nth-child(3)');
    assert.match(await partial.innerText(),/service\.test · …/);
    assert.equal(await partial.locator('.editor-link').count(),0);
    const fresh=page.locator('tr[data-flow="c1"] td:nth-child(3) button.editor-link');
    await fresh.click();
    await detail.waitFor();
    assert.match(await detail.locator('h2,h3').first().textContent(),/2/);
    await close();
    // Both rows were compiled from the same type. The original decision now
    // points at a different index and its old text no longer matches either.
    const first='a'.repeat(32), second='b'.repeat(32), removed='f'.repeat(32);
    current.rule_keys={rows:[first,second],extra:[]};
    current.rule_book={
      [first]:{origin:'rows',scenario:A,index:0,name:'First set'},
      [second]:{origin:'rows',scenario:A,index:1,name:'Renamed second set'}
    };
    current.traffic={rules:{AND:{download:80000,upload:0}},rule_ids:{
      [first]:{download:111,upload:0},[second]:{download:222,upload:0},
      [removed]:{download:333,upload:0}
    }};
    flows.rows[0].path=[{...step(sets[0],9),rule_uid:second}];
    flows.rows[1].path=[{...step(sets[1],10,false),rule_uid:removed}];
    await page.reload();
    await page.locator('#diag-monitor').click();
    const pinned=page.locator('tr[data-flow="c0"] td:nth-child(3) button.editor-link');
    await pinned.waitFor();
    assert.match(await pinned.innerText(),/Renamed second set/);
    assert.equal(await fresh.count(),0,'deleted ID must not fall back to current index');
    await pinned.click();
    await detail.waitFor();
    assert.match(await detail.locator('h2,h3').first().textContent(),/2/);
    await detail.evaluate(e=>e.close());
    await page.getByRole('button',{name:'Выше · правило 2',exact:true}).click();
    await page.waitForFunction(()=>readSettings().rule_keys.rows[0]==='b'.repeat(32));
    assert.deepEqual(await page.evaluate(()=>checkedSettings(readSettings(),true).rule_keys.rows),[second,first]);
    await close();
    await page.goto('https://panel.test/?tab=overview');
    await page.locator('#usage-kind').selectOption('rule_ids');
    await page.locator('#usage-table .editor-link').first().waitFor();
    assert.equal(await page.locator('#usage-table .editor-link').count(),2);
    const totals=await page.locator('#usage-table').innerText();
    assert.match(totals,/111/);assert.match(totals,/222/);assert.match(totals,/333/);
    assert.doesNotMatch(totals,/AND/);
    await page.locator('#usage-table .editor-link').filter({hasText:'Renamed second set'}).click();
    await detail.waitFor();
    assert.match(await detail.locator('h2,h3').first().textContent(),/2/);
    await close();
    assert.deepEqual(errors,[]);
    console.log('PASS scenario rule links, disabled + expanded rows, services, personal paths, fallback, stale and unsaved guards');
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
