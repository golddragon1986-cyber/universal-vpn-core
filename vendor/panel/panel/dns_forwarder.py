"""Bounded local DNS forwarder implementing ordered upstream failover."""
import socketserver
import struct
import threading
import time
import logging
import http.client
from hashlib import blake2s
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from pathlib import Path

import dns_response_cache

from dns_panel import read_settings, bootstrap_servers, exchange, read_name, receive
from dns_groups import matching_groups

_STARTED = False
_SLOTS = threading.BoundedSemaphore(24)
_PARALLEL_SLOTS = threading.BoundedSemaphore(16)
_PARALLEL = ThreadPoolExecutor(max_workers=16, thread_name_prefix='dns-group')


def failure(packet, rcode=2):
    try:
        _, end = read_name(packet, 12)
        question = packet[12:end + 4]
        ident, flags = struct.unpack_from('!HH', packet)
        return struct.pack('!6H', ident, 0x8080 | (flags & 0x0110) | rcode, 1, 0, 0, 0) + question
    except (ValueError, struct.error):
        return b''


def upstreams(values, name):
    """Use the most specific zone and retain the configured order of its servers."""
    name = name.rstrip('.').lower()
    default, selected = [], []
    best = 0
    for row in values['servers']:
        if not row['enabled']:
            continue
        zones = row.get('zones', ())
        if not zones:
            default.append(row)
            continue
        length = max((len(zone) for zone in zones if name == zone or name.endswith('.' + zone)), default=0)
        if not length or length < best:
            continue
        if length > best:
            selected = []
            best = length
        selected.append(row)
    return selected or default


def _system_resolvers():
    rows = (line.split() for line in Path('/etc/resolv.conf').read_text(encoding='ascii').splitlines())
    return [row[1] for row in rows if len(row) >= 2 and row[0] == 'nameserver'][:3]


def _group_members(addresses, routed):
    for address in addresses:
        if address == 'system':
            if not routed:
                yield from _system_resolvers()
        else:
            yield address


def _member_response(address, query, *, routed, port, timeout):
    packet, name, qtype, bootstrap = query
    rcodes = {'rcode://name_error': 3, 'rcode://refused': 5, 'rcode://server_failure': 2}
    if address in rcodes:
        code = rcodes[address]
        return failure(packet, code) if code in (3, 5) else None
    try:
        response = exchange(address, name, qtype, bootstrap=bootstrap, routed=routed,
                            raw=True, request=packet, timeout=timeout, listener_port=port)
        if response[3] & 15 in (0, 3):
            return response
    except (OSError, ValueError, struct.error, http.client.HTTPException):
        pass
    return None


def _parallel_submit(operation, address, timeout):
    if not _PARALLEL_SLOTS.acquire(blocking=False):
        return None
    try:
        future = _PARALLEL.submit(operation, address, timeout)
    except BaseException:
        _PARALLEL_SLOTS.release()
        raise
    future.add_done_callback(lambda _: _PARALLEL_SLOTS.release())
    return future


def _parallel_group(operation, addresses, deadline):
    pending = set()
    members = iter(addresses)
    exhausted = False
    try:
        while time.monotonic() < deadline:
            while len(pending) < 4 and not exhausted:
                address = next(members, None)
                if address is None:
                    exhausted = True
                    break
                timeout = max(0.01, min(1.5, deadline - time.monotonic()))
                if future := _parallel_submit(operation, address, timeout):
                    pending.add(future)
                else:
                    # Saturation must not drop an address or queue unlimited work.
                    if answer := operation(address, timeout):
                        return answer
                    break
            if not pending:
                if exhausted:
                    return None
                continue
            done, pending = wait(pending, timeout=max(0, deadline - time.monotonic()),
                                 return_when=FIRST_COMPLETED)
            for completed in done:
                if answer := completed.result():
                    return answer
    finally:
        for future in pending:
            future.cancel()
    return None


def _group_resolve(groups, query, deadline, *, route=None, instance=None):
    from vpn_profile_runtime import dns_group_target

    packet = query[0]
    for index, group in enumerate(groups):
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        target = dns_group_target(instance.model, group['route']) if instance else (route or group['route'])
        if target == 'REJECT':
            explicit = next((address for address in group['addresses'] if address.startswith('rcode://')), None)
            if explicit == 'rcode://server_failure':
                continue
            return failure(packet, 3 if explicit == 'rcode://name_error' else 5)
        port = None
        routed = target != 'DIRECT'
        if instance and routed:
            port = instance.dns_group_ports.get(target)
            if port is None or instance.stopped.is_set() or instance.process.poll() is not None:
                continue
        group_deadline = time.monotonic() + remaining / (len(groups) - index)
        addresses = list(_group_members(group['addresses'], routed))

        def attempt(address, timeout, *, egress=(route or target) if routed and not instance else False,
                    listener=port):
            return _member_response(address, query, routed=egress, port=listener, timeout=timeout)

        if group['mode'] == 'parallel' and len(addresses) > 1:
            if answer := _parallel_group(attempt, addresses, group_deadline):
                return answer
            continue
        for position, address in enumerate(addresses):
            left = group_deadline - time.monotonic()
            if left <= 0:
                break
            if answer := attempt(address, min(1.5, left / (len(addresses) - position))):
                return answer
    return None


def _common_groups(values, name):
    if values.get('version') == 3:
        return matching_groups(values['groups'], name)
    from dns_groups import groups_from_servers
    return groups_from_servers(upstreams(values, name), sort_scopes=False)


def _settings_key(values):
    return blake2s(repr(values).encode(), digest_size=16).digest()


def _resolve_groups(packet, name, qtype, values, deadline, route, instance):
    profile_owner = instance
    if instance is not None:
        from vpn_profile_runtime import match_profile_dns_geosite

        groups = matching_groups(instance.model['dns_groups'], name,
                                 lambda category, domain: match_profile_dns_geosite(instance, category, domain))
        if not groups:
            profile_owner = None
            groups = _common_groups(values, name)
    else:
        groups = _common_groups(values, name)
        if not groups:
            values = read_settings(shared=True)
            groups = _common_groups(values, name)
    if not groups:
        return failure(packet)
    generation = (instance.home, instance.process.pid) if instance is not None else None
    key = (route, packet[2:], _settings_key(values), generation)
    if cached := dns_response_cache.get(key, packet):
        return cached
    query = (packet, name.lower(), qtype, bootstrap_servers(values))
    answer = _group_resolve(groups, query, deadline, route=route, instance=profile_owner)
    if answer is None:
        return failure(packet)
    if answer[3] & 15 in (0, 3):
        dns_response_cache.put(key, answer)
    return answer


def resolve(packet, route=None, *, profile_port=None):
    try:
        if len(packet) < 12 or struct.unpack_from('!H', packet, 4)[0] != 1:
            return failure(packet)
        name, offset = read_name(packet, 12)
        qtype, qclass = struct.unpack_from('!HH', packet, offset)
        if qclass != 1: return failure(packet)
        instance = None
        if profile_port is not None:
            from vpn_profile_runtime import group_dns_profile
            instance = group_dns_profile(profile_port)
            if instance is None:
                return failure(packet)
        values = read_settings(shared=True) if instance else read_settings()
        from local_dns_zones import match
        zone=match(name)
        deadline = time.monotonic() + 4.0
        if not zone and (instance is not None or values.get('version') == 3):
            return _resolve_groups(packet, name, qtype, values, deadline, route, instance)
        servers = ([{'name':zone['name'],'address':server,'route':'DIRECT'} for server in zone['servers']]
                   if zone else upstreams(values, name))
        if zone:route=None
        cache_key = None if zone else (route, packet[2:], _settings_key(values), None)
        if cache_key is not None:
            cached = dns_response_cache.get(cache_key, packet)
            if cached is not None: return cached
        bootstrap = bootstrap_servers(values)
        for index, row in enumerate(servers):
            remaining = deadline - time.monotonic()
            if remaining <= 0: break
            timeout = min(1.5, remaining / (len(servers) - index))
            try:
                answer = exchange(row['address'], name.lower(), qtype, bootstrap=bootstrap,
                                  routed=route if route else False if row['route'] == 'DIRECT' else row['route'],
                                  raw=True, request=packet, timeout=timeout)
                # Negative answers are final; transient/protocol failures try the next DNS.
                if answer[3] & 15 in (0, 3):
                    if cache_key is not None: dns_response_cache.put(cache_key, answer)
                    return answer
            except (OSError, ValueError, struct.error, http.client.HTTPException) as error:
                logging.debug('DNS upstream %s failed: %s', row['name'], error)
        return failure(packet)
    except (OSError, ValueError, struct.error, KeyError):
        return failure(packet)


class BoundedThreads(socketserver.ThreadingMixIn):
    daemon_threads = True
    def verify_request(self, request, client_address):
        return _SLOTS.acquire(blocking=False)
    def process_request_thread(self, request, client_address):
        try: super().process_request_thread(request, client_address)
        finally: _SLOTS.release()


class UDP(BoundedThreads, socketserver.UDPServer):
    allow_reuse_address = True


class TCP(BoundedThreads, socketserver.TCPServer):
    allow_reuse_address = True


class UDPHandler(socketserver.BaseRequestHandler):
    def handle(self):
        packet, sock = self.request
        answer = resolve(packet)
        if answer: sock.sendto(answer, self.client_address)


class TCPHandler(socketserver.BaseRequestHandler):
    def resolve(self, packet):
        return resolve(packet)

    def handle(self):
        self.request.settimeout(6)
        try:
            for _ in range(100):
                size = struct.unpack('!H', receive(self.request, 2))[0]
                if size < 12: return
                answer = self.resolve(receive(self.request, size))
                if not answer: return
                self.request.sendall(struct.pack('!H', len(answer)) + answer)
        except (OSError, ValueError, struct.error):
            pass


class ProfileTCPHandler(TCPHandler):
    def resolve(self, packet):
        return resolve(packet, profile_port=self.server.server_address[1])


def start_profile_dns(port):
    server = TCP(('127.0.0.1', port), ProfileTCPHandler)
    threading.Thread(target=server.serve_forever, kwargs={'poll_interval': 0.1},
                     name='profile-dns', daemon=True).start()
    return server


def client_route(address):
    import client_policy, ipaddress
    host=ipaddress.IPv4Address(address)
    for net,row in client_policy.effective(client_policy.read()):
        if host in net:return row.get('route','RULES')
    return 'RULES'


class ClientUDPHandler(UDPHandler):
    def handle(self):
        packet,sock=self.request
        route=client_route(self.client_address[0])
        answer=resolve(packet,route) if route not in {'RULES','BYPASS'} else failure(packet)
        if answer:sock.sendto(answer,self.client_address)


class ClientTCPHandler(TCPHandler):
    def handle(self):
        self.request.settimeout(6)
        route=client_route(self.client_address[0])
        if route in {'RULES','BYPASS'}:return
        try:
            for _ in range(100):
                size=struct.unpack('!H',receive(self.request,2))[0]
                if size<12:return
                answer=resolve(receive(self.request,size),route)
                self.request.sendall(struct.pack('!H',len(answer))+answer)
        except (OSError,ValueError,struct.error):pass


def start():
    global _STARTED
    if _STARTED: return
    from local_dns_zones import start as start_zones
    start_zones()
    udp = UDP(('127.0.0.1', 1054), UDPHandler)
    try: tcp = TCP(('127.0.0.1', 1054), TCPHandler)
    except Exception:
        udp.server_close(); raise
    client_udp=UDP(('0.0.0.0',1055),ClientUDPHandler)
    try:client_tcp=TCP(('0.0.0.0',1055),ClientTCPHandler)
    except Exception:
        client_udp.server_close();udp.server_close();tcp.server_close();raise
    for server in (udp, tcp, client_udp, client_tcp):
        threading.Thread(target=server.serve_forever, name='ordered-dns', daemon=True).start()
    _STARTED = True
