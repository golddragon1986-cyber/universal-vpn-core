"""First step of the local setup wizard."""

from pathlib import Path
from shutil import disk_usage

from router_routes import Router


MIN_CPU_CORES = 4
MIN_FREE_MEMORY = 256 * 1024**2
MIN_FREE_STORAGE = 128 * 1024**2
RESOURCE_FIELDS = {
    'board': 'board-name',
    'cores': 'cpu-count',
    'load': 'cpu-load',
    'memory': 'free-memory',
    'memory_total': 'total-memory',
}


def read_number(value):
    try:
        number = int(str(value))
    except (TypeError, ValueError):
        return None
    return number if number >= 0 else None


def max_cpu_frequency(board):
    frequencies = []
    for path in Path("/sys/devices/system/cpu/cpufreq").glob("policy*/cpuinfo_max_freq"):
        try:
            value = read_number(path.read_text(encoding="ascii").strip())
        except OSError:
            continue
        if value:
            frequencies.append(value // 1000)
    if frequencies:
        return max(frequencies)
    # RouterOS system/resource reports the current clock for this model.
    if board in {"hAP ax^3", "hAP ax³", "hAP ax3"}:
        return 1800  # https://mikrotik.com/product/hap_ax3
    return None


def assess():
    response = Router().call('system/resource')
    if isinstance(response, list) and len(response) == 1:
        response = response[0]
    if not isinstance(response, dict):
        raise ValueError('RouterOS вернул неожиданный ответ о ресурсах.')

    resources = {
        name: read_number(response.get(field))
        for name, field in RESOURCE_FIELDS.items() if name != 'board'
    }
    resources['board'] = response.get('board-name') or None
    resources['architecture'] = response.get('architecture-name') or response.get('cpu')
    resources['max_frequency'] = max_cpu_frequency(resources['board'])
    try:
        usage = disk_usage('/etc/mihomo')
    except OSError:
        resources.update(storage=None, storage_used=None)
    else:
        resources.update(storage=usage.free, storage_used=usage.used)
    limits = {'cores': MIN_CPU_CORES, 'memory': MIN_FREE_MEMORY, 'storage': MIN_FREE_STORAGE}
    missing = [key for key in limits if resources[key] is None]
    limited = [key for key, threshold in limits.items()
               if resources[key] is not None and resources[key] < threshold]
    recommendation = 'manual' if missing else 'light' if limited else 'full'
    return {'resources': resources, 'recommendation': recommendation,
            'missing': missing, 'limited': limited}


def confirmed_scenario(*, settings=None, db=None):
    from provider_priority import active_profile, scenario_id
    from quick_scenarios import scenario_kind
    from routing_panel import read_settings

    if settings is None:
        settings = read_settings()
    if node := active_profile(settings, db):
        return scenario_id(node)
    scenario = settings.get("quick_scenario", "")
    if scenario and scenario_kind(settings, scenario) == "outside-ru" and not settings.get("outside_ru_geodata"):
        return ""
    return scenario


def render(view="subscriptions", *, dns="", clients=""):
    import proxy_manager
    import vpn_balancers
    import vpn_subscriptions
    from html import escape
    from connection_template import MAX_TIMEOUT_SECONDS
    from quick_failover import FAILOVER_DEFAULTS, FAILOVER_NAME_LIMIT
    from routing_panel import available_main_routes, global_info, main_route_options, read_settings
    from scenario_panel import (
        SCENARIOS, configured_scenario_pairs, render_scenario_options, scenario_name,
        subscription_scenario_options, user_scenarios,
    )
    from scheduler import QUICK_SETUP_FAILOVER_TASK_ID
    from ui_i18n import language_button, text

    try:
        info = global_info()
        choices = available_main_routes(info)
        saved_route = read_settings(info.get('now', 'DIRECT'))['main_proxy']
        selected = next((route for route in ('LOADBALANCE', saved_route, 'DIRECT') if route in choices), None)
        options = ''.join(main_route_options(choices, selected, saved_route))
        vpn_routes = [route for route in choices if route == "LOADBALANCE" or route.startswith(("CHANNEL-", "BAL-"))]
        reserve_routes = ''.join(main_route_options(vpn_routes, None))
    except (OSError, ValueError, RuntimeError):
        saved_route = ''
        options = ''
        reserve_routes = ''
    if not options:
        options = '<option value="" selected disabled>' + escape(text('Маршруты недоступны')) + '</option>'

    snapshot = proxy_manager.render_snapshot()
    try:
        settings = read_settings()
        scenario = confirmed_scenario(settings=settings, db=snapshot.db)
        user_options = [(key, scenario_name(settings, key)) for _, key in user_scenarios(settings)]
    except (OSError, ValueError, RuntimeError):
        scenario = ""
        user_options = []
    pairs = configured_scenario_pairs()
    failover_name = next((pair.name for pair in pairs if pair.task_id == QUICK_SETUP_FAILOVER_TASK_ID), "")
    presets = [(key, text(label)) for key, label in SCENARIOS if key != "custom"]
    scenario_options = render_scenario_options([*presets, ("custom", text("Настроить позже")), *user_options], pairs)
    scenario_options += subscription_scenario_options(snapshot.db, saved_route)
    reserve_scenarios = render_scenario_options([*presets, *user_options], pairs)
    template = text(Path(__file__).with_name('quick_setup.html').read_text(encoding='utf-8'))
    defaults = {**FAILOVER_DEFAULTS, "max_timeout": MAX_TIMEOUT_SECONDS, "max_name": FAILOVER_NAME_LIMIT}
    for key, value in defaults.items():
        template = template.replace(f'<!--QUICK_FAILOVER_{key.upper()}-->', escape(str(value), quote=True), 1)
    vpn_sections = (
        ("subscriptions", "Подписки", vpn_subscriptions.render(wizard=True, snapshot=snapshot)),
        ("connections", "Соединения", proxy_manager.render(shared_assets=False, snapshot=snapshot)),
        ("balancers", "Балансировщики", vpn_balancers.render(db=snapshot.db, show_tasks=False)),
    )
    if view not in {key for key, _, _ in vpn_sections}:
        view = "subscriptions"
    vpn = "".join(
        f'<details class="panel panel-spoiler quick-vpn-section" data-vpn-section="{key}"'
        f'{" open" if key == view else ""}><summary>{escape(text(label))}</summary>{content}</details>'
        for key, label, content in vpn_sections
    )
    report_script = Path(__file__).with_name('quick_report.js').read_text(encoding='utf-8')
    return (template.replace('<!--QUICK_REPORT_SCRIPT-->', '<script>' + text(report_script) + '</script>', 1)
            .replace('<!--QUICK_LANGUAGE-->', language_button(), 1)
            .replace('<!--QUICK_MAIN_ROUTES-->', options, 1)
            .replace('<!--QUICK_SAVED_ROUTE-->', escape(saved_route, quote=True), 1)
            .replace('<!--QUICK_CONFIRMED_SCENARIO-->', escape(scenario, quote=True), 1)
            .replace('<!--QUICK_SCENARIO_OPTIONS-->', scenario_options, 1)
            .replace('<!--QUICK_FAILOVER_NAME-->', escape(failover_name, quote=True), 1)
            .replace('<!--QUICK_RESERVE_SCENARIOS-->', reserve_scenarios, 1)
            .replace('<!--QUICK_RESERVE_ROUTES-->', reserve_routes, 1)
            .replace('<!--QUICK_DNS_PANEL-->', dns, 1)
            .replace('<!--QUICK_CLIENTS_PANEL-->', clients, 1)
            .replace('<!--QUICK_ACTIVE_VPN-->', str(snapshot.active_count), 1)
            .replace('<!--QUICK_VPN_PANEL-->', vpn, 1))
