(()=>{
'use strict';
const el=id=>document.getElementById(id);
let en=navigator.language?.startsWith('en'), data=null, updated, failed=false;
function render(){
  const locale=en?'en-US':'ru-RU';
  document.documentElement.lang=en?'en':'ru';
  el('title').textContent=en?'My traffic':'Мой трафик';
  document.title=el('title').textContent+' · Universal VPN Core';
  el('lang').textContent=en?'RU':'EN';
  el('down').textContent=en?'↓ Received':'↓ Принято';
  el('up').textContent=en?'↑ Sent':'↑ Передано';
  el('refresh').textContent=en?'Refresh':'Обновить';
  if(data){
    el('peer').textContent='IP · '+data.ip;
    for(const key of ['download','upload']){
      let n=data.traffic[key],i=0;
      while(n>=1024&&i<4){i++;n/=1024}
      el(key).textContent=n.toLocaleString(locale,{maximumFractionDigits:2})+' '+
        (en?['B','KiB','MiB','GiB','TiB']:['Б','КиБ','МиБ','ГиБ','ТиБ'])[i];
    }
  }
  el('status').textContent=failed?(en?'Update failed':'Не удалось обновить'):
    updated?(en?'Updated · ':'Обновлено · ')+updated.toLocaleTimeString(locale):'';
}
async function refresh(){
  if(el('refresh').disabled||document.hidden)return;
  el('refresh').disabled=true;
  try{
    const response=await fetch('/api/auth/stats',{cache:'no-store',credentials:'omit'});
    const next=await response.json();
    if(!response.ok||!next.ok||!next.traffic)throw Error();
    data=next;updated=new Date();failed=false;
  }catch{failed=true}
  finally{el('refresh').disabled=false;render()}
}
el('lang').onclick=()=>{en=!en;render()};
el('refresh').onclick=refresh;
document.addEventListener('visibilitychange',refresh);
render();refresh();setInterval(refresh,10000);
})();
