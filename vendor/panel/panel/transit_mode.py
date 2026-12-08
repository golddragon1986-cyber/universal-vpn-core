"""RouterOS NAT return path for traffic routed through the container TUN."""
import re


def with_group(text):
    """Upgrade old on-disk templates without replacing user configuration."""
    if '  - name: TRANSIT\n' not in text:
        group = ('  - name: TRANSIT\n    type: select\n    proxies:\n'
                 '      - DIRECT\n')
        marker = '  # BEGIN SERVICE-CHANNEL-GROUPS\n'
        if marker not in text:
            raise ValueError('В конфигурации отсутствует раздел групп маршрутов')
        text = text.replace(marker, group + marker, 1)
    selector = re.search(r'(?ms)^  - name: SELECTOR\n.*?(?=^  - name:|^rules:|\Z)', text)
    if selector is None:
        raise ValueError('В конфигурации отсутствует основной маршрут SELECTOR')
    block = selector.group()
    if '      - TRANSIT\n' not in block:
        block = block.replace('      - LOADBALANCE\n',
                              '      - LOADBALANCE\n      - TRANSIT\n', 1)
        if '      - TRANSIT\n' not in block:
            raise ValueError('SELECTOR не содержит LOADBALANCE')
        text = text[:selector.start()] + block + text[selector.end():]
    return text


def with_sniffer(text):
    begin = '# BEGIN TRANSIT SNIFFER\n'
    end = '# END TRANSIT SNIFFER\n'
    text = re.sub(r'(?ms)^# BEGIN TRANSIT SNIFFER\n.*?^# END TRANSIT SNIFFER\n', '', text)
    if re.search(r'(?m)^sniffer:', text): return text
    if not sniffer_active(): return text
    scoped = _domain_port_matches()
    tcp = scoped['tcp']
    udp = scoped['udp']
    sniff_ports = {
        'HTTP': ', '.join(dict.fromkeys(('80', '8080-8880', *tcp))),
        'TLS': ', '.join(dict.fromkeys(('443', '8443', *tcp))),
        'QUIC': ', '.join(dict.fromkeys(('443', '8443', *udp))),
    }
    block = (begin + 'sniffer:\n  enable: true\n  force-dns-mapping: true\n'
             '  parse-pure-ip: true\n  override-destination: false\n'
             '  sniff:\n' + ''.join(f'    {protocol}:\n      ports: [{ports}]\n'
                                    for protocol, ports in sniff_ports.items()) + end)
    return text.rstrip() + '\n' + block


def with_fallback(text):
    """Captured traffic not matched by a TRANSIT rule follows the main route."""
    text = text.replace('  - MATCH,SELECTOR # TRANSIT-FALLBACK\n',
                        '  - MATCH,DIRECT\n')
    if capture_mode() == "main":
        text = re.sub(r'(?m)^  - MATCH,DIRECT$',
                      '  - MATCH,SELECTOR # TRANSIT-FALLBACK', text, count=1)
    return text


def capture_mode(*, check_networks=True):
    from provider_priority import active_profile
    from routing_panel import read_settings
    from quick_scenarios import VPN_EXCEPTIONS, fallback_override, scenario_kind, scenario_owner, service_rows
    settings = read_settings()
    if (settings['main_proxy'] == 'TRANSIT' or active_profile(settings) or scenario_kind(settings) in VPN_EXCEPTIONS | {'all'}
            or fallback_override(settings) not in {None, 'DIRECT'}):
        return "main"
    if not settings['services_enabled']:
        return None
    from service_network_policy import needs_capture
    from service_rule_conditions import capture_conditions
    from service_routes_panel import read_services

    items = [row for row in service_rows(read_services()) if row.get('enabled', True)]
    if capture_conditions(settings, items):
        return "rules"
    if any(scenario_owner(row) and row.get('target') == 'DIRECT'
           and not (row.get('port_matches') or row.get('conditions')) for row in items):
        return "rules"
    if check_networks and any(needs_capture(row) for row in items):
        return "rules"
    return None


def active():
    return capture_mode() is not None


def _active_port_rules():
    from quick_scenarios import service_rows
    from routing_panel import read_settings
    from service_routes_panel import read_services

    settings = read_settings()
    if not settings['services_enabled']:
        return []
    try:
        rows = read_services()
    except FileNotFoundError:
        return []
    return [row for row in service_rows(rows, settings)
            if row.get('enabled', True) and row.get('target') != 'PASS'
            and row.get('port_matches') and not row.get('conditions')]


def active_port_matches():
    """Transport matches to capture before Mihomo checks rule destinations."""
    return tuple(sorted({(item['protocol'], item['ports'])
                         for row in _active_port_rules() for item in row['port_matches']}))


def _domain_port_matches():
    from service_network_policy import has_domains

    ports = {'tcp': set(), 'udp': set()}
    for row in _active_port_rules():
        if has_domains(row):
            for match in row['port_matches']:
                ports[match['protocol']].update(match['ports'].split(','))
    return {protocol: sorted(values) for protocol, values in ports.items()}


def sniffer_active():
    if active(): return True
    from client_policy import read
    if any(row.get('enabled', True) and row.get('route') == 'TRANSIT' for row in read()):
        return True
    return any(_domain_port_matches().values())
