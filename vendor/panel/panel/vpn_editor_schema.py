"""Editable paths in UvpnC's canonical connection profiles."""

from vpn_clients import TLS_PROFILES


MIHOMO = ['mihomo']
XRAY = ['xray']
SING_BOX = ['sing-box']


def field(path, label, kind='text', **metadata):
    return {'path': path.split('.'), 'label': label, 'kind': kind, **metadata}


def matches(path, *values):
    return [path.split('.'), list(values)]


def group(label, *fields, when=()):
    return {'label': label, 'fields': [
        {**item, 'when': [*when, *item.get('when', ())]} if when else item
        for item in fields
    ]}


def choices(*values):
    return [[value, value] for value in values]


def endpoint(*options, udp=True):
    fields = [field('server', 'Адрес'), field('port', 'Порт', 'number')]
    if udp:
        fields.append(field('udp', 'UDP', 'boolean'))
    return group('Подключение', *fields, *options)


def tls(sni, *, optional=False, reality=False, client_profile=False):
    when = [matches('tls', True)] if optional else []
    fields = [
        field(sni, 'SNI', when=when),
        field('alpn', 'ALPN', 'list', when=when, placeholder='h2\nhttp/1.1'),
        field('skip-cert-verify', 'Пропускать проверку сертификата', 'boolean', when=when),
        field('fingerprint', 'Отпечаток сертификата (SHA-256)', when=when, engines=MIHOMO),
    ]
    if optional:
        tls_only = [['alpn']]
        if reality:
            tls_only.append(['reality-opts'])
        fields.insert(0, field('tls', 'Использовать TLS', 'boolean', default=False,
                               clear=[[[None, False], tls_only]]))
    if client_profile:
        fields.append(field('client-fingerprint', 'Отпечаток TLS-клиента', 'select', when=when,
                            options=[['', 'По умолчанию'], *choices(*TLS_PROFILES)]))
    groups = [group('TLS', *fields)]
    if reality:
        groups.append(group('REALITY',
            field('reality-opts.public-key', 'Открытый ключ'),
            field('reality-opts.short-id', 'Short ID'),
            field('reality-opts.spider-x', 'SpiderX', engines=XRAY),
            field('reality-opts.support-x25519mlkem768', 'Гибридный обмен X25519/ML-KEM', 'boolean',
                  engines=[*MIHOMO, *XRAY]),
            when=when))
    return groups


def transports(options):
    ws = matches('network', 'ws', 'httpupgrade')
    return [
        group('Транспорт', field('network', 'Транспорт', 'select', options=options, default='tcp')),
        group('WebSocket / HTTPUpgrade',
            field('ws-opts.path', 'Путь', placeholder='/'),
            field('ws-opts.headers.Host', 'HTTP Host'),
            field('ws-opts.v2ray-http-upgrade', 'HTTPUpgrade', 'boolean', when=[matches('network', 'ws')]),
            field('ws-opts.v2ray-http-upgrade-fast-open', 'HTTPUpgrade Fast Open', 'boolean',
                  when=[matches('ws-opts.v2ray-http-upgrade', True)], engines=MIHOMO),
            field('ws-opts.max-early-data', 'Ранние данные WebSocket, байт', 'number',
                  when=[matches('network', 'ws'), matches('ws-opts.v2ray-http-upgrade', None, False)],
                  engines=[*MIHOMO, *SING_BOX]),
            field('ws-opts.early-data-header-name', 'Заголовок ранних данных',
                  when=[matches('network', 'ws'), matches('ws-opts.v2ray-http-upgrade', None, False)],
                  engines=[*MIHOMO, *SING_BOX]),
            when=[ws]),
        group('gRPC',
            field('grpc-opts.grpc-service-name', 'Имя сервиса gRPC'),
            field('grpc-opts.grpc-user-agent', 'User-Agent', engines=MIHOMO),
            when=[matches('network', 'grpc')]),
    ]


def http_transports():
    return [
        group('HTTP',
            field('http-opts.path', 'Пути HTTP', 'list'),
            field('http-opts.headers.Host', 'HTTP Host', 'list'),
            when=[matches('network', 'http')]),
        group('HTTP/2',
            field('h2-opts.path', 'Путь HTTP/2'),
            field('h2-opts.host', 'HTTP Host', 'list'),
            when=[matches('network', 'h2')]),
    ]


def xray_transport():
    return group('Транспорт Xray',
        field('xray-raw', 'TCP-заголовок (JSON)', 'json', engines=XRAY,
              when=[matches('network', None, 'tcp', 'raw')]),
        field('xray-finalmask', 'FinalMask (JSON)', 'json', engines=XRAY))


def packet_encoding():
    return field('packet-encoding', 'Кодирование UDP-пакетов', 'select',
                 options=[['', 'По умолчанию'], *choices('packetaddr', 'xudp')], engines=MIHOMO)


TCP = ['tcp', 'raw / TCP']
STREAMS = [TCP, ['ws', 'WebSocket'], ['grpc', 'gRPC']]
HTTP = [['http', 'HTTP', [*MIHOMO, *SING_BOX]], ['h2', 'HTTP/2', MIHOMO]]
EXTERNAL_STREAMS = [['httpupgrade', 'HTTPUpgrade', [*SING_BOX, *XRAY]],
                    ['quic', 'QUIC', SING_BOX]]


def vless():
    return [
        endpoint(field('uuid', 'UUID'),
                 field('flow', 'Управление потоком (Flow)', 'select',
                       options=[['', 'Нет'], ['xtls-rprx-vision', 'xtls-rprx-vision'],
                                ['xtls-rprx-vision-udp443', 'xtls-rprx-vision-udp443', XRAY]]),
                 field('encryption', 'Шифрование VLESS', default='none', engines=MIHOMO),
                 packet_encoding()),
        *transports([*STREAMS, *HTTP, ['xhttp', 'XHTTP', [*MIHOMO, *XRAY]],
                     ['mkcp', 'mKCP', XRAY], *EXTERNAL_STREAMS]),
        *http_transports(),
        group('XHTTP',
              field('xhttp-opts.path', 'Путь XHTTP', placeholder='/'),
              field('xhttp-opts.host', 'HTTP Host'),
              field('xhttp-opts.mode', 'Режим XHTTP', 'select', default='auto',
                    options=choices('auto', 'packet-up', 'stream-up', 'stream-one')),
              field('xhttp-opts.x-padding-bytes', 'Диапазон заполнения XHTTP', engines=MIHOMO),
              when=[matches('network', 'xhttp')]),
        xray_transport(),
        *tls('servername', optional=True, reality=True, client_profile=True),
    ]


def vmess():
    return [
        endpoint(field('uuid', 'UUID'),
                 field('alterId', 'Alter ID', 'number', default=0),
                 field('cipher', 'Шифр', 'select', default='auto',
                       options=choices('auto', 'aes-128-gcm', 'chacha20-poly1305', 'none', 'zero')),
                 packet_encoding()),
        *transports([*STREAMS, *HTTP, ['mkcp', 'mKCP', [*MIHOMO, *XRAY]],
                     ['mekya', 'Mekya', MIHOMO], *EXTERNAL_STREAMS]),
        *http_transports(),
        group('mKCP',
              field('mkcp-opts.mtu', 'MTU', 'number', engines=MIHOMO),
              field('mkcp-opts.tti', 'Интервал передачи, мс', 'number', engines=MIHOMO),
              field('mkcp-opts.seed', 'Seed', 'secret', engines=MIHOMO),
              field('mkcp-opts.header', 'Тип заголовка mKCP', engines=MIHOMO),
              when=[matches('network', 'mkcp')]),
        group('Mekya', field('mekya-opts.url', 'URL Mekya', engines=MIHOMO),
              when=[matches('network', 'mekya')]),
        xray_transport(),
        *tls('servername', optional=True, reality=True, client_profile=True),
    ]


def trojan():
    return [
        endpoint(field('password', 'Пароль', 'secret')),
        *transports([*STREAMS, ['httpupgrade', 'HTTPUpgrade', [*SING_BOX, *XRAY]]]),
        *tls('sni', reality=True, client_profile=True),
        group('Trojan-Go',
              field('ss-opts.enabled', 'Шифрование Shadowsocks', 'boolean', engines=MIHOMO),
              field('ss-opts.method', 'Шифр', when=[matches('ss-opts.enabled', True)], engines=MIHOMO),
              field('ss-opts.password', 'Пароль Shadowsocks', 'secret',
                    when=[matches('ss-opts.enabled', True)], engines=MIHOMO)),
    ]


def shadowsocks():
    aead = ('aes-128-gcm', 'aes-192-gcm', 'aes-256-gcm', 'chacha20-ietf-poly1305',
            'xchacha20-ietf-poly1305')
    ss2022 = ('2022-blake3-aes-128-gcm', '2022-blake3-aes-256-gcm', '2022-blake3-chacha20-poly1305')
    return [
        endpoint(field('cipher', 'Шифр', 'select', options=choices(*aead, *ss2022)),
                 field('password', 'Пароль или ключи 2022', 'secret')),
        group('Плагин и UDP',
              field('plugin', 'Плагин SIP003', engines=MIHOMO),
              field('plugin-opts', 'Параметры плагина (JSON)', 'json', engines=MIHOMO),
              field('udp-over-tcp', 'UDP через TCP', 'boolean', engines=MIHOMO),
              field('udp-over-tcp-version', 'Версия UDP через TCP', 'number', engines=MIHOMO,
                    when=[matches('udp-over-tcp', True)])),
    ]


def hysteria2():
    return [
        endpoint(field('password', 'Пароль', 'secret'), udp=False),
        group('Транспорт Hysteria 2',
              field('up', 'Скорость отправки', placeholder='20 Mbps', engines=MIHOMO),
              field('down', 'Скорость приёма', placeholder='100 Mbps', engines=MIHOMO),
              field('ports', 'Порты и диапазоны', placeholder='443,10000-20000', engines=MIHOMO),
              field('hop-interval', 'Интервал смены портов, с', engines=MIHOMO),
              field('obfs', 'Обфускация', 'select',
                    options=[['', 'Нет'], ['salamander', 'Salamander']],
                    clear=[[[None, ''], [['obfs'], ['obfs-password']]]]),
              field('obfs-password', 'Пароль обфускации', 'secret', when=[matches('obfs', 'salamander')])),
        *tls('sni'),
    ]


def tuic():
    v5 = [matches('token', None, '')]
    return [
        endpoint(field('token', 'Токен TUIC v4', 'secret', engines=MIHOMO),
                 field('uuid', 'UUID TUIC v5', when=v5),
                 field('password', 'Пароль TUIC v5', 'secret', when=v5), udp=False),
        group('Транспорт TUIC',
              field('udp-relay-mode', 'Режим UDP relay', 'select', default='native',
                    options=choices('native', 'quic')),
              field('congestion-controller', 'Алгоритм контроля перегрузки', 'select',
                    options=[['', 'По умолчанию'], *choices('bbr', 'cubic', 'new_reno')]),
              field('heartbeat-interval', 'Интервал heartbeat, мс', 'number'),
              field('request-timeout', 'Таймаут запроса, мс', 'number', engines=MIHOMO),
              field('reduce-rtt', 'Режим 0-RTT', 'boolean')),
        *tls('sni'),
    ]


def wireguard():
    awg = 'amnezia-wg-option'
    versions = [matches(awg + '.version', 1, 2, 3)]
    version3 = [matches(awg + '.version', 3)]
    return [
        endpoint(field('public-key', 'Открытый ключ пира'),
                 field('pre-shared-key', 'Предварительный ключ (PSK)', 'secret'),
                 field('allowed-ips', 'Подсети пира (AllowedIPs)', 'list'),
                 field('reserved', 'Зарезервированные байты (JSON)', 'json')),
        group('Интерфейс WireGuard',
              field('ip', 'Адрес IPv4 интерфейса'),
              field('ipv6', 'Адрес IPv6 интерфейса'),
              field('private-key', 'Приватный ключ интерфейса', 'secret'),
              field('mtu', 'MTU', 'number'),
              field('persistent-keepalive', 'Интервал keepalive, с', 'number'),
              field('remote-dns-resolve', 'Разрешать DNS через туннель', 'boolean'),
              field('dns', 'DNS-серверы', 'list')),
        group('Несколько пиров', field('peers', 'Пиры WireGuard (JSON)', 'json')),
        group('AmneziaWG',
              field(awg + '.version', 'Режим WireGuard', 'select', default=None,
                    options=[[None, 'WireGuard'], [1, 'AmneziaWG 1 / 1.5'],
                             [2, 'AmneziaWG 2'], [3, 'AmneziaWG 3 / 3.1']],
                    clear=[[[None], [[awg]]]]),
              *(field(awg + '.' + key.lower(), key, 'number', when=versions)
                for key in ('Jc', 'Jmin', 'Jmax', 'S1', 'S2', 'S3', 'S4')),
              *(field(awg + '.' + key, key.upper(), when=versions)
                for key in ('h1', 'h2', 'h3', 'h4', 'i1', 'i2', 'i3', 'i4', 'i5')),
              field(awg + '.header-protection-key', 'Ключ защиты заголовка', 'secret', when=version3),
              field(awg + '.content-padding-addition', 'Диапазон дополнительного заполнения', when=version3),
              field(awg + '.random-trailers', 'Случайные дополнения пакетов', 'boolean', when=version3),
              field(awg + '.disable-cookies', 'Отключить cookie WireGuard', 'boolean', when=version3)),
    ]


def schemas():
    return {'vless': vless(), 'vmess': vmess(), 'trojan': trojan(), 'ss': shadowsocks(),
            'hysteria2': hysteria2(), 'tuic': tuic(), 'wireguard': wireguard()}
