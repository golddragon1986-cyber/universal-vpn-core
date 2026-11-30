"""First step of the local setup wizard."""

from pathlib import Path

from router_routes import Router


MIN_CPU_CORES = 4
MIN_FREE_MEMORY = 256 * 1024**2
MIN_FREE_STORAGE = 128 * 1024**2
RESOURCE_FIELDS = {
    'board': 'board-name',
    'cores': 'cpu-count',
    'load': 'cpu-load',
    'memory': 'free-memory',
    'storage': 'free-hdd-space',
}


def read_number(value):
    try:
        number = int(str(value))
    except (TypeError, ValueError):
        return None
    return number if number >= 0 else None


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
    limits = {'cores': MIN_CPU_CORES, 'memory': MIN_FREE_MEMORY, 'storage': MIN_FREE_STORAGE}
    missing = [key for key in limits if resources[key] is None]
    limited = [key for key, threshold in limits.items()
               if resources[key] is not None and resources[key] < threshold]
    recommendation = 'manual' if missing else 'light' if limited else 'full'
    return {'resources': resources, 'recommendation': recommendation,
            'missing': missing, 'limited': limited}


def render(subscriptions=False):
    import proxy_manager
    import vpn_subscriptions
    from html import escape
    from dns_panel import read_settings as read_dns, route_choices
    from dns_table_ui import render_settings
    from routing_panel import available_main_routes, global_info, main_route_options, read_settings
    from ui_i18n import text

    try:
        info = global_info()
        choices = available_main_routes(info)
        selected = read_settings(info.get('now', 'DIRECT'))['main_proxy']
        if selected not in choices:
            selected = 'DIRECT' if 'DIRECT' in choices else None
        options = ''.join(main_route_options(choices, selected))
    except (OSError, ValueError, RuntimeError):
        options = ''
    if not options:
        options = '<option value="" selected disabled>' + escape(text('Маршруты недоступны')) + '</option>'

    template = text(Path(__file__).with_name('quick_setup.html').read_text(encoding='utf-8'))
    vpn = (vpn_subscriptions.render('quick-setup') if subscriptions else
           proxy_manager.render(vpn_subscriptions.navigation(False, 'quick-setup')))
    try:
        dns_routes = route_choices()
    except (OSError, ValueError, RuntimeError):
        dns_routes = ['DIRECT', 'LOADBALANCE']
    dns = render_settings(read_dns(), dns_routes, wizard=True)
    return (template.replace('<!--QUICK_MAIN_ROUTES-->', options, 1)
            .replace('<!--QUICK_DNS_PANEL-->', dns, 1)
            .replace('<!--QUICK_VPN_PANEL-->', vpn, 1))
