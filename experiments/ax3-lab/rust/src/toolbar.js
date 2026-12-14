// The toolbar shows applied channels even if another scenario is being edited.
(() => {
  'use strict';
  const panes=[$('vpn-count'),$('queue-count')];
  let trigger=null,health=[],report={},context=null;
  const manual=new Map(),checking=new Set();
  const panel=b=>$(b.getAttribute('aria-controls'));
  function close(focus=false){
    if(!trigger)return;
    const b=trigger;
    trigger=null;
    panel(b).hidden=true;
    b.setAttribute('aria-expanded','false');
    if(b.id==='queue-count')window.queuePreview(false);
    if(focus)b.focus({preventScroll:true});
  }
  window.closeToolbar=close;
  for(const b of panes){
    b.onclick=()=>{
      const opening=trigger!==b;
      close();
      if(!opening)return;
      toggleMenu(false);
      trigger=b;panel(b).hidden=false;b.setAttribute('aria-expanded','true');
      if(b.id==='queue-count')window.queuePreview(true);
      else paint();
    };
  }
  function outside(e){
    if(trigger&&!trigger.contains(e.target)&&!panel(trigger).contains(e.target))close();
  }
  document.addEventListener('click',outside,true);
  document.addEventListener('focusin',outside);
  document.addEventListener('keydown',e=>{
    if(trigger&&e.key==='Escape'&&!document.querySelector('dialog[open]')){
      e.preventDefault();close(true);
    }
  });
  const resultFor=name=>{
    const item=manual.get(name);
    if(item&&item.checked===report.checked_at)return item.ms;
    for(const step of list(report.trace)){
      const sample=step.output?.results?.[name];
      if(sample)return sample.success?sample.time_ms:-1;
    }
  };
  window.recordDelay=(name,ms)=>{
    if(!Number.isFinite(ms))return;
    if(name==='DIRECT'||health.some(n=>n.name===name)){
      manual.set(name,{ms,checked:report.checked_at});
      paint();
    }
  };
  window.toolbarDelay=resultFor;
  async function check(name){
    if(checking.has(name))return;
    const original=context;
    checking.add(name);paint();
    try{
      const data=await window.request('native/probe',{name});
      if(original===context)window.recordDelay(name,data.delay_ms);
    }catch(error){
      if(original===context)window.recordDelay(name,-1);
      toast(error.message,true);
    }finally{
      checking.delete(name);paint();
      if(page==='vpn')window.renderVPN?.(state);
    }
  }
  function paint(){
    if($('vpn-health').hidden)return;
    const host=$('vpn-health-list');
    const before=new Map(Array.from(host.children,b=>[b.dataset.node,b]));
    for(const n of [{name:'DIRECT'},...health]){
      const name=n.name;
      let b=before.get(name);
      if(!b){
        b=button('',()=>check(name));b.className='health-row';b.dataset.node=name;
        const label=el('span'),ms=el('b');
        label.translate=false;ms.setAttribute('aria-live','polite');
        b.replaceChildren(label,ms);host.append(b);
      }
      before.delete(name);
      const label=b.firstChild,ms=b.lastChild;
      const title=txt(n.label||name),sub=n.subscription;
      if(b.title!==(sub?sub+' · ':'')+title){
        label.replaceChildren();
        if(sub)label.append(el('small','',sub));
        label.append(title);b.title=(sub?sub+' · ':'')+title;
      }
      const delay=resultFor(name),running=checking.has(name);
      b.setAttribute('aria-busy',String(running));
      ms.className=running?'warn':delay>0?'positive':Number.isFinite(delay)?'negative':'dim';
      ms.textContent=running?'…':delay>0?fmt(delay,1)+' '+window.uiText('мс'):Number.isFinite(delay)?'−1':'—';
    }
    for(const b of before.values())b.remove();
  }
  window.renderToolbar=v=>{
    health=list(v.health_nodes||list(v.nodes).filter(n=>n.enabled)).filter(n=>n.name&&n.name!=='DIRECT');
    const key=JSON.stringify([v.active,health.map(n=>n.name)]);
    if(key!==context){manual.clear();context=key}
    report=v.automation?.runtime?.latest?.['vpn-health']||{};
    text('vpn-total',health.length);
    paint();window.queueSummary(v.queue||{});
  };
})();
