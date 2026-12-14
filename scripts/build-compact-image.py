#!/usr/bin/env python3
"""Build a testable small RouterOS ARM64 image from a verified clean release."""
import argparse
import copy
import gzip
import hashlib
import io
import json
import lzma
import re
import subprocess
import tarfile
import tempfile
from pathlib import Path


IMAGE = 'universal-vpn-core-arm64.tar'
PANEL = 'usr/local/lib/mihomo-panel/'
PANEL_CODE = PANEL + 'panel/'
PANEL_VERSION = PANEL + 'default-state/panel-version.json'
SHARED_ENTRY = '/dev/shm/uvpnc-mihomo/mihomo'
BLOCK = 4096
ROUTER_SCRIPTS = ('01-install.rsc', '02-enable-routing.rsc', '03-disable-routing.rsc', '04-uninstall.rsc')
RAM_GEODAT_MODULES = (
    'profile_geodata_cache.py',
    'profile_geosite.py',
    'quick_report.py',
    'vpn_happ_geoip.py',
    'vpn_profile_runtime.py',
)
SOURCE_URL = 'https://github.com/golddragon1986-cyber/universal-vpn-core'
GO_LIMIT = re.compile(rb'''((?:"GOMEMLIMIT"|'GOMEMLIMIT')\s*:\s*["'])\d+MiB(["'])''')
GO_LIMIT_SH = re.compile(rb'\bGOMEMLIMIT=\d+MiB\b')


def sha(data):
    return hashlib.sha256(data).hexdigest()


def json_bytes(data):
    return (json.dumps(data, sort_keys=True, indent=2) + '\n').encode()


def blob_name(digest):
    if not re.fullmatch(r'sha256:[0-9a-f]{64}', digest):
        raise ValueError(f'Unsupported OCI descriptor: {digest}')
    return 'blobs/' + digest.replace(':', '/')


def read_blob(archive, reference):
    with archive.extractfile(blob_name(reference['digest'])) as stream:
        raw = stream.read()
    if reference['size'] != len(raw) or reference['digest'] != 'sha256:' + sha(raw):
        raise ValueError('OCI descriptor does not match the blob')
    return raw


def descriptor(reference, payload):
    return {**reference, 'digest': 'sha256:' + sha(payload), 'size': len(payload)}


def append(archive, name, data, mode=0o644):
    member = tarfile.TarInfo(name)
    member.size = len(data)
    member.mode = mode
    member.uname = member.gname = 'root'
    archive.addfile(member, io.BytesIO(data))


def verify_elf(payload, arch='arm64'):
    elf_class, machine = {'arm64': (2, 183), 'armv7': (1, 40)}[arch]
    if (payload[:6] != b'\x7fELF' + bytes([elf_class, 1])
            or int.from_bytes(payload[18:20], 'little') != machine):
        raise ValueError(f'Expected a Linux {arch} executable')


def pack_core(core, upx, packed_core, *, flags=('-9', '--lzma'), arch='arm64'):
    """Pack an ARM binary and require an exact round trip before embedding it."""
    verify_elf(core, arch)
    version = subprocess.check_output([str(upx), '--version'], text=True).splitlines()[0]
    with tempfile.TemporaryDirectory(prefix='uvpnc-upx-') as name:
        work = Path(name)
        original = work / 'mihomo'
        packed = work / 'mihomo.upx'
        restored = work / 'mihomo.restored'
        original.write_bytes(core)
        if packed_core is None:
            subprocess.run([str(upx), *flags, '-o', str(packed), str(original)], check=True)
        else:
            packed.write_bytes(packed_core.read_bytes())
        subprocess.run([str(upx), '-t', str(packed)], check=True)
        subprocess.run([str(upx), '-d', '-o', str(restored), str(packed)], check=True)
        if restored.read_bytes() != core:
            raise ValueError('UPX decompression did not reproduce the original executable bytes')
        result = packed.read_bytes()
    verify_elf(result, arch)
    if len(result) >= len(core):
        raise ValueError('UPX did not reduce executable size')
    return result, version


def clean_source(members):
    for member in members:
        if member.name.startswith('/') or '..' in Path(member.name).parts:
            raise ValueError(f'Unexpected path in the source image: {member.name}')
        if member.isdir():
            continue
        if member.name.startswith(('etc/mihomo/', 'var/log/', PANEL + 'default-domains/')):
            raise ValueError('Compact build requires an empty release image')
        if Path(member.name).name in {'managed-proxies.json', '.subscription-hwid', 'routing-settings.json'}:
            raise ValueError('Compact build requires a source without saved settings')
        if member.name.lower().endswith(('.dat', '.mrs', '.mmdb', '.srs', '.sqlite', '.sqlite3')):
            raise ValueError('Compact source image contains a downloaded database')


def substitute(raw, before, after):
    if b'\r\n' in raw:
        before = before.replace(b'\n', b'\r\n')
        after = after.replace(b'\n', b'\r\n')
    if raw.count(before) != 1:
        raise ValueError(f'Could not locate shared-runtime integration: {before!r}')
    return raw.replace(before, after)


def shared_integration(name, raw):
    if name == PANEL + 'entrypoint.sh':
        return substitute(raw, b'python3 "$PACKAGE/initialize.py"',
                          b'python3 "$PACKAGE/shared_core.py"\npython3 "$PACKAGE/initialize.py"')
    if name == PANEL_CODE + 'component_binary.py':
        raw = substitute(raw, b"    require(destination.parent,candidate.stat().st_size+(destination.stat().st_size if destination.exists() else 0),",
                         b"    shared_target = '/dev/shm/uvpnc-mihomo/mihomo'\n"
                         b"    shared_link = destination.is_symlink() and os.readlink(destination) == shared_target\n"
                         b"    old_size = destination.stat().st_size if destination.exists() and not shared_link else 0\n"
                         b"    require(destination.parent,candidate.stat().st_size+old_size,")
        raw = substitute(raw, b'        if existed:shutil.copy2(destination,old)',
                         b'        if existed:\n'
                         b'            if shared_link:\n'
                         b'                old.symlink_to(shared_target)\n'
                         b'            else:\n'
                         b'                shutil.copy2(destination,old)')
        raw = substitute(raw, b'    return component+',
                         b"    if shared_link:\n"
                         b"        Path(shared_target).unlink(missing_ok=True)\n"
                         b"    return component+")
    if name == PANEL_CODE + 'vpn_profile_runtime.py':
        raw = substitute(raw, b'        if Path(executable) != Path(_binary()).resolve() or arguments != expected:',
                         b'        managed = {Path(_binary()).resolve(), Path("/dev/shm/uvpnc-mihomo/mihomo")}\n'
                         b'        if Path(executable) not in managed or arguments != expected:')
        raw = substitute(raw, b'    sources = model.get("geo_sources")\n    assets = _geo_assets(model)',
                         b'    executable = Path(_binary()).stat()\n'
                         b'    snapshot["binary"] = [executable.st_dev, executable.st_ino, executable.st_mtime_ns]\n'
                         b'    sources = model.get("geo_sources")\n    assets = _geo_assets(model)')
    return raw


def ram_geodat_overlay():
    panel = Path(__file__).resolve().parents[1] / 'vendor/panel/panel'
    return {
        PANEL_CODE + name: (panel / name).read_bytes().replace(b'\r\n', b'\n')
        for name in RAM_GEODAT_MODULES
    }


def layer_entries(layer, core, *, shared=None, panel_overlay=None):
    with tarfile.open(fileobj=io.BytesIO(layer), mode='r:gz') as source:
        members = source.getmembers()
        clean_source(members)
        if len({member.name for member in members}) != len(members):
            raise ValueError('The source layer contains duplicate paths')
        if 'mihomo' not in {member.name for member in members if member.isfile()}:
            raise ValueError('The source layer contains no Mihomo executable')
        panel_files = {}
        changes = {}
        panel_overlay = dict(panel_overlay or {})
        memory_limits_removed = 0
        for member in members:
            if not member.isfile() or not (member.name.startswith(PANEL_CODE) or member.name == PANEL + 'entrypoint.sh'):
                continue
            with source.extractfile(member) as stream:
                raw = stream.read()
            updated = panel_overlay.pop(member.name, raw)
            if member.name.endswith('.py'):
                updated, removed = GO_LIMIT.subn(rb'\1off\2', updated)
                memory_limits_removed += removed
            elif member.name.endswith('.sh'):
                updated, removed = GO_LIMIT_SH.subn(b'GOMEMLIMIT=off', updated)
                memory_limits_removed += removed
            if shared:
                updated = shared_integration(member.name, updated)
            if updated != raw:
                if member.name.endswith('.py'):
                    compile(updated, member.name, 'exec')
                changes[member.name] = updated
            if member.name.startswith(PANEL_CODE):
                panel_files[member.name.removeprefix(PANEL_CODE)] = updated, member.mode
        if not memory_limits_removed:
            raise ValueError('Could not locate application Go soft memory limits')
        # Include new modules in the same manifest as the replacements.
        for name, payload in panel_overlay.items():
            compile(payload, name, 'exec')
            panel_files[name.removeprefix(PANEL_CODE)] = payload, 0o644
        # Mark the exact packaged panel contents in the local version history.
        with source.extractfile(PANEL_VERSION) as stream:
            panel_version = json.load(stream)
        manifest = {'version': panel_version['version'], 'files': [
            {'name': name, 'size': len(raw), 'sha256': sha(raw), 'mode': mode}
            for name, (raw, mode) in sorted(panel_files.items())
        ]}
        panel_version['sha256'] = sha(json_bytes(manifest))
        changes[PANEL_VERSION] = json_bytes(panel_version)
        if shared:
            launcher = Path(__file__).with_name('shared-core-launcher.py').read_bytes()
            compile(launcher, 'shared_core.py', 'exec')
            extra = {PANEL + 'mihomo.xz': core, PANEL + 'mihomo-xz.json': json_bytes(shared),
                     PANEL + 'shared_core.py': launcher}
            if set(extra) & {member.name for member in members}:
                raise ValueError('The source layer already contains a shared-executable payload')
        else:
            changes['mihomo'] = core
            extra = {}
        extra.update(panel_overlay)
        raw_layer = io.BytesIO()
        with tarfile.open(fileobj=raw_layer, mode='w', format=tarfile.GNU_FORMAT) as output:
            for original in members:
                new = copy.copy(original)
                if shared and new.name == 'mihomo':
                    new.type, new.linkname, new.mode, new.size = tarfile.SYMTYPE, SHARED_ENTRY, 0o777, 0
                    output.addfile(new)
                elif new.name in changes:
                    payload = changes[new.name]
                    new.size = len(payload)
                    output.addfile(new, io.BytesIO(payload))
                elif new.isfile():
                    with source.extractfile(original) as stream:
                        output.addfile(new, stream)
                else:
                    output.addfile(new)
            for name, payload in extra.items():
                append(output, name, payload)
        return raw_layer.getvalue(), panel_version, sorted(changes.keys() | extra.keys() | {'mihomo'})


def inspect_layer(raw, *, shared=False):
    with tarfile.open(fileobj=io.BytesIO(raw), mode='r:') as archive:
        members = archive.getmembers()
        clean_source(members)
        names = {member.name for member in members}
        for path in ('mihomo', 'bin/sh', 'usr/local/bin/mihomo', 'usr/bin/python3',
                     'sbin/apk', PANEL + 'entrypoint.sh', PANEL_CODE + 'manage_ru_blocked.py'):
            if path not in names:
                raise ValueError(f'Compact layer lost a required file: {path}')
        core = archive.getmember('mihomo')
        if shared:
            if not core.issym() or core.linkname != SHARED_ENTRY:
                raise ValueError('The shared Mihomo entry does not resolve to the planned tmpfs path')
        elif not core.isfile() or not core.mode & 0o111:
            raise ValueError('Mihomo is no longer executable')
        regular = sum(m.size for m in members if m.isfile())
        allocated = sum((m.size + BLOCK - 1) // BLOCK * BLOCK for m in members if m.isfile())
        # Include directory entries, and long symlinks not stored in the inode.
        allocated += BLOCK * sum(m.isdir() or (m.issym() and len(m.linkname) > 60) for m in members)
        return regular, allocated


def install_scripts(release):
    if not all((release / name).is_file() for name in ROUTER_SCRIPTS):
        return {}
    checksums = {}
    for line in (release / 'SHA256SUMS').read_text(encoding='ascii').splitlines():
        digest, name = line.split(maxsplit=1)
        if name in ROUTER_SCRIPTS:
            if name in checksums:
                raise ValueError(f'Duplicate checksum for RouterOS script: {name}')
            checksums[name] = digest
    scripts = {name: (release / name).read_bytes() for name in ROUTER_SCRIPTS}
    for name, script in scripts.items():
        if sha(script) != checksums.get(name):
            raise ValueError(f'RouterOS source script SHA-256 does not match: {name}')
    limits = b' memory-high=160M memory-max=200M'
    start = scripts[ROUTER_SCRIPTS[0]]
    if start.count(limits) != 1 or start.count(b'memory-high=') != 1 or start.count(b'memory-max=') != 1:
        raise ValueError('Expected exactly one pair of memory limits in the RouterOS installer')
    unlimited = b' memory-high=unlimited memory-max=unlimited'
    scripts[ROUTER_SCRIPTS[0]] = start.replace(limits, unlimited, 1)
    return scripts


def write_kit(work, layout, index, config, payloads, result, scripts):
    work.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.uvpnc-compact-', dir=work.parent) as temp:
        staged = Path(temp)
        image = staged / IMAGE
        with tarfile.open(image, mode='w', format=tarfile.GNU_FORMAT) as archive:
            append(archive, 'oci-layout', layout)
            append(archive, 'index.json', json_bytes(index))
            for payload in payloads:
                append(archive, blob_name('sha256:' + sha(payload)), payload)
        with tarfile.open(image, mode='r:') as archive:
            reference, = json.load(archive.extractfile('index.json'))['manifests']
            manifest = json.loads(read_blob(archive, reference))
            checked = json.loads(read_blob(archive, manifest['config']))
            layer = read_blob(archive, manifest['layers'][0])
            if (reference != index['manifests'][0]
                    or checked != config
                    or checked['rootfs']['diff_ids'] != ['sha256:' + sha(gzip.decompress(layer))]):
                raise ValueError('Compact archive verification failed')
        with image.open('rb') as stream:
            result['image_sha256'] = hashlib.file_digest(stream, 'sha256').hexdigest()
        result['image_bytes'] = image.stat().st_size
        meta = json_bytes(result)
        (staged / 'BUILD-INFO.json').write_bytes(meta)
        sums = {'BUILD-INFO.json': sha(meta), IMAGE: result['image_sha256']}
        for name, script in scripts.items():
            (staged / name).write_bytes(script)
            sums[name] = sha(script)
        (staged / 'SHA256SUMS').write_text(''.join(f'{value}  {name}\n' for name, value in sorted(sums.items())),
                                            encoding='ascii', newline='\n')
        if work.exists():
            raise FileExistsError(work)
        staged.rename(work)


def build(release, work, upx, packed_core, max_bytes, *, shared_xz=None, ram_geodat=False):
    if work.exists():
        raise FileExistsError(work)
    if ram_geodat and not shared_xz:
        raise ValueError('The RAM GeoDAT variant requires the shared Mihomo XZ payload')
    scripts = install_scripts(release)
    info = json.loads((release / 'BUILD-INFO.json').read_bytes())
    original_hash = info['architectures']['arm64']['sha256']
    with (release / IMAGE).open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != original_hash:
            raise ValueError('ARM64 source image SHA-256 does not match BUILD-INFO.json')
    with tarfile.open(release / IMAGE, mode='r:') as archive:
        layout = archive.extractfile('oci-layout').read()
        index = json.load(archive.extractfile('index.json'))
        reference, = index['manifests']
        manifest = json.loads(read_blob(archive, reference))
        layer_reference, = manifest['layers']
        config = json.loads(read_blob(archive, manifest['config']))
        if config['architecture'] != 'arm64' or config['os'] != 'linux':
            raise ValueError('Not a Linux ARM64 OCI image')
        layer = read_blob(archive, layer_reference)
    with tarfile.open(fileobj=io.BytesIO(layer), mode='r:gz') as archive:
        core = archive.extractfile('mihomo').read()
    if sha(core) != info['architectures']['arm64']['mihomo_sha256']:
        raise ValueError('Mihomo source does not match the release SHA-256')

    if shared_xz:
        packed = shared_xz.read_bytes()
        if lzma.decompress(packed, format=lzma.FORMAT_XZ) != core or len(packed) >= len(core):
            raise ValueError('XZ payload does not reproduce the source Mihomo ELF')
        shared = {'sha256': sha(core), 'size': len(core)}
        variant, codec = 'compact-xz-shared', {'compression': 'xz', 'mihomo_runtime': SHARED_ENTRY,
                                               'mihomo_original_sha256': shared['sha256']}
    else:
        packed, tool_version = pack_core(core, upx, packed_core)
        shared = None
        variant, codec = 'compact-upx', {'upx': tool_version}
    panel_overlay = ram_geodat_overlay() if ram_geodat else {}
    raw, panel_version, changes = layer_entries(layer, packed, shared=shared, panel_overlay=panel_overlay)
    regular, allocated = inspect_layer(raw, shared=bool(shared))
    if allocated > max_bytes:
        raise ValueError(f'Estimated rootfs uses {allocated / 1024**2:.2f} MiB, maximum {max_bytes / 1024**2:.2f} MiB')

    settings = config['config']
    settings['Env'] = [item for item in settings.get('Env', ()) if not item.startswith('GOMEMLIMIT=')]
    settings['Env'].append('GOMEMLIMIT=off')
    labels = settings.setdefault('Labels', {})
    if ram_geodat:
        variant += '-geo-ram'
        settings['Env'].append('UVPNC_RAM_GEODAT=1')
        labels['org.opencontainers.image.source'] = SOURCE_URL
    labels['com.uvpnc.variant'] = variant
    config['rootfs']['diff_ids'] = ['sha256:' + sha(raw)]
    compressed = gzip.compress(raw, compresslevel=9, mtime=0)
    config_bytes = json_bytes(config)
    manifest['config'] = descriptor(manifest['config'], config_bytes)
    manifest['layers'] = [descriptor(layer_reference, compressed)]
    manifest_bytes = json_bytes(manifest)
    index['manifests'] = [descriptor(reference, manifest_bytes)]
    result = {
        'version': info['version'], 'panel_version': panel_version['version'], 'variant': variant,
        'source_commit': info['source_commit'], 'source_image_sha256': original_hash,
        'image': IMAGE, 'oci_manifest_digest': index['manifests'][0]['digest'],
        'oci_config_digest': manifest['config']['digest'], 'oci_layer_digest': manifest['layers'][0]['digest'],
        'rootfs_regular_bytes': regular, 'rootfs_allocated_estimate_bytes': allocated,
        'rootfs_tar_bytes': len(raw), 'memory_go_target': 'off', **codec,
        'mihomo_original_bytes': len(core), 'mihomo_packed_bytes': len(packed),
        'mihomo_packed_sha256': sha(packed), 'panel_package_manifest_sha256': panel_version['sha256'],
        'changed_image_files': changes,
    }
    write_kit(work, layout, index, config, (config_bytes, manifest_bytes, compressed), result, scripts)
    print(json.dumps({key: value for key, value in result.items() if not isinstance(value, list)}, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('release', type=Path, help='verified clean universal-vpn release directory')
    parser.add_argument('output', type=Path, help='new destination directory')
    packing = parser.add_mutually_exclusive_group(required=True)
    packing.add_argument('--upx', type=Path, help='path to the approved UPX executable')
    packing.add_argument('--shared-xz', type=Path, help='exact source ELF in XZ format for shared tmpfs execution')
    parser.add_argument('--packed-core', type=Path, help='optional previously packed core, verified by decompression')
    parser.add_argument('--ram-geodat', action='store_true', help='include the RAM GeoDAT converter from this checkout')
    parser.add_argument('--max-mib', type=int, default=75, help='maximum estimated ext4 space for rootfs')
    args = parser.parse_args()
    if args.shared_xz and args.packed_core:
        parser.error('--packed-core requires --upx')
    if args.ram_geodat and not args.shared_xz:
        parser.error('--ram-geodat requires --shared-xz')
    build(args.release.resolve(), args.output.resolve(), args.upx.resolve() if args.upx else None,
          args.packed_core, args.max_mib * 1024**2, shared_xz=args.shared_xz, ram_geodat=args.ram_geodat)


if __name__ == '__main__':
    main()
