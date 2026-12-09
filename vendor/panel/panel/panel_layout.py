"""Shared navigation and chrome for the existing panel renderers."""
from ui_i18n import language_button, text


GROUPS = (
    ("", (("home", "/", "Главная"),)),
    ("Конфигурация", (
        ("proxies", "/?tab=vpn", "VPN"),
        ("balancers", "/?tab=balancers", "Балансировщики"),
        ("scenarios", "/?tab=scenarios", "Сценарии"),
        ("geodata", "/?tab=geodata", "GeoDAT"),
        ("services", "/?tab=services", "Правила"),
        ("domains", "/?tab=dns", "DNS"),
        ("routes", "/?tab=routes", "Маршруты"),
        ("clients", "/?tab=clients", "Клиенты"),
        ("scheduler", "/?tab=scheduler", "Планировщик"),
        ("templates", "/?tab=templates", "Шаблоны"),
    )),
    ("Система", (
        ("components", "/?tab=components", "Компоненты"),
        ("logs", "/?tab=logs", "Логи"),
        ("backup", "/?tab=backup", "Резервная копия"),
    )),
)

NAV_ICONS = {
    "home": '<rect x="3" y="3" width="7" height="10" rx="1"/><rect x="14" y="3" width="7" height="6" rx="1"/>'
            '<rect x="3" y="17" width="7" height="4" rx="1"/><rect x="14" y="13" width="7" height="8" rx="1"/>',
    "proxies": '<path d="M12 22c5-2 8-5.5 8-10V5l-8-3-8 3v7c0 4.5 3 8 8 10Z"/>',
    "balancers": '<path d="M12 3v18m-5 0h10M4 7h16M6 7l-4 8h8L6 7Zm12 0-4 8h8l-4-8Z"/>'
                 '<path d="M2 15a4 3 0 0 0 8 0m4 0a4 3 0 0 0 8 0"/>',
    "services": '<path d="M3 6h9m4 0h5M3 12h3m4 0h11M3 18h12m4 0h2M12 4v4m-6 2v4m9 2v4"/>',
    "geodata": '<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>',
    "domains": '<rect x="9" y="3" width="6" height="5" rx="1"/><rect x="3" y="16" width="6" height="5" rx="1"/>'
               '<rect x="15" y="16" width="6" height="5" rx="1"/><path d="M12 8v4m-6 4v-4h12v4"/>',
    "routes": '<circle cx="6" cy="18" r="2.5"/><circle cx="18" cy="6" r="2.5"/>'
              '<path d="M8.5 18h8a3 3 0 0 0 0-6h-9a3 3 0 0 1 0-6h8"/>',
    "scenarios": '<rect x="5" y="3" width="14" height="18" rx="2"/>'
                 '<path d="m8 8 1 1 2-2m2 2h3m-8 6 1 1 2-2m2 2h3"/>',
    "clients": '<circle cx="9" cy="7" r="3.5"/><path d="M3 20v-2a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v2m2-16a3.5 3.5 0 0 1 0 7m1 3a4 4 0 0 1 3 4v2"/>',
    "scheduler": '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
    "templates": '<rect x="5" y="4" width="14" height="17" rx="2"/><path d="M9 8h6m-6 4h6m-6 4h6"/>',
    "components": '<rect x="5" y="5" width="14" height="14" rx="2"/><rect x="9" y="9" width="6" height="6" rx="1"/>'
                  '<path d="M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"/>',
    "logs": '<path d="M5 8H2V5a2 2 0 0 1 4 0v12h12V5a2 2 0 0 0-2-2H4m2 14a4 4 0 0 0 4 4h8a4 4 0 0 0 4-4v-1h-4M9 8h6m-6 4h6"/>',
    "backup": '<rect x="3" y="3" width="18" height="5" rx="1"/><path d="M5 8v11a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8m-9 4h4"/>',
}


def navigation(active):
    groups = []
    for label, links in GROUPS:
        heading = f'<span class="panel-nav-label">{text(label)}</span>' if label else ''
        items = []
        for key, href, title in links:
            current = ' class="active" aria-current="page"' if active == key else ''
            icon = ('<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" '
                    'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">'
                    + NAV_ICONS[key] + '</svg>')
            items.append(f'<a href="{href}"{current}>{icon}<span>{text(title)}</span></a>')
        groups.append('<div class="panel-nav-group">' + heading + ''.join(items) + '</div>')
    return text('<nav class="unified-tabs panel-nav" id="panel-nav" aria-label="Разделы">') + ''.join(groups) + '</nav>'


def toolbar(proxy_buttons, count, queue_html):
    return (
        '<header class="unified-topbar panel-topbar">'
        '<a class="unified-brand" href="/"><span class="unified-logo" aria-hidden="true">UvpnC</span>'
        '<strong class="unified-brand-title">Universal VPN Core</strong></a>'
        '<div class="panel-toolbar">'
        + text('<button type="button" class="panel-nav-toggle" aria-expanded="false" aria-controls="panel-nav">Разделы</button>')
        + '<details class="panel-vpn-health"><summary>VPN <span id="panel-vpn-health-count">'
        + str(count) + '</span></summary><div class="unified-health-group" id="panel-vpn-health-results">'
        + '<span class="health-empty"' + (' hidden' if proxy_buttons else '') + '>'
        + text('Нет результатов проверки') + '</span>' + proxy_buttons
        + '</div></details>' + queue_html + language_button() + '</div></header>'
    )


def metrics(active, total, domain_counts, read_services):
    from quick_scenarios import service_rows
    from router_routes import route_count
    from routes_table_ui import container_route_count

    def format_count(value):
        return '—' if value is None else f'{value:,}'.replace(',', '\u202f')

    domains, _ = domain_counts()
    count = container_route_count(cached_only=True)
    internal = f'<span data-container-route-total="{"" if count is None else count}">{format_count(count)}</span>'
    routes = format_count(route_count()) + ' / ' + internal
    try:
        rules = len(service_rows(read_services()))
    except (OSError, ValueError):
        rules = None
    rows = (("VPN", f"{active}/{total}"), ("Правила", format_count(rules)),
            ("Домены", format_count(domains)), ("Маршруты RouterOS / Внутренние", routes))
    cards = [f'<div class="unified-metric"><div>{text(label)}</div><strong>{value}</strong></div>'
             for label, value in rows]
    return ('<section class="unified-metrics dashboard-metrics">'
            '<div class="dashboard-metrics-summary">' + ''.join(cards[:-1])
            + '</div>' + cards[-1] + '</section>')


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
  const header = toggle.closest('.panel-topbar');
  new ResizeObserver(() => {
    header.parentElement.style.setProperty('--panel-header-height', header.offsetHeight + 'px');
  }).observe(header);
  toggle.addEventListener('click', () => {
    const expanded = nav.classList.toggle('panel-nav-open');
    toggle.setAttribute('aria-expanded', String(expanded));
  });
  const popovers = header.querySelectorAll('.panel-toolbar > details');
  document.addEventListener('click', event => {
    for (const popover of popovers) {
      if (popover.open && !popover.contains(event.target)) popover.open = false;
    }
  });
})();
</script>
'''
