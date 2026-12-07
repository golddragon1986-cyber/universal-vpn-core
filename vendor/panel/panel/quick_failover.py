"""Build the quick setup wizard's periodic switching task."""

from typing import NamedTuple

from connection_template import DIRECT_CONNECTION


PRIMARY_SCENARIO_STEP = "primary-scenario"
RESERVE_SCENARIO_STEP = "reserve-scenario"
FAILOVER_START = "direct-outage"
RECOVERY_START = "direct-recovery"


class ScenarioPair(NamedTuple):
    primary: str
    reserve: str
    enabled: bool

    @property
    def label(self):
        from ui_i18n import text

        return text("Автопереключение" if self.enabled else "Автопереключение отключено")


def configured_scenario_pair():
    from scheduler import QUICK_SETUP_FAILOVER_TASK_ID, SCHEDULER

    try:
        with SCHEDULER.lock:
            task = SCHEDULER.read().get(QUICK_SETUP_FAILOVER_TASK_ID)
    except (OSError, ValueError):
        return None
    return scenario_pair(task)


def scenario_pair(task):
    if not task:
        return None

    steps = task["steps"]
    if steps[0]["template"] != "active_scenario":
        return None
    targets = {step["id"]: step["inputs"]["scenario"] for step in steps if step["template"] == "scenario"}
    primary = targets.get(PRIMARY_SCENARIO_STEP)
    reserve = targets.get(RESERVE_SCENARIO_STEP)
    directions = {(condition["value"], condition["next"]) for condition in steps[0]["conditions"]
                  if condition["output"] == "scenario" and condition["op"] == "eq" and "reference" not in condition}
    if (primary and reserve and primary != reserve
            and {(primary, FAILOVER_START), (reserve, RECOVERY_START)} <= directions):
        return ScenarioPair(primary, reserve, task["enabled"])
    return None


def build_task(settings, routes, options):
    from quick_scenarios import scenario_id
    from scheduler import validate

    if not isinstance(options, dict) or type(options.get("enabled")) is not bool:
        raise ValueError("Некорректные настройки автопереключения.")
    if not options["enabled"]:
        return None

    primary = options.get("primary_scenario")
    reserve = options.get("reserve_scenario")
    primary_route = options.get("primary_route")
    reserve_route = options.get("reserve_route")
    if primary != (settings.get("quick_scenario") or "custom") or primary_route != settings["main_proxy"]:
        raise ValueError("Основной сценарий или маршрут изменился. Вернитесь к шагу «Сценарии».")
    if not isinstance(reserve, str) or reserve == primary:
        raise ValueError("Выберите другой сценарий для резерва.")
    scenario_id(primary, settings)
    scenario_id(reserve, settings)
    for route in (primary_route, reserve_route):
        if (not isinstance(route, str) or route not in routes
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
    return validate({
        "name": "Автопереключение сценария и канала",
        "enabled": True,
        "interval": options.get("interval"),
        "owner_scenario": primary,
        "steps": [
            step("active", "active_scenario", {},
                 transition("scenario", primary, FAILOVER_START),
                 transition("scenario", reserve, RECOVERY_START)),
            check(FAILOVER_START, address, DIRECT_CONNECTION, False, "local-control"),
            check("local-control", control, DIRECT_CONNECTION, True, "reserve-health"),
            check("reserve-health", address, reserve_route, True, "reserve-route"),
            step("reserve-route", "channel", {"route": reserve_route}, transition("success", True, RESERVE_SCENARIO_STEP)),
            step(RESERVE_SCENARIO_STEP, "scenario", {"scenario": reserve}),
            check(RECOVERY_START, address, DIRECT_CONNECTION, True, "primary-health"),
            check("primary-health", address, primary_route, True, "primary-route"),
            step("primary-route", "channel", {"route": primary_route}, transition("success", True, PRIMARY_SCENARIO_STEP)),
            step(PRIMARY_SCENARIO_STEP, "scenario", {"scenario": primary}),
        ],
    })


def apply_configuration(options, report, after_commit, job_id, revision):
    from configuration_draft import apply, preview
    from routing_panel import available_main_routes, global_info, read_settings
    from scheduler import SCHEDULER

    if isinstance(options, dict) and options.get("enabled") is False:
        return apply(report, after_commit, job_id, revision)

    with preview():
        info = global_info()
        task = build_task(read_settings(info.get("now", "DIRECT")), available_main_routes(info), options)

    def save_task():
        # The queue's recovery journal already covers the scheduler file.
        report("Сохраняем задачу автопереключения…")
        SCHEDULER.set_quick_setup_failover(task)

    with SCHEDULER.pause_quick_setup_failover():
        message = apply(report, after_commit, job_id, revision, finalize=save_task)
    return message.rstrip(".") + ". Автопереключение настроено в Планировщике."
