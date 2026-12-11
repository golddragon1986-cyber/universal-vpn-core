from ui_i18n import text as _ui
"""Per-connection client selection. Reject lossy conversions before changing traffic."""
import base64, copy, hashlib, html, ipaddress, json, os, re, shutil, signal, subprocess, tempfile, threading, time
from pathlib import Path
from durable_io import write

ROOT=Path('/etc/mihomo/clients')
SB=ROOT/'sing-box.json'
XR=ROOT/'panel-xray.json'
LOCK=threading.RLock()
IDLE=Path('/tmp/sing-box-idle')
NAMES={'mihomo':'Mihomo','sing-box':'sing-box','xray':'Xray'}
TLS_PROFILES=('chrome','firefox','safari','ios','android','edge','360','qq','random','randomized','randomizednoalpn')

def users(engine):
    import proxy_manager
    nodes=proxy_manager.read()['nodes']
    path=SB if engine=='sing-box' else XR
    cfg=json.loads(path.read_text()) if path.exists() else {}
    ports={int(x.get('listen_port',x.get('port',0))) for x in cfg.get('inbounds',[]) if x.get('listen') in ('127.0.0.1','localhost','::1')}
    return [n['proxy']['name'] for n in nodes if n.get('client')==engine or
            (n['proxy'].get('type') in ('socks5','http') and n['proxy'].get('server') in ('127.0.0.1','localhost','::1') and int(n['proxy'].get('port',0)) in ports)]

def pause_unused(engine):
    if users(engine):raise ValueError('Клиент '+NAMES[engine]+' используется соединениями: '+', '.join(users(engine)))
    if engine=='sing-box':
        import sing_box_update
        write(IDLE,b'1\n')
        try:state=sing_box_update.supervisor()
        except (OSError,ValueError):state=None
        if state and not state.get('idle'):os.kill(state['pid'],signal.SIGHUP)
        deadline=time.monotonic()+10
        while subprocess.run(['pidof','sing-box'],capture_output=True).returncode==0:
            if time.monotonic()>deadline:raise ValueError('Не удалось остановить неиспользуемый sing-box; файл клиента сохранён')
            time.sleep(.2)
    else:
        previous=PROCESSES.pop(engine,None)
        if previous and previous[0].poll() is None:
            previous[0].terminate()
            try:previous[0].wait(timeout=5)
            except subprocess.TimeoutExpired:previous[0].kill();previous[0].wait()

def binary(engine):
    return shutil.which({'mihomo':'mihomo','sing-box':'sing-box','xray':'xray'}[engine])

def legacy(node):
    p=node['proxy']
    if p.get('server') not in ('127.0.0.1','localhost','::1') or p.get('type') not in ('socks5','http') or not SB.exists():return None
    cfg=json.loads(SB.read_text())
    for inbound in cfg.get('inbounds',[]):
        if inbound.get('listen_port')!=int(p['port']):continue
        for rule in cfg.get('route',{}).get('rules',[]):
            if rule.get('inbound') not in (inbound.get('tag'),[inbound.get('tag')]):continue
            out=next((o for o in cfg.get('outbounds',[]) if o.get('tag')==rule.get('outbound')),None)
            if out:return copy.deepcopy(out)

def current(node):
    return node.get('client') or ('sing-box' if legacy(node) else 'mihomo')

def canonical(node):
    if node.get('connection'):return copy.deepcopy(node['connection'])
    out=legacy(node)
    if not out:return copy.deepcopy(node['proxy'])
    # Adopt existing bridges without rewriting their original sing-box configuration.
    allowed(out,{'tag','type','server','server_port','uuid','flow','tls'})
    if out.get('type')!='vless':raise ValueError('Для этого существующего клиента требуется исходная конфигурация Mihomo')
    p={'name':node['proxy']['name'],'type':'vless','server':out['server'],'port':out['server_port'],'uuid':out['uuid'],'udp':True}
    if out.get('flow'):p['flow']=out['flow']
    tls=out.get('tls',{});allowed(tls,{'enabled','server_name','insecure','utls','reality','alpn'})
    if tls.get('enabled'):
        p['tls']=True;p['servername']=tls.get('server_name','')
        if tls.get('insecure'):p['skip-cert-verify']=True
        if 'alpn' in tls:p['alpn']=copy.deepcopy(tls['alpn'])
        u=tls.get('utls',{});allowed(u,{'enabled','fingerprint'})
        if u.get('enabled'):p['client-fingerprint']=u.get('fingerprint','chrome')
        r=tls.get('reality',{});allowed(r,{'enabled','public_key','short_id','enable_mlkem'})
        if r.get('enabled'):
            p['reality-opts']={'public-key':r['public_key'],'short-id':r.get('short_id','')}
            if r.get('enable_mlkem'):p['reality-opts']['support-x25519mlkem768']=True
    return p

def allowed(obj,keys):
    unknown=set(obj)-set(keys)
    if unknown:raise ValueError('Перенос этих параметров между клиентами пока не поддерживается: '+', '.join(sorted(unknown)))

def xray_mlkem_supported(fingerprint):
    # Xray 26.10.31 Firefox negotiates the hybrid share and passed repeated
    # live probes; randomized does not reliably offer it on that version.
    if fingerprint not in ('firefox','chrome'):return False
    executable=binary('xray')
    if not executable:return False
    try:
        result=subprocess.run([executable,'version'],capture_output=True,text=True,timeout=10)
        match=re.search(r'^Xray (\d+)\.(\d+)\.(\d+)',result.stdout)
        return result.returncode==0 and match is not None and tuple(map(int,match.groups()))>=(26,10,31)
    except (OSError,subprocess.TimeoutExpired):return False

def xray_reality_fingerprint(p):
    fingerprint=p.get('client-fingerprint','chrome')
    if p.get('reality-opts',{}).get('support-x25519mlkem768') and fingerprint in ('randomized','randomizednoalpn'):
        return 'firefox'
    return fingerprint


def httpupgrade_options(ws):
    allowed(ws, {'path', 'headers'})
    headers = ws.get('headers', {})
    if not isinstance(headers, dict) or not all(isinstance(k, str) and isinstance(v, str) for k, v in headers.items()):
        raise ValueError('Неверные заголовки HTTPUpgrade')
    options = {'path': ws['path']} if 'path' in ws else {}
    hosts = [value for key, value in headers.items() if key.lower() == 'host']
    if len(hosts) > 1:
        raise ValueError('Для HTTPUpgrade нужен один заголовок Host')
    if hosts:
        options['host'] = hosts[0]
    additional_headers = {key: value for key, value in headers.items() if key.lower() != 'host'}
    if additional_headers:
        options['headers'] = additional_headers
    return options


def sing_box_tuic(p):
    from uuid import UUID

    if p.get('token') not in (None, ''):
        raise ValueError('sing-box не поддерживает TUIC v4')
    try:
        user = str(UUID(p['uuid']))
        if not isinstance(p['password'], str) or not p['password']:
            raise ValueError
    except (KeyError, TypeError, ValueError, AttributeError):
        raise ValueError('Для TUIC v5 нужны действительный UUID и пароль') from None
    allowed(p, {'name', 'type', 'server', 'port', 'udp', 'token', 'uuid', 'password', 'tls',
                'sni', 'servername', 'alpn', 'skip-cert-verify', 'disable-sni', 'reduce-rtt',
                'congestion-controller', 'udp-relay-mode', 'heartbeat-interval'})
    if (p.get('tls', True) is not True
            or not all(isinstance(p.get(k, False), bool) for k in ('skip-cert-verify', 'disable-sni'))
            or not all(isinstance(p.get(k, ''), str) for k in ('sni', 'servername'))):
        raise ValueError('Неверные параметры TLS для TUIC v5')
    alpn = p.get('alpn', ['h3'])
    if not isinstance(alpn, list) or not all(isinstance(v, str) and v for v in alpn):
        raise ValueError('ALPN должен быть списком протоколов')
    tls = {'enabled': True, 'server_name': p.get('sni') or p.get('servername') or p['server'],
           'alpn': list(alpn)}
    if p.get('skip-cert-verify'):
        tls['insecure'] = True
    if p.get('disable-sni'):
        tls['disable_sni'] = True

    congestion = p.get('congestion-controller', '')
    relay = p.get('udp-relay-mode', 'native')
    heartbeat = p.get('heartbeat-interval', 0)
    if (congestion not in ('', 'bbr', 'cubic', 'new_reno') or relay not in ('native', 'quic')
            or type(heartbeat) is not int or heartbeat < 0
            or not isinstance(p.get('reduce-rtt', False), bool)):
        raise ValueError('Неверные параметры транспорта TUIC v5')
    out = {'type': 'tuic', 'server': p['server'], 'server_port': int(p['port']), 'uuid': user,
           'password': p['password'], 'tls': tls, 'udp_relay_mode': relay}
    if congestion:
        out['congestion_control'] = congestion
    if heartbeat:
        out['heartbeat'] = f'{heartbeat}ms'
    if 'reduce-rtt' in p:
        out['zero_rtt_handshake'] = p['reduce-rtt']
    return out


def hysteria2_mask(p):
    # Older editor drafts could keep an empty selector after disabling obfs.
    if p.get('obfs', '') == '' and 'obfs-password' not in p:
        return None
    password = p.get('obfs-password')
    if p.get('obfs') != 'salamander' or not isinstance(password, str) or not password:
        raise ValueError('Для переноса Hysteria 2 нужен полный профиль Salamander')
    return password


def xray_hysteria2(p, mask, alpn):
    # Xray separates the proxy endpoint, QUIC authentication and UDP masking.
    allowed(p, {'name', 'type', 'server', 'port', 'udp', 'tls', 'password', 'sni', 'servername',
                'alpn', 'skip-cert-verify', 'obfs', 'obfs-password'})
    tls = {'serverName': p.get('sni') or p.get('servername') or p['server'],
           'alpn': list(alpn) or ['h3']}
    if p.get('skip-cert-verify'):
        tls['allowInsecure'] = True
    stream = {'network': 'hysteria', 'security': 'tls', 'tlsSettings': tls,
              'hysteriaSettings': {'version': 2, 'auth': p['password']}}
    if mask is not None:
        stream['finalmask'] = {'udp': [{'type': 'salamander', 'settings': {'password': mask}}]}
    return {'protocol': 'hysteria', 'settings': {'version': 2, 'address': p['server'], 'port': int(p['port'])},
            'streamSettings': stream}


def wg_reserved(value):
    if isinstance(value, str):
        try:
            value = list(base64.b64decode(value, validate=True))
        except ValueError:
            value = None
    if not isinstance(value, list) or len(value) != 3 or any(type(x) is not int or not 0 <= x <= 255 for x in value):
        raise ValueError('Поле reserved в WireGuard должно содержать три байта')
    return list(value)


def wg_dns(p):
    if not isinstance(p.get('remote-dns-resolve', False), bool):
        raise ValueError('Неверные параметры DNS для WireGuard')
    if not p.get('remote-dns-resolve'):
        return []
    servers = p.get('dns')
    if not isinstance(servers, list) or not servers or not all(isinstance(s, str) for s in servers):
        raise ValueError('Для удалённого DNS WireGuard укажите IP-адреса серверов')
    try:
        return list(dict.fromkeys(str(ipaddress.ip_address(s)) for s in servers))
    except ValueError:
        raise ValueError('Для удалённого DNS WireGuard укажите IP-адреса серверов') from None


def wireguard(p, engine):
    # An AWG profile is still typed "wireguard". Xray silently ignores unknown
    # options, so don't let even a valid-looking plain WG config replace it.
    if 'amnezia-wg-option' in p:
        raise ValueError('Для AmneziaWG выберите Mihomo')
    peer_fields = {'server', 'port', 'public-key', 'pre-shared-key', 'allowed-ips', 'reserved', 'persistent-keepalive'}
    allowed(p, peer_fields | {'name', 'type', 'udp', 'ip', 'ipv6', 'private-key', 'mtu',
                              'peers', 'dns', 'remote-dns-resolve'})
    addresses = []
    for field, family in (('ip', 4), ('ipv6', 6)):
        if not p.get(field):
            continue
        try:
            interface = ipaddress.ip_interface(str(p[field]))
            if interface.version != family:
                raise ValueError
        except ValueError:
            raise ValueError('Неверный адрес интерфейса WireGuard') from None
        addresses.append(interface)
    mtu = p.get('mtu', 1408)
    if not addresses or not p.get('private-key') or type(mtu) is not int or not 0 < mtu <= 65535:
        raise ValueError('Проверьте адрес, приватный ключ и MTU интерфейса WireGuard')
    dns = wg_dns(p)
    default_routes = ['0.0.0.0/0' if a.version == 4 else '::/0' for a in addresses]
    sources = p.get('peers', [p])
    if not isinstance(sources, list) or not sources:
        raise ValueError('Неверные параметры пира WireGuard')
    peers = []
    reserved = None
    for src in sources:
        if not isinstance(src, dict):
            raise ValueError('Неверные параметры пира WireGuard')
        if src is not p:
            allowed(src, peer_fields)
        host = src.get('server')
        port = src.get('port')
        keepalive = src.get('persistent-keepalive', p.get('persistent-keepalive', 0))
        networks = src.get('allowed-ips', default_routes if len(sources) == 1 else None)
        if (not isinstance(host, str) or not host or not src.get('public-key')
                or type(port) is not int or not 1 <= port <= 65535
                or type(keepalive) is not int or not 0 <= keepalive <= 65535
                or not isinstance(networks, list) or not networks):
            raise ValueError('Неверные параметры пира WireGuard')
        try:
            networks = [str(ipaddress.ip_network(str(n), strict=False)) for n in networks]
        except ValueError:
            raise ValueError('Неверные подсети WireGuard в AllowedIPs') from None
        if ':' in host:
            try:
                host = str(ipaddress.IPv6Address(host.strip('[]')))
            except ValueError:
                raise ValueError('Неверные параметры пира WireGuard') from None
        padding = wg_reserved(src.get('reserved', [0, 0, 0]))
        if engine == 'sing-box':
            peer = {'address': host, 'port': port, 'public_key': src['public-key'], 'allowed_ips': networks}
            if 'reserved' in src:
                peer['reserved'] = padding
            if keepalive:
                peer['persistent_keepalive_interval'] = keepalive
            if src.get('pre-shared-key'):
                peer['pre_shared_key'] = src['pre-shared-key']
        else:
            if reserved is not None and reserved != padding:
                raise ValueError('Xray требует одинаковое поле reserved для всех пиров WireGuard')
            reserved = padding
            endpoint = f'[{host}]:{port}' if ':' in host else f'{host}:{port}'
            peer = {'endpoint': endpoint, 'publicKey': src['public-key'], 'allowedIPs': networks}
            if keepalive:
                peer['keepAlive'] = keepalive
            if src.get('pre-shared-key'):
                peer['preSharedKey'] = src['pre-shared-key']
        peers.append(peer)
    if engine == 'sing-box':
        return {'type': 'wireguard', 'system': False, 'address': [str(a) for a in addresses],
                'private_key': p['private-key'], 'mtu': mtu, 'peers': peers}
    settings = {'address': [str(a.ip) for a in addresses], 'secretKey': p['private-key'],
                'mtu': mtu, 'noKernelTun': True, 'peers': peers}
    if any(reserved):
        settings['reserved'] = reserved
    out = {'protocol': 'wireguard', 'settings': settings}
    if dns:
        settings['remoteDNS'] = dns
    else:
        # Without targetStrategy Xray would silently use its built-in remote resolvers.
        out['targetStrategy'] = 'ForceIP' if len(addresses) == 2 else 'ForceIPv' + str(addresses[0].version)
    return out


def convert(p,engine):
    if 'xray_outbound' in p:
        if engine != 'xray':
            raise ValueError('This native Xray profile requires Xray.')
        return copy.deepcopy(p['xray_outbound'])
    if engine=='mihomo':return copy.deepcopy(p)
    if 'client-version' in p.get('reality-opts', {}):
        p=copy.deepcopy(p)
        p['reality-opts'].pop('client-version')
    typ=p['type']
    if typ == 'tuic' and engine == 'sing-box':
        return sing_box_tuic(p)
    if typ == 'wireguard' and engine in ('sing-box','xray'):
        return wireguard(p, engine)
    # VLESS `encryption=none` is explicit in imported URI profiles but
    # implicit in sing-box. Reject other values instead of silently dropping them.
    if typ=='vless' and 'encryption' in p:
        if p['encryption']!='none':
            raise ValueError('Перенос VLESS encryption поддерживается только для значения none')
        p=copy.deepcopy(p)
        p.pop('encryption')
    if typ not in ('vless','vmess','trojan','ss','socks5','http','hysteria2','anytls'):
        raise ValueError('Перенос протокола '+typ+' в '+NAMES[engine]+' пока не поддерживается')
    mask = None
    if typ == 'hysteria2':
        if not isinstance(p.get('password'), str) or not p['password']:
            raise ValueError('Для Hysteria 2 нужен пароль подключения')
        if p.get('tls', True) is not True or not isinstance(p.get('skip-cert-verify', False), bool):
            raise ValueError('Неверные параметры TLS для Hysteria 2')
        mask = hysteria2_mask(p)
    extra_keys = {'obfs', 'obfs-password'} if typ == 'hysteria2' else set()
    allowed(p, {'name','type','server','port','uuid','flow','udp','tls','servername','sni','alpn',
                'client-fingerprint','skip-cert-verify','reality-opts','network','ws-opts','grpc-opts',
                'http-opts','xhttp-opts','xray-raw','xray-finalmask','password','username','cipher',
                'alterId','encryption'} | extra_keys)
    net=p.get('network','tcp')
    ws = {}
    if net in ('ws', 'httpupgrade'):
        ws = p.get('ws-opts', {})
        if not isinstance(ws, dict):
            raise ValueError('Неверные параметры WebSocket')
        ws = copy.deepcopy(ws)
        use_upgrade = ws.pop('v2ray-http-upgrade', False)
        fast_open = ws.pop('v2ray-http-upgrade-fast-open', False)
        if not isinstance(use_upgrade, bool) or not isinstance(fast_open, bool):
            raise ValueError('Неверный переключатель HTTPUpgrade')
        if fast_open:
            raise ValueError('Этот режим HTTPUpgrade Fast Open требует Mihomo')
        if use_upgrade:
            net = 'httpupgrade'
    supported={'sing-box':('tcp','ws','grpc','http','httpupgrade','quic'),'xray':('tcp','ws','grpc','xhttp','mkcp','httpupgrade')}
    if net not in supported.get(engine,()):raise ValueError('Транспорт '+net+' нельзя перенести в выбранный клиент')
    if engine!='xray' and (p.get('xray-raw') or p.get('xray-finalmask')):
        raise ValueError('Raw-камуфляж и FinalMask поддерживаются только Xray')
    reality=p.get('reality-opts',{})
    allowed(reality,{'public-key','short-id','support-x25519mlkem768','spider-x'})
    tls_enabled = p.get('tls') or typ in ('trojan', 'hysteria2', 'anytls')
    alpn = p.get('alpn', [])
    if not isinstance(alpn, list) or not all(isinstance(value, str) and value for value in alpn):
        raise ValueError('ALPN должен быть списком протоколов')
    if alpn and (not tls_enabled or (engine == 'xray' and reality)):
        raise ValueError('Выбранный режим безопасности не поддерживает перенос ALPN')
    if engine=='sing-box':
        out={'type':{'ss':'shadowsocks','socks5':'socks'}.get(typ,typ),'server':p['server'],'server_port':int(p['port'])}
        for key in ('uuid','flow','password','username'):
            if key in p:out[key]=p[key]
        if typ=='ss':out['method']=p['cipher']
        if typ=='vmess':
            # sing-box 1.14 on ARM can close both TCP and WS VMess streams
            # with auto. Resolve only the automatic choice for this adapter.
            cipher=p.get('cipher','auto')
            out['security']='aes-128-gcm' if cipher=='auto' else cipher
            out['alter_id']=p.get('alterId',0)
        if typ=='socks5':out['version']='5'
        if mask is not None:
            out['obfs'] = {'type': 'salamander', 'password': mask}
        if tls_enabled:
            tls={'enabled':True,'server_name':p.get('servername',p.get('sni',p['server']))}
            if p.get('skip-cert-verify'):tls['insecure']=True
            if p.get('client-fingerprint'):tls['utls']={'enabled':True,'fingerprint':p['client-fingerprint']}
            if alpn:tls['alpn']=list(alpn)
            if reality:
                # sing-box 1.14 rejects SpiderX and enable_mlkem. They remain in the
                # canonical profile for JSON editing and switching back to other clients.
                tls['reality']={'enabled':True,'public_key':reality['public-key'],'short_id':reality.get('short-id','')}
            out['tls']=tls
        if net=='ws':
            allowed(ws, {'path', 'headers', 'max-early-data', 'early-data-header-name'})
            for source, field in (('max-early-data', 'max_early_data'), ('early-data-header-name', 'early_data_header_name')):
                if source in ws:
                    ws[field] = ws.pop(source)
            out['transport']={'type':'ws',**ws}
        if net=='grpc':
            g=p.get('grpc-opts',{});allowed(g,{'grpc-service-name'})
            out['transport']={'type':'grpc','service_name':g.get('grpc-service-name','')}
        if net=='http':
            h=p.get('http-opts',{});allowed(h,{'path','headers'})
            host=h.get('headers',{}).get('Host',[])
            out['transport']={'type':'http','path':(h.get('path') or ['/'])[0]}
            if host:out['transport']['host']=host
        if net == 'httpupgrade':
            out['transport']={'type': net, **httpupgrade_options(ws)}
        if net == 'quic':
            out['transport']={'type': net}
        return out
    if engine!='xray':raise ValueError('Неизвестный клиент')
    if typ == 'hysteria2':
        return xray_hysteria2(p, mask, alpn)
    if typ == 'anytls':raise ValueError('Этот протокол не поддерживается адаптером Xray')
    if reality.get('support-x25519mlkem768') and not xray_mlkem_supported(xray_reality_fingerprint(p)):
        raise ValueError('Для REALITY/ML-KEM нужен Xray 26.10.31+ с проверенным TLS-профилем Firefox или Chrome; используйте sing-box или Mihomo для остальных профилей')
    out={'protocol':{'ss':'shadowsocks','socks5':'socks'}.get(typ,typ)}
    if typ in ('vless','vmess'):
        user={'id':p['uuid']}
        if typ=='vless':user['encryption']='none'
        else:user.update(security=p.get('cipher','auto'),alterId=p.get('alterId',0))
        if p.get('flow'):user['flow']=p['flow']
        out['settings']={'vnext':[{'address':p['server'],'port':int(p['port']),'users':[user]}]}
    else:
        server={'address':p['server'],'port':int(p['port'])}
        if typ in ('trojan','ss'):server['password']=p['password']
        if typ=='ss':server['method']=p['cipher']
        if typ in ('socks5','http') and p.get('username'):server['users']=[{'user':p['username'],'pass':p.get('password','')}]
        out['settings']={'servers':[server]}
    stream={'network':{'tcp':'raw','mkcp':'kcp'}.get(net,net),'security':'none'}
    if tls_enabled:
        stream['security']='reality' if reality else 'tls'
        opts={'serverName':p.get('servername',p.get('sni',p['server'])),'fingerprint':xray_reality_fingerprint(p)}
        if reality:
            opts.update(password=reality['public-key'],shortId=reality.get('short-id',''))
            if reality.get('spider-x'):opts['spiderX']=reality['spider-x']
        else:
            if p.get('skip-cert-verify'):opts['allowInsecure']=True
            if alpn:opts['alpn']=list(alpn)
        stream['realitySettings' if reality else 'tlsSettings']=opts
    if net=='ws':
        allowed(ws, {'path', 'headers'});stream['wsSettings']=ws
    if net=='grpc':
        g=p.get('grpc-opts',{});allowed(g,{'grpc-service-name'});stream['grpcSettings']={'serviceName':g.get('grpc-service-name','')}
    if net=='tcp' and p.get('xray-raw'):
        raw=p['xray-raw'];allowed(raw,{'type','host','path'})
        if raw.get('type')!='http':raise ValueError('Неизвестный тип raw-камуфляжа')
        request={'path':[raw.get('path') or '/']}
        if raw.get('host'):request['headers']={'Host':[raw['host']]}
        stream['rawSettings']={'header':{'type':'http','request':request}}
    if net=='xhttp':
        x=p.get('xhttp-opts',{});allowed(x,{'path','host','mode'})
        if x.get('mode', 'auto') not in ('auto', 'packet-up', 'stream-up', 'stream-one'):
            raise ValueError('Режим XHTTP не поддерживается')
        stream['xhttpSettings']=copy.deepcopy(x)
    if net=='httpupgrade':stream['httpupgradeSettings']=httpupgrade_options(ws)
    if net=='mkcp':stream['kcpSettings']={}
    if p.get('xray-finalmask'):stream['finalmask']=copy.deepcopy(p['xray-finalmask'])
    out['streamSettings']=stream
    return out

def validate(engine,cfg):
    executable=binary(engine)
    if not executable:raise ValueError('Сначала установите '+NAMES[engine]+' во вкладке «Компоненты»')
    ROOT.mkdir(parents=True,exist_ok=True)
    fd,path=tempfile.mkstemp(prefix='.client-check-',suffix='.json' if engine=='xray' else '',dir=ROOT)
    try:
        with os.fdopen(fd,'w') as f:json.dump(cfg,f)
        args=([executable,'-t','-d','/etc/mihomo','-f',path] if engine=='mihomo' else [executable,'check','-c',path] if engine=='sing-box' else [executable,'run','-test','-config',path])
        r=subprocess.run(args,capture_output=True,timeout=45)
        if r.returncode and engine == 'xray' and b'"allowInsecure" has been removed' in r.stdout + r.stderr:
            raise ValueError('Эта версия Xray не поддерживает отключение проверки сертификата')
        if r.returncode:raise ValueError(NAMES[engine]+' отклонил параметры соединения. Работающий клиент сохранён; проверьте совместимость протокола и настроек')
    finally:os.unlink(path)

def effective_profile(node):
    profile=canonical(node)
    fingerprint=node.get('tls_fingerprint')
    if fingerprint:
        if not profile.get('tls') or 'xray_outbound' in profile:
            raise ValueError('TLS-профиль можно менять для переносимой конфигурации с TLS или REALITY')
        profile['client-fingerprint']=fingerprint
    return profile


def sing_box_wg_dns(cfg, tag, profile):
    # Resolve before routing into the userspace endpoint. Limit custom servers
    # to this inbound, including failover, without changing other clients' DNS.
    remote = wg_dns(profile)
    strategy = 'prefer_ipv4' if profile.get('ip') and profile.get('ipv6') else (
        'ipv4_only' if profile.get('ip') else 'ipv6_only')
    resolve = {'inbound': [tag], 'action': 'resolve', 'strategy': strategy}
    if not remote:
        return resolve
    dns = cfg.setdefault('dns', {})
    servers = dns.setdefault('servers', [])
    if not servers:
        servers.append({'type': 'local', 'tag': 'panel-wg-local'})
    route = cfg.setdefault('route', {})
    if 'default_domain_resolver' not in route and servers[0].get('tag') == 'panel-wg-local':
        route['default_domain_resolver'] = 'panel-wg-local'
    rules = []
    for index, address in enumerate(remote):
        server = f'{tag}-dns-{index}'
        servers.append({'type': 'udp', 'tag': server, 'server': address, 'detour': tag})
        if len(remote) == 1:
            resolve['server'] = server
        elif index == len(remote) - 1:
            rules.append({'inbound': [tag], 'action': 'route', 'server': server})
        else:
            rules.extend([{'inbound': [tag], 'action': 'evaluate', 'server': server},
                          {'inbound': [tag], 'match_response': True, 'response_rcode': 'NOERROR', 'action': 'respond'}])
    if rules:
        dns['rules'] = rules + dns.get('rules', [])
    return resolve


def build_external(node,engine,cfg=None):
    p=effective_profile(node);key=hashlib.sha256(p['name'].encode()).hexdigest()[:16];tag='panel-'+key
    path=SB if engine=='sing-box' else XR
    if cfg is None:cfg=json.loads(path.read_text()) if path.exists() else ({'log':{'level':'warn'},'inbounds':[],'outbounds':[],'route':{'rules':[]}} if engine=='sing-box' else {'log':{'loglevel':'warning'},'inbounds':[],'outbounds':[],'routing':{'rules':[]}})
    used={x.get('listen_port',x.get('port')) for x in cfg.get('inbounds',[]) if x.get('tag')!=tag}
    port=node.get('client_ports',{}).get(engine)
    if not port or port in used:
        port=next((x for x in range(18200 if engine=='sing-box' else 18400,18400 if engine=='sing-box' else 18600) if x not in used),None)
    if port is None:raise ValueError('Нет свободных портов клиентов')
    out=convert(p,engine);out['tag']=tag
    cfg=without_bridges(engine,cfg,[p['name']])
    is_endpoint = engine == 'sing-box' and out['type'] == 'wireguard'
    cfg.setdefault('endpoints' if is_endpoint else 'outbounds', []).append(out)
    inbound=({'type':'mixed','tag':tag,'listen':'127.0.0.1','listen_port':port} if engine=='sing-box' else {'protocol':'socks','tag':tag,'listen':'127.0.0.1','port':port,'settings':{'udp':True}})
    cfg['inbounds'].append(inbound)
    route=cfg.setdefault('route' if engine=='sing-box' else 'routing',{})
    if is_endpoint:
        route['rules'].append(sing_box_wg_dns(cfg,tag,p))
    route['rules'].append({'inbound':[tag],'action':'route','outbound':tag} if engine=='sing-box' else
                          {'type':'field','inboundTag':[tag],'outboundTag':tag})
    return path,cfg,port

def reload_sb():
    import sing_box_update as updater
    IDLE.unlink(missing_ok=True)
    try:state=updater.supervisor()
    except (OSError,ValueError):return False
    os.kill(state['pid'],signal.SIGHUP)
    updater.wait_ready(state,subprocess.check_output([binary('sing-box'),'version'],text=True).splitlines()[0].removeprefix('sing-box version '))
    return True

def select(name,engine,fingerprint=None):
    import proxy_manager as manager
    if engine not in NAMES:raise ValueError('Неизвестный VPN-клиент')
    with LOCK:
        d=manager.read();old=copy.deepcopy(d)
        node=next((n for n in d['nodes'] if n['proxy']['name']==name),None)
        if node is None:raise ValueError('Сначала импортируйте соединение в управляемый список VPN')
        if node.get('provider_profile_key'):raise ValueError('Профиль подписки выполняется в Mihomo.')
        if not binary(engine):raise ValueError('Сначала установите '+NAMES[engine]+' во вкладке «Компоненты»')
        previous=current(node)
        if fingerprint == 'source':
            fingerprint = ''
        if fingerprint is not None and fingerprint not in ('',*TLS_PROFILES):
            raise ValueError('Неизвестный TLS-профиль')
        if previous==engine and (fingerprint is None or fingerprint==node.get('tls_fingerprint','')):
            return 'Для «'+name+'» уже выбран '+NAMES[engine]
        original=canonical(node);node['connection']=original
        if fingerprint:
            node['tls_fingerprint']=fingerprint
        elif fingerprint is not None:
            node.pop('tls_fingerprint',None)
        effective=effective_profile(node)
        if previous=='sing-box' and 'sing-box' not in node.setdefault('client_proxies',{}):node['client_proxies']['sing-box']=copy.deepcopy(node['proxy'])
        old_file=None;path=None
        if engine=='mihomo':
            profile=convert(effective,engine)
            validate(engine,{'proxies':[profile],'rules':['MATCH,DIRECT']});node['proxy']=profile
        else:
            path,cfg,port=build_external(node,engine);validate(engine,cfg)
            old_file=path.read_bytes() if path.exists() else None
            write(path,json.dumps(cfg).encode(),0o600)
            try:
                if engine=='sing-box' and reload_sb():pass
                else:ensure_runtime(engine,force=True)
            except Exception:
                if old_file is None:path.unlink(missing_ok=True)
                else:write(path,old_file,0o600)
                if engine=='sing-box':
                    try:reload_sb()
                    except Exception:pass
                raise
            node.setdefault('client_ports',{})[engine]=port
            node['proxy']={'name':name,'type':'socks5','server':'127.0.0.1','port':port,'udp':original.get('udp',True)}
            node.setdefault('client_proxies',{})[engine]=copy.deepcopy(node['proxy'])
        node['client']=engine
        if engine=='sing-box' and IDLE.exists():
            if not reload_sb():ensure_runtime(engine,force=True)
        stage='применение конфигурации Mihomo'
        try:
            manager.save(d);manager.sync()
            if previous != engine and previous in ('sing-box','xray'):
                remove_unused([name], only=previous)
        except Exception as error:
            reason=type(error).__name__+': '+str(error)
            def redact(obj):
                nonlocal reason
                if isinstance(obj,dict):
                    for key,value in obj.items():
                        if key in ('uuid','password','obfs-password','auth','username','public-key','private-key','pre-shared-key','short-id','server','servername','sni') and isinstance(value,str) and value:
                            reason=reason.replace(value,'[скрыто]')
                        else:redact(value)
                elif isinstance(obj,list):
                    for item in obj:redact(item)
            redact(original)
            manager.save(old)
            if path:
                if old_file is None:path.unlink(missing_ok=True)
                else:write(path,old_file,0o600)
            try:
                if path and (engine!='sing-box' or not reload_sb()):
                    ensure_runtime(engine)
            finally:
                manager.sync()
            raise ValueError('Не удалось применить смену клиента. Предыдущий клиент и настройки восстановлены. Этап: '+stage+'. Причина: '+reason[:900]) from error
        for unused in ('sing-box','xray'):
            if not users(unused):pause_unused(unused)
        note=' Для REALITY/ML-KEM Xray использует TLS-профиль '+xray_reality_fingerprint(effective)+'; исходный профиль сохранён.' if engine=='xray' and xray_reality_fingerprint(effective)!=effective.get('client-fingerprint','chrome') else ''
        return 'Для «'+name+'» выбран '+NAMES[engine]+'. Конфигурация применена. Доступность можно проверить кнопкой «Проверить»'+note

PROCESSES={}
def ensure_runtime(engine,force=False,restart=False):
    if not force and not users(engine):
        pause_unused(engine)
        return
    if engine=='sing-box':IDLE.unlink(missing_ok=True)
    path=SB if engine=='sing-box' else XR
    if not path.exists():
        previous=PROCESSES.pop(engine,None)
        if previous and previous[0].poll() is None:
            previous[0].terminate()
            try:previous[0].wait(timeout=5)
            except subprocess.TimeoutExpired:previous[0].kill();previous[0].wait()
        return
    if engine=='sing-box':
        import sing_box_update
        try:sing_box_update.supervisor();return
        except (OSError,ValueError):pass
    digest=hashlib.sha256(path.read_bytes()).hexdigest()
    previous=PROCESSES.get(engine)
    if previous and previous[0].poll() is None and previous[1]==digest and not restart:return
    if previous and previous[0].poll() is None:
        previous[0].terminate()
        try:previous[0].wait(timeout=5)
        except subprocess.TimeoutExpired:previous[0].kill();previous[0].wait()
    executable=binary(engine)
    if not executable:raise ValueError('VPN-клиент не установлен')
    command=([os.sys.executable,'-u','/etc/mihomo/rules/sing_box_supervisor.py',executable,str(path)] if engine=='sing-box' else [executable,'run','-config',str(path)])
    proc=subprocess.Popen(command,env={**os.environ,'GOMEMLIMIT':'60MiB','GOGC':'50'})
    PROCESSES[engine]=(proc,digest);time.sleep(.5)
    if proc.poll() is not None:raise ValueError('VPN-клиент не запустился')

def start():
    def loop():
        while True:
            with LOCK:
                for engine in ('sing-box','xray'):
                    try:ensure_runtime(engine)
                    except Exception:pass
            time.sleep(5)
    threading.Thread(target=loop,name='vpn-clients',daemon=True).start()

def without_bridges(engine,cfg,names):
    tags={'panel-'+hashlib.sha256(name.encode()).hexdigest()[:16] for name in names}
    cfg=copy.deepcopy(cfg)
    for key in ('inbounds','outbounds'):
        cfg[key]=[x for x in cfg.get(key,[]) if x.get('tag') not in tags]
    route=cfg.setdefault('route' if engine=='sing-box' else 'routing',{})
    key='inbound' if engine=='sing-box' else 'inboundTag'
    route['rules']=[x for x in route.get('rules',[]) if not any(x.get(key) in (tag,[tag]) for tag in tags)]
    if engine == 'sing-box' and 'endpoints' in cfg:
        cfg['endpoints'] = [x for x in cfg['endpoints'] if x.get('tag') not in tags]
        dns = cfg.get('dns', {})
        if 'rules' in dns:
            dns['rules'] = [r for r in dns['rules'] if not any(r.get('inbound') == [tag] for tag in tags)]
        if 'servers' in dns:
            servers = dns['servers']
            servers[:] = [s for s in servers if not (s.get('detour') in tags and
                          s.get('tag', '').startswith(s['detour'] + '-dns-'))]
            if servers == [{'type': 'local', 'tag': 'panel-wg-local'}]:
                if route.get('default_domain_resolver') == 'panel-wg-local':
                    del route['default_domain_resolver']
                del dns['servers']
            if not dns.get('rules'):
                dns.pop('rules',None)
            if not dns:
                del cfg['dns']
    return cfg


def empty_bridge_config(cfg):
    """Only retire a file that has no other listeners, routes or custom settings."""
    for key, value in cfg.items():
        if key == 'log':
            continue
        if key in ('route','routing') and value == {'rules': []}:
            continue
        if key in ('inbounds','outbounds','endpoints') and value == []:
            continue
        return False
    return True


def remove_unused(names, only=None):
    """Drop generated bridges only; never remove administrator-owned legacy routes."""
    with LOCK:
        for engine,path in (('sing-box',SB),('xray',XR)):
            if only and engine != only:continue
            if not path.exists():continue
            before=json.loads(path.read_text())
            if not before.get('inbounds'):continue
            cfg=without_bridges(engine,before,names)
            if before==cfg:continue
            if not cfg.get('inbounds'):
                # The image watches the supervisor. Put it in idle mode before
                # retiring its last generated file, so no peer keys stay behind.
                if empty_bridge_config(cfg):
                    pause_unused(engine)
                    path.unlink()
                continue
            original=path.read_bytes()
            try:
                validate(engine,cfg);write(path,json.dumps(cfg).encode(),0o600)
                if engine=='sing-box':reload_sb()
                else:ensure_runtime(engine)
            except Exception:
                write(path,original,0o600)
                if engine=='sing-box':reload_sb()
                else:ensure_runtime(engine)
                raise

def form(node):
    engine=current(node);e=lambda x:html.escape(str(x),quote=True)
    options=''.join('<option value="'+key+'"'+(' selected' if key==engine else '')+(' disabled' if not binary(key) else '')+'>'+label+(_ui(' · не установлен') if not binary(key) else '')+'</option>' for key,label in NAMES.items())
    profile=canonical(node)
    tls=''
    if profile.get('tls') and 'xray_outbound' not in profile:
        selected=node.get('tls_fingerprint','')
        fingerprints=''.join(f'<option value="{fp}" {"selected" if fp==selected else ""}>{fp}</option>' for fp in TLS_PROFILES)
        tls=_ui('<details><summary>TLS-профиль</summary><select name="fingerprint" aria-label="TLS-профиль"><option value="source">Из источника</option>')+fingerprints+'</select></details>'
    return '<form method="post" class="vpn-client-form"><input type="hidden" name="action" value="vpn_client"><input type="hidden" name="name" value="'+e(node['proxy']['name'])+_ui('"><select name="client" aria-label="Клиент ')+e(node['proxy']['name'])+'">'+options+'</select>'+tls+_ui('<button type="submit">Применить</button></form>')
