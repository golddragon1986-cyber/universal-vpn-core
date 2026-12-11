"""Eligibility and isolated Mihomo health checks for user-defined balancers."""

from html import escape

from proxy_manager import TEST
from ui_i18n import text as _ui


INTERVAL = 120
TIMEOUT = 5000


def parse(data):
    conditions = {}
    for key in ("include", "exclude"):
        raw = data.get(key, [""])[0]
        if len(raw) > 256 or any(ord(char) < 32 for char in raw):
            raise ValueError("Проверьте фильтры по имени.")
        terms = list(dict.fromkeys(term.strip() for term in raw.split(",") if term.strip()))
        if terms:
            conditions[key] = terms
    if data.get("enabled_only", [""])[0] == "1":
        conditions["enabled_only"] = True
    try:
        interval = int(data.get("check_interval", [INTERVAL])[0])
        timeout = int(data.get("check_timeout", [TIMEOUT // 1000])[0])
        if not (10 <= interval <= 86400 and 1 <= timeout <= 60 and timeout < interval):
            raise ValueError
    except (TypeError, ValueError):
        raise ValueError("Проверьте интервал и таймаут. Таймаут должен быть меньше интервала.") from None
    if interval != INTERVAL:
        conditions["interval"] = interval
    if timeout * 1000 != TIMEOUT:
        conditions["timeout"] = timeout * 1000
    return conditions


def fields(row):
    values = row.get("conditions", {})
    checked = " checked" if values.get("enabled_only") else ""
    return (
        f'<h3>{_ui("Условия участия")}</h3><div class="vpn-auto-fields balancer-conditions">'
        f'<label>{_ui("Имя содержит")}<input name="include" maxlength="256" '
        f'value="{escape(",".join(values.get("include", ())))}"></label>'
        f'<label>{_ui("Исключить по имени")}<input name="exclude" maxlength="256" '
        f'value="{escape(",".join(values.get("exclude", ())))}"></label>'
        '<small class="hint balancer-failure">'
        + _ui("Фрагменты через запятую. Достаточно одного совпадения. Исключения имеют приоритет.")
        + '</small><label class="balancer-failure balancer-enabled-only">'
        f'<input type="checkbox" name="enabled_only" value="1"{checked}>{_ui("Только включённые соединения")}</label>'
        f'<label>{_ui("Интервал проверки, с")}<input type="number" name="check_interval" min="10" max="86400" '
        f'value="{int(values.get("interval", INTERVAL))}" required></label>'
        f'<label>{_ui("Таймаут проверки, с")}<input type="number" name="check_timeout" min="1" max="60" '
        f'value="{values.get("timeout", TIMEOUT) // 1000}" required></label>'
        '<small class="hint balancer-failure">'
        + _ui("После ошибки или таймаута узел выбывает до успешной проверки (HTTP 204).")
        + '</small></div>'
    )


def _enabled(node, db):
    return db.get("balance_overrides", {}).get(node["proxy"]["name"], node.get("balance", True))


def eligible(node, db, conditions):
    if node.get("stale") or (conditions.get("enabled_only") and not _enabled(node, db)):
        return False
    if not conditions.get("include") and not conditions.get("exclude"):
        return True
    names = (node["proxy"]["name"], node.get("source_label"), node.get("provider_scenario", {}).get("name"))
    labels = [name.casefold() for name in names if name]

    def matches(key):
        return any(term.casefold() in label for term in conditions.get(key, ()) for label in labels)

    return (not conditions.get("include") or matches("include")) and not matches("exclude")


def pool_members(db, key, row, channels):
    conditions = row.get("conditions", {})
    nodes = {node["proxy"]["name"]: node for node in db.get("nodes", ())
             if node["proxy"]["name"] in channels and eligible(node, db, conditions)}
    members, subpools = [], {}
    for item in row["members"]:
        kind, _, target = item.partition(":")
        if kind == "node" and target in nodes:
            members.append(channels[target])
        elif kind == "sub" and target in db.get("subscriptions", {}):
            group = "BAL-SUB-" + target + ("-" + key if conditions else "")
            pool = [channels[name] for name, node in nodes.items()
                    if node.get("subscription") == target and _enabled(node, db)]
            if pool:
                subpools[group] = pool
                members.append(group)
    return list(dict.fromkeys(members)), subpools


def health(key, row):
    conditions = row.get("conditions", {})
    # Mihomo indexes health statistics by URL. The fragment stays local.
    return {"url": TEST + ("#" + key if conditions else ""),
            "interval": conditions.get("interval", INTERVAL), "timeout": conditions.get("timeout", TIMEOUT),
            "expected-status": 204, "lazy": not conditions}
