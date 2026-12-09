"""Build clean RouterOS release artifacts from verified 0.45b OCI images."""
import argparse
import copy
import gzip
import hashlib
import io
import json
import re
import subprocess
import tarfile
from datetime import datetime, timezone
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'version/0.45b/universal-vpn'
PANEL = ROOT / 'vendor/panel'
PREFIX = 'usr/local/lib/mihomo-panel/'
ROUTER_SCRIPTS = ('01-install.rsc', '02-enable-routing.rsc', '03-disable-routing.rsc', '04-uninstall.rsc')
PANEL_FILES = {'.py', '.js', '.html', '.css', '.sh'}
PANEL_ASSETS = {'vpn-flags.json', 'pyyaml-6.0.4.pyz'}
IMAGE_VERSION = '0.65b'
TELEGRAM_SOURCE = {
    'name': 'telegram-ip', 'kind': 'mrs', 'behavior': 'ipcidr',
    'url': 'https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/telegram.mrs',
}
LOCAL_DATA_SUFFIXES = {'.dat', '.mrs', '.mmdb', '.srs', '.sqlite', '.sqlite3', '.domains',
                       '.log', '.bak', '.backup'}


def json_bytes(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + '\n').encode()


def sha(content):
    return hashlib.sha256(content).hexdigest()


def blob_name(digest):
    algorithm, value = digest.split(':', 1)
    if algorithm != 'sha256' or not re.fullmatch(r'[0-9a-f]{64}', value):
        raise ValueError(f'Unsupported OCI digest: {digest}')
    return f'blobs/sha256/{value}'


def read_blob(archive, reference):
    data = archive.extractfile(blob_name(reference['digest'])).read()
    if len(data) != reference['size'] or 'sha256:' + sha(data) != reference['digest']:
        raise ValueError('OCI descriptor does not match the blob')
    return data


def update_blob(reference, data):
    reference.update(digest='sha256:' + sha(data), size=len(data))


def archive_bytes(entries, *, compressed=False):
    tar_bytes = io.BytesIO()
    with tarfile.open(fileobj=tar_bytes, mode='w', format=tarfile.GNU_FORMAT) as archive:
        for name, payload, mode in entries:
            append(archive, name, payload, mode)
    raw = tar_bytes.getvalue()
    return gzip.compress(raw, mtime=0) if compressed else raw


def append(archive, name, payload, mode=0o644):
    member = tarfile.TarInfo(name)
    member.size = len(payload)
    member.mode = mode
    member.uid = member.gid = 0
    member.uname = member.gname = 'root'
    archive.addfile(member, io.BytesIO(payload))


def panel_files():
    files = {}
    for path in sorted((PANEL / 'panel').iterdir()):
        if path.is_file() and (path.suffix in PANEL_FILES or path.name in PANEL_ASSETS):
            files[path.name] = (path.read_bytes(), 0o755 if path.suffix == '.sh' else 0o644)
    for name, (payload, mode) in files.items():
        if mode == 0o755:
            files[name] = (payload.replace(b'\r\n', b'\n'), mode)
    return files


def clean_seed(*, base=BASE):
    sources_path = 'default-state/geodata/sources.json'
    with tarfile.open(base / 'SEED-STATE.tgz', 'r:gz') as archive:
        catalog = json.load(archive.extractfile(sources_path))
    sources = {
        key: {**{field: source[field] for field in ('name', 'kind', 'behavior', 'url')}, 'scenario_created': True}
        for key, source in catalog.items() if source['url'].startswith('https://')
    }
    telegram_id = sha(b'uvpnc-builtin-telegram-ip')[:32]
    sources[telegram_id] = {**TELEGRAM_SOURCE, 'scenario_created': True}
    return {
        'default-services.json': (PANEL / 'default-services.json').read_bytes(),
        sources_path: json_bytes(sources),
    }


def build_image(source, destination, replacements, image_version, created, source_commit):
    with tarfile.open(source, 'r:') as outer:
        layout = outer.extractfile('oci-layout').read()
        index = json.load(outer.extractfile('index.json'))
        if len(index['manifests']) != 1:
            raise ValueError('Expected exactly one platform')
        descriptor = index['manifests'][0]
        manifest = json.loads(read_blob(outer, descriptor))
        if len(manifest['layers']) != 1:
            raise ValueError('Expected exactly one base layer')
        layer = manifest['layers'][0]
        config = json.loads(read_blob(outer, manifest['config']))
        base_layer = read_blob(outer, layer)

    raw = io.BytesIO()
    with tarfile.open(fileobj=io.BytesIO(base_layer), mode='r:gz') as original, \
         tarfile.open(fileobj=raw, mode='w', format=tarfile.GNU_FORMAT) as updated:
        for member in original:
            name = member.name
            if name in replacements or (not member.isdir() and name.startswith(
                    (PREFIX + 'panel/', PREFIX + 'default-state/', PREFIX + 'default-domains/', 'etc/mihomo/'))):
                continue
            if member.isfile():
                with original.extractfile(member) as content:
                    updated.addfile(copy.copy(member), content)
            else:
                updated.addfile(copy.copy(member))
        for name, (content, mode) in sorted(replacements.items()):
            append(updated, name, content, mode)

    raw_layer = raw.getbuffer()
    new_layer = gzip.compress(raw_layer, mtime=0)
    config['rootfs']['diff_ids'] = ['sha256:' + sha(raw_layer)]
    config['created'] = created
    labels = config['config'].setdefault('Labels', {})
    labels['org.opencontainers.image.version'] = image_version
    labels['org.opencontainers.image.revision'] = source_commit
    config_bytes = json_bytes(config)
    update_blob(manifest['config'], config_bytes)
    update_blob(layer, new_layer)
    manifest_bytes = json_bytes(manifest)
    update_blob(descriptor, manifest_bytes)

    with tarfile.open(destination, 'w', format=tarfile.GNU_FORMAT) as outer:
        for name, content in (
            ('oci-layout', layout), ('index.json', json_bytes(index)),
            (blob_name(descriptor['digest']), manifest_bytes),
            (blob_name(manifest['config']['digest']), config_bytes),
            (blob_name(layer['digest']), new_layer),
        ):
            append(outer, name, content)

    with tarfile.open(destination, 'r:') as outer:
        verified = json.load(outer.extractfile('index.json'))['manifests'][0]
        manifest = json.loads(read_blob(outer, verified))
        config = json.loads(read_blob(outer, manifest['config']))
        compressed = read_blob(outer, manifest['layers'][0])
        assert config['rootfs']['diff_ids'] == ['sha256:' + sha(gzip.decompress(compressed))]
        assert config['config']['Labels']['org.opencontainers.image.version'] == image_version
        assert config['config']['Labels']['org.opencontainers.image.revision'] == source_commit
        with tarfile.open(fileobj=io.BytesIO(compressed), mode='r:gz') as built:
            for name, (payload, _) in replacements.items():
                assert built.extractfile(name).read() == payload, name
            assert json.load(built.extractfile(PREFIX + 'default-services.json')) == []
            for member in built:
                if member.isdir():
                    continue
                assert not member.name.startswith(('etc/mihomo/', 'var/log/', PREFIX + 'default-domains/')), member.name
                assert Path(member.name).suffix.lower() not in LOCAL_DATA_SUFFIXES, member.name
                if member.name.startswith(PREFIX + 'default-state/'):
                    assert member.name in replacements, member.name
    return {'size': destination.stat().st_size, 'sha256': sha(destination.read_bytes()),
            'platform': verified['platform']}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path)
    parser.add_argument('--public', action='store_true', help='include the release notes and GitHub installer')
    parser.add_argument('--base', type=Path, default=BASE, help='directory containing the verified 0.45b inputs')
    parser.add_argument('--version', default=IMAGE_VERSION, help='version of the output images')
    parser.add_argument('--panel-version', help='override the bundled panel version')
    parser.add_argument('--mihomo-dir', type=Path, help='directory containing mihomo-arm64 and mihomo-armv7 executables')
    args = parser.parse_args()
    output = args.output.resolve()
    base = args.base.resolve()
    output.mkdir(parents=True, exist_ok=False)

    image_version = args.version
    panel_version = args.panel_version or (ROOT / 'version/panel/VERSION').read_text(encoding='ascii').strip()
    created = datetime.now(timezone.utc).isoformat()
    source_commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    panel = panel_files()
    bundle_manifest = {'version': panel_version, 'files': [
        {'name': name, 'size': len(payload), 'sha256': sha(payload), 'mode': mode}
        for name, (payload, mode) in panel.items()
    ]}
    entries = [('panel/panel-release.json', json_bytes(bundle_manifest), 0o644)]
    entries.extend((f'panel/{name}', payload, mode) for name, (payload, mode) in panel.items())
    bundle = archive_bytes(entries, compressed=True)
    (output / 'panel.tar.gz').write_bytes(bundle)
    seed = clean_seed(base=base)
    seed['default-state/panel-version.json'] = json_bytes(
        {'version': panel_version, 'tag': f'v{image_version}', 'sha256': sha(bundle)}
    )
    (output / 'SEED-STATE.tgz').write_bytes(archive_bytes(
        [(name, data, 0o644) for name, data in sorted(seed.items())], compressed=True
    ))
    replacements = {PREFIX + 'panel/' + name: value for name, value in panel.items()}
    replacements.update({PREFIX + name: (payload, 0o644) for name, payload in seed.items()})
    for name, mode in (('initialize.py', 0o644), ('entrypoint.sh', 0o755), ('default-config.yaml', 0o644)):
        replacements[PREFIX + name] = ((PANEL / name).read_bytes().replace(b'\r\n', b'\n'), mode)
    replacements[PREFIX + 'VERSION'] = ((image_version + '\n').encode(), 0o644)

    verified = {}
    sums = {}
    for line in (base / 'SHA256SUMS').read_text(encoding='ascii').splitlines():
        digest, name = line.split(maxsplit=1)
        sums[name.strip()] = digest
    for arch, machine in (('arm64', 183), ('armv7', 40)):
        name = f'universal-vpn-core-{arch}.tar'
        if sha((base / name).read_bytes()) != sums[name]:
            raise ValueError('Invalid base image checksum: ' + name)
        image_files = replacements.copy()
        if args.mihomo_dir:
            core = (args.mihomo_dir / f'mihomo-{arch}').read_bytes()
            elf_class = 2 if arch == 'arm64' else 1
            if core[:6] != b'\x7fELF' + bytes((elf_class, 1)) or int.from_bytes(core[18:20], 'little') != machine:
                raise ValueError(f'Invalid Mihomo ELF architecture for {arch}')
            image_files['mihomo'] = (core, 0o755)
        verified[arch] = build_image(base / name, output / name, image_files, image_version, created, source_commit)
        if args.mihomo_dir:
            verified[arch]['mihomo_sha256'] = sha(core)
        print(arch, verified[arch]['sha256'], flush=True)

    for name in ROUTER_SCRIPTS:
        script = (base / name).read_text(encoding='utf-8-sig')
        if name == '01-install.rsc':
            client_access = ('    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan '
                             'src-address-list=$clients protocol=tcp dst-port=9091,9090,1080 action=accept comment=$tag')
            panel_access = ('    /ip firewall filter add chain=uvpn-main-in in-interface-list=$lan '
                            'dst-address=172.31.41.2 protocol=tcp dst-port=9091 connection-state=new '
                            'connection-nat-state=dstnat action=accept comment=$tag')
            panel_forward = 'chain=dstnat in-interface-list=$lan src-address-list=$clients dst-address=$localIp protocol=tcp dst-port=19091'
            if script.count(client_access) != 1 or script.count(panel_forward) != 1:
                raise ValueError('Expected one RouterOS panel filter and port-forward template')
            script = script.replace(client_access, panel_access + '\n' + client_access)
            script = script.replace(panel_forward, panel_forward.replace('src-address-list=$clients ', ''))
        if name == '04-uninstall.rsc':
            marker = ':local policyTag "uvpn-main: client policy"'
            cleanup = ':foreach id in=[/ip firewall address-list find where list="uvpn-main-direct-destinations" and comment=$policyTag] do={ /ip firewall address-list remove $id }'
            if script.count(marker) != 1:
                raise ValueError('Expected one RouterOS uninstall policy section')
            script = script.replace(marker, marker + '\n' + cleanup)
        (output / name).write_text(script, encoding='utf-8', newline='\n')
    if args.public:
        docs = ROOT / 'version' / image_version / 'universal-vpn'
        for path in (docs / 'README.md', docs / 'README.html', docs / 'CHANGELOG.md',
                     ROOT / 'scripts/install-latest.rsc'):
            (output / path.name).write_text(path.read_text(encoding='utf-8'), encoding='utf-8', newline='\n')

    metadata = {'version': image_version, 'panel_version': panel_version, 'source_commit': source_commit,
                'created': created, 'base_version': '0.45b', 'architectures': verified,
                'vpn_profiles': 0, 'subscriptions': 0, 'custom_balancers': 0, 'local_geodata_files': 0,
                'release': image_version if args.public else 'local'}
    (output / 'BUILD-INFO.json').write_bytes(json_bytes(metadata))
    (output / 'SHA256SUMS').write_text(''.join(f'{sha(path.read_bytes())}  {path.name}\n'
                                             for path in sorted(output.iterdir())), encoding='ascii', newline='\n')


if __name__ == '__main__':
    main()
