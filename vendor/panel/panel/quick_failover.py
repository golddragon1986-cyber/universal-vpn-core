"""Configure named scenario pairs and their periodic switching tasks."""

from typing import NamedTuple
from uuid import uuid4

from connection_template import DIRECT_CONNECTION


PRIMARY_SCENARIO_STEP = "primary-scenario"
RESERVE_SCENARIO_STEP = "reserve-scenario"
FAILOVER_START = "direct-outage"
RECOVERY_START = "direct-recovery"
FAILOVER_CHOICE_PREFIX = "failover:"
FAILOVER_NAME_LIMIT = 100
FAILOVER_DEFAULTS = {
    "address": "https://www.gstatic.com/generate_204",
    "control_address": "https://dzen.ru/",
    "interval": 120,
    "timeout_seconds": 5,
    "retries": 4,
}


class ScenarioPair(NamedTuple):
    primary: str
    reserve: str
    enabled: bool
    task_id: str = ""
    name: str = ""
    owned: bool = False


def configured_scenario_pairs():
    from scheduler import SCHEDULER, is_failover_task_id

    try:
        with SCHEDULER.lock:
            return tuple(pair for task_id, task in SCHEDULER.read().items()
                         if is_failover_task_id(task_id) and (pair := scenario_pair(task, task_id=task_id)))
    except (OSError, ValueError):
        return ()


def scenario_pair(task, *, task_id=""):
    if not task:
        return None

    steps = task["steps"]
    if steps[0]["template"] != "active_scenario":
        return None
    targets = {step["id"]: step["inputs"]["scenario"] for step in steps
               if step["template"] in {"scenario", "failover_transition"}}
    primary = targets.get(PRIMARY_SCENARIO_STEP)
    reserve = targets.get(RESERVE_SCENARIO_STEP)
    directions = {(condition["value"], condition["next"]) for condition in steps[0]["conditions"]
                  if condition["output"] == "scenario" and condition["op"] == "eq" and "reference" not in condition}
    if (primary and reserve and primary != reserve
            and {(primary, FAILOVER_START), (reserve, RECOVERY_START)} <= directions):
        return ScenarioPair(primary, reserve, task["enabled"], task_id, task["name"],
                            bool(task.get("failover_sources")))
    return None


def transition_routes(task):
    routes = {step["id"]: step["inputs"]["route"] for step in task["steps"]
              if step["template"] in {"channel", "failover_transition"}}
    return {
        "primary": routes.get(PRIMARY_SCENARIO_STEP) or routes.get("primary-route"),
        "reserve": routes.get(RESERVE_SCENARIO_STEP) or routes.get("reserve-route"),
    }


def migrate_legacy_task(task):
    """Replace the original generated route/scenario edges with paired transitions."""
    pair = scenario_pair(task)
    if not pair:
        return task
    steps = {step["id"]: step for step in task["steps"]}
    incoming = {}
    for step in task["steps"]:
        for rule in [step, *step["conditions"]]:
            incoming.setdefault(rule["next"], []).append(step["id"])
    destinations, replacements = {}, {}
    for role, step_id, source in (
            ("primary", PRIMARY_SCENARIO_STEP, pair.reserve), ("reserve", RESERVE_SCENARIO_STEP, pair.primary)):
        route_id = f"{role}-route"
        route = steps.get(route_id)
        target = steps[step_id]
        if (not route or route["template"] != "channel" or route["next"]
                or route["conditions"] != [{"output": "success", "op": "eq", "value": True, "next": step_id}]
                or incoming.get(route_id) != [f"{role}-health"] or incoming.get(step_id) != [route_id]
                or target["template"] != "scenario" or target["conditions"] or target["next"]):
            return task
        destinations[route_id] = step_id
        replacements[step_id] = {**target, "template": "failover_transition", "inputs": {
            "route": route["inputs"]["route"], "scenario": target["inputs"]["scenario"], "source_scenario": source}}

    def redirect(rule):
        return {**rule, "next": destinations.get(rule["next"], rule["next"])}

    return {**task, "steps": [
        {**redirect(replacements.get(step["id"], step)),
         "conditions": [redirect(condition) for condition in step["conditions"]]}
        for step in task["steps"] if step["id"] not in destinations
    ]}


def group_options(task_id):
    from scheduler import SCHEDULER, is_failover_task_id

    if not is_failover_task_id(task_id):
        return None
    with SCHEDULER.lock:
        task = SCHEDULER.read().get(task_id)
    if not (pair := scenario_pair(task, task_id=task_id)):
        return None
    steps = {step["id"]: step["inputs"] for step in task["steps"]}
    routes = transition_routes(task)
    if not {FAILOVER_START, "local-control"} <= steps.keys() or not all(routes.values()):
        return None
    probe = steps[FAILOVER_START]
    return {
        "name": pair.name, "enabled": pair.enabled, "revision": task["revision"], "interval": task["interval"],
        "owned": pair.owned,
        "primary_scenario": pair.primary, "reserve_scenario": pair.reserve,
        "primary_route": routes["primary"], "reserve_route": routes["reserve"],
        "address": probe["address"], "control_address": steps["local-control"]["address"],
        "timeout_seconds": probe["timeout_seconds"], "retries": probe["retries"],
    }


def stage_group_selection(task_id, report):
    """Stage a group member and its route in the current configuration draft."""
    from configuration_draft import applied, staging
    from provider_priority import primary_scenario
    from quick_scenarios import USER_SCENARIO, scenario_id, stage as select_scenario
    from routing_panel import handle_routing_action, read_settings

    if not staging():
        raise RuntimeError("Выбор автопереключения выполняется через черновик конфигурации.")
    options = group_options(task_id)
    if not options or not options["owned"]:
        raise ValueError("Группа автопереключения не найдена.")

    settings = read_settings()
    members = {options["primary_scenario"]: options["primary_route"],
               options["reserve_scenario"]: options["reserve_route"]}
    if any(not USER_SCENARIO.fullmatch(scenario) for scenario in members):
        raise ValueError("Сценарии автопереключения не найдены.")
    for scenario in members:
        scenario_id(scenario, settings)

    selected = primary_scenario(settings)
    if selected in members:
        if options["enabled"] and settings["main_proxy"] != members[selected]:
            return handle_routing_action({"main_proxy": [members[selected]]})
        return "Группа автопереключения уже выбрана."
    if not options["enabled"]:
        raise ValueError("Группа автопереключения отключена.")

    with applied():
        active = primary_scenario(read_settings())
    target = active if active in members else options["primary_scenario"]
    handle_routing_action({"main_proxy": [members[target]]})
    return select_scenario(target, report)


def build_task(settings, routes, options, *, wizard=True, previous=None):
    from provider_priority import SCENARIO_PREFIX
    from quick_scenarios import scenario_id
    from scheduler import validate

    if not isinstance(options, dict) or type(options.get("enabled")) is not bool:
        raise ValueError("Некорректные настройки автопереключения.")
    if wizard and not options["enabled"]:
        return None

    primary = options.get("primary_scenario")
    reserve = options.get("reserve_scenario")
    primary_route = options.get("primary_route")
    reserve_route = options.get("reserve_route")
    if wizard and isinstance(primary, str) and primary.startswith(SCENARIO_PREFIX):
        raise ValueError("Автопереключение недоступно для сценария подписки. Отключите автопереключение или выберите другой основной сценарий.")
    if wizard and (primary != (settings.get("quick_scenario") or "custom") or primary_route != settings["main_proxy"]):
        raise ValueError("Основной сценарий или маршрут изменился. Вернитесь к шагу «Сценарии».")
    if not isinstance(primary, str) or not isinstance(reserve, str) or reserve == primary:
        raise ValueError("Выберите другой сценарий для резерва.")
    scenario_id(primary, settings)
    scenario_id(reserve, settings)
    saved_routes = transition_routes(previous) if scenario_pair(previous) else {}
    for role, route in (("primary", primary_route), ("reserve", reserve_route)):
        if (not isinstance(route, str) or (route not in routes and route != saved_routes.get(role))
                or not (route == "LOADBALANCE" or route.startswith(("CHANNEL-", "BAL-")))):
            raise ValueError("Выберите доступное VPN-соединение или балансировщик для основного и резервного маршрутов.")

    def transition(output, value, destination):
        return {"output": output, "op": "eq", "value": value, "next": destination}

    def step(key, template, inputs, *conditions):
        return {"id": key, "template": template, "inputs": inputs, "conditions": list(conditions)}

    def check(key, address, route, expected, destination):
        channels = []
        balancers = []
        if route == DIRECT_CONNECTION:
            channels = [route]
        elif route.startswith("CHANNEL-"):
            channels = [route.removeprefix("CHANNEL-")]
        else:
            balancers = [route]
        return step(key, "check", {
            "address": address, "channels": channels, "routes": balancers,
            "timeout_seconds": options.get("timeout_seconds"), "retries": options.get("retries"),
        }, transition("success", expected, destination))

    address = options.get("address")
    control = options.get("control_address")
    name = options.get("name", "")
    if not isinstance(name, str) or len(name.strip()) > FAILOVER_NAME_LIMIT or (not wizard and not name.strip()):
        raise ValueError("Укажите название автопереключения до 100 символов.")
    return validate({
        "name": name.strip() or "Автопереключение",
        "enabled": options["enabled"],
        "interval": options.get("interval"),
        "owner_scenario": primary,
        "steps": [
            step("active", "active_scenario", {},
                 transition("scenario", primary, FAILOVER_START),
                 transition("scenario", reserve, RECOVERY_START)),
            check(FAILOVER_START, address, DIRECT_CONNECTION, False, "local-control"),
            check("local-control", control, DIRECT_CONNECTION, True, "reserve-health"),
            check("reserve-health", address, reserve_route, True, RESERVE_SCENARIO_STEP),
            step(RESERVE_SCENARIO_STEP, "failover_transition",
                 {"route": reserve_route, "scenario": reserve, "source_scenario": primary}),
            check(RECOVERY_START, address, DIRECT_CONNECTION, True, "primary-health"),
            check("primary-health", address, primary_route, True, PRIMARY_SCENARIO_STEP),
            step(PRIMARY_SCENARIO_STEP, "failover_transition",
                 {"route": primary_route, "scenario": primary, "source_scenario": reserve}),
        ],
    })


def copy_scenarios(settings, options, previous):
    from scenario_panel import clone_scenario, scenario_name

    existing = scenario_pair(previous)
    previous_sources = previous.get("failover_sources", {}) if existing and existing.owned else {}
    copies = {}
    sources = {}
    for role in ("primary", "reserve"):
        key = f"{role}_scenario"
        source = options[key]
        old_copy = getattr(existing, role, None)
        if role in previous_sources and source in (old_copy, previous_sources[role]):
            copies[key] = old_copy
            sources[role] = previous_sources[role]
        else:
            copies[key] = clone_scenario(settings, source, name=scenario_name(settings, source)[:100])
            sources[role] = source
    return copies, sources


def save_group(task_id, options, *, expected_revision=None):
    from configuration_draft import LOCK, save_failover_group
    from routing_panel import available_main_routes, global_info, read_settings
    from scheduler import FAILOVER_TASK_PREFIX, SCHEDULER, is_failover_task_id

    new = not task_id
    if new:
        task_id = FAILOVER_TASK_PREFIX + uuid4().hex
        expected_revision = 0
    if not is_failover_task_id(task_id):
        raise ValueError("Неизвестная группа автопереключения.")

    with LOCK, SCHEDULER.pause_failover(task_id), SCHEDULER.lock:
        previous = SCHEDULER.read().get(task_id)
        pair = scenario_pair(previous, task_id=task_id)
        if not new and not pair:
            raise ValueError("Группа автопереключения уже удалена.")
        if pair:
            options = {**options, "primary_scenario": pair.primary, "reserve_scenario": pair.reserve}

        def create():
            info = global_info()
            settings = read_settings(info.get("now", "DIRECT"))
            routes = available_main_routes(info)
            build_task(settings, routes, options, wizard=False, previous=previous)
            copies, sources = copy_scenarios(settings, options, previous)
            task = build_task(settings, routes, {**options, **copies}, wizard=False, previous=previous)
            task["failover_sources"] = sources
            raw = SCHEDULER.prepare_failover(task_id, task, expected_revision=expected_revision, settings=settings)
            if pair and pair.owned:
                return "", "", raw
            return copies["primary_scenario"], copies["reserve_scenario"], raw

        save_failover_group(create)
        SCHEDULER.finish_failover(task_id)
    return "Автопереключение сохранено."


def delete_group(task_id):
    from configuration_draft import LOCK, save_failover_group
    from quick_scenarios import USER_SCENARIO
    from routing_panel import read_settings
    from scenario_panel import remove_scenarios, selection
    from scheduler import SCHEDULER, encode_tasks, is_failover_task_id, references_scenario

    if not is_failover_task_id(task_id):
        raise ValueError("Неизвестная группа автопереключения.")

    with LOCK, SCHEDULER.pause_failover(task_id), SCHEDULER.lock:
        tasks = SCHEDULER.read()
        task = tasks.pop(task_id, None)
        if not (pair := scenario_pair(task, task_id=task_id)):
            raise ValueError("Группа автопереключения уже удалена.")

        def remove():
            if not pair.owned:
                return "", "", encode_tasks(tasks)
            originals = set(task["failover_sources"].values())
            keys = tuple(key for key in (pair.primary, pair.reserve)
                         if USER_SCENARIO.fullmatch(key) and key not in originals)
            if keys:
                settings = read_settings()
                if set(keys).intersection(selection(settings)):
                    raise ValueError("Сначала выберите другой сценарий и примените конфигурацию.")
                references = set(SCHEDULER.scenario_task_references(keys, tasks))
                references.update(other["name"] for key, other in tasks.items() if is_failover_task_id(key)
                                  and any(references_scenario(other, scenario) for scenario in keys))
                if references:
                    names = "\n".join(f"• «{' '.join(name.splitlines())}»" for name in sorted(references, key=str.casefold))
                    raise ValueError("Сценарии автопереключения используют другие задачи планировщика.\n" + names)
                remove_scenarios(settings, keys)
            role_copies = tuple(key if key in keys else "" for key in (pair.primary, pair.reserve))
            return (*role_copies, encode_tasks(tasks))

        save_failover_group(remove, deleting=True)
        SCHEDULER.manual.discard(task_id)
        SCHEDULER.finish_failover(task_id)
    return "Автопереключение удалено."


def apply_configuration(options, report, after_commit, job_id, revision):
    from configuration_draft import apply, stage_failover_apply
    from quick_scenarios import stage as select_scenario
    from routing_panel import available_main_routes, global_info, read_settings
    from scheduler import QUICK_SETUP_FAILOVER_TASK_ID, SCHEDULER

    if isinstance(options, dict) and options.get("enabled") is False:
        return apply(report, after_commit, job_id, revision)

    task_id = QUICK_SETUP_FAILOVER_TASK_ID

    def create():
        info = global_info()
        settings = read_settings(info.get("now", "DIRECT"))
        routes = available_main_routes(info)
        with SCHEDULER.lock:
            previous = SCHEDULER.read().get(task_id)
        build_task(settings, routes, options, previous=previous)
        copies, sources = copy_scenarios(settings, options, previous)
        if (primary := copies["primary_scenario"]) != settings.get("quick_scenario"):
            select_scenario(primary, report)
        task = build_task(settings, routes, {**options, **copies, "name": options.get("name") or "Автопереключение"},
                          wizard=False, previous=previous)
        task["failover_sources"] = sources
        return task

    def save_task():
        # The queue's recovery journal already covers the scheduler file.
        report("Сохраняем задачу автопереключения…")
        SCHEDULER.set_failover(task_id, task)

    with SCHEDULER.pause_failover(task_id):
        task, staged_revision = stage_failover_apply(create, revision, job_id)
        message = apply(report, after_commit, job_id, staged_revision, finalize=save_task)
    return message.rstrip(".") + ". Автопереключение настроено в Планировщике."
