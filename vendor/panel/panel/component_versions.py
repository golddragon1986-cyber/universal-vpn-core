"""Version catalogs are read-only metadata; only explicit install changes binaries."""
import codecs,gzip,hashlib,json,os,platform,re,shutil,subprocess,tarfile,tempfile,threading,time,zipfile
from concurrent.futures import ThreadPoolExecutor, wait
from http.client import IncompleteRead
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request,build_opener,ProxyHandler
from durable_io import write
from storage_space import require, require_many, binary_budget

CACHE=Path('/etc/mihomo/rules/component-versions.json')
LOCK=threading.Lock()
REPOS={'mihomo':'MetaCubeX/mihomo','sing-box':'SagerNet/sing-box','xray':'XTLS/Xray-core'}
PACKAGES={'openvpn':'openvpn','wireguard-tools':'wireguard-tools-wg'}
MAX_BINARY=150_000_000
CATALOG_TIMEOUT=25
# A late socket from a previous check must not spawn unbounded background work.
SOURCES=ThreadPoolExecutor(max_workers=len(REPOS)+1,thread_name_prefix='component-source')

def arch():
    value=platform.machine().lower()
    result={'armv7l':'armv7','armv7':'armv7','aarch64':'arm64','arm64':'arm64','x86_64':'amd64','amd64':'amd64','i386':'386','i686':'386'}.get(value)
    if not result:raise ValueError('Архитектура не поддерживается каталогом версий: '+value)
    return result

def request(url, *, headers=None, timeout=25):
    opener=build_opener(ProxyHandler({'https':'http://127.0.0.1:1080'}))
    defaults={'User-Agent':'VPN-Control-Panel','Accept':'application/vnd.github+json'}
    return opener.open(Request(url,headers={**defaults,**(headers or {})}),timeout=timeout)

def sing_box_abi():
    # A glibc-linked binary can exist and still fail execve(2) with ENOENT on Alpine.
    return 'musl' if platform.system()=='Linux' and any(Path('/lib').glob('ld-musl-*.so.1')) else 'default'


def asset_name(component,version,architecture):
    if component=='mihomo':
        target={'amd64':'amd64-compatible','386':'386','arm64':'arm64','armv7':'armv7'}[architecture]
        return 'mihomo-linux-'+target+'-'+version+'.gz'
    if component=='sing-box':return 'sing-box-'+version.removeprefix('v')+'-linux-'+architecture+'.tar.gz'
    return 'Xray-linux-'+{'armv7':'arm32-v7a','arm64':'arm64-v8a','amd64':'64','386':'32'}[architecture]+'.zip'

def releases(response,deadline=None):
    decoder=json.JSONDecoder();utf8=codecs.getincrementaldecoder('utf-8')();buffer='';started=False;total=0
    while True:
        buffer=buffer.lstrip()
        if not started and buffer:
            if not buffer.startswith('['):raise ValueError('Некорректный каталог релизов')
            buffer=buffer[1:];started=True
        buffer=buffer.lstrip(' \r\n\t,')
        if started and buffer.startswith(']'):return
        if started and buffer:
            try:item,end=decoder.raw_decode(buffer)
            except ValueError:pass
            else:
                buffer=buffer[end:];yield item;continue
        if deadline is not None and time.monotonic()>=deadline:
            raise TimeoutError('GitHub timeout')
        chunk=response.read(65536)
        if not chunk:raise EOFError('Каталог релизов загрузился не полностью')
        total+=len(chunk)
        if total>60_000_000 or len(buffer)>2_000_000:raise ValueError('Каталог релизов слишком большой')
        buffer+=utf8.decode(chunk)

def github_entries(component,stream,deadline):
    architecture=arch();repo=REPOS[component];result=[]
    prefer_musl=component=='sing-box' and sing_box_abi()=='musl'
    for release in releases(stream,deadline):
        version=release.get('tag_name','')
        if release.get('draft') or release.get('prerelease') or not re.fullmatch(r'v?\d+\.\d+(?:\.\d+)?',version):continue
        name=asset_name(component,version,architecture)
        assets={x.get('name'):x for x in release.get('assets',[])}
        if prefer_musl:
            musl=name.removesuffix('.tar.gz')+'-musl.tar.gz'
            if musl in assets:
                name=musl
        asset=assets.get(name)
        if not asset or asset.get('size',MAX_BINARY)>MAX_BINARY:continue
        url=asset.get('browser_download_url','')
        if not url.startswith('https://github.com/'+repo+'/releases/download/'):continue
        digest=asset.get('digest') or ''
        verified=bool(re.fullmatch(r'sha256:[0-9a-f]{64}',digest))
        result.append({'id':'github:'+version,'version':version,'source':'GitHub · '+repo,'installable':verified,'note':'' if verified else 'Нет опубликованного SHA256','url':url,'sha256':digest.removeprefix('sha256:'),'asset':name,'size':asset.get('size',MAX_BINARY)})
    return result

def github_versions(component,previous,etag,deadline):
    # Keep the same 100-release page for both cold and conditional requests.
    url='https://api.github.com/repos/'+REPOS[component]+'/releases?per_page=100'
    headers={'Accept-Encoding':'gzip'}
    if etag and previous:
        headers['If-None-Match']=etag
    for attempt in range(2):
        try:
            with request(url,headers=headers,timeout=8) as response:
                if response.headers.get('Content-Encoding','').lower()=='gzip':
                    with gzip.GzipFile(fileobj=response) as stream:
                        entries=github_entries(component,stream,deadline)
                else:
                    entries=github_entries(component,response,deadline)
                return entries,response.headers.get('ETag')
        except HTTPError as error:
            error.close()
            if error.code==304 and 'If-None-Match' in headers:
                return previous,etag
            if attempt or error.code not in (408,500,502,503,504) or (error.headers or {}).get('Retry-After'):
                raise
        except (OSError,IncompleteRead,EOFError):
            if attempt:
                raise
        if time.monotonic()>=deadline-1:
            raise TimeoutError('GitHub timeout')
        time.sleep(.35)


def alpine_versions():
    import vpn_components as c
    try:
        update=subprocess.run(['apk','update'],capture_output=True,timeout=15)
    except subprocess.TimeoutExpired as exc:
        raise TimeoutError('Репозиторий Alpine не ответил за 15 секунд') from exc
    if update.returncode:
        raise ValueError('Не удалось обновить индексы Alpine')
    installed=c.package_versions(installed=True)
    available=c.package_versions(installed=False)
    packages={**PACKAGES,**{key:package for key,(_,package,_) in c.SYSTEM_PACKAGES.items() if package in installed}}
    return {key:[{'id':'apk:'+v,'version':v,'source':'Alpine · подключённые репозитории',
                  'installable':True,'note':''} for v in available.get(package,[])]
            for key,package in packages.items()}


def local_versions(component):
    import vpn_components as c
    if component=='sing-box' and c.LOCAL_SING_BOX.is_file():
        version=c.run([str(c.LOCAL_SING_BOX),'version'],timeout=5).splitlines()[0].removeprefix('sing-box version ')
        result=[{'id':'installed:'+version,'version':version,'source':'Установленная совместимая сборка','installable':True,'note':'ML-KEM'}]
        path=Path('/etc/mihomo/updates/sing-box/release.json')
        if path.is_file():
            prepared=json.loads(path.read_text())
            result.insert(0,{'id':'prepared:'+prepared['version'],'version':prepared['version'],'source':'Подготовленная совместимая сборка','installable':True,'note':'ML-KEM'})
        return result
    if component=='mihomo':
        version=c.run(['/mihomo','-v'],timeout=5).splitlines()[0].split()[2]
        return [{'id':'installed:'+version,'version':version,'source':'Установленная сборка','installable':True,'note':''}]
    return []

def cached_catalog():
    try:
        data=json.loads(CACHE.read_bytes())
        if isinstance(data,dict) and data.get('architecture')==arch() and isinstance(data.get('items'),dict):
            # The same GitHub response (and ETag) selects a different binary on musl.
            # Pre-ABI catalogs always selected the default asset. Keep other sources.
            if data.get('sing_box_abi','default')!=sing_box_abi() and 'sing-box' in data['items']:
                data['items']['sing-box']=[]
                data.get('etags',{}).pop('sing-box',None)
                data.get('stale',{}).pop('sing-box',None)
                data.setdefault('errors',{})['sing-box']='Сначала проверьте версии'
            return data
    except (OSError,ValueError):
        pass
    return {'architecture':arch(),'checked_at':None,'items':{},'errors':{},'unchecked':True}


def remote_entries(data,key):
    prefix='github:' if key in REPOS else 'apk:'
    return [entry for entry in data['items'].get(key,[]) if entry['id'].startswith(prefix)]


def catalog(refresh=False):
    if not refresh:
        data=cached_catalog()
        for key in data['items']:
            data['items'][key]=local_versions(key)+remote_entries(data,key)
        return data
    with LOCK:
        prior=cached_catalog()
        data={'architecture':arch(),'checked_at':time.strftime('%Y-%m-%d %H:%M:%S'),
              'items':{},'errors':{},'etags':{},'stale':{},'sing_box_abi':sing_box_abi()}
        require_many([('/var/cache/apk',16*1024*1024),(tempfile.gettempdir(),16*1024*1024)],'Обновление каталога приложений')
        deadline=time.monotonic()+CATALOG_TIMEOUT
        jobs={'alpine':SOURCES.submit(alpine_versions)}
        for key in REPOS:
            jobs[key]=SOURCES.submit(github_versions,key,remote_entries(prior,key),
                                     prior.get('etags',{}).get(key),deadline)
        done,pending=wait(jobs.values(),timeout=max(0,deadline-time.monotonic()))
        for task in pending:
            task.cancel()
        for source,task in jobs.items():
            try:
                if task not in done:
                    raise TimeoutError(source+' timeout')
                if source=='alpine':
                    data['items'].update(task.result())
                else:
                    entries,etag=task.result()
                    data['items'][source]=entries
                    if etag:
                        data['etags'][source]=etag
            except Exception as error:
                data['errors'][source]=str(error)[:200] or type(error).__name__
                if source in prior.get('etags',{}):
                    data['etags'][source]=prior['etags'][source]
                keys=(PACKAGES.keys() | (prior['items'].keys() - REPOS.keys())) if source=='alpine' else [source]
                for key in keys:
                    entries=remote_entries(prior,key)
                    data['items'][key]=entries
                    if entries:
                        data['stale'][key]=prior.get('stale',{}).get(key,prior.get('checked_at'))
        for key in REPOS:
            data['items'][key]=local_versions(key)+data['items'][key]
        write(CACHE,json.dumps(data).encode())
        return data

def public_catalog(refresh=False):
    import vpn_components as components
    data=catalog(refresh)
    if data.get('unchecked'):
        return data
    installed = {item['id']: item['version'] for item in components.installed_components() if item['installed']}
    items = {}
    for key, values in data['items'].items():
        current = installed.get(key)
        items[key] = []
        for value in values:
            item = {k:v for k,v in value.items() if k not in ('url','sha256','asset')}
            item['newer'] = bool(current and item.get('installable') and newer_version(item, current))
            items[key].append(item)
        if key in components.SYSTEM_PACKAGES:
            latest = None
            for item in items[key]:
                if item['newer'] and (latest is None or newer_version(item, latest['version'])):
                    latest = item
            if latest is not None:
                items[key].remove(latest)
                items[key].insert(0, latest)
    return {**{k:v for k,v in data.items() if k not in ('routeros','etags','sing_box_abi')}, 'items':items}


def newer_version(item, current):
    candidate = item['version']
    if candidate == current:
        return False
    if item['id'].startswith('apk:'):
        result = subprocess.run(['apk','version','-t',candidate,current], capture_output=True, text=True, timeout=5)
        return result.returncode == 0 and result.stdout.strip() == '>'
    # Stable binary releases use numeric versions. A local rebuild of the
    # same release is treated as a reinstall, regardless of its build suffix.
    def numbers(version):
        match = re.match(r'v?(\d+(?:\.\d+){0,3})', version)
        return tuple(map(int, match[1].split('.'))) if match else ()
    left, right = numbers(candidate), numbers(current)
    return bool(left and right and left + (0,) * (4-len(left)) > right + (0,) * (4-len(right)))

def download(component,item,directory):
    expected=item['sha256']
    if not re.fullmatch('[0-9a-f]{64}',expected):raise ValueError('Нет проверенной контрольной суммы сборки')
    repo=REPOS[component]
    if not item['url'].startswith('https://github.com/'+repo+'/releases/download/'):raise ValueError('Недопустимый источник сборки')
    archive=directory/'release';h=hashlib.sha256();size=0
    with request(item['url']) as source:
      length=source.headers.get('Content-Length','')
      if length.isdecimal() and int(length)>MAX_BINARY:raise ValueError('Слишком большой файл обновления')
      from vpn_components import CATALOG
      estimate=CATALOG.get(component,('', '',80_000_000))[2]
      binary_budget(component,directory,int(length) if length.isdecimal() else int(item.get('size',estimate)),estimate)
      with archive.open('wb') as target:
        while True:
            chunk=source.read(1024*1024)
            if not chunk:break
            size+=len(chunk)
            if size>MAX_BINARY:raise ValueError('Слишком большой файл обновления')
            require(directory,len(chunk),'Скачивание '+component)
            target.write(chunk);h.update(chunk)
    if h.hexdigest()!=expected:raise ValueError('SHA256 загруженного файла не совпадает')
    binary=directory/'binary'
    if component=='mihomo':
        with archive.open('rb') as footer:footer.seek(-4,2);unpacked=int.from_bytes(footer.read(4),'little')
        stream=gzip.open(archive,'rb')
    elif component=='sing-box':
        tar=tarfile.open(archive,'r:gz');members=[x for x in tar.getmembers() if x.isfile() and Path(x.name).name=='sing-box']
        if len(members)!=1 or members[0].size>MAX_BINARY:tar.close();raise ValueError('Некорректный архив sing-box')
        unpacked=members[0].size;stream=tar.extractfile(members[0])
    else:
        zip=zipfile.ZipFile(archive);members=[x for x in zip.infolist() if not x.is_dir() and Path(x.filename).name=='xray']
        if len(members)!=1 or members[0].file_size>MAX_BINARY:zip.close();raise ValueError('Некорректный архив Xray')
        unpacked=members[0].file_size;stream=zip.open(members[0])
    try:
        if unpacked>MAX_BINARY:raise ValueError('Распакованный файл слишком большой')
        binary_budget(component,directory,0,unpacked)
        total=0
        with stream,binary.open('wb') as target:
            while True:
                chunk=stream.read(1024*1024)
                if not chunk:break
                total+=len(chunk)
                if total>MAX_BINARY:raise ValueError('Распакованный файл слишком большой')
                require(directory,len(chunk),'Распаковка '+component)
                target.write(chunk)
    finally:
        stream.close()
        if component=='sing-box':tar.close()
        elif component=='xray':zip.close()
    binary.chmod(0o755)
    return binary

def install(component,selected):
    import vpn_components as c
    if component not in set(REPOS)|set(PACKAGES):raise ValueError('Неизвестный компонент')
    data=catalog();entry=next((x for x in data['items'].get(component,[]) if x['id']==selected),None)
    if not entry or not entry['installable']:raise ValueError('Выберите доступную версию после проверки каталога')
    if component in PACKAGES:
        package=PACKAGES[component];spec=package+'='+entry['version']
        if c.disk_limit() and c.used_bytes()+c.CATALOG[component][2]>c.disk_limit():raise ValueError('Недостаточно места в лимите диска')
        reserve=c.CATALOG[component][2]
        require_many([('/',reserve),(tempfile.gettempdir(),reserve)],'Установка '+component)
        c.run(['apk','add','--no-cache','--upgrade',spec])
        c.run(['apk','fix','--no-cache','--reinstall',package])
        return 'Установлена версия '+entry['version']+' компонента '+c.CATALOG[component][0]+'. Конфигурация сохранена'
    if selected.startswith('prepared:'):
        from sing_box_update import update
        return update(force=True)
    if selected.startswith('installed:'):
        binary=Path('/mihomo') if component=='mihomo' else c.LOCAL_SING_BOX
        from component_binary import install_binary
        return install_binary(component,binary,entry['version'])
    estimate=c.CATALOG.get(component,('', '',80_000_000))[2]
    binary_budget(component,tempfile.gettempdir(),int(entry.get('size',estimate)),estimate)
    with tempfile.TemporaryDirectory(prefix='component-release-') as temp:
        binary=download(component,entry,Path(temp))
        from component_binary import install_binary
        return install_binary(component,binary,entry['version'])
