// Real scrollable editors, isolated data. No writes or external requests.
'use strict';
const assert=require('node:assert/strict');
const path=require('node:path');
const {chromium}=require('playwright');
const source=path.join(__dirname,'rust','src');
const id='0000000000000001';
const targets=['SELECTOR','DIRECT','TRANSIT','REJECT'].map(value=>({value,label:value}));
const initial={
  active:id,revision:1,pending:false,preferred:'DIRECT',channel:'DIRECT',
  scenarios:[{id,name:'Scenario',custom:true}],nodes:[],subs:[],traffic:{},vpn:{},automation:{},
  network:{targets,clients:[],hosts:[],groups:[],zones:[],routes:[],rules:[],providers:[]},
  targets,settings:{fallback:'inherit',mode:'fake-ip',upstreams:['8.8.8.8'],rules:[]},
  source_rules:[...Array.from({length:36},(_,i)=>'DOMAIN,news'+i+'.test,DIRECT'),'MATCH,SELECTOR']
};

async function checkScroll(footer,section){
  const pos=await footer.evaluate(async foot=>{
    const dlg=foot.closest('dialog'),card=foot.closest('.dialog-card');
    const header=card.querySelector('.au-head');
    const max=dlg.scrollHeight-dlg.clientHeight;
    const at=(x,y)=>document.elementFromPoint(x,y);
    const hittable=el=>{
      const r=el.getBoundingClientRect();
      return el.contains(at(r.x+r.width/2,r.y+r.height/2))
    };
    const seen=[];
    for(const fraction of [.5,1]){
      dlg.scrollTop=max*fraction;
      await new Promise(resolve=>requestAnimationFrame(resolve));
      const b=foot.getBoundingClientRect(),c=card.getBoundingClientRect();
      const last=[...card.querySelectorAll('input,select,textarea,button')]
        .filter(el=>el.checkVisibility()&&!foot.contains(el)&&!header?.contains(el)).at(-1);
      const mid=b.x+b.width/2;
      seen.push({
        scroll:dlg.scrollTop,max,
        buttons:[...foot.querySelectorAll('button')].filter(el=>el.getClientRects().length).map(hittable),
        gap:innerHeight-b.bottom,edge:foot.contains(at(mid,innerHeight-3)),
        top:!header||header.contains(at(mid,3)),
        last:last&&last.getBoundingClientRect().bottom<=b.top+1&&hittable(last),
        outer:innerHeight-c.bottom
      })
    }
    return seen
  });
  const [middle,end]=pos;
  assert(middle.scroll>0&&middle.scroll<middle.max,section+' must scroll');
  assert(Math.abs(middle.gap)<=1&&middle.edge,section+' form visible below footer, gap '+middle.gap);
  assert(middle.top,section+' content visible above sticky header');
  for(const sample of pos)assert(sample.buttons.length>=2&&sample.buttons.every(Boolean),section+' buttons obstructed');
  assert(Math.abs(end.scroll-end.max)<=1&&end.outer>=1,section+' bottom of card unreachable');
  assert(end.last,section+' last form control obstructed at bottom')
}

async function main(){
  const browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,
    args:['--disable-background-networking','--host-resolver-rules=MAP * ~NOTFOUND']});
  try{
    for(const [width,height,deviceScaleFactor] of [[1280,480,1.25],[360,540,1]]){
      const page=await browser.newPage({offline:true,serviceWorkers:'block',viewport:{width,height},deviceScaleFactor});
      page.setDefaultTimeout(5000);
      const errors=[];
      page.on('pageerror',err=>errors.push(err.message));
      await page.addInitScript(()=>{window.EventSource=class{close(){}}});
      await page.route('**/*',r=>{
        const url=new URL(r.request().url()),u=url.pathname;
        if(url.host!=='panel.test')return r.abort();
        if(u==='/'||/^\/assets\/[\w-]+\.(js|css)$/.test(u))
          return r.fulfill({path:path.join(source,u==='/'?'native.html':path.basename(u))});
        if(u==='/api/native/status')return r.fulfill({json:initial});
        if(u==='/api/lab/status')return r.fulfill({json:{status:'ready',mihomo_count:1}});
        if(u==='/api/dashboard')return r.fulfill({json:{system:{},now:1}});
        errors.push(u);return r.abort()
      });
      for(const [tab,add,selector] of [
        ['scenarios',null,'#scenario-editor .sr-save'],
        ['vpn','Добавить подписку','.v-dlg .v-buttons'],
        ['balancers','Добавить балансировщик','.au-dialog .au-foot']
      ]){
        await page.goto('https://panel.test/?tab='+tab);
        const open=add?page.getByRole('button',{name:add,exact:true}):page.locator('#scenarios-list .editor-link');
        await open.click();
        if(tab==='vpn')await page.locator('.v-dlg summary').filter({hasText:'Источники GeoDAT'}).click();
        const foot=page.locator(selector+':visible');
        await checkScroll(foot,tab+' '+width);
        await foot.getByRole('button',{name:'Отмена',exact:true}).click();
        await foot.waitFor({state:'hidden'})
      }
      assert.deepEqual(errors,[]);
      await page.close()
    }
    console.log('PASS dialog scroll, scenario/VPN/balancer, sticky edges, buttons, last fields, desktop 125% DPR and mobile')
  }finally{await browser.close()}
}
main().catch(e=>{console.error(e);process.exitCode=1});
