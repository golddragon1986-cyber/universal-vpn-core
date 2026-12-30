"""Isolated RouterOS CHR compatibility test. Only Python's standard library is needed."""
import argparse
import base64
import http.client
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import tempfile
import time
from contextlib import ExitStack, contextmanager
from threading import Thread
from queue import Empty, Queue

LOOP = '127.0.0.1'
LAN, A, B, VPN = 'trunk', 'wan1', 'wan2', 'veth'
LINKS = (LAN, A, B, VPN)
CLIENT = {10: '10.77.10.2', 20: '10.77.20.2'}
PUBLIC = {A: '192.0.2.2', B: '198.51.100.2'}
GATE = {A: '192.0.2.1', B: '198.51.100.1'}
CORE = '172.31.41.2'
REMOTE = '203.0.113.80'
ENDPOINT = '203.0.113.90'
RULE = '203.0.113.92'
PCC = '203.0.113.93'
STATIC = '203.0.113.94'
TAG = 'uvpn-main: rust clients '
MAC = {k: '02:77:00:00:01:%02x' % i for i, k in enumerate(LINKS, 1)}
PEER = {k: '02:77:00:00:02:%02x' % i for i, k in enumerate(LINKS, 1)}


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


class Router:
    def __init__(self, port, password):
        self.port = port
        self.password = password
        self.http = http.client.HTTPConnection(LOOP, port, timeout=15)

    def call(self, menu, method='GET', value=None):
        auth = base64.b64encode(('admin:' + self.password).encode()).decode()
        self.http.request(method, '/rest/' + menu, json.dumps(value) if value else None,
                          {'Authorization': 'Basic ' + auth, 'Content-Type': 'application/json'})
        r = self.http.getresponse()
        data = r.read()
        if not 200 <= r.status < 300:
            raise RuntimeError(f'{menu} HTTP {r.status} {data[:220]!r}')
        return json.loads(data or b'null')

    def add(self, menu, **fields):
        return self.call(menu, 'PUT', {k.replace('_', '-'): v for k, v in fields.items()})

    def policy(self, exe, phase):
        # The Rust test checks loopback, the guest identity and the VETH subnet.
        env = dict(os.environ, UVPNC_CHR_TEST_PORT=str(self.port),
                   UVPNC_CHR_TEST_PASSWORD=self.password, UVPNC_CHR_PHASE=phase)
        proc = subprocess.run([exe, '--exact', '--ignored', 'router::capture::tests::chr_compat_policy',
                               '--nocapture'], env=env, timeout=150, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT)
        require(not proc.returncode and b'1 passed' in proc.stdout, proc.stdout.decode(errors='replace'))
        print('policy', phase, 'verified', flush=True)


def console(tty, password):
    def expect(regex, seconds=100):
        end = time.monotonic() + seconds
        buf = b''
        while time.monotonic() < end:
            tty.settimeout(max(.1, end - time.monotonic()))
            part = tty.recv(16384)
            require(part, 'serial port closed')
            buf = re.sub(rb'\x1b\[[0-9;?]*[a-zA-Z~]', b'', buf + part)[-25000:]
            if re.search(regex, buf, re.I):
                return buf
        raise TimeoutError('CHR console')

    def enter(line):
        tty.sendall(line.encode() + b'\r')

    prompt = rb'\[admin@[^\]]+\] [^\n]*>\s*$'
    expect(rb'Login:\s*$', 150)
    time.sleep(1)
    enter('admin+ct')
    expect(rb'Password:\s*$')
    enter(password)
    for _ in range(5):
        out = expect(prompt + rb'|Press Enter to continue|Login:\s*$|\[Y/n\]')
        if re.search(prompt, out):
            break
        require(b'Login:' not in out, 'use a previously initialized lab image and its password file')
        enter('n' if b'[Y/n]' in out else '')
    else:
        raise RuntimeError('CHR not ready')
    enter(':delay 5s; /ip address print')
    if b'10.0.2.15/24' not in expect(prompt):
        enter('/ip dhcp-client disable [find interface=ether1]; /ip address add address=10.0.2.15/24 interface=ether1')
        expect(prompt)
    enter('/ip service set www disabled=no address=10.0.2.2/32 port=80')
    expect(prompt)


@contextmanager
def guest(args):
    with ExitStack() as stack:
        def listener():
            s = stack.enter_context(socket.socket())
            s.bind((LOOP, 0))
            s.listen(1)
            s.settimeout(30)
            return s, s.getsockname()[1]

        password = args.password_file.read_text().strip()
        require(password and '\n' not in password, 'expected initialized CHR fixture')
        sock, port = listener()
        tty, serial = listener()
        run = stack.enter_context(tempfile.TemporaryDirectory())
        # Relative paths avoid the Windows QEMU command-line encoding issue.
        image = os.path.relpath(args.image).replace(',', ',,')
        cmd = [args.qemu, '-no-user-config', '-nodefaults', '-machine', 'q35', '-cpu', 'max',
               '-accel', 'tcg', '-m', '768', '-smp', '2', '-display', 'none', '-monitor', 'none',
               '-serial', f'tcp:{LOOP}:{serial}', '-drive',
               f'file={image},format=raw,if=none,snapshot=on,id=d0',
               '-device', 'virtio-blk-pci,drive=d0,addr=0x04',
               '-netdev', f'user,id=mgmt,restrict=on,ipv6=off,hostfwd=tcp:{LOOP}:{port}-10.0.2.15:80',
               '-device', 'virtio-net-pci,netdev=mgmt,addr=0x0d,romfile=']
        if args.bios:
            cmd.extend(['-L', os.path.relpath(args.bios)])
        listeners = {}
        for i, name in enumerate(LINKS, 14):
            listeners[name], link = listener()
            cmd.extend(['-netdev', f'socket,id={name},connect={LOOP}:{link}', '-device',
                        f'vmxnet3,netdev={name},addr=0x{i:x},mac={MAC[name]},romfile='])
        sock.close()
        proc = subprocess.Popen(cmd, env=dict(os.environ, TEMP=run, TMP=run, TMPDIR=run),
                                creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        try:
            time.sleep(.8)
            require(proc.poll() is None, f"QEMU exited early: {proc.returncode}")
            terminal = stack.enter_context(tty.accept()[0])
            sockets = {k: stack.enter_context(s.accept()[0]) for k, s in listeners.items()}
            console(terminal, password)
            api = Router(port, password)
            stack.callback(api.http.close)
            interfaces = {e['mac-address'].lower(): e['name'] for e in api.call('interface/ethernet')}
            require(set(MAC.values()) <= set(interfaces), 'wrong CHR topology')
            version = api.call('system/resource?.proplist=version')
            print('CHR', version, flush=True)
            api.call('system/identity/set', 'POST', {'name': 'uvpnc-matrix-lab'})
            yield api, sockets, {k: interfaces[m] for k, m in MAC.items()}
        finally:
            proc.kill()
            proc.wait(timeout=15)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('qemu', 'image', 'password-file', 'tests', 'bios'):
        parser.add_argument('--' + name, type=lambda s: Path(s).resolve(strict=True), required=name != 'bios')
    parser.add_argument('--repeat', action='store_true', help='also sample three extra install/remove cycles')
    parser.add_argument('--strict-transition', action='store_true',
                        help='fail if any initial packet takes an old path after REST verification')
    return parser.parse_args()


def configure(api, n):
    add = api.add
    lists = {i['name'] for i in api.call('interface/list')}
    for name in ('LAN', 'WAN'):
        if name not in lists:
            add('interface/list', name=name)
    for vid, ip in CLIENT.items():
        name = f'vlan{vid}'
        add('interface/vlan', name=name, vlan_id=str(vid), interface=n[LAN])
        add('interface/list/member', interface=name, list='LAN')
        add('ip/address', address=f'10.77.{vid}.1/24', interface=name)
        add('ip/arp', address=ip, interface=name, mac_address=PEER[LAN])
        add('ip/firewall/address-list', list='uvpn-main-lan', address=f'10.77.{vid}.0/24')
    add('ip/address', address='172.31.41.1/24', interface=n[VPN])
    add('ip/arp', address=CORE, interface=n[VPN], mac_address=PEER[VPN])
    for link in (A, B):
        add('interface/list/member', list='WAN', interface=n[link])
        add('ip/address', address=PUBLIC[link] + '/24', interface=n[link])
        add('ip/arp', address=GATE[link], interface=n[link], mac_address=PEER[link])
        add('routing/table', name=link, fib='true')
        add('ip/route', dst_address='0.0.0.0/0', gateway=GATE[link] + '@main', routing_table=link)
        add('ip/firewall/nat', chain='srcnat', action='src-nat', out_interface=n[link],
            to_addresses=PUBLIC[link], comment='site SNAT ' + link)
        for proto in ('tcp', 'udp'):
            add('ip/firewall/nat', chain='dstnat', action='dst-nat', in_interface=n[link], protocol=proto,
                dst_port='8443', dst_address=PUBLIC[link], to_addresses=CLIENT[10], to_ports='443',
                comment='site DNAT ' + link + ' ' + proto)
    # Use one specific route in main so management traffic never takes a test uplink.
    add('ip/route', dst_address='203.0.113.0/24', gateway=GATE[A])
    add('routing/rule', dst_address=RULE + '/32', action='lookup-only-in-table', table=B,
        comment='site policy')
    for protocol in ('udp', 'tcp'):
        add('ip/firewall/nat', chain='dstnat', in_interface_list='LAN', src_address_list='uvpn-main-lan',
            action='dst-nat', protocol=protocol, dst_port='53', to_addresses=CORE, to_ports='53',
            comment='site default DNS')

    def mangle(action, tag, **fields):
        add('ip/firewall/mangle', chain='prerouting', action=action, comment='site ' + tag, **fields)

    for i, link in enumerate((A, B)):
        for proto in ('tcp', 'udp'):
            mangle('mark-connection', 'in ' + link + ' ' + proto, in_interface=n[link], connection_state='new',
                   protocol=proto, dst_port='8443', new_connection_mark=link, passthrough='yes')
        mangle('mark-connection', 'pcc ' + link, in_interface_list='LAN', dst_address=PCC,
               connection_mark='no-mark', connection_state='new', new_connection_mark=link,
               per_connection_classifier=f'both-addresses-and-ports:2/{i}', passthrough='yes')
        mangle('mark-routing', 'route ' + link, in_interface_list='LAN', connection_mark=link,
               new_routing_mark=link, passthrough='no')
    for ip in (STATIC, ENDPOINT):
        mangle('mark-routing', 'pin ' + ip, in_interface_list='LAN', dst_address=ip,
               new_routing_mark=B, passthrough='no')
    # Only ordinary main-table flows and the VPN client are eligible.
    # It is up to the panel to exclude the latter before this rule.
    # Keep the optional lab guard protecting management in place.
    stop = next((r['.id'] for r in api.call('ip/firewall/filter')
                 if r.get('chain') == 'forward' and r.get('comment') == 'no-transit'), None)
    anchor = {'place_before': stop} if stop else {}
    add('ip/firewall/filter', chain='forward', action='fasttrack-connection', **anchor,
        connection_state='established,related', connection_mark='no-mark',
        dst_address=REMOTE, comment='site fasttrack')
    add('ip/firewall/filter', chain='forward', action='accept', connection_state='established,related',
        comment='site established', **anchor)
    for iface in ('vlan10', 'vlan20', n[A], n[B], n[VPN]):
        add('ip/firewall/filter', chain='forward', action='accept', in_interface=iface,
            out_interface='!ether1', comment='site fixture ' + iface, **anchor)
    time.sleep(2)
    require(all(any(r.get('routing-table') == link and r.get('active') == 'true'
                    for r in api.call('ip/route')) for link in (A, B)), 'both WANs must be active')


def checksum(b):
    if len(b) % 2:
        b += b'\0'
    n = sum(x for (x,) in struct.iter_unpack('!H', b))
    while n >> 16:
        n = (n & 65535) + (n >> 16)
    return 65535 - n


def frame(link, vlan, source, target, sport, dport, data, tcp=None):
    """One deterministic packet on a private QEMU link. No host network interfaces."""
    def mac(m):
        return bytes.fromhex(m[link].replace(':', ''))
    eth = mac(MAC) + mac(PEER)
    if vlan:
        eth += struct.pack('!HH', 0x8100, vlan)
    ips = socket.inet_aton(source) + socket.inet_aton(target)
    if tcp is None:
        proto = 17
        seg = struct.pack('!HHHH', sport, dport, len(data) + 8, 0) + data
        check = checksum(ips + struct.pack('!HH', proto, len(seg)) + seg)
        seg = seg[:6] + struct.pack('!H', check or 0xffff) + seg[8:]
    else:
        proto = 6
        seq, ack, flags = tcp
        seg = struct.pack('!HHIIHHHH', sport, dport, seq, ack, 0x5000 | flags, 8192, 0, 0) + data
        check = checksum(ips + struct.pack('!HH', proto, len(seg)) + seg)
        seg = seg[:16] + struct.pack('!H', check) + seg[18:]
    ip = struct.pack('!BBHHHBBH', 0x45, 0, 20 + len(seg), 77, 0x4000, 64, proto, 0) + ips
    ip = ip[:10] + struct.pack('!H', checksum(ip)) + ips
    return (eth + b'\x08\x00' + ip + seg).ljust(60, b'\0')


def decode(raw):
    vid = None
    if raw[12:14] == b'\x81\x00':
        vid = int.from_bytes(raw[14:16], 'big') & 4095
        raw = raw[:12] + raw[16:]
    if raw[12:14] != b'\x08\x00' or len(raw) < 42:
        return None
    ip = raw[14:]
    proto = ip[9]
    if proto not in (6, 17):
        return None
    seg = ip[4 * (ip[0] & 15):int.from_bytes(ip[2:4], 'big')]
    tcp = None
    if proto == 6:
        tcp = (*struct.unpack('!II', seg[4:12]), seg[13])
    payload = seg[(4 * (seg[12] >> 4) if tcp else 8):]
    return (vid, socket.inet_ntoa(ip[12:16]), socket.inet_ntoa(ip[16:20]),
            *struct.unpack('!HH', seg[:4]), payload, tcp)


class Wires:
    def __init__(self, sockets):
        self.queue = Queue()
        self.sockets = sockets
        for link, sock in sockets.items():
            sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            Thread(target=self.receive, args=(link, sock), daemon=True).start()

    def receive(self, link, sock):
        def read(n):
            buf = bytearray()
            while len(buf) < n:
                part = sock.recv(n - len(buf))
                if not part:
                    raise EOFError
                buf.extend(part)
            return bytes(buf)
        try:
            while True:
                size, = struct.unpack('!I', read(4))
                require(14 <= size <= 65536, 'bad QEMU frame')
                packet = decode(read(size))
                if packet:
                    self.queue.put((link, *packet))
        except (EOFError, OSError):
            pass

    def hop(self, link, vid, src, dst, sport, dport, data, tcp=None):
        raw = frame(link, vid, src, dst, sport, dport, data, tcp)
        self.sockets[link].sendall(struct.pack('!I', len(raw)) + raw)
        end = time.monotonic() + 2.5
        while time.monotonic() < end:
            try:
                pkt = self.queue.get(timeout=max(.01, end - time.monotonic()))
            except Empty:
                break
            if pkt[-2:] == (data, tcp):
                return pkt[:6]
        raise TimeoutError(f'no forwarded packet: {link} vlan={vid} {src}:{sport} -> {dst}:{dport} tcp={tcp}')


def expect(got, expected):
    require(got == expected, f'got {got!r}, expected {expected!r}')


def exchange(w, vid, dst, port, remote_port=6000, request=b'probe', response=b'answer'):
    src = CLIENT[vid]
    outgoing = w.hop(LAN, vid, src, dst, port, remote_port, request)
    link, tag, observed, target, sport, dport = outgoing
    if link == VPN:
        expected = (CORE, 1055) if remote_port == 53 else (dst, remote_port)
        expect(outgoing, (VPN, None, src, expected[0], port, expected[1]))
    else:
        require(link in PUBLIC, f'unexpected egress {outgoing}')
        expect(outgoing, (link, None, PUBLIC[link], dst, sport, remote_port))
    reply = w.hop(link, tag, target, observed, dport, sport, response)
    expect(reply, (LAN, vid, dst, src, remote_port, port))
    return link


def dns(w, vlan, server, response_ip):
    # A query and reply for one lab-only name, including the same transaction ID.
    question = b'\x05probe\x07example\x00\x00\x01\x00\x01'
    query = struct.pack('!6H', vlan, 0x100, 1, 0, 0, 0) + question
    reply = (struct.pack('!6H', vlan, 0x8180, 1, 1, 0, 0) + question +
             struct.pack('!HHHIH', 0xC00C, 1, 1, 60, 4) + socket.inet_aton(response_ip))
    via = exchange(w, vlan, server, 31000 + vlan, 53, query, reply)
    # Repeat over TCP with length-prefixed DNS messages on a fresh tuple.
    port = 32000 + vlan
    src = CLIENT[vlan]
    public = src if vlan == 10 else PUBLIC[A]
    dst, service = (CORE, 1055) if vlan == 10 else (server, 53)
    def tx(seq, ack, flags, payload=b''):
        got = w.hop(LAN, vlan, src, server, port, 53, payload, (seq, ack, flags))
        expect(got, (via, None, public, dst, port, service))

    def rx(seq, ack, flags, payload=b''):
        got = w.hop(via, None, dst, public, service, port, payload, (seq, ack, flags))
        expect(got, (LAN, vlan, server, src, 53, port))

    tx(100, 0, 2)
    rx(200, 101, 18)
    tx(101, 201, 16)
    tx(101, 201, 24, struct.pack('!H', len(query)) + query)
    rx(201, 103 + len(query), 24, struct.pack('!H', len(reply)) + reply)
    tx(103 + len(query), 203 + len(reply), 16)
    return via


def inbound(w, link, client_port):
    # DNAT to the VPN client. Both the TCP handshake and data must return
    # to the original public address, even for WAN2 with main pointing at WAN1.
    ip, server = PUBLIC[link], CLIENT[10]
    # UDP port forward, including reverse NAT and WAN affinity.
    expect(w.hop(link, None, REMOTE, ip, client_port, 8443, b'udp-in'),
           (LAN, 10, REMOTE, server, client_port, 443))
    expect(w.hop(LAN, 10, server, REMOTE, 443, client_port, b'udp-out'),
           (link, None, ip, REMOTE, 8443, client_port))

    def request(seq, ack, flags, data=b''):
        got = w.hop(link, None, REMOTE, ip, client_port, 8443, data, (seq, ack, flags))
        expect(got, (LAN, 10, REMOTE, server, client_port, 443))

    def reply(seq, ack, flags, data=b''):
        got = w.hop(LAN, 10, server, REMOTE, 443, client_port, data, (seq, ack, flags))
        expect(got, (link, None, ip, REMOTE, 8443, client_port))

    request(100, 0, 2)
    reply(300, 101, 18)
    request(101, 301, 16)
    request(101, 301, 24, b'hello')
    reply(301, 106, 24, b'world')
    request(106, 306, 16)


def tracker(api, src, port, proto='udp'):
    rows = api.call('ip/firewall/connection/print', 'POST',
                    {'.query': [f'protocol={proto}', f'src-address={src}', '#&']})
    matches = [r for r in rows if r.get('src-port') == str(port)]
    require(len(matches) == 1, f'expected one session: {matches!r}')
    row = matches[0]
    require(row.get('seen-reply') == 'true', 'expected a bidirectional connection')
    return {key: v for key, v in row.items() if 'fasttrack' in key or key.endswith('-packets')}


def ft_count(stats):
    return sum(int(stats[k]) for k in ('orig-fasttrack-packets', 'repl-fasttrack-packets'))


def acceleration(w, api):
    for vid, via in ((20, A), (10, VPN)):
        sport = 39000 + vid
        for seq in range(32):
            time.sleep(.025)
            data = struct.pack('!HH', vid, seq)*64
            expect(exchange(w, vid, REMOTE, sport, request=b'tx' + data, response=b'rx' + data), via)
        time.sleep(1)
        stats = tracker(api, CLIENT[vid], sport)
        print('fasttrack', vid, stats, flush=True)
        expect(stats.get('fasttrack', 'false'), 'true' if vid == 20 else 'false')
        require(ft_count(stats) > 0 if vid == 20 else ft_count(stats) == 0,
                'FastTrack counters do not match traffic policy')


def convergence(w, base, installed):
    """Probe fresh tuples. Record propagation separately from steady-state checks."""
    start = time.monotonic()
    hits = 0
    history = []
    want = ((VPN, 6600), (VPN, 1055), (A, 53)) if installed else ((A, 6600), (VPN, 53), (VPN, 53))
    for i in range(60):
        observed = []
        for j, (vid, dport) in enumerate(((10, 6600), (10, 53), (20, 53))):
            sport = base + i * 3 + j
            packet = w.hop(LAN, vid, CLIENT[vid], REMOTE, sport, dport, b'check' + struct.pack('!H', sport))
            observed.append((packet[0], packet[5]))
        if not history or history[-1][1] != observed:
            history.append((round((time.monotonic()-start)*1000), observed))
        hits = hits + 1 if tuple(observed) == want else 0
        if hits == 3:
            break
        time.sleep(.05)
    print('after', 'install' if installed else 'remove', 'ms, egress/port', history, flush=True)
    require(hits == 3, 'forwarding did not converge')
    if installed:
        # Retry the exact initial UDP tuples without resetting conntrack.
        for offset, (vid, dport) in enumerate(((10, 6600), (10, 53), (20, 53))):
            sport = base + offset
            pkt = w.hop(LAN, vid, CLIENT[vid], REMOTE, sport, dport, b'reuse' + struct.pack('!H', sport))
            print('reused', vid, dport, 'first', history[0][1][offset], 'later', (pkt[0],pkt[5]))
    transient = history[0][1] != list(want)
    if transient:
        print('WARNING old forwarding path observed after REST confirmation', flush=True)
    return history[-1][0], transient


def fingerprint(api):
    """Preserve site rule identities, matchers and their relative order."""
    seen = {}
    runtime = {'.nextid', 'bytes', 'packets', 'last-logged', 'last-seen', 'immediate-gw'}
    for menu in ('ip/firewall/filter', 'ip/firewall/nat', 'ip/firewall/mangle',
                 'ip/firewall/address-list', 'routing/rule', 'ip/route', 'routing/table'):
        seen[menu] = [{k: v for k, v in rule.items() if k not in runtime} for rule in api.call(menu)
                      if rule.get('dynamic') != 'true' and not rule.get('comment', '').startswith(TAG)]
    return seen


def unchanged(api, baseline, removed=False):
    live = fingerprint(api)
    for name in baseline:
        require(live[name] == baseline[name], f'foreign entries changed in {name}')
        if removed:
            require(not any(r.get('comment', '').startswith(TAG) for r in api.call(name)),
                    f'managed row survived in {name}')


def forwarding(w):
    expect(dns(w, 10, '203.0.113.53', '198.18.1.1'), VPN)
    expect(dns(w, 20, '203.0.113.54', '203.0.113.100'), A)
    print('DNS udp+tcp vlan10 -> VETH:1055, vlan20 -> WAN1:53, both replies OK')
    for i, ip in enumerate((REMOTE, RULE, STATIC, ENDPOINT, PCC)):
        expect(exchange(w, 10, ip, 31100 + i), B if ip == ENDPOINT else VPN)
        if ip != PCC:
            expect(exchange(w, 20, ip, 31200 + i), A if ip == REMOTE else B)
    print('site routing rule, mangle, VPN precedence and endpoint exemption OK')
    assignments = {p: exchange(w, 20, PCC, p) for p in range(33000, 33032)}
    for sport, link in reversed(assignments.items()):
        expect(exchange(w, 20, PCC, sport), link)
    counts = {k: list(assignments.values()).count(k) for k in (A, B)}
    require(min(counts.values()) > 0, 'PCC did not use both uplinks')
    print('PCC ports, stable on second pass', counts)
    for i, link in enumerate((A, B)):
        inbound(w, link, 35000 + i)
    print('DNAT tcp+udp/8443 -> vlan10:443 via both WANs, symmetric replies OK')


def tcp_control(w, api):
    # Positive control without a VLAN header in either direction. A TCP flow
    # sourced by the container follows main and is eligible for FastTrack.
    sport = 36123
    def tx(seq, ack, flags, payload=b''):
        got = w.hop(VPN, None, CORE, REMOTE, sport, 7000, payload, (seq, ack, flags))
        expect(got, (A, None, PUBLIC[A], REMOTE, sport, 7000))

    def rx(seq, ack, flags):
        got = w.hop(A, None, REMOTE, PUBLIC[A], 7000, sport, b'', (seq, ack, flags))
        expect(got, (VPN, None, REMOTE, CORE, 7000, sport))

    tx(102, 0, 2)
    rx(300, 103, 18)
    tx(103, 301, 16)
    for i in range(32):
        tx(103 + 128 * i, 301, 24, bytes([i]) * 128)
        rx(301, 103 + 128 * (i + 1), 16)
        time.sleep(.015)
    stats = tracker(api, CORE, sport, 'tcp')
    print('FastTrack untagged TCP', stats, flush=True)
    require(min(int(stats[k]) for k in ('orig-fasttrack-packets', 'repl-fasttrack-packets')) > 0,
            'no bidirectional accelerated TCP control')


def between_vlans(w):
    # The fixture allows private LAN traffic. Neither address should be translated.
    for a, b in ((10, 20), (20, 10)):
        x, y = 52000 + a, 52000 + b
        expect(w.hop(LAN, a, CLIENT[a], CLIENT[b], x, y, b'local' + bytes([a])),
               (LAN, b, CLIENT[a], CLIENT[b], x, y))
    print('inter-VLAN round trip OK')


def transition(w, api, base, args):
    # A quiet interval is an experiment, not a RouterOS readiness guarantee.
    samples = []
    issues = 0
    for i, wait in enumerate((0, 0, 1)):
        api.policy(args.tests, 'install')
        time.sleep(wait)
        delay, transient = convergence(w, 45000 + i * 1000, True)
        samples.append((wait, delay, transient))
        unchanged(api, base)
        api.policy(args.tests, 'remove')
        _, stale = convergence(w, 45500 + i * 1000, False)
        issues += int(stale) + int(transient)
        unchanged(api, base, removed=True)
    print('transition study (wait seconds, first stable sample ms, old path)', samples)
    return issues


def run(args):
    with guest(args) as (api, sockets, names):
        w = Wires(sockets)
        configure(api, names)
        base = fingerprint(api)
        expect(exchange(w, 10, REMOTE, 40101), A)
        api.policy(args.tests, 'install')
        delay, old = convergence(w, 41000, True)
        unchanged(api, base)
        forwarding(w)
        between_vlans(w)
        tcp_control(w, api)
        acceleration(w, api)
        api.policy(args.tests, 'remove')
        _, stale = convergence(w, 43000, False)
        unchanged(api, base, removed=True)
        expect(exchange(w, 10, REMOTE, 40102), A)
        issues = int(old) + int(stale)
        if args.repeat:
            issues += transition(w, api, base, args)
        print('PASS steady state, site configuration preserved, first stable sample (ms)', delay)
        print('transitions with stale packets:', issues)
        if args.strict_transition:
            require(issues == 0, 'transient forwarding after REST confirmation')


if __name__ == '__main__':
    run(arguments())
