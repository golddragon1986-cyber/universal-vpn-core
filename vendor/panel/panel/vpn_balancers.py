"""Named routing groups backed by Mihomo proxy groups."""
import copy
import hashlib
import html
import json
import re
import uuid
from urllib.parse import urlencode, urlsplit

import balancer_conditions
import profile_pool_settings as pool_settings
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


def srv_names(path="/etc/mihomo/srv.yaml"):
    names = []
    in_proxies = False
    with open(path, encoding="utf-8") as f:
        for line in f:
            if re.match(r"^proxies:\s*(?:#.*)?$", line):
                in_proxies = True
                continue
            if in_proxies and line and not line[0].isspace() and not line.startswith("#"):
                break
            if in_proxies:
                match = re.match(r"^\s+-\s+name:\s*(.*?)\s*(?:#.*)?$", line)
                if match:
                    name = match.group(1).strip()
                    if len(name) >= 2 and name[0] == name[-1] and name[0] in ("'", '"'):
                        name = name[1:-1]
                    if not name or "," in name or "\n" in name:
                        raise ValueError("ERROR: invalid proxy name in srv.yaml")
                    names.append(name)
    return names


def shared_members(db, names):
    nodes = {node["proxy"]["name"]: node for node in db.get("nodes", ())}
    overrides = db.get("balance_overrides", {})
    return [name for name in names if overrides.get(name, nodes.get(name, {}).get("balance", True))]


def configure_shared_group(text, db):
    strategy = db.get("loadbalance_strategy", DEFAULT["strategy"])
    if strategy not in STRATEGIES:
        raise ValueError("Проверьте стратегию и состав балансировщика.")
    kind = strategy if strategy in {"url-test", "fallback"} else "load-balance"
    fields = f"    type: {kind}\n"
    if kind == "load-balance":
        fields += f"    strategy: {strategy}\n"
    fields += (f"    url: {manager.TEST}\n    interval: 120\n    timeout: 5000\n"
               "    lazy: false\n    expected-status: 204\n")
    header = "  - name: LOADBALANCE\n"
    if text.count(header) != 1:
        raise ValueError("Missing or duplicate LOADBALANCE group")
    start = text.index(header) + len(header)
    end = text.index("      # BEGIN BALANCE-CHANNELS", start)
    block = re.sub(r"^    (type|strategy|url|interval|timeout|lazy|expected-status):.*\n",
                   "", text[start:end], flags=re.M)
    if "    proxies:\n" not in block or re.search(r"^  - ", block, re.M):
        raise ValueError("Invalid LOADBALANCE group")
    return text[:start] + fields + block + text[end:]


def _profile_rows(db):
    nodes = {node["proxy"]["name"]: node for node in db.get("nodes", ())}
    for sid, key, profile in manager.subscription_profiles(db, nodes):
        node = nodes[key]
        model = node.get("provider_profile") or {}
        policy = model.get("policy", {})
        if policy.get("balancer_tag") and len(policy.get("candidate_tags", ())) > 1:
            yield key, node, profile


def _strategy_target(db, key):
    if key == "LOADBALANCE":
        return db, "loadbalance_strategy", DEFAULT["strategy"]
    for name, node, _ in _profile_rows(db):
        if key == name:
            return node, "provider_balance_strategy", "provider"
    raise ValueError("Балансировщик не найден.")


def _strategy_baseline(db, key):
    target, field, default = _strategy_target(db, key)
    # A traffic counter refresh or a rename is independent of the selected strategy.
    identity = [key, target.get(field, default)]
    if default == "provider":
        identity.extend((target["subscription"], target["provider_profile_key"],
                         target["provider_profile"]["policy"]))
    return hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()


def _validate_strategy(db, key, strategy, baseline):
    target, field, default = _strategy_target(db, key)
    if strategy != default and strategy not in STRATEGIES:
        raise ValueError("Проверьте стратегию и состав балансировщика.")
    if baseline != _strategy_baseline(db, key):
        raise ValueError("Балансировщик изменился. Обновите страницу и повторите выбор.")
    return target, field, default


def stage_strategy(data):
    from scenario_side_draft import get, put

    key = data.get("balancer", [""])[0]
    strategy = data.get("strategy", [""])[0]
    db = manager.read()
    pending = get("balancers", key)
    baseline = pending["baseline"] if pending else data.get("baseline", [None])[0] or _strategy_baseline(db, key)
    target, field, default = _validate_strategy(db, key, strategy, baseline)
    entry = None if strategy == target.get(field, default) else {"baseline": baseline, "strategy": strategy}
    put("balancers", key, entry)
    return "Стратегия сохранена в черновике."


def apply_strategies(db, entries):
    changed = []
    for key, entry in entries.items():
        strategy = entry["strategy"]
        target, field, default = _validate_strategy(db, key, strategy, entry["baseline"])
        if strategy == default:
            target.pop(field, None)
        else:
            target[field] = strategy
        if default == "provider":
            from vpn_subscriptions import sync_profile_members
            sync_profile_members(db, target)
            changed.append(target)
    return changed


_POOL_CHANGED = "Группа серверов изменилась. Обновите страницу."


def _profile_group(db, task_id):
    for key, node, profile in _profile_rows(db):
        if task_id == "pool-" + key:
            return key, node, profile
    raise ValueError("Балансировщик не найден.")


def _pool_revision(node, pending=None):
    # Replacing a server under the same tag also invalidates an open editor.
    # Traffic, scenario edits and an independent mode change do not.
    model = node["provider_profile"]
    fields = [node["subscription"], node["provider_profile_key"], model["policy"], model["proxies"],
              node.get("provider_pool_settings"), pending]
    if model.get("pool_groups"):
        fields.append(model["pool_groups"])
    return hashlib.sha256(json.dumps(fields, sort_keys=True).encode()).hexdigest()


def _editor_revision(db, node, pending):
    # A foreign endpoint may change under the same name while the picker is open.
    endpoints = [(n.get("proxy"), n.get("provider_profile"), n.get("client"), n.get("stale"),
                  n.get("balance"), n.get("subscription")) for n in db["nodes"]]
    return hashlib.sha256(json.dumps([_pool_revision(node, pending), endpoints,
                                      db.get("balance_overrides"), db.get("balancers")], sort_keys=True).encode()).hexdigest()


def _source_revision(db, owner, sources):
    from profile_pool_sources import resolve

    selected = resolve(db, owner, sources)
    return hashlib.sha256(json.dumps([(tag, row["proxy"]) for tag, row in selected.items()],
                                     sort_keys=True).encode()).hexdigest()


def _pending_settings(db, node, entry):
    from scheduler import checked_profile_flow, default_profile_flow

    if not entry:
        return node.get("provider_pool_settings")
    base = node["provider_profile"]
    model = pool_settings.selected_model(base, entry)
    group = entry["group"]
    if entry["baseline"] != _pool_revision(node) or group != model["policy"]["balancer_tag"]:
        raise ValueError(_POOL_CHANGED)
    if entry["values"] is None:
        return None
    sources = entry.get("sources")
    if sources:
        owner = "pool-" + node["proxy"]["name"]
        if entry.get("source_revision") != _source_revision(db, owner, sources):
            raise ValueError(_POOL_CHANGED)
        model = pool_settings.with_sources(model, owner, sources, db, strict=True)
    settings = pool_settings.make_settings(model, group, entry["values"])
    values = pool_settings.values(pool_settings.effective(model, settings))
    flow = checked_profile_flow(group, values, entry.get("flow", default_profile_flow()))
    if sources or model is not base or flow != default_profile_flow():
        settings = settings or {"group": group, "values": {}}
        if sources:
            settings["sources"] = sources
        if flow != default_profile_flow():
            settings["flow"] = flow
    return settings


def profile_groups(db, subscription=None):
    """Offer only groups backed by a compiled profile, with no outbound credentials."""
    groups = []
    for key, node, profile in _profile_rows(db):
        sid = node["subscription"]
        if subscription is not None and sid != subscription:
            continue
        name, _ = manager.connection_label(key, node, subscription=True, profile=profile)
        base = node["provider_profile"]
        for group in dict.fromkeys([base["policy"]["balancer_tag"], *base.get("pool_groups", {})]):
            model = pool_settings.selected_model(base, {"group": group})
            tags = pool_settings.members(model, group)
            if not tags:
                continue
            policy = model["policy"]
            groups.append({"id": "pool-" + key, "group": group, "name": name, "members": tags,
                           "subscription": db["subscriptions"][sid].get("name") or sid,
                           "host": urlsplit(policy.get("probe", {}).get("url", "")).hostname or "",
                           "defaults": pool_settings.values(policy)})
    return groups


def profile_cards(db):
    """Keep inactive policies editable without starting their VPN clients or timers."""
    cards = []
    for key, node, profile in _profile_rows(db):
        if node.get("provider_balance_strategy", "provider") != "provider":
            continue
        overrides = node.get("provider_pool_settings")
        model = pool_settings.selected_model(node["provider_profile"], overrides)
        policy = pool_settings.effective(model, overrides)
        name, _ = manager.connection_label(key, node, subscription=True, profile=profile)
        cards.append({"id": "pool-" + key, "name": name, "interval": pool_settings.values(policy)["interval"]})
    return cards


def profile_settings(task_id):
    """Expose the editable policy of the current group, keeping private provider URLs hidden."""
    from scenario_side_draft import get
    from scheduler import default_profile_flow
    from profile_pool_sources import catalog, group_key

    db = manager.read()
    key, node, profile = _profile_group(db, task_id)
    base = node["provider_profile"]
    pending = get("profile_pools", key)
    # Never replay an old draft against new endpoints. Let the user reopen
    # this group and replace the conflicting entry without losing other edits.
    conflict = False
    try:
        settings = _pending_settings(db, node, pending)
    except ValueError:
        if not pending:
            raise
        conflict = True
        settings = node.get("provider_pool_settings")
    model = pool_settings.selected_model(base, settings)
    group = model["policy"]["balancer_tag"]
    current = settings if settings and settings.get("group") == group else {}
    model = pool_settings.with_sources(model, task_id, current.get("sources"), db)
    policy = model["policy"]
    effective = pool_settings.effective(model, current)
    name, _ = manager.connection_label(key, node, subscription=True, profile=profile)
    return {
        "ok": True, "id": task_id, "name": name, "group": group,
        "catalog": catalog(db, task_id), "sources": current.get("sources") or [group_key(task_id, group)],
        "groups": profile_groups(db, node["subscription"]), "provider_group": base["policy"]["balancer_tag"],
        "flow": current.get("flow", default_profile_flow()), "members": pool_settings.members(model, group),
        "host": urlsplit(policy.get("probe", {}).get("url", "")).hostname or "",
        "baseline": _editor_revision(db, node, pending), "pending": bool(pending), "conflict": conflict,
        "custom": bool(settings), "values": pool_settings.values(effective), "defaults": pool_settings.values(policy),
    }


def stage_profile_settings(data):
    from scenario_side_draft import get, put
    from profile_pool_sources import group_key

    db = manager.read()
    owner = data.get("id", [""])[0]
    key, node, _ = _profile_group(db, owner)
    group = data.get("group", [""])[0]
    pending = get("profile_pools", key)
    if data.get("baseline", [""])[0] != _editor_revision(db, node, pending):
        raise ValueError(_POOL_CHANGED)
    entry = {"group": group, "baseline": _pool_revision(node), "values": None}
    if data.get("reset", [""])[0] != "1":
        try:
            entry["values"] = json.loads(data.get("payload", [""])[0])
            if "flow" in data:
                entry["flow"] = json.loads(data["flow"][0])
            if "sources" in data:
                entry["sources"] = json.loads(data["sources"][0])
        except (ValueError, RecursionError):
            raise ValueError("Проверьте параметры отбора серверов.") from None
        if not isinstance(entry["values"], dict):
            raise ValueError("Проверьте параметры отбора серверов.")
        if "sources" in entry:
            sources = pool_settings.checked_sources(entry.pop("sources"))
            if sources != [group_key(owner, group)]:
                entry.update(sources=sources, source_revision=_source_revision(db, owner, sources))
    settings = _pending_settings(db, node, entry)
    put("profile_pools", key, None if settings == node.get("provider_pool_settings") else entry)
    return "Настройки отбора серверов сохранены в черновике."


def apply_profile_settings(db, entries):
    from vpn_subscriptions import sync_profile_members

    changed = []
    for key, entry in entries.items():
        _, node, _ = _profile_group(db, "pool-" + key)
        settings = _pending_settings(db, node, entry)
        if settings is None:
            node.pop("provider_pool_settings", None)
        else:
            node["provider_pool_settings"] = settings
        sync_profile_members(db, node)
        changed.append(node)
    return changed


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
    pools = set()
    primary = {}
    balancers = db.get("balancers", {})

    def group(name, strategy, members, owner):
        options = {"name": name, "type": strategy if strategy in {"fallback", "url-test"} else "load-balance",
                   "proxies": members, **balancer_conditions.health(owner, balancers[owner])}
        if options["type"] == "load-balance":
            options["strategy"] = strategy
        groups.append(options)

    for key, row in balancers.items():
        members, subpools = balancer_conditions.pool_members(db, key, row, channels)
        for tag, pool in subpools.items():
            if tag not in pools:
                pools.add(tag)
                group(tag, "round-robin", pool, key)
        if members:
            primary[key] = key + "-POOL"
            group(primary[key], row["strategy"], members, key)

    for key, row in balancers.items():
        chain, failure = fallback_chain(balancers, key, row.get("failure", "REJECT"))
        candidates = [primary[member] for member in [key, *chain] if member in primary]
        if not candidates:
            groups.append({"name": key, "type": "select", "proxies": [failure]})
            continue
        # A failed health check of a nested wrapper would hide its terminal REJECT.
        # Try the primary pools in order and apply the last balancer's policy once.
        group(key, "fallback", [failure, *candidates] if failure == "REJECT" else [*candidates, failure], key)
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
            conditions = (balancer_conditions.parse(data)
                          if data.keys() & {"check_interval", "check_timeout", "include", "exclude", "enabled_only"}
                          else groups.get(key, {}).get("conditions", {}))
            groups[key] = {"name": name, "strategy": strategy, "failure": failure, "members": members}
            if conditions:
                groups[key]["conditions"] = conditions
        if db != old:
            manager.put(manager.DB, db)
            try:
                manager.sync()
            except Exception:
                manager.put(manager.DB, old)
                manager.sync()
                raise
    return "Балансировщики обновлены."


def render(*, db=None, show_tasks=True):
    from scenario_side_draft import get
    from scheduler import SCHEDULER, render_profile_editor
    from vpn_profile_runtime import selected_pool_tags

    with SCHEDULER.lock:
        active_tasks = {key.removeprefix("pool-") for key in SCHEDULER.profile_tasks}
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
                + _ui('</select><button type="button" data-add>Добавить</button></div>')
                + balancer_conditions.fields(row)
                + _ui('<div class="vpn-auto-actions"><button type="submit">Сохранить</button>'
                      '<button type="button" data-balancer-close>Отмена</button></div></form></dialog>'))

    def task_link(label, **params):
        if not show_tasks:
            return ""
        query = urlencode({"tab": "scheduler", **params})
        return f'<a class="balancer-task" href="/?{escape(query)}">{_ui(label)}</a>'

    def table_row(key, label, count, description, detail, *, removable=False, profile_task=False):
        group = escape(key)
        task_marker = ""
        if profile_task:
            hidden = "" if get("profile_pools", key) else " hidden"
            task_marker = f'<span id="balancer-draft-pool-{group}"{hidden}> ({_ui("Черновик")})</span>'
        delete = ""
        if removable:
            delete = (_ui('<form class="vpn-group-delete" method="post" action="/action" onsubmit="return confirm(\'Удалить балансировщик?\')">')
                      + '<input type="hidden" name="action" value="balancer_change">'
                      '<input type="hidden" name="operation" value="delete">'
                      f'<input type="hidden" name="balancer" value="{group}"><button type="submit">{_ui("Удалить")}</button></form>')
        return (f'<tbody><tr class="vpn-group-heading"><th scope="rowgroup" colspan="4"><div class="vpn-group-bar">'
                f'<button type="button" class="vpn-group-toggle" aria-expanded="false" data-balancer-toggle'
                f' aria-controls="balancer-members-{group}"><span><strong>{escape(label)}</strong> <small>({count})</small>'
                f'<small class="vpn-group-meta">{escape(description)}{task_marker}</small></span></button>'
                f'<div class="vpn-group-actions"><button type="button" data-balancer-open="{group}">{_ui("Изменить")}</button>'
                f'{delete}</div></div></th></tr><tr id="balancer-members-{group}" hidden>'
                f'<td colspan="4" class="balancer-expanded">{detail}</td></tr></tbody>')

    def channel_list(names):
        rows = []
        for name in names:
            node = nodes.get(name, {})
            sid = node.get("subscription")
            source = db.get("subscriptions", {}).get(sid, {}).get("name", "")
            label, flag = manager.connection_label(name, node, subscription=bool(sid), profile=profiles.get(name))
            rows.append(f'<li>{escape(" ".join(filter(None, (flag, label))))}'
                        f'<small class="vpn-group-meta">{escape(source)}</small></li>')
        return '<ol>' + "".join(rows) + '</ol>' if rows else _ui('<span>Участников нет</span>')

    def named_row(key, row):
        target = row.get("failure", "REJECT")
        failure = failures.get(target, target + unavailable)
        description = f'{strategies[row["strategy"]]} · {_ui("При отказе:")} {failure}'
        members, subpools = balancer_conditions.pool_members(db, key, row, {name: name for name in nodes})
        names = list(dict.fromkeys(name for member in members for name in subpools.get(member, (member,))))
        detail = channel_list(names) + task_link("Создать задачу проверки", create_balancer=key)
        return table_row(key, row["name"], len(names), description, detail, removable=True)

    def strategy_editor(key, label, current, choices, hint):
        group = escape(key)
        return (f'<dialog class="vpn-auto-dialog balancer-editor" id="balancer-{group}" aria-labelledby="balancer-title-{group}">'
                f'<h2 id="balancer-title-{group}">{escape(label)}</h2>'
                '<form method="post" action="/action"><input type="hidden" name="action" value="balancer_strategy">'
                f'<input type="hidden" name="balancer" value="{group}">'
                f'<input type="hidden" name="baseline" value="{_strategy_baseline(db, key)}">'
                f'<label>{_ui("Стратегия")}<select name="strategy">{options(choices, current)}</select></label>'
                f'<p class="hint">{escape(hint)}</p>'
                + _ui('<div class="vpn-auto-actions"><button type="submit">Сохранить в черновик</button>'
                      '<button type="button" data-balancer-close>Отмена</button></div></form></dialog>'))

    def mode(key, saved, choices):
        entry = get("balancers", key)
        current = entry["strategy"] if entry else saved
        description = choices.get(saved, saved)
        if entry:
            description += " → " + choices[current] + " (" + _ui("Черновик") + ")"
        return current, description

    nodes = {node["proxy"]["name"]: node for node in db.get("nodes", ())}
    profiles = {name: profile for _, name, profile in manager.subscription_profiles(db, nodes)}
    try:
        extra = srv_names()
    except FileNotFoundError:
        extra = []
    shared = shared_members(db, [*extra, *nodes])
    current, strategy = mode("LOADBALANCE", db.get("loadbalance_strategy", DEFAULT["strategy"]), strategies)
    description = _ui("Общий пул включённых соединений") + " · " + strategy
    detail = channel_list(shared) if shared else _ui("Нет включённых соединений. Используется DIRECT.")
    detail += task_link("Создать задачу проверки", create_balancer="LOADBALANCE")
    shared_row = table_row("LOADBALANCE", "LOADBALANCE", len(shared), description, detail)
    dialogs = [strategy_editor("LOADBALANCE", "LOADBALANCE", current, strategies,
                               _ui("Состав меняется автоматически при включении и отключении соединений в разделе VPN."))]
    imported = []
    has_task_editor = False
    choices = {"provider": _ui("По правилам провайдера") + " · leastLoad", **strategies}
    for key, node, profile in _profile_rows(db):
        sid = node["subscription"]
        source = db["subscriptions"][sid].get("name") or sid
        name, flag = manager.connection_label(key, node, subscription=True, profile=profile)
        label = " ".join(filter(None, (flag, name)))
        saved = node.get("provider_balance_strategy", "provider")
        # Membership represents the applied pool even if a pending edit has become stale.
        overrides = node.get("provider_pool_settings") if saved == "provider" else None
        model = pool_settings.selected_model(node["provider_profile"], overrides)
        if overrides and overrides.get("sources"):
            model = pool_settings.with_sources(model, "pool-" + key, overrides["sources"], db)
        policy = pool_settings.effective(model, overrides)
        tags = pool_settings.members(model, policy["balancer_tag"])
        current, strategy = mode(key, saved, choices)
        selected = selected_pool_tags(key)
        description = source + " · " + strategy
        if saved == "provider":
            target = policy.get("expected") or _ui("Автоматически")
            description += f' · {policy["balancer_tag"]} · {_ui("Цель отбора")} {target} / {len(tags)}'
        detail = f'<ol data-pool="{escape(key)}">'
        fallback = policy.get("fallback_tag") if saved == "provider" else None
        for tag in dict.fromkeys([*tags, *([fallback] if fallback in model["proxies"] else [])]):
            endpoint = model["proxies"].get(tag, {})
            host = str(endpoint.get("server", ""))
            if ":" in host and not host.startswith("["):
                host = "[" + host + "]"
            address = f'{host}:{endpoint["port"]}' if host and endpoint.get("port") else host
            backup = " · " + _ui("Резерв") if tag == fallback else ""
            member = policy.get("profile_labels", {}).get(tag, tag)
            detail += (f'<li><div class="balancer-server"><span>{escape(member + backup)}</span>'
                       f'<span class="hint">{escape(address)}</span>'
                       f'<strong class="vpn-group-active" data-pool-tag="{escape(tag)}"'
                       f'{"" if tag in selected else " hidden"}>{_ui("В пуле")}</strong></div></li>')
        detail += '</ol>'
        if saved != "provider":
            detail += task_link("Создать задачу проверки", check_profile=key)
        elif show_tasks:
            if key not in active_tasks:
                detail += f'<small class="hint">{_ui("Задача отбора запускается вместе с профилем.")}</small>'
            detail += (f'<button type="button" class="balancer-task" data-balancer-task="pool-{escape(key)}" '
                       f'aria-haspopup="dialog" aria-controls="scheduler-dialog">{_ui("Настроить отбор")}</button>')
            has_task_editor = True
        imported.append(table_row(key, label, len(tags), description, detail, profile_task=saved == "provider"))
        dialogs.append(strategy_editor(key, label, current, choices, _ui(
            "В режиме провайдера состав выбирает задача планировщика. В остальных режимах Mihomo использует всех кандидатов.")))

    profile_table = ""
    if imported:
        profile_table = (f'<h3>{_ui("Балансировщики подписок")}</h3>'
                         '<div class="proxy-table-wrap"><table class="proxy-manager-table subscription-table">'
                         + "".join(imported) + '</table></div>')

    return ('<section class="routing-panel proxy-manager balancers">'
            + _ui('<div class="balancer-toolbar"><button type="button" data-balancer-open="new">Добавить балансировщик</button></div>'
                  '<div class="proxy-table-wrap"><table class="proxy-manager-table subscription-table" aria-label="Балансировщики">')
            + shared_row + "".join(named_row(key, row) for key, row in groups.items())
            + '</table></div>' + profile_table + '</section>'
            + editor("", DEFAULT) + "".join(editor(key, row) for key, row in groups.items()) + "".join(dialogs)
            + (render_profile_editor(db, extra) if has_task_editor else "")
            + manager.VPN_GROUP_TABLE_STYLE + _ui('''<style>
.balancer-toolbar{margin:12px 0}
.balancers h3{margin:22px 0 10px}
body .balancers .subscription-table .vpn-group-bar .vpn-group-toggle{white-space:normal;overflow-wrap:anywhere}
.balancers .vpn-group-meta{display:block;margin:3px 0 0;font-size:13px}
.balancers .balancer-expanded{white-space:normal;overflow-wrap:anywhere;text-align:left;padding:12px 20px}
.balancers .balancer-expanded .vpn-group-meta{display:inline;margin-left:10px}
.balancer-server{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,2fr) minmax(60px,auto);gap:10px;align-items:center}
.balancer-server .hint{margin:0}
.balancer-expanded li{padding:6px 0}
.balancer-task{display:block;width:fit-content;margin:10px 0 4px}
.balancer-editor .balancer-enabled-only{display:flex;align-items:center}
.balancer-editor .balancer-enabled-only input{width:auto;height:auto}
.balancer-editor .balancer-conditions small{margin:0}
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
@media(max-width:600px){.balancers .vpn-group-bar,.balancer-editor .vpn-auto-fields,.balancer-server{grid-template-columns:1fr;gap:6px}.balancers .vpn-group-meta{display:block;margin-left:0}}
</style><script>
(()=>{
let refreshing=false;
async function updatePools(){
 if(refreshing||document.hidden)return;
 const pools=document.querySelectorAll('.balancers tr:not([hidden]) [data-pool]');
 if(!pools.length)return;
 refreshing=true;
 try{
  const response=await fetch('/api/balancers/selection',{cache:'no-store',signal:AbortSignal.timeout(5000)});
  if(!response.ok)return;
  const data=await response.json();
  for(const pool of pools){
   const selected=new Set(data[pool.dataset.pool]||[]);
   for(const tag of pool.querySelectorAll('[data-pool-tag]'))tag.hidden=!selected.has(tag.dataset.poolTag);
  }
 }catch{}finally{refreshing=false;}
}
if(document.querySelector('.balancers [data-pool]'))setInterval(updatePools,10000);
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
  if(expanded)updatePools();
 }
});
for(const form of document.querySelectorAll('.balancer-editor form')){
 const list=form.querySelector('.balancer-members'),select=form.querySelector('[data-member]');
 if(!list)continue;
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
})();
</script>'''))
