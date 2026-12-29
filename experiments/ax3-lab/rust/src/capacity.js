// Read-only planning model for the first page of Quick setup. No router edits.
(()=>{
'use strict';
const MiB=1024**2;
const value=v=>typeof v==='number'&&Number.isFinite(v)&&v>=0?v:
  typeof v==='string'&&/^\d+$/.test(v)&&Number.isSafeInteger(+v)?+v:null;
const mb=v=>value(v)===null?null:Math.floor(+v/MiB);
const arch=v=>/^(arm|arm32|armv7l?)$/i.test(v)?'arm':/^(arm64|aarch64)$/i.test(v)?'arm64':null;
// Disk and staging RAM before download in MiB, from install-latest.rsc.
const upxDisk=50;
const armStorage = {disk: 85, smallDisk: upxDisk};
const platforms={
  arm:{name:'ARMv7',plain:40,upx:85,fullStage:48,stage:100,...armStorage},
  arm64:{name:'ARM64',plain:50,upx:100,fullStage:60,stage:120,...armStorage}
};
const scenarios=[
  {kind:'blocked',share:35,cost:5},
  {kind:'outside-ru',share:70,cost:9},
  {kind:'all',share:100,cost:12}
];
// CPU clock scales down when idle. Board-specific rates take precedence.
function speed(info){
  const model=String(info.model||'').toLowerCase().replace(/³|\^3/g,'3').replace(/\s/g,'');
  // The ac³ measurement covers the entire router, including the LTE board.
  if(/^hapac3(?:[^0-9]|$)/.test(model)||/^(?:rb)?d53(?:ig|gr)-5hacd2hnd(?:[-&+]|$)/.test(model))
    return {perCore:null,total:40,measured:true};
  const cores=value(info.cores),mhz=value(info.cpu_mhz);
  const perCore=/^rb5009(?:[a-z+]|$)/.test(model)?40:
    /^rb4011(?:[a-z+]|$)/.test(model)||/^hapax3(?:[^0-9]|$)/.test(model)?35:
    arch(info.architecture)==='arm'&&mhz>0&&mhz<1000?20:null;
  return {perCore,total:perCore&&Number.isInteger(cores)&&cores>0?perCore*cores:null};
}
function estimate(info,clients){
  const hw=platforms[arch(info.architecture)],setup=info.installation||{},memory=setup.memory||{};
  const installed=typeof setup.image==='string'&&/^\d[\w.+-]*$/i.test(setup.image)?
    (/-upx$/i.test(setup.image)?'upx':'plain'):null;
  const total=mb(info.total_memory),free=mb(info.free_memory);
  const live=value(memory.total)===null?null:Math.ceil(+memory.total/MiB);
  const hard=mb(memory.limit),soft=mb(memory.high);
  const roots=[mb(setup.root_free),mb(setup.storage_free)].filter(n=>n!==null);
  const disk=roots.length?Math.min(...roots):setup.medium==='internal'?mb(info.free_disk):null;
  const spec={hw,installed,total,free,disk,live,hard,soft,speed:speed(info)};
  if(!hw||!installed||!total||free===null||free>total||
     !Number.isInteger(clients)||clients<1||clients>9999)return spec;

  // If cgroup accounting is not available, avoid charging the running base
  // twice. Never size below the observed aggregate or the 100 MiB OS floor.
  const current=live??hw[installed];
  const used=total-free;
  const os=Math.max(100,used-current);
  const extra=Math.max(0,current-hw[installed]);
  const reserve=Math.ceil(total*.1);
  function plan(type){
    const base=hw[type]+extra;
    const available=Math.min(total-os-reserve,hard??Infinity,soft??Infinity)-base;
    const rows=scenarios.map(rule=>{
      const load=base+clients*rule.cost;
      const used=os+load;
      const status=hard!==null&&load>hard?'limit':used>total?'over':
        soft!==null&&load>soft?'soft':total-used<reserve?'low':'ok';
      return {...rule,used,load,status,max:Math.max(0,Math.floor(available/rule.cost))};
    });
    return {base,rows};
  }
  // Only the storage advice compares alternatives. The table always uses the installed image.
  const plain=plan('plain'),upx=plan('upx');
  return {...spec,os,extra,reserve,...(installed==='upx'?upx:plain),plain,upx};
}
if(typeof module!=='undefined'&&module.exports){module.exports={estimate,speed};return}

// The client count stays local and never enters a draft.
let count='10',refreshLanguage;
const block=(cls,...kids)=>{const box=el('div',cls);box.append(...kids);return box};
const b=(text,cls='')=>el('b',cls,text);
const sub=text=>el('small','',text);
const tr=(ru,en)=>window.panelI18n?.language==='en'?en:ru;
const mbText=n=>n==null?'—':n+' '+tr('МиБ','MiB');
const big=n=>n==null?'—':window.uiText(size(n*MiB));
const statuses={
  ok:['Есть запас','Fits with reserve','positive'],
  low:['Мало запаса','Low headroom','warn'],
  soft:['Выше мягкого лимита','Over soft limit','warn'],
  over:['Не хватает ОЗУ','Insufficient RAM','negative'],
  limit:['Выше лимита ОЗУ','Over RAM limit','negative']
};
function storageTip(q){
  const {hw,disk,installed,free}=q;
  if(!hw||disk===null||!installed)return tr('Для выбора образа проверьте архитектуру и свободное место.','Check the architecture and available space before choosing an image.');
  if(disk<16)return tr('На диске осталось меньше 16 МиБ. Освободите место или перенесите установку на внешний ext4.',
    'Less than 16 MiB remains. Free up space or move the installation to an external ext4 drive.');
  if(!q.rows)return '';
  const plainFits=q.plain.rows.some(r=>r.status==='ok');
  const upxFits=q.upx.rows.some(r=>r.status==='ok');
  if(!plainFits)return tr('Даже с обычным образом запас мал. Уменьшите число активных клиентов или выберите роутер с большей ОЗУ.',
    'Even the standard image has little headroom. Reduce the active device count or use a router with more RAM.');
  if(installed==='upx'&&!upxFits)return tr('Для экономии ОЗУ используйте обычный образ на внешнем ext4.',
    'Use the standard image on external ext4 to reduce memory use.');
  if(installed==='plain')return tr('Рекомендуем оставить обычный образ. UPX сэкономит место на диске, но потребует ещё '+(hw.upx-hw.plain)+' МиБ ОЗУ.',
    'Keep the standard image. UPX saves disk space but requires an extra '+(hw.upx-hw.plain)+' MiB of RAM.');
  if(disk>=hw.disk)return tr('Места хватает для обычного образа. Переход на него сэкономит около '+(hw.upx-hw.plain)+' МиБ ОЗУ.',
    'There is space for the standard image. Switching would save about '+(hw.upx-hw.plain)+' MiB of RAM.');
  if(upxFits&&disk>=hw.smallDisk&&free>=hw.stage)return tr('При ограниченном месте подойдёт UPX. Обычный образ на внешнем ext4 сэкономит ОЗУ.',
    'UPX suits limited storage. A standard image on external ext4 saves RAM.');
  return tr('Для новой установки проверьте свободное место до загрузки. На внешнем ext4 предпочтителен обычный образ.',
    'For a fresh installation, check free space before downloading. Prefer the standard image on external ext4.');
}
function installRequirements(full,fullRam,upxRam){
  return tr('Для чистой установки нужно свободно на диске от '+full+' МиБ для обычного образа или от '+upxDisk+' МиБ для UPX.',
    'A fresh installation requires '+full+' MiB of free disk space for standard or '+upxDisk+' MiB for UPX.')+
    tr(' До загрузки нужно свободно не менее '+fullRam+' МиБ ОЗУ для Full или '+upxRam+' МиБ для UPX.',
       ' Before download, allow at least '+fullRam+' MiB of free RAM for Full or '+upxRam+' MiB for UPX.');
}
function report(host,info,state){
  const q=estimate(info,Number(count)),sys=info.installation||{};
  const box=el('div','cap');
  box.setAttribute('translate','no');
  const metric=(label,main,detail)=>block('cap-metric',sub(label),b(main),sub(detail));
  const media={internal:tr('Внутренняя память','Internal storage'),external:tr('Внешний диск','External storage')};
  const speeds=q.speed;
  const rate=speeds.measured?tr('до '+speeds.total+' Мбит/с','up to '+speeds.total+' Mbps'):
    speeds.total?tr('≈ '+speeds.total+' Мбит/с','≈ '+speeds.total+' Mbps'):tr('Нужен замер','Test required');
  const cpu=speeds.measured?tr('Суммарно для роутера','Router total'):
    speeds.total?tr(info.cores+' × '+speeds.perCore+' Мбит/с на ядро',info.cores+' × '+speeds.perCore+' Mbps per core'):
    tr('Нет оценки для этого CPU','No estimate for this CPU');
  const image=q.installed==='plain'?tr('Обычный образ','Standard image'):q.installed==='upx'?'UPX':null;
  const machine=[String(info.model||'').replace(/\^3\b/g,'³'),q.hw?.name||info.architecture,image].filter(Boolean).join(' · ');
  box.append(block('cap-head',b(machine),sub('RouterOS '+(info.version||'—'))),
    block('cap-metrics',
      metric(tr('Свободно ОЗУ','Free RAM'),big(q.free),tr('Всего ','Total ')+mbText(q.total)),
      metric(tr('Свободно на диске','Free storage'),big(q.disk),media[sys.medium]||tr('Хранилище контейнера','Container storage')),
      metric(tr('VPN без Vision','VPN without Vision'),rate,cpu)),
    sub(speeds.measured?tr('Ориентир по замерам на hAP ac³. Проверьте свой сервер в разделе «Диагностика → Скорость».',
      'Based on hAP ac³ tests. Test your server under Diagnostics → Speed.'):
      tr('С Vision скорость может быть значительно выше. Проверьте свой сервер в разделе «Диагностика → Скорость».',
      'Vision can be substantially faster. Test your server under Diagnostics → Speed.')));
  if(/^(x86([-_]64)?|amd64|i[3-6]86)$/i.test(info.architecture)){
    const full=/^(x86[-_]64|amd64)$/i.test(info.architecture)?95:90;
    box.append(sub(installRequirements(full,192,256)));
    box.append(sub(tr('Для x86 и CHR пока нет замеров нагрузки по сценариям. Ориентируйтесь на свободную память и тест скорости.',
      'Scenario capacity measurements for x86 and CHR are not available yet. Check free memory and run the speed test.')));
    host.replaceChildren(box);return
  }
  if(!q.hw||!q.installed||!q.total||q.free===null||q.free>q.total){
    box.append(block('warn',tr('Для расчёта нужны архитектура ARM, тип образа и показатели ОЗУ RouterOS. Повторите проверку.',
      'The estimate needs the ARM architecture, image type and RouterOS memory readings. Run the check again.')));
    host.replaceChildren(box);return
  }
  const input=el('input');input.type='number';input.inputMode='numeric';input.min=1;input.max=9999;input.step=1;
  input.id='capacity-count';input.value=count;
  const presets=block('cap-presets');
  const control=el('label','',tr('Активных клиентов','Active clients'));control.htmlFor=input.id;
  const output=el('div','cap-output');output.setAttribute('aria-live','polite');
  const controls=block('cap-field',control,block('cap-picker',input,presets));
  const details=el('details','cap-details');
  details.append(el('summary','',tr('Как рассчитана нагрузка','How estimates work')));
  box.append(controls,output,details);
  function update(){
    count=input.value;
    const plan=estimate(info,Number(count));
    for(const node of presets.children)node.setAttribute('aria-pressed',String(node.textContent===count));
    input.setAttribute('aria-invalid',String(!plan.rows));
    output.replaceChildren();
    details.hidden=!plan.rows;
    if(!plan.rows){
      output.append(block('warn',tr('Введите целое число от 1 до 9999.','Enter a whole number from 1 to 9999.')));return
    }
    const names=[tr('Заблокированное через VPN','Blocked sites via VPN'),tr('Всё, кроме России','Everything except Russia'),tr('Всё через VPN','All traffic via VPN')];
    const title=block('cap-grid cap-titles',sub(tr('Сценарий','Scenario')),sub(tr('ОЗУ всего','Total RAM')),sub(tr('Макс. клиентов с резервом','Max clients with reserve')),sub(tr('Оценка','Estimate')));
    output.append(title);
    for(const [i,row] of plan.rows.entries()){
      const [ru,en,cls]=statuses[row.status];
      const meter=block('cap-meter');
      const width=n=>Math.min(100,n/plan.total*100)+'%';
      const segment=(n,name)=>{const v=el('span',name);v.style.width=width(n);meter.append(v)};
      segment(plan.os,'cap-os');segment(plan.base,'cap-base');segment(row.cost*Number(count),'cap-users');
      const threshold=el('i');threshold.style.left=width(plan.total-plan.reserve);meter.append(threshold);
      const note=tr(row.share+'% соединений · '+row.cost+' МиБ/клиент',row.share+'% of connections · '+row.cost+' MiB/client');
      const main=block('cap-rule',b(names[i]),sub(note));
      const total=block('cap-use',b(mbText(row.used)),meter);
      const max=block('cap-max',sub(tr('До ','Up to ')),b(String(row.max)),sub(tr(' устр.',' devices')));
      const status=block('cap-status '+cls,b(tr(ru,en)));
      const line=block('cap-grid cap-line',main,total,max,status);
      line.dataset.kind=row.kind;line.dataset.status=row.status;
      output.append(line);
    }
    const legend=block('cap-legend',
      sub(tr('RouterOS и прочее ','RouterOS and other ')+mbText(plan.os)),sub('UvpnC '+mbText(plan.base)),
      sub(tr('Клиенты','Clients')),sub(tr('Резерв ','Reserve ')+mbText(plan.reserve)));
    output.append(legend);
    if(plan.soft!==null||plan.hard!==null)output.append(sub(tr('Лимиты контейнера · мягкий ','Container limits · soft ')+
      mbText(plan.soft)+tr(' · жёсткий ',' · hard ')+mbText(plan.hard)));
    const full=state.published_scenario_capture===true;
    output.append(block('cap-note '+(full?'warn':'hint'),full?
      tr('Сейчас включён общий перехват LAN. Для текущей настройки смотрите строку «Всё через VPN», даже если часть трафика выходит напрямую.',
        'LAN capture is on. Use the all-traffic row for this setup, even when some connections exit directly.'):
      tr('35% и 70% применимы, если остальные соединения обходят контейнер. При полном перехвате считайте 100%.',
        'Use 35% and 70% only when the remaining connections bypass the container. Use 100% for full capture.')));
    const tip=storageTip(plan);
    if(tip)output.append(block('cap-advice '+(plan.disk!==null&&plan.disk<16?'warn':'hint'),tip));
    const extra=tr('Базовый расход образа ','Base image ')+mbText(plan.hw[plan.installed])+
      tr(' · сверх базы сейчас ',' · current overhead ')+mbText(plan.extra)+'.';
    const thresholds=installRequirements(plan.hw.disk,plan.hw.fullStage,plan.hw.stage);
    details.replaceChildren(details.firstElementChild,sub(extra),
      sub(tr('Для RouterOS берём фактический расход вне контейнера, минимум 100 МиБ. Клиентов добавляем к текущей нагрузке. Учитываем лимиты контейнера и оставляем 10% ОЗУ для пиков.',
        'We use current memory outside the container, at least 100 MiB. Clients add to current load. We account for container limits and reserve 10% of router RAM for spikes.')),
      sub(tr('Оценка для 50 соединений на устройство. Многопоточные загрузки, новые подписки и GeoDAT могут потребовать больше памяти.',
        'Estimates assume 50 connections per device. Parallel downloads, new subscriptions and GeoDAT can require more RAM.')),
      sub(thresholds),
      sub(speeds.measured?tr('Указана суммарная скорость VPN по замерам. Скорость одного соединения зависит от протокола, сервера и нагрузки на роутер.',
        'The estimate uses measured total VPN throughput. Single-connection speed depends on the protocol, server and router load.'):
        tr('Скорость рассчитана для нескольких потоков по всем ядрам. На неё влияют протокол, сервер и загрузка роутера.',
        'Throughput assumes several flows across all cores. Protocol, server and router load affect the result.')));
  }
  for(const n of [5,10,20,30]){
    const pick=button(String(n),()=>{input.value=n;update()});
    presets.append(pick);
  }
  input.oninput=update;
  update();
  host.replaceChildren(box);
}
window.renderCapacity=(host,info,state)=>{
  const draw=()=>report(host,info,state);
  refreshLanguage=()=>{if(host.isConnected)draw()};
  draw();
};
window.addEventListener('uvpnc:language',()=>refreshLanguage?.());
})();
