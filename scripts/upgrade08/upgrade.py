#!/usr/bin/env python3
"""In-place RouterOS migration from the stock 0.77b kit to 0.8b."""
from __future__ import annotations

import argparse
import getpass
import os
from pathlib import Path
import secrets
import sys
import time

from paramiko import SSHException as router_ssh_error

import releases
import state
import vault
from router import LOCK, MARKER, MIB, VETH, Refused, Router, check, path_ok, quote, sha

OLD, NEW = '0.77b', '0.8b'
TRAFFIC = 'native/traffic.json'


def log(*args):
    print(*args, flush=True)


def idle(status):
    queue = status.get('queue') or {}
    jobs = (status.get('automation') or {}).get('runtime') or {}
    check(not status.get('pending') and not status.get('draft') and
          not queue.get('running') and not queue.get('waiting')
          and not jobs.get('running') and not jobs.get('queued'),
          'Есть черновик, активное задание или очередь. Завершите операции и повторите.')
    check(not (status.get('traffic') or {}).get('save_error'), 'Панель не сохраняет счётчики')


def compare_options(original, current):
    for key in original:
        if key not in ('image-id', 'running', 'stopped', 'extracting', 'start-on-boot'):
            check(current[key] == original[key], 'Изменилось свойство контейнера ' + key)


def kit_files(kit):
    return {**kit.scripts, MARKER: ('uvpnc-' + kit.version).encode()}


def totals(snapshot):
    axes = snapshot['traffic']
    return ', '.join(f'{key}={sum(v["download"]+v["upload"] for v in axes.get(key, {}).values())}'
                     for key in state.AXES)


class Migration:
    def __init__(self, router, kits, backup, password):
        self.r = router
        self.kits = kits
        self.backup = backup
        self.password = password
        self.committed = False
        self.meta = {}

    def image(self, version):
        return self.kits[version].images[self.meta['tar']]

    @property
    def base(self):
        return self.r.base

    @property
    def work(self):
        return self.base + '/' + LOCK

    @property
    def owner(self):
        return self.work + '/transaction'

    def own(self):
        check(self.r.read(self.owner, 128) == self.meta['tx'].encode(),
              'Другой владелец каталога обновления')
        self.r.guard()

    def files(self):
        result = {}
        for name in state.CHECK_FILES:
            path = self.base + '/data/' + name
            if self.r.exists(path):
                result[name] = self.r.read(path)
        return result

    def check_kit(self, version):
        for name, raw in kit_files(self.kits[version]).items():
            check(self.r.read(self.base+'/'+name, MIB) == raw,
                  'Маркер или скрипт отличается от выпуска ' + version + ' (' + name + ')')

    def validate(self, version, before=None):
        row = self.image(version)
        current = self.r.info()
        check(current and current['running']=='true' and current['image-id']==row['image_id'],
              'Не запущен ожидаемый образ')
        compare_options(self.meta['options'], current)
        self.r.guard()
        self.r.check_runtime(row)
        health = self.r.get('lab/status')
        system = self.r.get('dashboard')['system']
        status = self.r.get('native/status')
        check(health.get('status')=='ready' and health.get('mihomo_count')==1 and
              health.get('standalone') is True and system.get('image')==row['version']
              and system.get('core')=='v1.19.35' and status.get('version')==version,
              'Неверная версия или состояние панели и ядра')
        check(status.get('router_configured') and not status.get('capture_error')
              and (status.get('veth') or {}).get('managed'),
              'Нет управления RouterOS или VETH')
        if before is not None:
            current_snapshot = state.snapshot(self.files())
            state.verify(before, current_snapshot, status=status)
            check(status['veth']['cidr']==self.meta['cidr'] and
                  status.get('published_scenario_capture')==self.meta['capture'],
                  'Изменились адрес VETH или режим перехвата')
        return status

    def healthy(self, version, before):
        # The panel may be up before its first traffic sample.
        end = time.monotonic()+120
        while True:
            try:
                lab = self.r.get('lab/status')
                if lab.get('status')=='ready' and lab.get('mihomo_count')==1:
                    status = self.r.get('native/status')
                    if status.get('version')==version and status.get('traffic') is not None:
                        break
            except (OSError, ValueError, KeyError):
                pass
            check(time.monotonic()<end, 'Панель или ядро не запустились за 120 секунд')
            time.sleep(2)
        for i in range(2):
            time.sleep(3)
            self.validate(version,before)
        self.dns()
        log('Проверены версия, TUN, DNS, настройки и накопления',version)

    def dns(self):
        ip = self.meta['cidr'].split('/')[0]
        import ipaddress
        ip = str(ipaddress.IPv4Address(ip))
        answer = self.r.command(':put [:typeof [:resolve domain-name="example.com" server='
                                +ip+' type=ipv4]]', timeout=30)
        check(answer == 'ip','Ядро не отвечает на контрольный DNS-запрос')

    def prepare(self):
        r = self.r
        opt = r.info()
        check(opt and opt['running']=='true' and opt['interface']==VETH
              and opt['mountlists']==opt['envlists']=='uvpn-main', 'Ожидался штатный работающий контейнер')
        r.base = path_ok(opt['root-dir'])
        check(not r.exists(self.work), 'Есть каталог обновления. Сначала выполните восстановление.')
        tar = next((name for name, item in self.kits[OLD].images.items()
                    if item['image_id']==opt['image-id']), None)
        check(tar, 'Ожидается официальный образ 0.77b. Другие сборки не изменены.')
        self.meta = dict(tx=secrets.token_hex(12), tar=tar, options=opt, host=r.host,
                         device=r.identity(), dirs=[], phase='prepared')
        self.check_kit(OLD)
        status = self.validate(OLD)
        idle(status)
        self.meta.update(cidr=status['veth']['cidr'],capture=status.get('published_scenario_capture'))
        self.dns()
        self.baseline = state.snapshot(self.files())
        log('Исходная установка',tar,'→',self.image(NEW)['version'], 'подписок', len(status.get('subs') or []))
        log('Настройки',self.baseline['settings'][:16], 'трафик, байт',totals(self.baseline))
        for kit in self.kits.values():
            kit.archive(tar)
        exists = r.exists(self.base+'/'+tar)
        if exists:
            self.check_archive(OLD, self.base+'/'+tar)
        new,old=self.image(NEW),self.image(OLD)
        need = new['bytes'] + (0 if exists else old['bytes'])
        reserve = max(0,new['sizes']['blocks_4k']-old['sizes']['blocks_4k'])+5*MIB
        free = r.space()
        ram = free < need+reserve
        check(not ram or (tar.endswith('-upx.tar') and free>=reserve and not exists),
              'Недостаточно места для двух архивов и проверки распаковки')
        if ram:
            check(int(r.command(':put [/system resource get free-memory]'))>need+80*MIB,
                  'Недостаточно свободной ОЗУ для временного диска')
        self.meta.update(retain_tar=exists,ram=ram)
        log('Проверены оба TAR. Носитель',self.base,'свободно', free//MIB,'МиБ',
            'временные TAR в ОЗУ' if ram else 'TAR на диске')
        return status

    def check_archive(self, version, path):
        check(sha(self.r.read(path,32*MIB))==self.image(version)['sha256'],
              'Неверный SHA-256 TAR на роутере: '+version)

    @property
    def ram_name(self):
        return 'uv08'+self.meta['tx'][:10]

    def spool(self, version):
        where=self.ram_name if self.meta['ram'] else self.work
        return where + ('/source.tar' if version==OLD else '/target.tar')

    def ram_disk(self):
        name=self.ram_name
        if not self.r.exists(name):
            self.r.command(f'''
:if ([:len [/disk find where slot="{name}" or mount-point="{name}"]]>0) do={{:error "occupied"}}
/disk add slot="{name}" type=tmpfs tmpfs-max-size=48M smb-sharing=no media-sharing=no
''')
            for _ in range(15):
                if self.r.exists(name):
                    break
                time.sleep(1)
        self.r.command(f':if ([:len [/disk find where slot="{name}" and type="tmpfs" and mount-point="{name}"]]!=1) do={{:error "tmpfs"}}')

    def archive(self, version):
        if self.meta['ram']:
            self.ram_disk()
        if version==OLD and self.meta['retain_tar']:
            for path in (self.work+'/prior.tar', self.base+'/'+self.meta['tar']):
                if self.r.exists(path):
                    self.check_archive(OLD,path)
                    return path
            raise Refused('Исходный архив исчез')
        path = self.spool(version)
        if not self.r.exists(path):
            raw=self.kits[version].archive(self.meta['tar']).read_bytes()
            partial = path+'.part'
            if self.r.exists(partial):
                self.r.sf.remove(partial)
            self.r.put(partial,raw)
            self.r.sf.rename(partial,path)
        self.check_archive(version,path)
        return path

    def checkpoint(self):
        self.own()
        status=self.r.get('native/status')
        idle(status)
        check(state.snapshot(self.files())['settings']==self.baseline['settings'],
              'Настройки изменились при подготовке')
        log('Останавливаю 0.77b и проверяю файлы тома')
        self.r.stop(self.image(OLD)['image_id'])
        files,dirs=self.r.volume()
        snap=state.snapshot(files)
        state.verify(self.baseline,snap)
        state.check_traffic(status['traffic'],snap['traffic'])
        self.meta.update(phase='frozen',dirs=dirs)
        vault.write(self.backup,self.password,self.meta,files,replace=True)
        check(vault.read(self.backup,self.password)==(self.meta,files),
              'Не прошла проверка резервной копии')
        log('Сверен зашифрованный снимок',len(files),'файлов, байт',totals(snap))
        return snap

    def promote_archive(self, target):
        self.own()
        self.check_kit(OLD)
        if self.meta['retain_tar']:
            path=self.base+'/'+self.meta['tar']
            self.r.sf.rename(path,self.work+'/prior.tar')
            self.r.sf.rename(target,path)
            self.check_archive(NEW,path)
            return path
        return target

    def install_kit(self):
        # Change the ownership marker last. The four scripts stay untouched
        # while the replacement boots and is being verified.
        self.own()
        self.check_kit(OLD)
        for name,raw in kit_files(self.kits[NEW]).items():
            dst=self.base+'/'+name
            self.r.put(self.work+'/next-'+name,raw)
            self.r.sf.rename(dst,self.work+'/prior-'+name)
            self.r.sf.rename(self.work+'/next-'+name,dst)
        self.check_kit(NEW)

    def boot(self, version):
        boot=self.meta['options']['start-on-boot']=='true'
        self.r.start(self.image(version)['image_id'],boot)
        row=self.r.info()
        check(row and row['running']=='true' and row['start-on-boot']==str(boot).lower()
              and row['image-id']==self.image(version)['image_id'], 'Не восстановлен режим автозапуска')

    def restore_kit(self):
        for name,raw in kit_files(self.kits[OLD]).items():
            path=self.base+'/'+name
            saved=self.work+'/prior-'+name
            if self.r.exists(saved):
                check(self.r.read(saved)==raw,'Проверьте резервные скрипты')
                if self.r.exists(path):
                    check(self.r.read(path)==kit_files(self.kits[NEW])[name],
                          'Установочный файл изменён извне')
                    self.r.sf.remove(path)
                self.r.sf.rename(saved,path)
        if self.meta['retain_tar'] and self.r.exists(self.work+'/prior.tar'):
            dst=self.base+'/'+self.meta['tar']
            self.check_archive(OLD,self.work+'/prior.tar')
            if self.r.exists(dst):
                self.check_archive(NEW,dst)
                self.r.sf.remove(dst)
            self.r.sf.rename(self.work+'/prior.tar',dst)
        self.check_kit(OLD)

    def restore_volume(self, files):
        r=self.r
        data=self.base+'/data/'
        live,dirs=r.volume()
        traffic=state.traffic_for_rollback(files.get(TRAFFIC),live.get(TRAFFIC))
        if traffic is not None:
            files[TRAFFIC]=traffic
        # The rollback journal is authoritative. Only a stopped, owned
        # installation may be restored, never a shared or unrelated mount.
        for name,raw in live.items():
            if raw!=files.get(name):
                r.sf.remove(data+name)
        wanted=set(self.meta['dirs'])
        for path in sorted(set(dirs)-wanted,reverse=True):
            r.sf.rmdir(data+path)
        for path in sorted(wanted-set(dirs)):
            r.sf.mkdir(data+path)
        for name,raw in files.items():
            if live.get(name)!=raw:
                r.put(data+name,raw)
        restored,dirs=r.volume()
        check(restored==files and set(dirs)==wanted, 'Не прошла сверка восстановленного тома')
        return state.snapshot(restored)

    def rollback(self):
        r=self.r
        meta,files=vault.read(self.backup,self.password)
        check(meta['device']==r.identity() and meta['host']==r.host,
              'Резервная копия другого роутера')
        self.meta=meta
        r.base=path_ok(meta['options']['root-dir'])
        self.own()
        if r.exists(self.work+'/committed'):
            check(r.read(self.work+'/committed')==meta['tx'].encode(), 'Проверьте маркер завершения')
            self.committed=True
            self.check_kit(NEW)
            self.healthy(NEW,state.snapshot(files))
            log('0.8b уже зафиксирована. Проверка пройдена.')
            self.cleanup()
            return
        old,new=self.image(OLD)['image_id'],self.image(NEW)['image_id']
        opt=r.wait(lambda row:row is None or row['running']=='true' or row['stopped']=='true' or
                   (row['comment']=='uv08-'+meta['tx'] and row['extracting']!='true'),750)
        if opt and opt['comment']=='uv08-'+meta['tx'] and opt['running']!='true':
            r.remove_failed(meta['tx'])
            opt=None
        if opt:
            check(opt['root-dir']==meta['options']['root-dir'] and opt['image-id'] in (old,new),
                  'Обнаружен посторонний контейнер')
        if opt and opt['image-id']==old:
            # Never reset the live old volume if the cutover did not occur.
            self.restore_kit()
            self.boot(OLD)
            self.healthy(OLD,state.snapshot(files) if meta['phase']=='frozen' else None)
        else:
            check(meta['phase']=='frozen' and files,'Нет подтверждённого снимка тома')
            self.archive(OLD)
            if opt:
                r.stop(new)
            snap=self.restore_volume(files)
            if opt:
                r.remove(new)
            self.restore_kit()
            path=self.archive(OLD)
            log('Возвращаю образ',OLD)
            r.add(path,self.image(OLD),meta['options'],meta['tx'])
            self.boot(OLD)
            self.healthy(OLD,snap)
        log('Восстановлена 0.77b')
        self.cleanup()

    def cleanup(self):
        # Remove only files of this transaction. Never recursively remove a
        # remote directory or another container's tmpfs.
        self.own()
        r=self.r
        for version in (OLD,NEW):
            path=self.spool(version)
            for f in (path,path+'.part'):
                if r.exists(f):
                    r.sf.remove(f)
        if self.meta['ram'] and r.exists(self.ram_name):
            name=self.ram_name
            check(not r.sf.listdir(name),'Посторонние файлы на временном диске')
            r.command(f'''
:local slot [/disk find where slot="{name}" and type="tmpfs" and mount-point="{name}"]
:if ([:len $slot]!=1 || [:len [/container find where extracting=yes]]>0) do={{ :error "busy" }}
/disk remove $slot''')
        known={'target.tar','source.tar','prior.tar','commit.part'}
        for name in kit_files(self.kits[OLD]):
            known.update(('next-'+name,'prior-'+name))
        for name in sorted(known):
            path=self.work+'/'+name
            if r.exists(path) and name!='committed':
                r.sf.remove(path)
        # An interrupted directory cleanup must not strand the migration lock.
        done=self.work+'-done-'+self.meta['tx']
        r.sf.rename(self.work,done)
        if r.exists(done+'/committed'):
            r.sf.remove(done+'/committed')
        r.sf.remove(done+'/transaction')
        r.sf.rmdir(done)

    def recover(self):
        # A dropped SSH reply does not tell us whether the operation ran.
        # Always reread image identity, lock and marker on a fresh connection.
        for attempt in range(4):
            try:
                self.r.connect()
                self.rollback()
                return
            except (OSError, EOFError, RuntimeError, ValueError, router_ssh_error) as err:
                if attempt==3:
                    raise Refused('Откат не подтверждён. Сохраните журнал и запустите --recover. '
                                  + safe_error(err)) from None
                time.sleep(3*(attempt+1))

    def apply(self, *, rehearsal=False):
        self.prepare()
        r=self.r
        vault.write(self.backup,self.password,self.meta,{})
        pending=self.work+'-create-'+self.meta['tx']
        r.sf.mkdir(pending)
        r.put(pending+'/transaction',self.meta['tx'].encode())
        r.sf.rename(pending,self.work)
        try:
            self.own()
            old=self.image(OLD)
            self.archive(OLD)
            target=self.archive(NEW)
            snap=self.checkpoint()
            self.own()
            check(state.snapshot(self.files())['settings']==snap['settings'],'Том изменился после остановки')
            r.remove(old['image_id'])
            target=self.promote_archive(target)
            log('Распаковываю образ 0.8b')
            r.add(target,self.image(NEW),self.meta['options'],self.meta['tx'])
            self.healthy(NEW,snap)
            self.install_kit()
            self.boot(NEW)
            self.healthy(NEW,snap)
            if rehearsal:
                raise TrialFailure('Контрольный отказ после проверки 0.8b')
            r.put(self.work+'/commit.part',self.meta['tx'].encode())
            r.sf.rename(self.work+'/commit.part',self.work+'/committed')
            self.committed=True
        except BaseException as err:
            log('Ошибка перехода.',safe_error(err),'Запускаю автоматический откат.')
            self.recover()
            if self.committed:
                return
            if isinstance(err,TrialFailure):
                log('Контрольный откат прошёл успешно')
                return
            raise Refused('Обновление отменено, 0.77b восстановлена. '+safe_error(err)) from None
        log('Обновление до 0.8b подтверждено. Резервная копия:',self.backup)
        try:
            self.cleanup()
        except Exception as err:
            log('Установлена 0.8b. Остались временные файлы в',self.work,safe_error(err))


class TrialFailure(Refused):
    pass


def safe_error(err):
    if isinstance(err,(Refused,state.StateError,vault.VaultError)):
        return str(err)
    return type(err).__name__


def main():
    parser=argparse.ArgumentParser(description='Universal VPN Core 0.77b → 0.8b. Без флага действия только проверка.')
    parser.add_argument('--host',required=True,help='IPv4-адрес RouterOS в доверенной LAN')
    parser.add_argument('--user',required=True)
    parser.add_argument('--port',type=int,default=22)
    parser.add_argument('--key',type=Path)
    parser.add_argument('--known-hosts',type=Path)
    parser.add_argument('--ask-pass',action='store_true',help='Запросить пароль SSH')
    parser.add_argument('--cache',type=Path,default=Path.home()/'.cache/uvpnc')
    parser.add_argument('--offline',action='store_true',help='Использовать проверенные локальные файлы двух релизов')
    parser.add_argument('--backup',type=Path,help='Путь зашифрованного журнала на компьютере')
    group=parser.add_mutually_exclusive_group()
    group.add_argument('--apply',action='store_true',help='Установить 0.8b с автоматическим откатом')
    group.add_argument('--rehearse',action='store_true',help='Испытать полный переход и намеренно вернуть 0.77b')
    group.add_argument('--recover',action='store_true',help='Восстановить 0.77b после прерванного обновления')
    args=parser.parse_args()
    if args.recover and not args.backup:
        parser.error('Для восстановления укажите --backup')
    if args.ask_pass:
        args.password=getpass.getpass('Пароль SSH: ')
    router=Router(args)
    path=args.backup or Path.cwd()/('uvpnc-'+router.host+'-'+time.strftime('%Y%m%d-%H%M%S')+'.uv08')
    try:
        kits=releases.load(args.cache,offline=args.offline or args.recover)
        write=args.apply or args.rehearse or args.recover
        password=''
        if write:
            log('Журнал восстановления:',path.resolve())
            password=getpass.getpass('Пароль шифрования резервной копии: ')
            check(password and (args.recover or password==getpass.getpass('Повторите пароль: ')),
                  'Пароли не совпадают или пусты')
        job=Migration(router,kits,path,password)
        if args.recover:
            job.recover()
        else:
            router.connect()
            if write:
                job.apply(rehearsal=args.rehearse)
            else:
                job.prepare()
                log('Проверка пройдена. Роутер не изменён.')
    finally:
        router.close()


if __name__=='__main__':
    try:
        main()
    except Exception as exc:
        sys.exit('Ошибка: '+safe_error(exc))
