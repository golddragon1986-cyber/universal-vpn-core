// Maintenance is deliberately user-driven. Only server-issued file IDs
// are submitted. Keep snapshots separate from regenerable package caches.
(()=>{
'use strict';
const open=$('disk-cleanup');
if(!open)return;
const translations={
 'Очистка диска':'Disk cleanup','Поиск файлов…':'Scanning files…','Идёт очистка…':'Cleaning up…',
 'Удалить выбранное':'Delete selected','Повторить поиск':'Scan again','Выбрано':'Selected',
 'Свободно на диске контейнера':'Free on container storage','Размер по данным RouterOS':'Size reported by RouterOS',
 'Свободно на томе данных':'Free on data volume','Установочные архивы RouterOS':'RouterOS installation archives',
 'Кеш пакетов Alpine':'Alpine package cache','Временные файлы установки':'Temporary installation files',
 'Устаревшие копии клиентов':'Obsolete client copies','Локальные пакеты':'Offline packages',
 'Отложенные файлы обновлений':'Isolated update files','Служебные копии':'Maintenance backups',
 'Удаление необратимо. Продолжить?':'Deletion is permanent. Continue?',
 'Контейнер':'Container','Том данных':'Data volume',
 'Файлов для очистки нет':'No files to clean up','Удалено':'Removed',
 'Свободное место на диске изменилось на':'Change in free storage',
 'Не удалось удалить':'Could not delete','Объём файлов':'File size',
 'Рабочие компоненты, настройки, статистика, слои образа и файлы штатного отката защищены.':'Installed components, settings, statistics, image layers and rollback files are protected.',
 'Последняя копия':'Latest backup','Удаление снимков':'Remove snapshots',
 'Изменение свободного места на томе данных':'Change in free space on the data volume',
 'Проверьте доступ к RouterOS. Архивы на роутере не проверены.':'Check RouterOS access. Installation archives on the router have not been scanned.',
 'Не все каталоги удалось проверить.':'Some directories could not be scanned.',
 'Файлы для повторной установки без интернета. После удаления потребуется загрузка.':'These files support offline installation. Removing them requires downloading them again.',
 'Снимки настроек и программ перед обновлением. Последняя копия защищена.':'Configuration and executable snapshots taken before updates. The latest one is protected.',
 'Снимки содержат настройки. Удалить выбранные копии?':'Snapshots contain settings. Delete the selected backups?',
 'Архивы в папке установки. После удаления для повторной установки потребуется загрузка.':'Archives in the installation folder. A reinstall will require a new download.',
 'Объём файлов может отличаться от освобождённого места. Базовые слои образа сохраняются.':'The change in free space may differ from the file sizes. Base image layers are kept.',
 'Идёт установка или обновление. Повторите поиск позже':'Installation or upgrade in progress. Try again later.',
 'Состав файлов изменился. Повторите поиск':'Files changed. Scan again.',
 'Проверьте выбранные файлы':'Check selected files',
 'Не удалось подтвердить очистку. Повторите поиск.':'Cleanup could not be confirmed. Scan again.'
};
window.panelI18n?.add(translations);
const tr=s=>window.uiText?.(s)||s;
const kinds={temporary:'Временные файлы установки',apk:'Кеш пакетов Alpine',orphan:'Устаревшие копии клиентов',
  tar:'Установочные архивы RouterOS',archive:'Локальные пакеты',held:'Отложенные файлы обновлений',backup:'Служебные копии'};
const scope={root:'Контейнер',data:'Том данных',router:'RouterOS'};
const css=el('style');
css.textContent=String.raw`
#cleanup-dialog{--dialog-width:720px}
#cleanup-dialog .dialog-card{padding:0}
#cleanup-dialog .dc-header,#cleanup-dialog .dc-footer{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;padding:14px 18px;background:var(--surface);position:sticky;z-index:1}
#cleanup-dialog .dc-header{top:0;border-bottom:1px solid var(--line);border-radius:14px 14px 0 0}
#cleanup-dialog .dc-footer{bottom:0;border-top:1px solid var(--line);border-radius:0 0 14px 14px}
#cleanup-dialog .dc-body{display:grid;grid-template-columns:minmax(0,1fr);padding:16px 18px;gap:16px}
.dc-head>.hint{white-space:nowrap}
.dc-head{display:flex;align-items:center;justify-content:space-between;gap:10px}
.dc-stat{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(158px,100%),1fr));gap:10px}
.dc-stat>div{background:var(--bg);border-radius:8px;display:grid;gap:4px;padding:10px 12px}
.dc-stat strong{font-size:17px}
.dc-section{display:grid;gap:6px;min-width:0}
.dc-section+.dc-section{border-top:1px solid var(--line);padding-top:14px}
.dc-check{display:grid;align-items:center;grid-template-columns:auto minmax(0,1fr) auto;gap:10px;cursor:pointer;padding:7px 4px;line-height:1.35;font-size:13px;border-radius:6px}
.dc-check:hover{background:#263449}
.dc-check span{overflow-wrap:anywhere;min-width:0}
.dc-check b{white-space:nowrap;font-weight:550}
.dc-check input{width:17px;height:17px;margin:0;accent-color:var(--blue)}
.dc-check small{display:block;color:var(--muted);font-size:12px}
.dc-check input:not(:checked)~b{color:var(--muted)}
#cleanup-dialog .dc-footer .flex{gap:8px}
#cleanup-dialog button.danger:enabled{color:#ffd7d9;background:#70363f;border-color:#ab505d}
@media(max-width:550px){
 #cleanup-dialog .dc-header,#cleanup-dialog .dc-footer,#cleanup-dialog .dc-body{padding:12px}
 #cleanup-dialog .dc-footer .flex{width:100%;display:grid;grid-template-columns:repeat(2,minmax(0,1fr))}
 #cleanup-dialog .dc-footer button{font-size:13px;padding:6px}
 .dc-stat{grid-template-columns:1fr}
 .dc-stat>div{display:flex;justify-content:space-between;align-items:center}
 .dc-stat strong{font-size:15px;white-space:nowrap}
}
`;
document.head.append(css);
const wrap=(tag,cls,...kids)=>{const n=el(tag,cls);n.append(...kids);return n};
const line=(name,value,cls='')=>wrap('div',cls,el('span','',name),' · ',el('b','',value));
const hint=str=>el('div','hint',str);
const sum=list=>list.reduce((n,f)=>n+f.bytes,0);
function show(){
 if(window.readerMode?.active||$('cleanup-dialog'))return;
 const d=el('dialog'),root=el('div','dialog-card'),body=el('div','dc-body'),title=el('h2','','Очистка диска');
 d.id='cleanup-dialog';title.id='dc-title';d.setAttribute('aria-labelledby',title.id);
 const close=button('×',()=>d.close());close.setAttribute('aria-label','Закрыть');
 const message=el('div','hint');message.setAttribute('role','status');
 const check=button('Повторить поиск',()=>request(false)),remove=writeButton('Удалить выбранное',()=>request(true),true);
 remove.className='danger';
 root.append(wrap('div','dc-header',title,close),body,
   wrap('div','dc-footer',message,wrap('div','flex wrap',check,remove)));
 d.append(root);document.body.append(d);
 let busy=false,applying=false,choices=[];
 const selected=()=>choices.filter(x=>x.control.checked).map(x=>x.item);
 function update(){
   const items=selected();
   remove.disabled=busy||!items.length;
   message.replaceChildren(line('Выбрано',items.length+' · '+size(sum(items))))
 }
 function group(kind,items){
   const section=el('section','dc-section');
   section.dataset.kind=kind;
   section.append(wrap('div','dc-head',el('h3','',kinds[kind]),hint(size(sum(items)))));
   if(kind==='backup')section.append(hint('Снимки настроек и программ перед обновлением. Последняя копия защищена.'));
   if(kind==='archive')section.append(hint('Файлы для повторной установки без интернета. После удаления потребуется загрузка.'));
   if(kind==='tar')section.append(hint('Архивы в папке установки. После удаления для повторной установки потребуется загрузка.'));
   for(const item of items){
     const control=el('input');control.type='checkbox';
     control.checked=kind!=='backup'&&item.selected===true;
     control.onchange=update;
     const name=el('span','',item.name);name.translate=false;
     const meta=el('small','',scope[item.volume]);
     if(item.at)meta.append(' · '+new Date(item.at*1000).toLocaleString('ru-RU'));
     section.append(wrap('label','dc-check',control,wrap('span','',name,meta),el('b','',size(item.bytes))));
     choices.push({control,item})
   }
   body.append(section)
 }
 function render(report){
   const {space,result,items}=report;
   const stats=el('div','dc-stat');
   for(const [name,n] of [['Свободно на диске контейнера',space.root],['Размер по данным RouterOS',space.container],
      ['Свободно на томе данных',space.data!==space.root?space.data:null]]){
      if(Number.isFinite(n))stats.append(wrap('div','',hint(name),el('strong','',size(n))))
   }
   body.replaceChildren(stats);
   if(result){
     const notice=el('div','dc-section');
     notice.append(line('Удалено',result.removed+' · '+size(result.bytes),'positive'));
     const before=result.before.root,after=space.root;
     if(Number.isFinite(before)&&Number.isFinite(after))notice.append(line('Свободное место на диске изменилось на',(after>before?'+':after<before?'−':'')+size(Math.abs(after-before))));
     if(Number.isFinite(space.data)&&Number.isFinite(result.before.data)&&
       (space.data!==space.root||result.before.data!==before)){
       const delta=space.data-result.before.data;
       notice.append(line('Изменение свободного места на томе данных',(delta>0?'+':delta<0?'−':'')+size(Math.abs(delta))))
     }
     if(result.failed.length)notice.append(line('Не удалось удалить',result.failed.join(', '),'warn'));
     body.append(notice)
   }
   if(!report.router)body.append(el('div','warn','Проверьте доступ к RouterOS. Архивы на роутере не проверены.'));
   if(report.partial)body.append(el('div','warn','Не все каталоги удалось проверить.'));
   if(!items.length)body.append(el('div','empty','Файлов для очистки нет'));
   for(const kind of Object.keys(kinds)){
     const rows=items.filter(v=>v.kind===kind);
     if(rows.length)group(kind,rows)
   }
   if(report.protected_backup){
     const latest=report.protected_backup;
     const details=wrap('details','',el('summary','hint','Последняя копия'),
       line(latest.name,size(latest.bytes),'hint'));
     if(latest.at)details.append(hint(new Date(latest.at*1000).toLocaleString('ru-RU')));
     body.append(details)
   }
   body.append(hint('Рабочие компоненты, настройки, статистика, слои образа и файлы штатного отката защищены.'),
     hint('Объём файлов может отличаться от освобождённого места. Базовые слои образа сохраняются.'));
   d.scrollTop=0
 }
 async function request(apply){
   if(busy||window.readerMode?.active)return;
   const items=selected();
   if(apply){
     if(!items.length)return;
     const warning=items.some(i=>i.kind==='backup')?'Снимки содержат настройки. Удалить выбранные копии?':'Удаление необратимо. Продолжить?';
     if(!confirm(tr('Выбрано')+' · '+items.length+' · '+size(sum(items))+'\n\n'+tr(warning)))return
   }
   applying=apply;busy=true;check.disabled=remove.disabled=true;close.disabled=apply;
   choices=[];body.replaceChildren(el('div','empty',apply?'Идёт очистка…':'Поиск файлов…'));message.replaceChildren();
   try{
     const report=await window.moduleRun('components',apply?'cleanup_apply':'cleanup_scan',apply?{confirm:true,ids:items.map(x=>x.id)}:{});
     if(d.open)render(report);
     if(apply)void window.refresh?.()
   }catch(e){if(d.open)body.replaceChildren(el('div','warn',e.message||'Не удалось подтвердить очистку. Повторите поиск.'))}
   finally{applying=busy=false;check.disabled=close.disabled=false;update()}
 }
 d.oncancel=e=>{if(applying)e.preventDefault()};
 d.onclose=()=>{d.remove();open.focus()};
 d.showModal();request(false)
}
open.onclick=show;
})();
