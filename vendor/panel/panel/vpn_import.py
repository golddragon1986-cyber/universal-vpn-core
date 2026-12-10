from ui_i18n import text as _ui
"""Connection import independent of the old VLESS-only form."""
import base64
import configparser
import ipaddress
import json
import re
import shlex
import urllib.parse

TYPES=('vless','vmess','ss','ssr','trojan','socks5','http','hysteria','hysteria2','tuic','wireguard','openvpn','ssh','snell','anytls','mieru','shadowquic','gost-relay','sudoku','masque','trusttunnel','tailscale','zerotier','easytier')


def decode(value):
    value = ''.join(value.split())
    return base64.b64decode(value + '=' * (-len(value) % 4), altchars=b'-_', validate=True).decode()


def unique(node, used):
    node=dict(node)
    name=re.sub(r'[^A-Za-z0-9_.-]+','-',str(node.get('name') or node.get('server') or node.get('type','VPN'))).strip('-.')[:55] or 'VPN'
    base=name;n=2
    while name in used:name=base+'-'+str(n);n+=1
    node['name']=name;used.add(name)
    if node.get('type') not in TYPES:
        raise ValueError('Неизвестный тип соединения: '+str(node.get('type')))
    return node


def wireguard(text, name):
    config=configparser.ConfigParser(interpolation=None,strict=True)
    config.read_string(text)
    if set(config.sections())!={'Interface','Peer'}:
        raise ValueError('Для одного соединения нужны ровно [Interface] и [Peer]')
    interface=config['Interface'];peer=config['Peer']
    if any(k.lower() in ('preup','postup','predown','postdown') for k in interface):
        raise ValueError('Shell-хуки в конфигурации не поддерживаются')
    endpoint=urllib.parse.urlsplit('//'+peer.get('Endpoint',''))
    if not endpoint.hostname or not endpoint.port:raise ValueError('Нужен Endpoint хост:порт')
    addresses=[ipaddress.ip_interface(x.strip()) for x in interface.get('Address','').split(',') if x.strip()]
    node={'name':name,'type':'wireguard','server':endpoint.hostname,'port':endpoint.port,
          'private-key':interface['PrivateKey'],'public-key':peer['PublicKey'],'udp':True}
    for address in addresses:node['ip' if address.version==4 else 'ipv6']=str(address.ip)
    if peer.get('PresharedKey'):node['pre-shared-key']=peer['PresharedKey']
    if peer.get('AllowedIPs'):node['allowed-ips']=[x.strip() for x in peer['AllowedIPs'].split(',')]
    if peer.get('PersistentKeepalive'):node['persistent-keepalive']=int(peer['PersistentKeepalive'])
    if interface.get('MTU'):node['mtu']=int(interface['MTU'])
    if interface.get('DNS'):
        node['dns']=[x.strip() for x in interface['DNS'].split(',')]
        node['remote-dns-resolve']=True
    fields={'jc':'jc','jmin':'jmin','jmax':'jmax','s1':'s1','s2':'s2','s3':'s3','s4':'s4',
            'h1':'h1','h2':'h2','h3':'h3','h4':'h4','i1':'i1','i2':'i2','i3':'i3','i4':'i4','i5':'i5',
            'headerprotectionkey':'header-protection-key','contentpaddingaddition':'content-padding-addition',
            'randomtrailers':'random-trailers','disablecookies':'disable-cookies','rekeyaftertime':'rekey-after-time',
            'rekeytimeout':'rekey-timeout','rejectaftertime':'reject-after-time','keepalivetimeout':'keepalive-timeout',
            'maxhandshakeattempts':'max-handshake-attempts'}
    awg={}
    unknown=set(interface)-set(fields)-{'privatekey','address','dns','mtu','listenport','version'}
    if unknown:raise ValueError('Неизвестные поля Interface: '+', '.join(sorted(unknown)))
    unknown=set(peer)-{'publickey','presharedkey','endpoint','allowedips','persistentkeepalive'}
    if unknown:raise ValueError('Неизвестные поля Peer: '+', '.join(sorted(unknown)))
    for key,value in interface.items():
        if key in fields:
            if key in ('jc','jmin','jmax','s1','s2','s3','s4'):value=int(value)
            elif key in ('randomtrailers','disablecookies'):value=interface.getboolean(key)
            awg[fields[key]]=value
    if awg:
        awg['version']=interface.getint('Version',fallback=3 if any(k in awg for k in ('header-protection-key','content-padding-addition','random-trailers','disable-cookies')) else 2)
        node['amnezia-wg-option']=awg
    return node


def options_of(uri):
    return {key: ','.join(values) if key == 'alpn' else values[0]
            for key, values in urllib.parse.parse_qs(uri.query, max_num_fields=100).items()}


def require_options(options, supported):
    if options.keys() - supported:
        raise ValueError('Дополнительные параметры URI задайте через JSON')


def comma_list(value):
    items = value if isinstance(value, list) else value.split(',')
    if not all(isinstance(item, str) for item in items):
        raise ValueError('Ожидается список строк')
    return [item.strip() for item in items if item.strip()]


def node_from_uri(uri, typ, default_port=None):
    port = uri.port if uri.port is not None else default_port
    if not uri.hostname or not port:
        raise ValueError('В URI нужны сервер и допустимый порт')
    return {'name': urllib.parse.unquote(uri.fragment) or typ, 'type': typ,
            'server': uri.hostname, 'port': port, 'udp': True}


TLS_OPTIONS = {'sni', 'insecure', 'allowInsecure', 'alpn', 'fp'}
TRANSPORT_OPTIONS = {'type', 'path', 'host', 'headerType', 'serviceName', 'authority', 'mode',
                     'extra', 'x_padding_bytes', 'ed', 'eh', 'seed', 'mtu', 'tti'}


def uri_boolean(value):
    flag = str(value).lower()
    if flag not in ('0', 'false', '1', 'true'):
        raise ValueError('Неверное значение переключателя URI')
    return flag in ('1', 'true')


def apply_tls_options(node, options, *, sni_key='servername'):
    if options.get('sni'):
        node[sni_key] = options['sni']
    if options.get('alpn'):
        node['alpn'] = comma_list(options['alpn'])
    if options.get('fp'):
        node['client-fingerprint'] = options['fp']
    for key in ('insecure', 'allowInsecure', 'allow_insecure'):
        if key in options:
            node['skip-cert-verify'] = uri_boolean(options[key])


def xhttp_options(path, host, options):
    extra = json.loads(options['extra']) if options.get('extra') else {}
    if not isinstance(extra, dict):
        raise ValueError('Неверные расширенные параметры XHTTP')
    mode = options.get('mode', extra.get('mode', 'auto'))
    if mode not in ('auto', 'packet-up', 'stream-up', 'stream-one'):
        raise ValueError('Режим XHTTP не поддерживается')
    if 'mode' in extra and extra['mode'] != mode:
        raise ValueError('Режимы XHTTP в URI и extra различаются')
    xhttp = {'path': path or '/', 'mode': mode}
    if host:
        xhttp['host'] = host
    if options.get('x_padding_bytes'):
        xhttp['x-padding-bytes'] = options['x_padding_bytes']
    strings = {'xPaddingBytes': 'x-padding-bytes', 'xPaddingKey': 'x-padding-key',
               'xPaddingHeader': 'x-padding-header', 'xPaddingPlacement': 'x-padding-placement',
               'xPaddingMethod': 'x-padding-method', 'uplinkHTTPMethod': 'uplink-http-method',
               'sessionPlacement': 'session-placement', 'sessionKey': 'session-key',
               'sessionTable': 'session-table', 'sessionLength': 'session-length',
               'sessionIDPlacement': 'session-placement', 'sessionIDKey': 'session-key',
               'sessionIDTable': 'session-table', 'sessionIDLength': 'session-length',
               'seqPlacement': 'seq-placement', 'seqKey': 'seq-key',
               'uplinkDataPlacement': 'uplink-data-placement', 'uplinkDataKey': 'uplink-data-key',
               'uplinkChunkSize': 'uplink-chunk-size', 'scMaxEachPostBytes': 'sc-max-each-post-bytes',
               'scMinPostsIntervalMs': 'sc-min-posts-interval-ms'}
    flags = {'noGRPCHeader': 'no-grpc-header', 'xPaddingObfsMode': 'x-padding-obfs-mode'}
    if extra.keys() - (strings.keys() | flags.keys() | {'headers', 'mode'}):
        raise ValueError('Расширенные параметры XHTTP задайте через JSON')
    for src, dst in strings.items():
        if src in extra:
            if type(extra[src]) not in (str, int):
                raise ValueError('Неверный параметр XHTTP')
            xhttp[dst] = str(extra[src])
    for src, dst in flags.items():
        if src in extra:
            if not isinstance(extra[src], bool):
                raise ValueError('Неверный переключатель XHTTP')
            xhttp[dst] = extra[src]
    if 'headers' in extra:
        if not isinstance(extra['headers'], dict) or not all(isinstance(v, str) for v in extra['headers'].values()):
            raise ValueError('Неверные заголовки XHTTP')
        xhttp['headers'] = extra['headers']
    return xhttp


def apply_transport(node, options):
    net = options.get('type', 'tcp').lower()
    net = {'raw': 'tcp', 'websocket': 'ws', 'http-upgrade': 'httpupgrade', 'splithttp': 'xhttp'}.get(net, net)
    header = options.get('headerType', 'none')
    if net == 'tcp' and header == 'http' and node['type'] in ('vless', 'vmess'):
        net = 'http'
    elif header not in ('none', ''):
        raise ValueError('Маскировка транспорта не поддерживается')
    path, host = options.get('path'), options.get('host')
    supported = {'vless': ('tcp', 'ws', 'grpc', 'http', 'h2', 'httpupgrade', 'xhttp'),
                 'vmess': ('tcp', 'ws', 'grpc', 'http', 'h2', 'httpupgrade'),
                 'trojan': ('tcp', 'ws', 'grpc', 'httpupgrade')}
    if net not in supported[node['type']]:
        raise ValueError('Транспорт URI не поддерживается')
    fields = {'tcp': set(), 'ws': {'path', 'host', 'ed', 'eh'},
              'httpupgrade': {'path', 'host'}, 'http': {'path', 'host'}, 'h2': {'path', 'host'},
              'grpc': {'serviceName', 'authority', 'mode'}, 'xhttp': {'path', 'host', 'mode', 'x_padding_bytes', 'extra'}}
    if (options.keys() & TRANSPORT_OPTIONS) - (fields[net] | {'type', 'headerType'}):
        raise ValueError('Параметр URI не поддерживается для этого транспорта')
    if net == 'tcp':
        return
    node['network'] = 'ws' if net == 'httpupgrade' else net
    if net in ('ws', 'httpupgrade'):
        ws = {'path': path or '/'}
        if host:
            ws['headers'] = {'Host': host}
        if net == 'httpupgrade':
            ws['v2ray-http-upgrade'] = True
        if options.get('ed'):
            early_data = int(options['ed'])
            if early_data < 0:
                raise ValueError('Размер ранних данных WebSocket должен быть неотрицательным')
            ws['max-early-data'] = early_data
        if options.get('eh'):
            ws['early-data-header-name'] = options['eh']
        node['ws-opts'] = ws
    elif net == 'grpc':
        if options.get('authority') or options.get('mode', 'gun') not in ('gun', 'single'):
            raise ValueError('authority и режим multi для gRPC требуют другого клиента')
        node['grpc-opts'] = {'grpc-service-name': options.get('serviceName', '')}
    elif net == 'http':
        node['http-opts'] = {'path': comma_list(path or '/')}
        if host:
            node['http-opts']['headers'] = {'Host': comma_list(host)}
    elif net == 'h2':
        node['h2-opts'] = {'path': path or '/'}
        if host:
            node['h2-opts']['host'] = comma_list(host)
    elif net == 'xhttp':
        node['xhttp-opts'] = xhttp_options(path, host, options)


def vmess_uri(line):
    data = json.loads(decode(line[8:]))
    if not isinstance(data, dict):
        raise ValueError('Неверная запись VMess')
    node = {'type': 'vmess', 'name': data.get('ps', 'VMess'), 'server': data['add'],
            'port': int(data['port']), 'uuid': data['id'], 'alterId': int(data.get('aid', 0)),
            'cipher': data.get('scy', 'auto'), 'udp': True}
    options = {key: data[key] for key in ('host', 'path', 'sni', 'alpn', 'fp', 'insecure', 'allowInsecure')
               if data.get(key)}
    if data.get('tls') == 'tls':
        node['tls'] = True
        apply_tls_options(node, {'sni': data['add'], **options})
    net = data.get('net') or 'tcp'
    options['type'] = net
    if net == 'grpc':
        options['serviceName'] = options.pop('path', '')
        if data.get('host'):
            options['authority'] = options.pop('host')
        if data.get('type') not in (None, '', 'none'):
            options['mode'] = data['type']
    elif net in ('raw', 'tcp') and data.get('type') == 'http':
        options['headerType'] = 'http'
    elif net == 'ws':
        options.setdefault('host', data['add'])
    apply_transport(node, options)
    return node


SS2022_KEY_SIZE = {'2022-blake3-aes-128-gcm': 16, '2022-blake3-aes-256-gcm': 32,
                   '2022-blake3-chacha20-poly1305': 32}


def shadowsocks_uri(line, uri):
    options = options_of(uri)
    require_options(options, {'type', 'headerType'})
    if options.get('type', 'tcp') not in ('tcp', 'raw') or options.get('headerType', 'none') != 'none':
        raise ValueError('Транспорт Shadowsocks URI не поддерживается')
    raw = line[5:].split('#', 1)[0].split('?', 1)[0]
    if '@' not in raw:
        credentials, endpoint = decode(raw).rsplit('@', 1)
    else:
        credentials, endpoint = raw.rsplit('@', 1)
        credentials = urllib.parse.unquote(credentials)
        if ':' not in credentials:
            credentials = decode(credentials)
    cipher, password = credentials.split(':', 1)
    if not cipher or not password:
        raise ValueError('В URI Shadowsocks нужны шифр и пароль')
    if size := SS2022_KEY_SIZE.get(cipher):
        if any(len(base64.b64decode(key, validate=True)) != size for key in password.split(':')):
            raise ValueError('Неверный размер ключа Shadowsocks 2022')
    node = node_from_uri(urllib.parse.urlsplit('ss://' + endpoint + '#' + uri.fragment), 'ss')
    node.update(cipher=cipher, password=password)
    return node


def wireguard_uri(uri, options):
    require_options(options, {'publickey', 'presharedkey', 'address', 'allowedips', 'dns', 'mtu', 'keepalive'})
    node = node_from_uri(uri, 'wireguard')
    private = urllib.parse.unquote(uri.username or '')
    public = options.get('publickey', '')
    if not private or not public or not options.get('address'):
        raise ValueError('В URI WireGuard нужны оба ключа и адрес интерфейса')
    node.update({'private-key': private, 'public-key': public})
    for value in comma_list(options['address']):
        address = ipaddress.ip_interface(value)
        field = 'ip' if address.version == 4 else 'ipv6'
        if field in node:
            raise ValueError('Несколько адресов WireGuard одной версии задайте через JSON')
        node[field] = str(address.ip)
    if not (node.get('ip') or node.get('ipv6')):
        raise ValueError('В URI WireGuard нужен адрес интерфейса')
    if options.get('presharedkey'):
        node['pre-shared-key'] = options['presharedkey']
    if options.get('allowedips'):
        node['allowed-ips'] = [str(ipaddress.ip_network(x, strict=False)) for x in comma_list(options['allowedips'])]
    if options.get('dns'):
        node.update({'dns': comma_list(options['dns']), 'remote-dns-resolve': True})
    for src, dst in (('mtu', 'mtu'), ('keepalive', 'persistent-keepalive')):
        if options.get(src):
            node[dst] = int(options[src])
    return node


def parse_uri_record(line):
    if line.lower().startswith('vpn://'):
        payload, _, label = line[6:].partition('#')
        try:
            return wireguard(decode(payload).lstrip('\ufeff').strip(), urllib.parse.unquote(label) or 'AmneziaWG')
        except (ValueError, KeyError, configparser.Error):
            raise ValueError('Запись vpn:// должна содержать конфигурацию WireGuard/AmneziaWG в Base64') from None
    uri = urllib.parse.urlsplit(line)
    if uri.scheme == 'vless':
        from proxy_manager import parse_uri
        return parse_uri(line, set())
    if uri.scheme == 'vmess':
        return vmess_uri(line)
    if uri.scheme == 'ss':
        return shadowsocks_uri(line, uri)
    options = options_of(uri)
    if uri.scheme in ('wg', 'wireguard'):
        return wireguard_uri(uri, options)
    typ = {'socks': 'socks5', 'socks5': 'socks5', 'http': 'http', 'https': 'http', 'trojan': 'trojan',
           'hy2': 'hysteria2', 'hysteria2': 'hysteria2', 'tuic': 'tuic'}.get(uri.scheme)
    if not typ:
        raise ValueError('Формат URI не поддерживается')
    node = node_from_uri(uri, typ, 443 if typ == 'hysteria2' else None)
    if typ in ('trojan', 'hysteria2', 'tuic'):
        userinfo, at, _ = uri.netloc.rpartition('@')
        if not at or not userinfo:
            raise ValueError('В URI нужны параметры авторизации')
        if typ != 'tuic':
            node['password'] = urllib.parse.unquote(userinfo)
        else:
            if not uri.username or not uri.password:
                raise ValueError('В URI TUIC v5 нужны UUID и пароль')
            node.update(uuid=urllib.parse.unquote(uri.username), password=urllib.parse.unquote(uri.password))
        apply_tls_options(node, options, sni_key='sni')
    elif uri.username is not None:
        node.update(username=urllib.parse.unquote(uri.username), password=urllib.parse.unquote(uri.password or ''))

    if typ == 'trojan':
        require_options(options, TLS_OPTIONS | TRANSPORT_OPTIONS | {'security'})
        if options.get('security', 'tls').lower() != 'tls':
            raise ValueError('Этот режим безопасности Trojan требует отдельного профиля')
        apply_transport(node, options)
    elif typ == 'hysteria2':
        require_options(options, TLS_OPTIONS - {'fp'} | {'security', 'obfs', 'obfs-password'})
        if options.get('security', 'tls').lower() != 'tls':
            raise ValueError('Hysteria 2 использует TLS')
        if options.keys() & {'obfs', 'obfs-password'}:
            if options.get('obfs') != 'salamander' or not options.get('obfs-password'):
                raise ValueError('В URI Hysteria 2 нужен полный профиль Salamander')
            node.update(obfs='salamander', **{'obfs-password': options['obfs-password']})
    elif typ == 'tuic':
        require_options(options, TLS_OPTIONS - {'fp'} | {'congestion_control', 'udp_relay_mode', 'allow_insecure'})
        for src, dst in (('congestion_control', 'congestion-controller'), ('udp_relay_mode', 'udp-relay-mode')):
            if options.get(src):
                node[dst] = options[src]
    else:
        require_options(options, {'sni', 'insecure'})
        apply_tls_options(node, options)
        if uri.scheme == 'https':
            node['tls'] = True
    return node


def parse(text, kind='auto', name='VPN', *, max_nodes=100, skipped=None):
    text = text.lstrip('\ufeff').strip()
    if kind == 'openvpn':
        return [openvpn(text, name)]
    if kind in ('wireguard', 'awg') or text.startswith('[Interface]'):
        return [wireguard(text, name)]
    json_input = text.startswith(('{', '['))
    if json_input:
        records = json.loads(text)
        if isinstance(records, dict):
            records = records.get('proxies', [records])
        if not isinstance(records, list):
            raise ValueError('Ожидается JSON-объект соединения или список proxies')
    else:
        if '://' not in text:
            try:
                text = decode(text).lstrip('\ufeff')
            except ValueError:
                raise ValueError('Нужны URI, JSON или конфигурация WireGuard/AWG') from None
        records = [line.strip() for line in text.splitlines() if line.strip() and not line.lstrip().startswith('#')]
    if not 1 <= len(records) <= max_nodes:
        raise ValueError(f'Можно добавить от 1 до {max_nodes} соединений')
    nodes = []
    for index, record in enumerate(records, 1):
        try:
            if json_input:
                if not isinstance(record, dict):
                    raise ValueError('Ожидается JSON-объект соединения')
                if kind.startswith('json:') and record.get('type') != kind[5:]:
                    raise ValueError('Тип JSON должен соответствовать выбранному типу '+kind[5:])
                node = record
            else:
                node = parse_uri_record(record)
            nodes.append(node)
        except (ValueError, KeyError, TypeError, AttributeError, OverflowError, RecursionError, configparser.Error):
            if skipped is None:
                raise
            skipped.append(index)
    if not nodes:
        raise ValueError('В источнике нет поддерживаемых подключений')
    return nodes


def openvpn(text,name):
    node={'name':name,'type':'openvpn','proto':'udp','udp':True}
    blocks={}
    def block(match):
        key=match.group(1).lower()
        if key in blocks:raise ValueError('Повторный блок '+key)
        blocks[key]=match.group(2).strip()+'\n'
        return ''
    text=re.sub(r'<([\w-]+)>\s*\n(.*?)</\1>',block,text,flags=re.S)
    block_keys={'ca':'ca','cert':'cert','key':'key','tls-auth':'tls-auth','tls-crypt':'tls-crypt','tls-crypt-v2':'tls-crypt-v2'}
    for key,value in blocks.items():
        if key in block_keys:node[block_keys[key]]=value
        elif key=='auth-user-pass':
            values=value.splitlines()
            if len(values)!=2:raise ValueError('В auth-user-pass нужны две строки: логин и пароль')
            node.update(username=values[0],password=values[1])
        else:raise ValueError('Неизвестный inline-блок '+key)
    ignored={'client','nobind','persist-key','persist-tun','resolv-retry','verb','mute','auth-nocache'}
    scalar={'proto':'proto','dev':'dev','cipher':'cipher','auth':'auth','key-direction':'key-direction','data-ciphers-fallback':'data-cipher-fallback','comp-lzo':'comp-lzo'}
    for line in text.splitlines():
        if not line.strip() or line.lstrip().startswith(('#',';')):continue
        parts=shlex.split(line,comments=True)
        if not parts:continue
        option=parts[0].lstrip('-');args=parts[1:]
        if option in ignored:continue
        if option=='remote-cert-tls' and args==['server']:continue
        if option=='remote':
            if 'server' in node or len(args)<2:raise ValueError('Нужен ровно один remote сервер порт')
            node['server']=args[0];node['port']=int(args[1])
            if len(args)>2:node['proto']=args[2]
        elif option in scalar:
            if len(args)!=1:raise ValueError('Неверный параметр '+option)
            node[scalar[option]]=args[0]
        elif option=='data-ciphers' and len(args)==1:node['data-ciphers']=args[0].split(':')
        elif option in block_keys or option=='auth-user-pass':
            if option not in blocks or args not in ([],['[inline]']):
                raise ValueError('Вставьте '+option+' inline-блоком; файлы с роутера не читаются')
        else:raise ValueError('Параметр .ovpn не поддерживается: '+option+'. Используйте JSON с поддерживаемыми ядром полями.')
    if not node.get('server') or not node.get('ca'):raise ValueError('Нужны remote и inline-блок <ca>')
    return node


def form():
    import vpn_clients

    formats = "".join(f'<option value="json:{kind}">{kind} · JSON</option>' for kind in TYPES)
    clients = []
    for key, label in vpn_clients.NAMES.items():
        installed = bool(vpn_clients.binary(key))
        availability = "" if installed else _ui(" · не установлен")
        disabled = "" if installed else " disabled"
        clients.append(f'<option value="{key}"{disabled}>{label}{availability}</option>')

    body = _ui('''<details class="proxy-import-spoiler">
  <summary>Добавить соединение</summary>
  <form method="post" class="proxy-import-form vpn-import-form">
    <input type="hidden" name="action" value="vpn_import">
    <div class="vpn-import-fields">
      <input id="vpn-import-name" name="vpn_name" maxlength="55" placeholder="Название"
             aria-label="Название для .conf / .ovpn" title="Название для .conf / .ovpn">
      <label for="vpn-import-client">Клиент VPN
        <select name="client" id="vpn-import-client"><!--VPN_CLIENTS--></select>
      </label>
      <label for="vpn-format">Формат
        <select name="vpn_format" id="vpn-format">
          <option value="auto">Авто</option>
          <option value="wireguard">WireGuard .conf</option>
          <option value="awg">AmneziaWG .conf</option>
          <option value="openvpn">OpenVPN .ovpn</option>
          <option value="json">JSON Mihomo</option>
          <optgroup label="Шаблоны JSON"><!--VPN_FORMATS--></optgroup>
        </select>
      </label>
    </div>
    <div class="vpn-import-source-heading">
      <label for="vpn-source">Данные подключения</label>
      <span class="hint" id="vpn-import-hint">Вставьте URI, HTTPS-ссылку на список, JSON или конфигурацию WireGuard / AmneziaWG.</span>
    </div>
    <div class="proxy-import-box">
      <textarea name="source" id="vpn-source" rows="7" wrap="off" spellcheck="false"
                aria-describedby="vpn-import-hint" placeholder="vless://…" required></textarea>
      <div class="proxy-import-footer"><button type="submit">Добавить и применить</button></div>
    </div>
  </form>
</details>
<style>
body .unified-main .vpn-import-form{display:grid;gap:12px;margin:0}
.vpn-import-fields{
 display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.15fr) minmax(0,1.35fr);
 align-items:center;gap:8px 12px;
}
.vpn-import-fields label{
 display:grid;grid-template-columns:max-content minmax(0,1fr);align-items:center;gap:8px;min-width:0;
}
body .unified-main .vpn-import-fields :is(input,select){
 width:100%;min-width:0;height:40px;margin:0;
}
.vpn-import-source-heading{display:flex;align-items:baseline;gap:2px 12px;flex-wrap:wrap}
.vpn-import-source-heading label{font-weight:600}
body .unified-main .vpn-import-form .proxy-import-box textarea{
 height:132px;min-height:110px;max-height:60vh;resize:vertical;
}
.vpn-import-form .proxy-import-box:focus-within{border-color:var(--ui-primary)}
@media(max-width:600px){
 .vpn-import-fields{grid-template-columns:minmax(0,1fr)}
}
</style>
<script>
(()=>{
 const source=document.getElementById("vpn-source");
 const form=source.form;
 const format=form.elements.vpn_format;
 const hint=form.querySelector("#vpn-import-hint");
 const automaticHint=hint.textContent;
 const confHint="Вставьте содержимое .conf с секциями [Interface] и [Peer].";
 const modes={
  wireguard:[confHint,"[Interface]"],
  awg:[confHint,"[Interface]"],
  openvpn:["Вставьте содержимое .ovpn со встроенными сертификатами и ключами.","client"],
  json:["Вставьте JSON-объект соединения или список proxies.",'{ "type": "…", "server": "…" }'],
  template:["Заполните параметры сервера в JSON для выбранного протокола.",'{ "server": "…" }'],
 };
 let previousTemplate="";

 function updateFormat(){
  const type=format.value.startsWith("json:")?format.value.slice(5):"";
  const [message,placeholder]=modes[type?"template":format.value]||[automaticHint,"vless://…"];
  hint.textContent=message;
  source.placeholder=placeholder;
  if(type&&(!source.value.trim()||source.value===previousTemplate)){
   const node={name:"VPN",type,server:"vpn.example",port:443};
   if(["vmess","vless"].includes(type))node.uuid="ЗАПОЛНИТЕ-UUID";
   if(type==="vmess"){node.alterId=0;node.cipher="auto";}
   if(["ss","ssr","trojan","hysteria","hysteria2","tuic","anytls","ssh","socks5","http"].includes(type))node.password="ЗАПОЛНИТЕ";
   if(type==="ss")node.cipher="aes-128-gcm";
   if(type==="wireguard"){node.ip="10.0.0.2";node["private-key"]="ЗАПОЛНИТЕ";node["public-key"]="ЗАПОЛНИТЕ";}
   if(type==="openvpn"){node.proto="udp";node.ca="ВСТАВЬТЕ PEM CA";}
   previousTemplate=JSON.stringify(node,null,2);
   source.value=previousTemplate;
  }
 }

 format.addEventListener("change",updateFormat);
 updateFormat();
})();
</script>''')
    return body.replace("<!--VPN_CLIENTS-->", "".join(clients)).replace("<!--VPN_FORMATS-->", formats)
