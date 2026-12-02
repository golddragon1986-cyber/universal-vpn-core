"""Shared navigation and chrome for the existing panel renderers."""
from ui_i18n import language_button, text


GROUPS = (
    ("", (("home", "/", "Главная"),)),
    ("Конфигурация", (
        ("proxies", "/?tab=vpn", "VPN"),
        ("services", "/?tab=services", "Правила"),
        ("geodata", "/?tab=geodata", "GeoDAT"),
        ("domains", "/?tab=dns", "DNS"),
        ("routes", "/?tab=routes", "Маршруты"),
        ("clients", "/?tab=clients", "Клиенты"),
    )),
    ("Система", (
        ("components", "/?tab=components", "Компоненты"),
        ("logs", "/?tab=logs", "Логи"),
        ("backup", "/?tab=backup", "Резервная копия"),
    )),
)


def navigation(active):
    groups = []
    for label, links in GROUPS:
        heading = f'<span class="panel-nav-label">{text(label)}</span>' if label else ''
        items = []
        for key, href, title in links:
            current = ' class="active" aria-current="page"' if active == key else ''
            items.append(f'<a href="{href}"{current}>{text(title)}</a>')
        groups.append('<div class="panel-nav-group">' + heading + ''.join(items) + '</div>')
    return text('<nav class="unified-tabs panel-nav" id="panel-nav" aria-label="Разделы">') + ''.join(groups) + '</nav>'


def toolbar(proxy_buttons, count, queue_html):
    return (
        '<header class="unified-topbar panel-topbar">'
        '<a class="unified-brand" href="/"><span class="unified-logo" aria-hidden="true">UvpnC</span>'
        '<strong class="unified-brand-title">Universal VPN Core</strong></a>'
        '<div class="panel-toolbar">'
        + text('<button type="button" class="panel-nav-toggle" aria-expanded="false" aria-controls="panel-nav">Разделы</button>')
        + '<details class="panel-vpn-health"><summary>VPN <span>'
        + str(count) + '</span></summary><div class="unified-health-group">'
        + (proxy_buttons or text('<span>Нет активных VPN</span>'))
        + '</div></details>' + queue_html + language_button() + '</div></header>'
    )


def metrics(active, total, domain_counts, read_services):
    from network_priority import internal_route_count
    from quick_scenarios import service_rows
    from router_routes import route_count

    def format_count(value):
        return '—' if value is None else f'{value:,}'.replace(',', '\u202f')

    domains, _ = domain_counts()
    routes = ' / '.join(map(format_count, (route_count(), internal_route_count())))
    try:
        rules = len(service_rows(read_services()))
    except (OSError, ValueError):
        rules = None
    rows = (("VPN", f"{active}/{total}"), ("Правила", format_count(rules)),
            ("Домены", format_count(domains)), ("Маршруты RouterOS / Внутренние", routes))
    return '<section class="unified-metrics dashboard-metrics">' + ''.join(
        f'<div class="unified-metric"><div>{text(label)}</div><strong>{value}</strong></div>' for label, value in rows
    ) + '</section>'


DRAFT_BAR = '''
<section class="panel-draft-bar" id="configuration-bar" hidden>
  <span id="configuration-message" role="status"></span>
  <div class="panel-draft-actions">
    <button type="button" id="configuration-cancel" disabled>Отмена</button>
    <button type="button" id="configuration-apply" disabled>Применить конфигурацию</button>
  </div>
</section>
'''


NAV_SCRIPT = '''
<script>
(() => {
  const toggle = document.querySelector('.panel-nav-toggle');
  const nav = document.getElementById('panel-nav');
  toggle.addEventListener('click', () => {
    const expanded = nav.classList.toggle('panel-nav-open');
    toggle.setAttribute('aria-expanded', String(expanded));
  });
})();
</script>
'''
