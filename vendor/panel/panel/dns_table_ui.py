from ui_i18n import text as _ui
"""DNS table editing; changes are committed together by dns_save."""
import html
import json


def servers_table(*, body_id=None, rows="", readonly=False):
    head = _ui("<th>Порядок</th><th>Название</th><th>Адрес</th><th>Зоны</th>"
               "<th>Маршрут</th><th>Состояние</th>")
    if not readonly:
        head += _ui("<th>Действия</th>")
    attrs = ' id="' + html.escape(body_id, quote=True) + '"' if body_id else ""
    table_class = "dns-servers-table" + (" dns-scope-table" if readonly else "")
    return (f'<div class="dns-table-scroll"><table class="{table_class}"><thead><tr>{head}</tr></thead>'
            f'<tbody{attrs}>{rows}</tbody></table></div>')


def table_styles():
    return """
<style>
body .unified-main .dns-table-scroll{overflow:auto;margin:12px 0}
body .unified-main .dns-servers-table{width:100%;table-layout:auto}
body .unified-main .dns-servers-table td,body .unified-main .dns-servers-table th{padding:8px;vertical-align:middle}
body .unified-main .dns-servers-table input,body .unified-main .dns-servers-table select{display:block;box-sizing:border-box;width:100%;height:40px;margin:0}
body .unified-main .dns-servers-table input[data-key=name]{min-width:110px}
body .unified-main .dns-servers-table input[data-key=address]{min-width:110px}
body .unified-main .dns-servers-table input[data-key=zones]{min-width:120px}
body .unified-main .dns-servers-table select{min-width:0}
body .unified-main #dns-table-body select{min-width:180px}
body .unified-main .dns-order{display:flex;align-items:center;gap:4px;white-space:nowrap}
body .unified-main .dns-order button{padding:0;width:28px;height:36px;min-width:28px}
body .unified-main .dns-servers-table button{white-space:nowrap;margin:0}
body .unified-main .dns-state.on{background:#128038;color:white;border-color:#128038}
body .unified-main .dns-scope-table td{height:40px;overflow-wrap:anywhere}
body .unified-main .dns-scope-table tr.dns-zone-start td{border-top:1px solid var(--ui-border)}
</style>"""


def render_settings(values, choices, *, wizard=False, scenario=None, shared=False):
    from vpn_balancers import route_labels
    seed = json.dumps({'route_labels':route_labels(), 'rows': values['servers'], 'routes': list(dict.fromkeys(choices + [r['route'] for r in values['servers']]))}, ensure_ascii=False).replace('<', '\\u003c')
    checked = ' checked' if values['fake_ip'] else ''
    submit = _ui('<span data-dns-step-status role="status"></span>' if wizard else
                 '<button type="submit" hidden disabled>Применить</button>')
    wizard_attr = ' data-dns-wizard' if wizard else ''
    if scenario:
        wizard_attr += ' data-dns-scenario="' + html.escape(scenario, quote=True) + '"'
        submit = _ui('<button type="submit" disabled>Сохранить</button>')
    hint = _ui('Изменения сохраняются в черновик.' if wizard else 'Изменения применяются общей кнопкой.')
    title = _ui('Общие DNS-серверы' if shared else 'DNS-серверы')
    fake_label = _ui('FakeIP (общая настройка)') if shared else 'FakeIP'
    return table_styles() + _ui('<div class="panel dns-table-panel"><form method="post" action="/action" id="dns-table-form"') + wizard_attr + _ui('>\n<input type="hidden" name="action" value="dns_save"><input type="hidden" name="servers" value="">\n<div class="dns-table-toolbar"><h2>') + title + _ui('</h2><label class="dns-fake-toggle"><input type="checkbox" name="fake_ip" value="1"') + checked + '> ' + fake_label + '</label>' + submit + _ui('<span id="dns-dirty" role="status"></span></div>\n<p class="hint">Включённые DNS проверяются сверху вниз. Следующий используется при ошибке или таймауте. NXDOMAIN считается ответом. Пустое поле зон означает DNS по умолчанию. ') + hint + _ui('</p>\n') + servers_table(body_id='dns-table-body') + _ui('\n<div class="dns-actions"><button type="button" id="dns-add-row">Добавить DNS</button><button type="submit" form="dns-cache-form" formnovalidate>Очистить DNS Cache</button></div>\n</form><form method="post" class="runtime-action" id="dns-cache-form"><input type="hidden" name="action" value="dns_flush"></form><script type="application/json" id="dns-table-data">') + seed + _ui("""</script></div>\n<style>\nbody .unified-main [data-dns-scenario] button[form=\"dns-cache-form\"]{display:none}\nbody .unified-main .dns-actions{display:flex;gap:10px;align-items:center;flex-wrap:wrap}\nbody .unified-main .dns-actions button{margin:0;height:40px;white-space:nowrap}\nbody .unified-main .dns-table-toolbar{display:flex;align-items:center;gap:16px;flex-wrap:wrap;margin-bottom:12px}\nbody .unified-main .dns-table-toolbar h2{margin:0;margin-right:auto}\nbody .unified-main .dns-fake-toggle{display:flex;align-items:center;gap:8px;margin:0;white-space:nowrap}\nbody .unified-main .dns-fake-toggle input{width:18px;height:18px;margin:0}\nbody .unified-main #dns-dirty{font-size:12px;color:var(--ui-muted)}\n</style><script>(()=>{\nconst form=document.getElementById('dns-table-form'),body=document.getElementById('dns-table-body'),data=JSON.parse(document.getElementById('dns-table-data').textContent);let rows=data.rows;const wizard=form.hasAttribute('data-dns-wizard'),scenario=form.dataset.dnsScenario;\nif(scenario){form.elements.action.value='scenario_dns_save';const scope=document.createElement('input');scope.type='hidden';scope.name='scenario';scope.value=scenario;form.append(scope);}\nconst signature=()=>JSON.stringify({fake_ip:form.elements.fake_ip.checked,servers:rows.map(r=>({name:r.name.trim(),address:r.address.trim(),route:r.route,enabled:r.enabled,zones:r.zones||[]}))});let baseline=signature();const apply=wizard?document.getElementById('quick-dns-next'):form.querySelector('button[type=submit]');\nconst dirty=()=>{const changed=signature()!==baseline;document.getElementById('dns-dirty').textContent=changed?'Есть неприменённые изменения':'';if(!wizard)apply.disabled=!changed;else form.dispatchEvent(new CustomEvent('wizard-dns-changed',{bubbles:true,detail:{changed}}));};\nlet draftReady=false;const syncDraft=()=>{if(wizard||scenario||!draftReady)return;const payload=new URLSearchParams({action:'dns_save',servers:JSON.stringify(rows)});if(form.elements.fake_ip.checked)payload.set('fake_ip','1');window.configurationDraft?.set('dns',payload);};\nform.addEventListener('input',()=>setTimeout(syncDraft,0));form.addEventListener('change',()=>setTimeout(syncDraft,0));form.addEventListener('click',event=>{if(event.target.closest('button[type=button]')&&!event.target.closest('select'))setTimeout(syncDraft,0);});\nfunction button(text,click){const b=document.createElement('button');b.type='button';b.textContent=text;b.addEventListener('click',click);return b;}\nfunction draw(){body.replaceChildren();rows.forEach((row,index)=>{const tr=body.insertRow();tr.dataset.dnsId=row.id;const order=document.createElement('div');order.className='dns-order';const num=document.createElement('span');num.textContent=index+1;order.append(num);\nfor(const [label,offset] of [['↑',-1],['↓',1]]){const b=button(label,()=>{const j=index+offset;[rows[index],rows[j]]=[rows[j],rows[index]];draw();dirty();});b.disabled=index+offset<0||index+offset>=rows.length;b.setAttribute('aria-label',offset<0?'DNS выше':'DNS ниже');order.append(b);}tr.insertCell().append(order);\nfor(const key of ['name','address']){const input=document.createElement('input');input.dataset.key=key;input.value=row[key];input.required=true;input.maxLength=key==='name'?100:2048;input.setAttribute('aria-label',key==='name'?'Название DNS':'Адрес DNS');input.addEventListener('input',()=>{row[key]=input.value;dirty();});tr.insertCell().append(input);}\nconst zoneInput=document.createElement('input');zoneInput.dataset.key='zones';zoneInput.value=(row.zones||[]).join(', ');zoneInput.spellcheck=false;zoneInput.setAttribute('aria-label','Зоны DNS');zoneInput.placeholder='.ru, .su';zoneInput.addEventListener('input',()=>{row.zones=zoneInput.value.split(/[,;\\s]+/).filter(Boolean);dirty();});tr.insertCell().append(zoneInput);
const select=document.createElement('select');select.className='route-select';select.setAttribute('aria-label','Маршрут DNS');select.innerHTML='<button type="button"><selectedcontent></selectedcontent></button>';for(const route of data.routes){const option=document.createElement('option');option.value=route;option.textContent=route==='SELECTOR'?'Основной маршрут':route==='DIRECT'?'Напрямую (DIRECT)':(data.route_labels[route]||route.replace(/^CHANNEL-/,''));option.selected=route===row.route;select.append(option);}select.addEventListener('change',()=>{row.route=select.value;dirty();});tr.insertCell().append(select);\nconst state=button(row.enabled?'Включено':'Отключено',()=>{row.enabled=!row.enabled;draw();dirty();});state.className='dns-state '+(row.enabled?'on':'off');state.dataset.toggleOn=row.enabled?'1':'0';state.dataset.togglePending=(window.activeToggleStates?.dns[row.id]!==row.enabled)?'1':'0';window.paintToggle?.(state,row.enabled,state.dataset.togglePending==='1');state.setAttribute('aria-pressed',String(row.enabled));tr.insertCell().append(state);\nconst remove=button('Удалить',()=>{rows.splice(index,1);draw();dirty();});remove.className='danger';tr.insertCell().append(remove);\n});}\ndocument.getElementById('dns-add-row').addEventListener('click',()=>{rows.push({id:'dns-'+Date.now().toString(36)+'-'+Math.random().toString(36).slice(2,8),name:'Новый DNS',address:'',route:'SELECTOR',enabled:true});draw();dirty();body.lastElementChild.querySelector('input').focus();});\nform.elements.fake_ip.addEventListener('change',dirty);form.addEventListener('submit',async event=>{
 if(!wizard){
  if(signature()===baseline){event.preventDefault();return;}
  form.elements.servers.value=JSON.stringify(rows);
  return;
 }
 event.preventDefault();
 if(apply.disabled)return;
 const status=form.querySelector('[data-dns-step-status]');
 const snapshot=signature();
 const payload=new URLSearchParams({action:'dns_save',servers:JSON.stringify(rows)});
 if(form.elements.fake_ip.checked)payload.set('fake_ip','1');
 apply.disabled=true;
 form.inert=true;
 try{
  if(snapshot!==baseline){
   status.textContent='Сохраняем DNS…';
   const response=await fetch('/api/configuration/stage',{method:'POST',body:payload});
   const result=await response.json();
   if(!response.ok||!result.ok)throw new Error(result.message||'Не удалось сохранить DNS');
   baseline=snapshot;
   dirty();
  }
  status.textContent='';
  form.dispatchEvent(new Event('wizard-dns-confirmed',{bubbles:true}));
 }catch(error){status.textContent=error.message;}
 finally{form.inert=false;apply.disabled=false;}
});draw();dirty();draftReady=true;})();</script>""")
