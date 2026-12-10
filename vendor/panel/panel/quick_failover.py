"""Configure named scenario pairs and their periodic switching tasks."""

from copy import deepcopy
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


def group_task(task_id):
    from scheduler import SCHEDULER, is_failover_task_id

    if not is_failover_task_id(task_id):
        return None
    with SCHEDULER.lock:
        task = SCHEDULER.read().get(task_id)
    if scenario_pair(task, task_id=task_id):
        return task
    return None


def group_options(task_id):
    return task_options(group_task(task_id))


def task_options(task):
    if not (pair := scenario_pair(task)):
        return None
    steps = {step["id"]: step["inputs"] for step in task["steps"] if step["template"] == "check"}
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
    require_group_routes({"primary": primary_route, "reserve": reserve_route}, routes, previous)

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


def require_group_routes(selected, available, previous):
    saved = transition_routes(previous) if scenario_pair(previous) else {}
    for role, route in selected.items():
        if (not isinstance(route, str) or (route not in available and route != saved.get(role))
                or not (route == "LOADBALANCE" or route.startswith(("CHANNEL-", "BAL-")))):
            raise ValueError("Выберите доступное VPN-соединение или балансировщик для основного и резервного маршрутов.")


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


def new_group_document():
    return {
        "task_id": "", "revision": 0, "name": "", "enabled": True,
        "primary_scenario": "", "primary_route": "", "reserve_scenario": "", "reserve_route": "",
        **FAILOVER_DEFAULTS,
    }


def update_group_fields(settings, routes, options, previous):
    """Apply changes to the standard controls without replacing the task graph."""
    old_options = task_options(previous)
    if not old_options:
        raise ValueError("Измените настройки автопереключения во вкладке JSON.")
    before = build_task(settings, routes, old_options, wizard=False, previous=previous)
    after = build_task(settings, routes, options, wizard=False, previous=previous)
    existing = deepcopy(previous)
    existing.update({key: after[key] for key in ("name", "enabled", "interval")})
    standard_steps = {step["id"]: step for step in existing["steps"]}
    for old, new in zip(before["steps"], after["steps"]):
        stored = standard_steps.get(old["id"])
        if not stored or stored["template"] != old["template"]:
            continue
        for key, value in new["inputs"].items():
            if old["inputs"][key] != value and stored["inputs"][key] == old["inputs"][key]:
                stored["inputs"][key] = value
    for step in existing["steps"]:
        if step["template"] == "channel" and step["id"] in {"primary-route", "reserve-route"}:
            step["inputs"]["route"] = options[step["id"].replace("-", "_")]
    return existing


def group_json_task(document, previous, pair, routes):
    from scheduler import validate

    task = validate(document)
    if (set(document) - task.keys() - {"task_id", "revision", "failover_sources"}
            or any(set(raw) - step.keys() or set(raw["inputs"]) - step["inputs"].keys()
                   for raw, step in zip(document["steps"], task["steps"]))
            or any(
                set(raw) - condition.keys() or
                ("reference" in condition and set(raw["reference"]) - condition["reference"].keys())
                for raw_step, step in zip(document["steps"], task["steps"])
                for raw, condition in zip(raw_step.get("conditions", ()), step["conditions"])
            )):
        raise ValueError("JSON содержит неизвестные поля задачи автопереключения.")
    if len(task["name"]) > FAILOVER_NAME_LIMIT:
        raise ValueError("Укажите название автопереключения до 100 символов.")
    edited = scenario_pair(task)
    if (not edited or (edited.primary, edited.reserve) != (pair.primary, pair.reserve)
            or task.get("owner_scenario") != previous.get("owner_scenario")
            or document.get("failover_sources") != previous.get("failover_sources")):
        raise ValueError("Идентификаторы сценариев автопереключения изменились. Откройте редактор заново.")
    partners = {pair.primary: pair.reserve, pair.reserve: pair.primary}
    for step in task["steps"]:
        if step["template"] in {"scenario", "failover_transition"}:
            source = partners.get(step["inputs"]["scenario"])
            if not source or (step["template"] == "failover_transition" and step["inputs"]["source_scenario"] != source):
                raise ValueError("Выберите сценарии этой группы автопереключения.")
    require_group_routes(transition_routes(task), routes, previous)
    if "failover_sources" in previous:
        task["failover_sources"] = previous["failover_sources"]
    return task


def own_group_scenarios(settings, task, pair):
    """Link legacy groups to their own copies without changing the order of steps."""
    scenario_inputs = {"scenario", "source_scenario"}
    copies, sources = copy_scenarios(settings, {"primary_scenario": pair.primary, "reserve_scenario": pair.reserve}, None)
    replacements = {pair.primary: copies["primary_scenario"], pair.reserve: copies["reserve_scenario"]}
    task.update(owner_scenario=copies["primary_scenario"], failover_sources=sources)
    for step in task["steps"]:
        for key in scenario_inputs.intersection(step["inputs"]):
            old = step["inputs"][key]
            step["inputs"][key] = replacements.get(old, old)
        if step["template"] == "active_scenario":
            for condition in step["conditions"]:
                if condition["output"] == "scenario" and "reference" not in condition:
                    old = condition["value"]
                    condition["value"] = replacements.get(old, old)


def stage_save_group(task_id, options, *, expected_revision=None, full_json=False):
    from configuration_draft import staging
    from durable_io import write
    from routing_panel import available_main_routes, global_info, read_settings
    from scheduler import FAILOVER_TASK_PREFIX, FILE, SCHEDULER, encode_tasks, is_failover_task_id

    if not staging():
        raise RuntimeError("Редактирование автопереключения выполняется через черновик конфигурации.")
    new = not task_id
    if new:
        task_id = FAILOVER_TASK_PREFIX + uuid4().hex
        expected_revision = 0
    if not is_failover_task_id(task_id):
        raise ValueError("Неизвестная группа автопереключения.")

    with SCHEDULER.lock:
        tasks = SCHEDULER.read()
        previous = tasks.get(task_id, {})
        pair = scenario_pair(previous, task_id=task_id)
        if not new and not pair:
            raise ValueError("Группа автопереключения уже удалена.")
        if type(expected_revision) is not int or expected_revision != previous.get("revision", 0):
            raise ValueError("Задача уже изменена. Откройте её заново.")

        info = global_info()
        settings = read_settings(info.get("now", "DIRECT"))
        routes = available_main_routes(info)
        if new:
            build_task(settings, routes, options, wizard=False)
            copies, sources = copy_scenarios(settings, options, None)
            task = build_task(settings, routes, {**options, **copies}, wizard=False)
            task["failover_sources"] = sources
        elif full_json:
            task = group_json_task(options, previous, pair, routes)
        else:
            if (options.get("primary_scenario"), options.get("reserve_scenario")) != (pair.primary, pair.reserve):
                raise ValueError("Идентификаторы сценариев автопереключения изменились. Откройте редактор заново.")
            task = update_group_fields(settings, routes, options, previous)
        if pair and not pair.owned:
            own_group_scenarios(settings, task, pair)
        raw = SCHEDULER.prepare_failover(task_id, task, expected_revision=expected_revision, settings=settings)
        if raw != encode_tasks(tasks):
            write(FILE, raw)
    return "Автопереключение сохранено в черновик."


def save_json(task_id, raw):
    from scenario_json_ui import parse_document

    document = parse_document(raw)
    revision = document.get("revision")
    if document.get("task_id") != task_id:
        raise ValueError("Идентификатор задачи автопереключения изменился. Откройте редактор заново.")
    if not task_id and (type(revision) is not int or revision != 0 or document.keys() - new_group_document().keys()):
        raise ValueError("Некорректный JSON новой группы автопереключения.")
    return stage_save_group(task_id, document, expected_revision=revision, full_json=bool(task_id))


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


def remove_group_copies(tasks, task, pair):
    from quick_scenarios import USER_SCENARIO
    from routing_panel import read_settings
    from scenario_panel import remove_scenarios, selection
    from scheduler import SCHEDULER, is_failover_task_id, references_scenario

    if not pair.owned:
        return "", ""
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
    return tuple(key if key in keys else "" for key in (pair.primary, pair.reserve))


def take_group(tasks, task_id):
    task = tasks.pop(task_id, None)
    if not (pair := scenario_pair(task, task_id=task_id)):
        raise ValueError("Группа автопереключения уже удалена.")
    return task, pair


def stage_delete_group(task_id):
    from configuration_draft import staging
    from durable_io import write
    from scheduler import FILE, SCHEDULER, encode_tasks, is_failover_task_id

    if not staging():
        raise RuntimeError("Редактирование автопереключения выполняется через черновик конфигурации.")
    if not is_failover_task_id(task_id):
        raise ValueError("Неизвестная группа автопереключения.")

    with SCHEDULER.lock:
        tasks = SCHEDULER.read()
        task, pair = take_group(tasks, task_id)
        remove_group_copies(tasks, task, pair)
        write(FILE, encode_tasks(tasks))
    return "Удаление автопереключения сохранено в черновик."


def delete_group(task_id):
    from configuration_draft import LOCK, save_failover_group
    from scheduler import SCHEDULER, encode_tasks, is_failover_task_id

    if not is_failover_task_id(task_id):
        raise ValueError("Неизвестная группа автопереключения.")

    with LOCK, SCHEDULER.pause_failover(task_id), SCHEDULER.lock:
        tasks = SCHEDULER.read()
        task, pair = take_group(tasks, task_id)

        def remove():
            return (*remove_group_copies(tasks, task, pair), encode_tasks(tasks))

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
