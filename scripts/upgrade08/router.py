"""RouterOS adapter for the stock universal-vpn-core installation."""
from __future__ import annotations

import base64
import hashlib
import ipaddress
import json
import re
import secrets
import stat
import time
import urllib.request
from contextlib import suppress

import paramiko

MIB = 1024**2
NAME = 'universal-vpn-core'
VETH = 'uvpn-main-veth'
MARKER = 'universal-vpn.install-marker'
LOCK = 'uvpnc-upgrade-08'
FIND = '/container find where name="universal-vpn-core"'


class Refused(RuntimeError):
    """Fixed diagnostic message. Never include remote output or user data."""


def check(ok, message):
    if not ok:
        raise Refused(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def quote(value):
    # No interpolation of untrusted text into RouterOS commands.
    return '"' + ''.join('\\%02X' % c for c in value.encode('utf-8')) + '"'


def path_ok(path):
    check(re.fullmatch(r'(?:[a-zA-Z0-9._-]+/)?universal-vpn/rootfs', path)
          and path.split('/')[0] not in {'.', '..'}, 'Нестандартный каталог rootfs')
    return path.rsplit('/', 1)[0]


def check_name(name):
    check(name not in ('', '.', '..') and not re.search(r'[\\/\x00-\x1f]', name),
          'Недопустимый путь на томе')


class Router:
    def __init__(self, args):
        self.args = args
        self.client = self.sf = None
        self.host = str(ipaddress.IPv4Address(args.host))
        self.base = None
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())

    def connect(self):
        self.close()
        ssh = self.client = paramiko.SSHClient()
        ssh.load_system_host_keys()
        if self.args.known_hosts:
            ssh.load_host_keys(str(self.args.known_hosts))
        ssh.set_missing_host_key_policy(paramiko.RejectPolicy())
        ssh.connect(self.host, port=self.args.port, username=self.args.user,
                    key_filename=str(self.args.key) if self.args.key else None,
                    password=getattr(self.args, 'password', None),
                    allow_agent=not self.args.key, look_for_keys=not self.args.key,
                    timeout=10, banner_timeout=12, auth_timeout=20)
        self.sf = ssh.open_sftp()
        self.sf.get_channel().settimeout(50)
        self.fingerprint = sha(ssh.get_transport().get_remote_server_key().asbytes())

    def close(self):
        for handle in (self.sf, self.client):
            if handle:
                with suppress(Exception):
                    handle.close()

    def command(self, source, timeout=40):
        # Send one SSH exec request even for multi-line RouterOS scripts.
        nonce = 'ok-' + secrets.token_hex(8)
        code = '{\n' + source + '\n:put "' + nonce + '"\n}'
        token = base64.b64encode(code.encode()).decode('ascii')
        cmd = ':local run [:parse [:convert "' + token + '" from=base64 to=raw]]; $run'
        _, stdout, stderr = self.client.exec_command(cmd, timeout=timeout)
        body, err = stdout.read().replace(b'\r', b'').strip(), stderr.read()
        if stdout.channel.recv_exit_status() or err or not body.endswith(nonce.encode()):
            raise Refused('RouterOS не подтвердил выполнение команды')
        return body[:-len(nonce)].decode().strip()

    def get(self, endpoint):
        url = f'http://{self.host}:19091/api/{endpoint}'
        with self.opener.open(url, timeout=10) as r:
            check(r.status == 200, 'Ошибка ответа панели')
            return json.loads(r.read(16 * MIB + 1))

    def identity(self):
        return sha((self.fingerprint + '/' + self.command(
            ':put [/system routerboard get serial-number]; :put [/system resource get architecture-name]'
        )).encode())

    def info(self):
        props = ('image-id', 'root-dir', 'interface', 'mountlists', 'envlists',
                 'running', 'stopped', 'extracting', 'start-on-boot', 'logging', 'dns',
                 'memory-high', 'memory-max', 'cpu-list', 'hostname', 'domain-name',
                 'restart-policy', 'restart-interval', 'restart-max-count', 'stop-time',
                 'shm-size', 'swap-max', 'comment')
        fields = ';'.join(quote(k) for k in props)
        reply = self.command('''
:local c [/container find where name="universal-vpn-core"]
:if ([:len $c]>1) do={ :error "ambiguous" }
:if ([:len $c]=1) do={
 :local info [/container get $c]
 :foreach key in={"cmd";"entrypoint";"env";"mount";"hosts";"devices";"tmpfs";"user";"workdir";"remote-image";"layer-dir"} do={
   :if ([:len [:tostr ($info->$key)]]>0) do={ :error "custom options" }
 }
 :if (($info->"privileged")=true || ($info->"stop-on-unhealthy")=true) do={ :error "custom permissions" }
 :foreach key in={''' + fields + '''} do={
   :put ($key . ":" . [:convert [:tostr ($info->$key)] to=base64])
 }
}''')
        if not reply:
            return None
        result = {}
        for line in reply.splitlines():
            key, raw = line.split(':', 1)
            result[key] = base64.b64decode(raw, validate=True).decode('utf-8')
        check(set(result) == set(props), 'Неполное описание контейнера')
        result['root-dir'] = result['root-dir'].lstrip('/')
        return result

    def guard(self):
        # Never change VETH, CA, env, mounts, DNS or firewall rules.
        self.command('''
:if ([:len [/container find where interface="uvpn-main-veth" and name!="universal-vpn-core"]]>0) do={:error "shared"}
:if ([:len [/interface veth find where name="uvpn-main-veth"]]!=1) do={:error "veth"}
:if ([:len [/container mounts find where list="uvpn-main"]]!=1 || [:len [/container mounts find where list="uvpn-main" and src=''' + quote('/'+self.base+'/data') + ''' and dst="/etc/mihomo"]]!=1) do={:error "mount"}
:local owned '''+quote('/'+self.base+'/')+'''
:foreach id in=[/container mounts find where list!="uvpn-main"] do={
 :local dir [:tostr [/container mounts get $id src]]
 :if ([:pick $dir 0 1]!="/") do={:set dir ("/".$dir)}
 :if ([:pick $dir ([:len $dir]-1) [:len $dir]]!="/") do={:set dir ($dir."/")}
 :if (([:find $dir $owned]=0) || ([:find $owned $dir]=0)) do={:error "overlapping mounts"}
}
:if ([:len [/system scheduler find where name="uvpn-main-veth-change"]]>0 || [:len [/system script job find where script="uvpn-main-veth-change"]]>0) do={:error "veth in progress"}
:local req [/ip firewall address-list find where list="uvpn-main-veth-request"]
:if ([:len $req]!=1 || [/ip firewall address-list get $req disabled]!=true || [/ip firewall address-list get $req address]!=127.0.0.1) do={:error "pending network"}
:foreach id in=[/container find where name!="universal-vpn-core"] do={
 :foreach m in=[/container get $id mountlists] do={:if ($m="uvpn-main") do={:error "shared mount"}}
 :local dir [:tostr [/container get $id root-dir]]
 :if ([:pick $dir 0 1]!="/") do={:set dir ("/".$dir)}
 :set dir ($dir."/")
 :if (([:find $dir $owned]=0) || ([:find $owned $dir]=0)) do={:error "overlap"}
}
''')

    def check_runtime(self, row, validate_files=True):
        prefix = 'packed_' if row.get('upx') else ''
        script = ('set -eu; cd /usr/local/lib/uvpnc-updates; '
                  'for f in /run/uvpnc-update.json transaction panel.next mihomo.next; '
                  'do test ! -e "$f"; done; ip route show table 206; ')
        if validate_files:
            script += 'sha256sum /usr/local/bin/uvpnc-lab /mihomo; '
        # "container shell" owns the SSH channel until it exits. Put the
        # receipt inside the guest, not in a second RouterOS statement.
        cmd = '/container shell [' + FIND + ' and running=yes] cmd=' + quote(
            "/bin/sh -c '" + script + "echo UVREADY'")
        _, out, err = self.client.exec_command(cmd, timeout=90)
        s = out.read().decode()
        check(not err.read() and out.channel.recv_exit_status()==0,'Проверка внутри контейнера не выполнена')
        check('UVREADY' in s and 'default dev Meta' in s, 'Проверьте TUN и локальные обновления компонентов')
        if validate_files:
            for k in ('panel', 'core'):
                check(row[prefix+k+'_sha256'] in s, 'Нештатная панель или ядро. Проверьте локальные обновления')

    def read(self, remote, limit=256 * MIB):
        attr = self.sf.lstat(remote)
        check(stat.S_ISREG(attr.st_mode) and attr.st_size <= limit, 'Неверный размер или тип файла')
        with self.sf.open(remote, 'rb') as f:
            if attr.st_size > 32768:
                f.prefetch(attr.st_size, max_concurrent_requests=24)
            raw = f.read()
        check(len(raw) == attr.st_size, 'Неполный файл SFTP')
        return raw

    def exists(self, path):
        # RouterOS reports SSH_FX_FAILURE for a missing intermediate directory.
        # List its parent to distinguish ENOENT from a transport or ACL error.
        try:
            self.sf.lstat(path)
            return True
        except FileNotFoundError:
            return False
        except OSError:
            parent, _, name = path.rpartition('/')
            if parent and not self.exists(parent):
                return False
            if name not in self.sf.listdir(parent or '/'):
                return False
            raise

    def put(self, path, raw):
        check(not self.exists(path), 'Путь для записи уже занят')
        with self.sf.open(path, 'wx') as f:
            f.set_pipelined(True)
            f.write(raw)
        check(self.read(path) == raw, 'Ошибка проверки записи SFTP')

    def volume(self):
        files, dirs = {}, []
        def walk(path, prefix):
            check(len(prefix)<1024 and len(files)+len(dirs)<20000,'Слишком много файлов или уровней')
            for entry in self.sf.listdir_attr(path):
                name = entry.filename
                check_name(name)
                local = prefix + name
                if stat.S_ISDIR(entry.st_mode):
                    dirs.append(local)
                    walk(path+'/'+name, local+'/')
                else:
                    check(stat.S_ISREG(entry.st_mode), 'Ссылки на томе не поддерживаются')
                    files[local] = self.read(path+'/'+name)
                    check(sum(map(len, files.values())) <= 256*MIB, 'Размер тома больше 256 МиБ')
        walk(self.base+'/data', '')
        return files, dirs

    def space(self):
        if '/' in self.base:
            return int(self.command(':put [/disk get [find where mount-point='
                                    +quote(self.base.split('/')[0])+'] free]'))
        return int(self.command(':put [/system resource get free-hdd-space]'))

    def wait(self, test, seconds=100):
        end = time.monotonic() + seconds
        while True:
            row = self.info()
            if test(row):
                return row
            check(time.monotonic()<end, 'Истекло время ожидания контейнера')
            time.sleep(2)

    def verify_image(self, image):
        check(self.base and re.fullmatch('[a-f0-9]{64}', image), 'Ошибка идентификатора образа')
        return (':local c ['+FIND+' and interface="'+VETH+'" and image-id="'+image+'"]\n'
                ':if ([:len $c]!=1 || [:tostr [/container get $c root-dir]]!='
                +quote('/'+self.base+'/rootfs')+') do={:error "identity"}\n')

    def stop(self, image):
        # On RouterOS even a change to start-on-boot on a running instance
        # can briefly clear running and restart it. Stop before any set.
        self.command(self.verify_image(image)+'''
:if ([/container get $c running]=true) do={/container stop $c}''')
        self.wait(lambda r:r and r['image-id']==image and r['stopped']=='true',160)

    def remove(self, image):
        self.guard()
        self.command(self.verify_image(image)+'''
:if ([/container get $c stopped]!=true) do={:error "not stopped"}
/container remove $c''')
        self.wait(lambda r:r is None,180)
        for _ in range(60):
            if not self.exists(self.base+'/rootfs'):
                return
            time.sleep(1)
        raise Refused('RouterOS ещё не освободила rootfs')

    def start(self, image, boot):
        ready = lambda row: row and row['image-id']==image
        row = self.wait(lambda r:ready(r) and ('true' in (r['stopped'],r['running'])))
        if row['start-on-boot']!=str(boot).lower():
            if row['running']=='true':
                self.stop(image)
            self.command(self.verify_image(image)+'/container set $c start-on-boot='
                         +('yes' if boot else 'no'))
            self.wait(lambda r:ready(r) and r['stopped']=='true'
                      and r['start-on-boot']==str(boot).lower())
        self.command(self.verify_image(image)+
                     ':if ([/container get $c stopped]=true) do={/container start $c}')
        self.wait(lambda r:ready(r) and r['running']=='true',90)

    def remove_failed(self, tx):
        # A failed extraction may have no image-id. Only our unique label,
        # exact paths and an inactive instance permit removing it.
        self.guard()
        self.command('''
:local c ['''+FIND+''' and interface="uvpn-main-veth" and comment='''+quote('uv08-'+tx)+''']
:if ([:len $c]!=1 || [:tostr [/container get $c root-dir]]!='''+quote('/'+self.base+'/rootfs')+'''
    || [:tostr [/container get $c mountlists]]!="uvpn-main" || [:tostr [/container get $c envlists]]!="uvpn-main"
    || [/container get $c running]=true || [/container get $c extracting]=true) do={:error "unsafe"}
/container remove $c'''.replace('\n    ||',' ||'))
        self.wait(lambda r:r is None,180)

    def add(self, path, row, original, tx):
        self.guard()
        check(self.info() is None and not self.exists(self.base+'/rootfs'), 'Каталог или контейнер занят')
        cmd = ('/container add name=universal-vpn-core interface=uvpn-main-veth '
               'envlists=uvpn-main mountlists=uvpn-main start-on-boot=no file='+quote(path)+
               ' root-dir='+quote(self.base+'/rootfs')+' comment='+quote('uv08-'+tx))
        defaults = {'swap-max':'0','restart-policy':'no','restart-max-count':'0',
                    'stop-time':'00:00:10','restart-interval':'00:00:00','shm-size':'67108864'}
        for key in ('dns','memory-high','memory-max','cpu-list','hostname','domain-name',
                    'restart-policy','restart-interval','restart-max-count','stop-time',
                    'shm-size','swap-max','logging'):
            value = original[key]
            if defaults.get(key)==value:
                continue
            if key=='logging':
                value = 'yes' if value=='true' else 'no'
            if key in ('memory-high','memory-max','swap-max') and value=='0':
                value = 'unlimited'
            if key in ('dns','cpu-list'):
                value=value.replace(';',',')
            if value:
                cmd+=' '+key+'='+quote(value)
        self.command(cmd)
        result = self.wait(lambda r:r and r['extracting']!='true' and r['stopped']=='true',750)
        check(result['image-id']==row['image_id'], 'RouterOS распаковала другой образ')
        self.command(self.verify_image(row['image_id'])+'/container set $c comment='+quote(original['comment']))
        self.wait(lambda r:r and r['stopped']=='true' and r['comment']==original['comment'])
        self.start(row['image_id'], False)


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None
