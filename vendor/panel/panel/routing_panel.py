from ui_i18n import text as _ui, message as _ui_message
from durable_io import replace as durable_replace
#!/usr/bin/env python3
import html
import json
import logging
import os
import proxy_manager
import subprocess
import tempfile
from urllib.request import Request, urlopen

BASE = "/etc/mihomo/rules"
SETTINGS = os.path.join(BASE, "routing-settings.json")
API = "http://127.0.0.1:9090"
APPLY = os.path.join(BASE, "apply-service-routes.py")
BUILDER = os.path.join(BASE, "build-service-routes.py")


def api_json(path):
    with urlopen(API + path, timeout=8) as response:
        return json.loads(response.read().decode("utf-8"))


def global_info():
    return api_json("/proxies/SELECTOR")


def available_main_routes(info):
    from vpn_balancers import order_routes, route_labels

    choices = info.get("all", [])
    db = proxy_manager.read()
    managed = {
        item.get("proxy", {}).get("name"): item
        for item in db.get("nodes", [])
        if isinstance(item, dict) and isinstance(item.get("proxy"), dict)
    }
    overrides = db.get("balance_overrides", {})
    available = []
    for name in choices:
        if not isinstance(name, str) or name == "SELECTOR":
            continue
        if name.startswith("CHANNEL-"):
            proxy_name = name[len("CHANNEL-"):]
            enabled = overrides.get(
                proxy_name,
                managed.get(proxy_name, {}).get("balance", True),
            )
            if not bool(enabled):
                continue
        available.append(name)
    return order_routes(available, route_labels(db))


def read_settings(current="DIRECT"):
    data = {}
    from configuration_draft import state_path
    path = state_path(SETTINGS)
    if path.is_file():
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
        if not isinstance(data, dict):
            raise RuntimeError("routing-settings.json must contain an object")
    return normalize_settings(data, current)


def normalize_settings(data, current="DIRECT"):
    result = {
        "main_proxy": str(data.get("main_proxy", current)),
        "services_enabled": bool(data.get("services_enabled", True)),
    }
    from quick_scenarios import PRESETS, USER_SCENARIO, scenario_kind
    if isinstance(data.get("scenario_profiles"), dict):
        result["scenario_profiles"] = {key: value for key, value in data["scenario_profiles"].items()
                                       if (key in PRESETS or USER_SCENARIO.fullmatch(key)) and isinstance(value, dict)}
    if type(data.get("scenario_id_high_water")) is int and data["scenario_id_high_water"] > 0:
        result["scenario_id_high_water"] = data["scenario_id_high_water"]
    selected = data.get("quick_scenario")
    if isinstance(selected, str) and (selected in PRESETS or selected in result.get("scenario_profiles", {})):
        result["quick_scenario"] = selected
    from provider_priority import selected_subscription
    if subscription := selected_subscription({"main_proxy": result["main_proxy"],
                                               "subscription_scenario": data.get("subscription_scenario")}):
        result["subscription_scenario"] = subscription
    kind = scenario_kind(result)
    if kind == "outside-ru" and data.get("outside_ru_geodata") is True:
        result["outside_ru_geodata"] = True
    if kind == "whitelist" and isinstance(data.get("whitelist_node_dns"), dict):
        result["whitelist_node_dns"] = data["whitelist_node_dns"]
    if "dns_enhanced_mode_before_direct" in data:
        result["dns_enhanced_mode_before_direct"] = str(data["dns_enhanced_mode_before_direct"])
    return result


def resolve_target(target=None):
    """Resolve an inherited route for policies that need its concrete behavior."""
    if target and target != "SELECTOR": return target
    route = read_settings()["main_proxy"]
    if route == "SELECTOR": raise ValueError("Основной маршрут не может ссылаться на себя")
    return route


def write_settings(data):
    fd, temp_path = tempfile.mkstemp(prefix=".routing-settings-", dir=BASE)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(data, f, ensure_ascii=False, indent=2)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        durable_replace(temp_path, SETTINGS)
    finally:
        if os.path.exists(temp_path):
            os.unlink(temp_path)


def set_global_proxy(name):
    info = global_info()
    choices = info.get("all", [])
    if name not in choices:
        raise RuntimeError("Unknown SELECTOR route: " + name)

    body = json.dumps({"name": name}).encode("utf-8")
    req = Request(
        API + "/proxies/SELECTOR",
        data=body,
        headers={"Content-Type": "application/json"},
        method="PUT",
    )
    with urlopen(req, timeout=10) as response:
        response.read()


def apply_services(*, rebuild=False):
    for path in (BUILDER, APPLY) if rebuild else (APPLY,):
        result = subprocess.run(
            ["python3", path],
            capture_output=True,
            text=True,
            timeout=60,
        )
        if result.returncode:
            message = (result.stderr or result.stdout or "apply failed").strip()
            raise RuntimeError(message[-1800:])
        if path == BUILDER:
            from domain_provider import update_split

            update_split(offline=True)
    return (result.stdout or "Service rules applied").strip()


def main_route_choices(choices, db=None):
    from vpn_balancers import route_labels
    balancer_labels = route_labels(db)
    for name in choices:
        label = (_ui("TRANSIT · контейнер → NAT RouterOS") if name == "TRANSIT" else
                 name[len("CHANNEL-"):] if name.startswith("CHANNEL-") else name)
        yield name, balancer_labels.get(name, label)


def main_route_options(choices, selected, current=None):
    options = []
    for name, label in main_route_choices(choices):
        mark = " selected" if name == selected else ""
        current_class = ' class="current-route"' if name == (selected if current is None else current) else ""
        options.append(
            '<option value="' + html.escape(name, quote=True) + '"' +
            current_class + mark + '>' + html.escape(label) + '</option>'
        )
    return options


def render_routing_panel(view):
    try:
        info = global_info()
        choices = available_main_routes(info)
        current = info.get("now", "DIRECT")
        settings = read_settings(current)

        selected = settings["main_proxy"] if settings["main_proxy"] in choices else "DIRECT"

        options = main_route_options(choices, selected, current)

        services_enabled = bool(settings["services_enabled"])
        error = ""
    except Exception as e:
        options = ['<option value="DIRECT">DIRECT</option>']
        services_enabled = False
        error = '<p class="routing-error">' + html.escape(_ui_message(e)) + '</p>'

    select = '<select class="route-select" id="main_proxy" name="main_proxy"'
    if view == "home":
        select += '><button type="button"><selectedcontent></selectedcontent></button>'
    else:
        select += ' hidden>'
    select += ''.join(options) + '</select>'
    if view not in {"home", "services"}:
        return select

    routing_form = (
        '<form method="post" action="/" class="routing-controls">'
        '<input type="hidden" name="action" value="routing_save">'
        '<input type="hidden" name="services_enabled" value="' + ('1' if services_enabled else '0') + '">'
    )
    if view == "home":
        return routing_form + _ui('<label for="main_proxy">Основной маршрут</label>') + select + '</form>' + error

    if services_enabled:
        service_button = (
            _ui('<button type="submit" name="services_enabled" value="0" class="service-toggle service-on" title="Правила включены — нажмите, чтобы отключить" aria-label="Правила включены, нажмите чтобы отключить">Включено</button>')
        )
    else:
        service_button = (
            _ui('<button type="submit" name="services_enabled" value="1" class="service-toggle service-off" title="Правила отключены — нажмите, чтобы включить" aria-label="Правила отключены, нажмите чтобы включить">Отключено</button>')
        )

    return routing_form + select + service_button + '</form>' + error

def handle_routing_action(data, *, select_connection_scenario=False):
    from configuration_draft import staging
    from provider_priority import profile_for_route, scenario_id, selected_subscription

    info = global_info()
    current = info.get("now", "DIRECT")
    old_settings = read_settings(current)
    new_proxy = data.get("main_proxy", [current])[0]
    new_enabled = data.get("services_enabled", ["1" if old_settings["services_enabled"] else "0"])[-1] == "1"

    choices = available_main_routes(info)
    if new_proxy not in choices:
        raise RuntimeError("Маршрут недоступен: прокси выключен в балансировке или отсутствует")

    new_settings = {**old_settings, "main_proxy": new_proxy, "services_enabled": new_enabled}
    route_changed = new_proxy != old_settings["main_proxy"]
    profile = None
    if route_changed:
        new_settings.pop("subscription_scenario", None)
        if select_connection_scenario and (profile := profile_for_route(new_proxy)):
            new_settings["subscription_scenario"] = scenario_id(profile)
    if new_enabled and route_changed:
        from quick_scenarios import service_rows
        from service_network_policy import require_vpn_target, vpn_target
        from service_routes_panel import read_services

        if not vpn_target(new_proxy, new_proxy):
            for row in service_rows(read_services(), new_settings):
                if row.get("enabled", True) and row.get("target", "SELECTOR") == "SELECTOR":
                    require_vpn_target(row, new_proxy)

    if staging():
        if profile:
            from vpn_profile_runtime import prepare_scenario_geoip

            try:
                prepare_scenario_geoip(profile)
            except (OSError, ValueError, RuntimeError):
                logging.getLogger(__name__).warning("GeoIP preparation deferred to configuration apply")
        write_settings(new_settings)
        return "Основной маршрут и состояние правил сохранены в черновик"

    rebuild = selected_subscription(old_settings) != selected_subscription(new_settings)
    apply_options = {"rebuild": True} if rebuild else {}
    existed = os.path.exists(SETTINGS)
    old_file = None
    if existed:
        with open(SETTINGS, "rb") as f:
            old_file = f.read()

    try:
        write_settings(new_settings)
        if new_proxy != current or rebuild:
            from vpn_profile_runtime import ensure_primary
            ensure_primary(new_settings)
        if new_proxy != current:
            set_global_proxy(new_proxy)
        output = apply_services(**apply_options)
        return "Настройки сохранены. " + output
    except Exception as error:
        try:
            if existed and old_file is not None:
                fd, temp_path = tempfile.mkstemp(
                    prefix=".routing-rollback-", dir=BASE
                )
                with os.fdopen(fd, "wb") as f:
                    f.write(old_file)
                durable_replace(temp_path, SETTINGS)
            elif os.path.exists(SETTINGS):
                os.unlink(SETTINGS)

            now = global_info().get("now", "DIRECT")
            if now != old_settings["main_proxy"]:
                set_global_proxy(old_settings["main_proxy"])
            if rebuild:
                from vpn_profile_runtime import ensure_primary
                ensure_primary(old_settings)
            apply_services(**apply_options)
        except Exception as rollback_error:
            raise RuntimeError(
                str(error) + "; rollback warning: " + str(rollback_error)
            ) from error
        raise RuntimeError("Изменения отменены: " + str(error)) from error


def restore_routing_settings():
    if not os.path.isfile(SETTINGS):
        return
    settings = read_settings()
    set_global_proxy(settings["main_proxy"])
    print("Routing settings restored: " + settings["main_proxy"], flush=True)
    print(apply_services(), flush=True)
