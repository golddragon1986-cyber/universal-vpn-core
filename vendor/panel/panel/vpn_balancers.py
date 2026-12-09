"""Named routing groups backed by Mihomo proxy groups."""
import copy
import html
import json
import re
import uuid

import proxy_manager as manager
from ui_i18n import text as _ui

STRATEGIES = {
    "round-robin": "По очереди",
    "consistent-hashing": "По назначению",
    "sticky-sessions": "Липкие сессии",
    "url-test": "Самый быстрый",
    "fallback": "Резервирование",
}
DEFAULT = {"name": "", "strategy": "round-robin", "failure": "REJECT", "members": []}
FAILURE_LABELS = {"REJECT": "Блокировать", "DIRECT": "Напрямую (DIRECT)", "LOADBALANCE": "⇄ LOADBALANCE"}


def labels(db=None):
    return {key: row["name"] for key, row in (manager.read() if db is None else db).get("balancers", {}).items()}


def order_routes(routes, balancers):
    system_routes = {"RULES", "BYPASS", "SELECTOR", "DIRECT", "TRANSIT", "REJECT", "PASS"}

    def priority(route):
        if route in system_routes:
            return 0
        if route in balancers:
            return 1
        return 2

    return sorted(routes, key=priority)


def route_labels(db=None):
    db = manager.read() if db is None else db
    names = {"LOADBALANCE": "LOADBALANCE", **labels(db)}
    for node in db.get("nodes", []):
        if node.get("provider_profile_key") and node.get("source_label"):
            slug = re.sub(r"[^A-Za-z0-9_-]+", "-", node["proxy"]["name"]).strip("-")
            names["CHANNEL-" + slug] = node["source_label"]
    return {key: f"⇄ {name}" for key, name in names.items()}


def connection_members(route, proxies):
    """Find VPN channels in an applied balancer, including its fallback pools."""
    pending = [route]
    seen = set()
    members = []
    while pending:
        name = pending.pop()
        if name in seen or name not in proxies:
            continue
        seen.add(name)
        if name.startswith("CHANNEL-"):
            members.append(name[len("CHANNEL-"):])
        elif name == "LOADBALANCE" or name.startswith("BAL-"):
            pending.extend(reversed(proxies[name].get("all", [])))
    return members


def member_labels(db):
    members = {"node:" + node["proxy"]["name"]: (node.get("source_label") or node["proxy"]["name"]
                if node.get("provider_profile_key") else node["proxy"]["name"])
               for node in db.get("nodes", []) if not node.get("stale")}
    members.update({"sub:" + key: _ui("Подписка") + " · " + row["name"]
                    for key, row in db.get("subscriptions", {}).items()})
    return members


def fallback_chain(groups, key, failure):
    seen = {key}
    chain = []
    while failure not in FAILURE_LABELS:
        if failure in seen:
            raise ValueError("Цикл резервирования между балансировщиками.")
        if failure not in groups:
            raise ValueError("Резервный балансировщик не найден.")
        chain.append(failure)
        seen.add(failure)
        failure = groups[failure].get("failure", "REJECT")
    return chain, failure


def policy_groups(db, channels):
    groups = []
    subscriptions = db.get("subscriptions", {})
    overrides = db.get("balance_overrides", {})
    pools = {}
    primary = {}
    standalone = {node["proxy"]["name"] for node in db.get("nodes", []) if not node.get("stale")}
    balancers = db.get("balancers", {})

    def group(name, strategy, members):
        options = {"name": name, "type": strategy if strategy in {"fallback", "url-test"} else "load-balance",
                   "proxies": members, "url": manager.TEST, "interval": 120, "timeout": 5000,
                   "lazy": True, "expected-status": 204}
        if options["type"] == "load-balance":
            options["strategy"] = strategy
        groups.append(options)

    for key, row in balancers.items():
        members = []
        for item in row["members"]:
            kind, _, target = item.partition(":")
            if kind == "node" and target in standalone and target in channels:
                members.append(channels[target])
            elif kind == "sub" and target in subscriptions:
                if target not in pools:
                    enabled = [
                        channels[name] for node in db.get("nodes", [])
                        if node.get("subscription") == target and not node.get("stale")
                        and (name := node["proxy"]["name"]) in channels
                        and overrides.get(name, node.get("balance", True))
                    ]
                    pools[target] = "BAL-SUB-" + target if enabled else None
                    if enabled:
                        group(pools[target], "round-robin", enabled)
                if pools[target]:
                    members.append(pools[target])
        members = list(dict.fromkeys(members))
        if members:
            primary[key] = key + "-POOL"
            group(primary[key], row["strategy"], members)

    for key, row in balancers.items():
        chain, failure = fallback_chain(balancers, key, row.get("failure", "REJECT"))
        candidates = [primary[member] for member in [key, *chain] if member in primary]
        if not candidates:
            groups.append({"name": key, "type": "select", "proxies": [failure]})
            continue
        # A failed health check of a nested wrapper would hide its terminal REJECT.
        # Try the primary pools in order and apply the last balancer's policy once.
        group(key, "fallback", [failure, *candidates] if failure == "REJECT" else [*candidates, failure])
    return groups


def change(data):
    import vpn_clients
    from configuration_draft import load

    with vpn_clients.LOCK:
        db = manager.read()
        old = copy.deepcopy(db)
        groups = db.setdefault("balancers", {})
        key = data.get("balancer", [""])[0]
        if key and key not in groups:
            raise ValueError("Балансировщик не найден.")
        if data.get("operation", [""])[0] == "delete":
            if not key:
                raise ValueError("Балансировщик не найден.")
            if any(row.get("failure") == key for row in groups.values()):
                raise ValueError("Балансировщик выбран как резервный в другой группе.")
            refs, _ = manager.route_transfer([key])
            draft = load()
            if refs or draft.get("files") or draft.get("clients") or draft.get("routes"):
                raise ValueError("Снимите привязки балансировщика и примените черновик перед удалением.")
            del groups[key]
        else:
            name = data.get("name", [""])[0].strip()
            strategy = data.get("strategy", [""])[0]
            failure = data.get("failure", ["REJECT"])[0]
            members = list(dict.fromkeys(data.get("member", [])))
            if not name or len(name) > 64 or any(ord(char) < 32 for char in name):
                raise ValueError("Укажите название балансировщика.")
            if name.casefold() == "loadbalance" or any(
                    other != key and row["name"].casefold() == name.casefold() for other, row in groups.items()):
                raise ValueError("Такое название уже используется.")
            known = set(member_labels(db)) | set(groups.get(key, {}).get("members", []))
            if strategy not in STRATEGIES or len(members) > 128 or any(
                    member not in known for member in members):
                raise ValueError("Проверьте стратегию и состав балансировщика.")
            if not key and len(groups) >= 32:
                raise ValueError("Можно создать до 32 балансировщиков.")
            key = key or "BAL-" + uuid.uuid4().hex
            fallback_chain(groups, key, failure)
            groups[key] = {"name": name, "strategy": strategy, "failure": failure, "members": members}
        if db != old:
            manager.put(manager.DB, db)
            try:
                manager.sync()
            except Exception:
                manager.put(manager.DB, old)
                manager.sync()
                raise
    return "Балансировщики обновлены."


def render(*, db=None):
    db = manager.read() if db is None else db
    labels_by_member = member_labels(db)
    escape = html.escape

    def options(values, current):
        return "".join(f'<option value="{escape(key)}"{" selected" if key == current else ""}>{escape(label)}</option>'
                       for key, label in values.items())

    groups = db.get("balancers", {})
    strategies = {key: _ui(label) for key, label in STRATEGIES.items()}
    failures = {**{key: _ui(label) for key, label in FAILURE_LABELS.items()}, **route_labels(db)}
    unavailable = _ui(" (недоступен)")

    def editor(key, row):
        reserves = {}
        for target, label in failures.items():
            try:
                fallback_chain(groups, key, target)
            except ValueError:
                continue
            reserves[target] = label
        members = "".join(
            f'<li><span>{escape(labels_by_member.get(member, member + unavailable))}</span>'
            f'<input type="hidden" name="member" value="{escape(member)}">'
            + _ui('<button type="button" data-move="-1" aria-label="Выше">↑</button>'
                  '<button type="button" data-move="1" aria-label="Ниже">↓</button>'
                  '<button type="button" data-remove>Убрать</button></li>') for member in row["members"])
        title = escape(row["name"] or _ui("Добавить балансировщик"))
        return (f'<dialog class="vpn-auto-dialog balancer-editor" id="balancer-{escape(key or "new")}"'
                f' aria-labelledby="balancer-title-{escape(key or "new")}">'
                f'<h2 id="balancer-title-{escape(key or "new")}">{title}</h2>'
                '<form method="post" action="/action"><input type="hidden" name="action" value="balancer_change">'
                f'<input type="hidden" name="balancer" value="{escape(key)}">'
                f'<div class="vpn-auto-fields"><label>{_ui("Название")}'
                f'<input name="name" maxlength="64" value="{escape(row["name"])}" required></label>'
                f'<label>{_ui("Стратегия")}<select name="strategy">{options(strategies, row["strategy"])}</select></label>'
                f'<label class="balancer-failure">{_ui("Если все узлы недоступны")}<select name="failure">'
                + options(reserves, row.get("failure", "REJECT"))
                + f'</select></label></div><h3>{_ui("Участники")}</h3><ol class="balancer-members">{members}</ol>'
                + _ui('<div class="balancer-add-row"><select data-member aria-label="Участник"><option value="">Выберите соединение или подписку</option>')
                + options(labels_by_member, "")
                + _ui('</select><button type="button" data-add>Добавить</button></div>'
                      '<div class="vpn-auto-actions"><button type="submit">Сохранить</button>'
                      '<button type="button" data-balancer-close>Отмена</button></div></form></dialog>'))

    def table_row(key, row):
        if not key:
            return _ui('<tbody><tr class="vpn-group-heading"><th scope="rowgroup" colspan="4">'
                    '<div class="vpn-group-bar"><div class="balancer-legacy"><strong>LOADBALANCE</strong> '
                    '<small class="vpn-group-meta">Общий пул включённых соединений</small>'
                    '</div></div></th></tr></tbody>')
        group = escape(key)
        name = escape(row["name"])
        count = len(row["members"])
        strategy = escape(strategies[row["strategy"]])
        target = row.get("failure", "REJECT")
        failure = escape(failures.get(target, target + unavailable))
        members = "".join(f'<li>{escape(labels_by_member.get(item, item + unavailable))}</li>'
                          for item in row["members"])
        detail = f'<ol>{members}</ol>' if members else _ui('<span>Участников нет</span>')
        return (f'<tbody><tr class="vpn-group-heading"><th scope="rowgroup" colspan="4"><div class="vpn-group-bar">'
                f'<button type="button" class="vpn-group-toggle" aria-expanded="false" data-balancer-toggle'
                f' aria-controls="balancer-members-{group}"><span><strong>{name}</strong> <small>({count})</small>'
                f'<small class="vpn-group-meta">{strategy} · {_ui("При отказе:")} {failure}</small></span></button>'
                f'<div class="vpn-group-actions"><button type="button" data-balancer-open="{group}">{_ui("Изменить")}</button>'
                + _ui('<form class="vpn-group-delete" method="post" action="/action" onsubmit="return confirm(\'Удалить балансировщик?\')">')
                + '<input type="hidden" name="action" value="balancer_change">'
                '<input type="hidden" name="operation" value="delete">'
                f'<input type="hidden" name="balancer" value="{group}"><button type="submit">{_ui("Удалить")}</button></form>'
                f'</div></div></th></tr><tr id="balancer-members-{group}" hidden>'
                f'<td colspan="4" class="balancer-expanded">{detail}</td></tr></tbody>')

    return ('<section class="routing-panel proxy-manager balancers">'
            + _ui('<div class="balancer-toolbar"><button type="button" data-balancer-open="new">Добавить балансировщик</button></div>'
                  '<div class="proxy-table-wrap"><table class="proxy-manager-table subscription-table" aria-label="Балансировщики">')
            + table_row("", DEFAULT) + "".join(table_row(key, row) for key, row in groups.items())
            + '</table></div></section>'
            + editor("", DEFAULT) + "".join(editor(key, row) for key, row in groups.items())
            + manager.VPN_GROUP_TABLE_STYLE + _ui('''<style>
.balancer-toolbar{margin:12px 0}.balancer-legacy{padding:8px 9px}
.balancer-expanded ol{margin:0;padding:3px 0 3px 28px}
body .balancer-editor{width:min(560px,calc(100vw - 36px));max-height:calc(100vh - 40px);overflow:auto;box-sizing:border-box;padding:22px;background:var(--ui-surface,#171e2b);color:var(--ui-text,#f4f7ff);border:1px solid var(--ui-border,#344056);border-radius:12px}
.balancer-editor::backdrop{background:rgba(0,0,0,.7)}
.balancer-editor h2{margin:0 0 18px;font-size:20px}
.balancer-editor h3{margin:16px 0 8px}
.balancer-editor .vpn-auto-fields{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:14px}
.balancer-editor label{display:grid;gap:6px;min-width:0;font-size:14px}
.balancer-editor label :is(input,select){width:100%;height:40px;margin:0}
.balancer-failure{grid-column:1/-1}
.balancer-add-row,.balancer-members li,.balancer-editor .vpn-auto-actions{display:flex;align-items:center;gap:6px}
.balancer-add-row select,.balancer-members li span{flex:1;min-width:0;overflow-wrap:anywhere}
.balancer-members{list-style:none;padding:0;margin:0 0 8px}
.balancer-members li{padding:6px 0;border-bottom:1px solid var(--ui-border)}
.balancer-editor .vpn-auto-actions{justify-content:flex-end;margin-top:18px}
.balancer-editor button{white-space:nowrap;margin:0}
@media(max-width:600px){.balancers .vpn-group-bar{grid-template-columns:1fr;gap:6px}.balancers .vpn-group-meta{display:block;margin-left:0}}
</style><script>
document.addEventListener('click',event=>{
 const open=event.target.closest('[data-balancer-open]');
 if(open){document.getElementById('balancer-'+open.dataset.balancerOpen)?.showModal();return;}
 const close=event.target.closest('[data-balancer-close]');
 if(close){close.closest('dialog')?.close();return;}
 const toggle=event.target.closest('[data-balancer-toggle]');
 if(toggle){
  const expanded=toggle.getAttribute('aria-expanded')!=='true';
  toggle.setAttribute('aria-expanded',String(expanded));
  document.getElementById(toggle.getAttribute('aria-controls')).hidden=!expanded;
 }
});
for(const form of document.querySelectorAll('.balancer-editor form')){
 const list=form.querySelector('.balancer-members'),select=form.querySelector('[data-member]');
 const updateOrderButtons=()=>{
  for(const row of list.children){
   row.querySelector('[data-move="-1"]').disabled=!row.previousElementSibling;
   row.querySelector('[data-move="1"]').disabled=!row.nextElementSibling;
  }
 };
 updateOrderButtons();
 form.addEventListener('click',event=>{
  const button=event.target.closest('button:is([data-add],[data-remove],[data-move])');
  if(!button||button.disabled)return;
  if(button.hasAttribute('data-add')){
   if(!select.value||Array.from(list.querySelectorAll('input')).some(input=>input.value===select.value))return;
   const li=document.createElement('li');
   li.innerHTML='<span></span><input type="hidden" name="member"><button type="button" data-move="-1" aria-label="Выше">↑</button> <button type="button" data-move="1" aria-label="Ниже">↓</button> <button type="button" data-remove>Убрать</button>';
   li.querySelector('input').value=select.value;
   li.querySelector('span').textContent=select.selectedOptions[0].textContent;
   list.append(li); select.selectedIndex=0;
  }else if(button.hasAttribute('data-remove'))button.closest('li').remove();
  else if(button.dataset.move){
   const row=button.closest('li');
   if(button.dataset.move==='-1'&&row.previousElementSibling)list.insertBefore(row,row.previousElementSibling);
   if(button.dataset.move==='1'&&row.nextElementSibling)list.insertBefore(row.nextElementSibling,row);
  }
  updateOrderButtons();
 });
}
</script>'''))
