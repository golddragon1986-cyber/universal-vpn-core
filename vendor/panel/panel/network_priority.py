"""Compile IPv4 policy by metric then prefix length into compact file providers."""
import hashlib
import heapq
import json
import os
import re
import ipaddress
import subprocess
import tempfile
from pathlib import Path
from durable_io import write

ROOT=Path('/etc/mihomo/rules/network-policy')
RULE_START='  # BEGIN NETWORK-PRIORITY\n'
RULE_END='  # END NETWORK-PRIORITY\n'
SCENARIO_RULE_START='  # BEGIN SCENARIO-NETWORK-PRIORITY\n'
SCENARIO_RULE_END='  # END SCENARIO-NETWORK-PRIORITY\n'
PROVIDER_START='  # BEGIN NETWORK-PRIORITY-PROVIDERS\n'
PROVIDER_END='  # END NETWORK-PRIORITY-PROVIDERS\n'
EXPORT_START='# BEGIN SERVICE-NETWORK-EXPORT\n'
EXPORT_END='# END SERVICE-NETWORK-EXPORT\n'
DIRECT_START='# BEGIN ROUTEROS-DIRECT-NETWORKS\n'
DIRECT_END='# END ROUTEROS-DIRECT-NETWORKS\n'
INTERNAL_COUNT = '# MIHOMO-INTERNAL-NETWORK-COUNT: '
CANDIDATE = ROOT.parent.parent / 'default_config_candidate.yaml'


def internal_route_count():
    """Read the compiled count without loading the rule providers."""
    try:
        with CANDIDATE.open('rb') as config:
            config.seek(max(0, os.fstat(config.fileno()).st_size - 256))
            line = config.read().splitlines()[-1].decode('ascii')
        return int(line.removeprefix(INTERNAL_COUNT)) if line.startswith(INTERNAL_COUNT) else None
    except (OSError, ValueError, IndexError):
        return None


def direct_networks(entries):
    """Keep the same metric and prefix precedence when bypassing Mihomo."""
    if not any(target == 'DIRECT' for _, _, target in entries.values()):
        return []
    from router_routes import FAKE, PRIVATE

    ranges = [(int(net.network_address), int(net.broadcast_address) + 1,
               metric, -net.prefixlen, order, target)
              for net, (metric, order, target) in entries.items()]
    # FakeIP stays reachable through the container even inside a broad prefix.
    ranges.extend((int(net.network_address), int(net.broadcast_address) + 1, 0, 0, 0, 'PROTECTED')
                  for net in [*PRIVATE, FAKE])
    ranges.sort()
    boundaries = sorted({point for start, stop, *_ in ranges for point in (start, stop)})
    active = []
    index = 0
    selected = []
    for start, stop in zip(boundaries, boundaries[1:]):
        while index < len(ranges) and ranges[index][0] == start:
            _, end, metric, prefix, order, target = ranges[index]
            heapq.heappush(active, (metric, prefix, order, end, target))
            index += 1
        while active and active[0][3] <= start:
            heapq.heappop(active)
        if active and active[0][4] == 'DIRECT':
            if selected and selected[-1][1] == start:
                selected[-1] = (selected[-1][0], stop)
            else:
                selected.append((start, stop))
    return [str(net) for start, stop in selected
            for net in ipaddress.summarize_address_range(ipaddress.IPv4Address(start), ipaddress.IPv4Address(stop - 1))]


def apply(text):
    from transit_mode import capture_mode
    from provider_priority import active_profile
    from service_routes_panel import read_services
    from geodata_service_files import provider_file, mrs_command
    from proxy_manager import read as read_proxies
    from routes_table_ui import service_networks
    import router_routes
    from routing_panel import read_settings
    from vpn_balancers import labels
    from quick_scenarios import SCENARIO_SERVICE_START, scenario_kind, scenario_owner, service_rows
    from service_network_policy import EXPORT_LIMIT_MESSAGE, ROUTEROS_RULE_LIMIT, export_selected, rule_network_count
    from service_rule_conditions import capture_conditions
    settings=read_settings()
    db = read_proxies() if settings.get('main_proxy', '').startswith('CHANNEL-') else None
    provider_selected = bool(active_profile(settings, db))
    items = service_rows(read_services(), settings, db=db) if settings.get('services_enabled', True) else []
    native_capture = capture_conditions(settings, items)
    direct_in_core = provider_selected or native_capture
    # Compound conditions are compiled with their full match in the service block.
    items=[item for item in items if not (item.get('port_matches') or item.get('conditions'))]
    capture=capture_mode(check_networks=False)
    manual=router_routes.read_targets()
    balancers=labels()
    signature=[manual,capture,sorted(balancers),provider_selected,native_capture]
    for item in items:
        files=[]
        for name in item.get('geo_sets',[]):
            path,behavior,_=provider_file(name)
            if behavior=='ipcidr':files.append((name,path.stat().st_mtime_ns,path.stat().st_size))
        signature.append((item.get('enabled',True),item.get('target'),item.get('networks',[]),files,
                          item.get('routeros_export'),scenario_owner(item)))
    key=hashlib.sha256(json.dumps([7, signature],sort_keys=True).encode()).hexdigest()
    ROOT.mkdir(parents=True,exist_ok=True)
    index=ROOT/'index.json'
    cached=json.loads(index.read_text()) if index.exists() else {}
    if cached.get('key')!=key or any(not (ROOT/name).exists() for name in cached.get('files',[])):
        shared, scenario_entries = {}, {}
        exported=set()
        def add(entries,net,target,metric,order):
            net=ipaddress.ip_network(net,strict=False)
            if net.version!=4:return
            if target == 'DIRECT' and net.prefixlen == 0:
                raise ValueError('Для правила DIRECT укажите IPv4-сеть с маской от 1 до 32.')
            candidate=(metric,order,target)
            if net not in entries or candidate[:2]<entries[net][:2]:entries[net]=candidate
        for position,item in enumerate(items):
            if not item.get('enabled',True) or item.get('target')=='PASS':continue
            target=item.get('target') or 'SELECTOR'
            if target == 'DIRECT' and rule_network_count(item) >= ROUTEROS_RULE_LIMIT:
                raise ValueError(f'«{item["name"]}». {EXPORT_LIMIT_MESSAGE}')
            if target not in {'SELECTOR','DIRECT','TRANSIT','REJECT','LOADBALANCE'} and target not in balancers and not target.startswith('CHANNEL-'):target='CHANNEL-'+target
            export = export_selected(item, capture)
            entries = scenario_entries if scenario_owner(item) else shared
            for value in service_networks(item):
                net = ipaddress.ip_network(value, strict=False)
                add(entries, net, target, 100, position)
                if export and net.version == 4:
                    exported.add(str(net))
        for position,(net,item) in enumerate(manual.items()):
            if item.get('enabled',True):add(shared,net,item['target'],item.get('metric',100),len(items)+position)
        groups={}
        for is_scenario, entries in ((False, shared), (True, scenario_entries)):
            for net,(metric,order,target) in entries.items():
                if target == 'DIRECT' and not is_scenario and not direct_in_core:
                    exported.discard(str(net))
                else:
                    groups.setdefault((is_scenario,metric,-net.prefixlen,target),[]).append(net)
        rules = {False: '', True: ''}
        providers='';files=[]
        for (is_scenario,metric,prefix,target),nets in sorted(groups.items()):
            payload=''.join(str(net)+'\n' for net in sorted(nets,key=lambda n:int(n.network_address))).encode()
            digest=hashlib.sha256(target.encode()+str(metric).encode()+payload).hexdigest()[:32]
            name='NET-'+digest
            fmt='mrs' if len(nets)>20000 else 'text'
            path=ROOT/(name+'.'+fmt)
            if not path.exists():
                if fmt=='mrs':
                    with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
                        source=Path(tmp)/'networks.txt';dest=Path(tmp)/'networks.mrs';source.write_bytes(payload)
                        subprocess.run(mrs_command(131072,'ipcidr','text',str(source),str(dest)),capture_output=True,check=True,timeout=30)
                        write(path,dest.read_bytes())
                else:write(path,payload)
            if path.name not in files:
                files.append(path.name)
                providers+='  '+name+':\n    type: file\n    behavior: ipcidr\n    format: '+fmt+'\n    path: '+str(path)+'\n'
            rules[is_scenario]+='  - '+json.dumps('RULE-SET,'+name+','+target+',no-resolve')+'\n'
        routeros_networks = exported | {str(router_routes.FAKE)}
        routeros_networks.update(net for net, item in manual.items() if item.get('enabled', True))
        internal = {str(net) for net, (_, _, target) in shared.items() if target != 'DIRECT' or direct_in_core}
        internal.update(map(str, scenario_entries))
        cached={'key':key,'files':files,'rules':rules[False],'scenario_rules':rules[True],'providers':providers,
                'exported':sorted(exported),'direct':[] if direct_in_core else direct_networks(shared),
                'internal_count':len(internal - routeros_networks)}
        write(index,json.dumps(cached).encode())
    for start,end in [(RULE_START,RULE_END),(SCENARIO_RULE_START,SCENARIO_RULE_END),(PROVIDER_START,PROVIDER_END),(EXPORT_START,EXPORT_END),(DIRECT_START,DIRECT_END)]:
        text=re.sub(re.escape(start)+'.*?'+re.escape(end),'',text,flags=re.S)
    text = re.sub(r'(?m)^' + re.escape(INTERNAL_COUNT) + r'\d+\n', '', text)
    # Replace the previous direct/manual block with the unified priority policy.
    text=re.sub(r'(?ms)^  # BEGIN MANUAL-NETWORK-ROUTES\n.*?^  # END MANUAL-NETWORK-ROUTES\n','',text)
    if cached['rules'] or cached['scenario_rules']:
        scenario = None if provider_selected else scenario_kind(settings)
        domains_first = scenario == 'whitelist' or (scenario == 'outside-ru' and settings.get('outside_ru_geodata'))
        if cached['rules']:
            block = RULE_START+cached['rules']+RULE_END
            if domains_first and SCENARIO_SERVICE_START in text:
                text=text.replace(SCENARIO_SERVICE_START,block+SCENARIO_SERVICE_START,1)
            else:
                anchor = '  # END SERVICE-ROUTES\n' if domains_first else 'rules:\n'
                text=text.replace(anchor,anchor+block,1)
        if cached['scenario_rules']:
            block = SCENARIO_RULE_START+cached['scenario_rules']+SCENARIO_RULE_END
            if domains_first or SCENARIO_SERVICE_START not in text:
                anchor = '  # END SERVICE-ROUTES\n'
                if domains_first and SCENARIO_SERVICE_START not in text and RULE_END in text:
                    anchor = RULE_END
            else:
                anchor = SCENARIO_SERVICE_START
            text=text.replace(anchor,anchor+block,1)
        text=text.replace('rule-providers:\n','rule-providers:\n'+PROVIDER_START+cached['providers']+PROVIDER_END,1)
    text = text.rstrip('\n') + '\n'
    for begin, end, key in ((EXPORT_START, EXPORT_END, 'exported'), (DIRECT_START, DIRECT_END, 'direct')):
        text += begin + ''.join(f'# {network}\n' for network in cached[key]) + end
    return text + INTERNAL_COUNT + str(cached['internal_count']) + '\n'
