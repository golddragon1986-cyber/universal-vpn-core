"""Repack the pinned ARM64 Full release with the test panel. No publication."""
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import sys
import tarfile

PIN = "3d83cb14b6d4e5b8d06460f7394ff4354e810ca6ca8290ff23341eae2f289a27"
EPOCH = 1798445398


def digest(b):
    return hashlib.sha256(b).hexdigest()


def encode(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def put(tar, name, data):
    item = tarfile.TarInfo(name)
    item.size, item.mtime = len(data), EPOCH
    tar.addfile(item, io.BytesIO(data))


def pack(base, binary, dest, revision, remote_repo=None):
    if digest(base) != PIN or binary[:6] != b'\x7fELF\x02\x01' or binary[18:20] != b'\xb7\0':
        raise ValueError("Expected 0.92b Full and an ARM64 ELF")
    for marker in (b'/api/native/image-state', b'uvpn-main-image-request'):
        if marker not in binary:
            raise ValueError("Image updater missing")
    label = "0.92b-ax3." + str(revision)
    if remote_repo and not re.fullmatch(r"[a-z0-9][a-z0-9_.-]{0,63}/[a-z0-9][a-z0-9_.-]{0,63}", remote_repo):
        raise ValueError("Expected owner/image for the configured registry")
    with tarfile.open(fileobj=io.BytesIO(base)) as src:
        def read(d):
            return src.extractfile("blobs/sha256/" + d["digest"][7:]).read()
        idx = json.load(src.extractfile('index.json'))
        man = json.loads(read(idx['manifests'][0]))
        cfg = json.loads(read(man['config']))
        body = io.BytesIO()
        count = 0
        with tarfile.open(fileobj=io.BytesIO(read(man["layers"][0]))) as root, \
                tarfile.open(fileobj=body, mode="w", format=tarfile.PAX_FORMAT) as out:
            for item in root:
                if item.name == "usr/local/bin/uvpnc-lab":
                    item.size = len(binary)
                    out.addfile(item, io.BytesIO(binary))
                    count += 1
                else:
                    out.addfile(item, root.extractfile(item) if item.isfile() else None)
            put(out, "usr/local/lib/mihomo-panel/IMAGE_BUILD", (label+"\n").encode())
    if count != 1:
        raise ValueError("Unexpected panel file count")
    cfg['rootfs']['diff_ids'] = ["sha256:" + digest(body.getvalue())]
    labels = cfg['config']['Labels']
    labels.pop('org.opencontainers.image.revision', None)
    labels['org.opencontainers.image.version'] = label
    labels['io.uvpnc.panel.sha256'] = digest(binary)
    cfg['history'][0]['created_by'] = label + (" registry test" if remote_repo else " local USB test")
    blobs = {}

    def set_blob(desc, content):
        h = digest(content)
        desc.update(size=len(content), digest="sha256:" + h)
        blobs[h] = content
        return h

    set_blob(man['layers'][0], gzip.compress(body.getvalue(), compresslevel=6, mtime=0))
    key = set_blob(man['config'], encode(cfg))
    set_blob(idx['manifests'][0], encode(man))
    dest.mkdir(parents=True, exist_ok=True)
    file = dest/(key+'.tar')
    with tarfile.open(file, 'w') as t:
        put(t, 'oci-layout', encode({'imageLayoutVersion': '1.0.0'}))
        put(t, 'index.json', encode(idx))
        for h, data in blobs.items():
            put(t, "blobs/sha256/"+h, data)
    with tarfile.open(file) as t:
        for h in blobs:
            if digest(t.extractfile("blobs/sha256/"+h).read()) != h:
                raise ValueError("OCI digest mismatch")
    entry = dict(build=label, id=key, size=file.stat().st_size, sha=digest(file.read_bytes()))
    if remote_repo:
        entry['remote'] = f"{remote_repo}:{label}"
    file.with_suffix('.json').write_bytes(encode(entry))
    print(label, key, entry['sha'])
    return key


if __name__ == '__main__':
    tar, exe, folder = map(Path, sys.argv[1:4])
    args = sys.argv[4:]
    registry = None
    if args[:1] == ['--registry']:
        if len(args) != 3:
            raise SystemExit("use --registry owner/image revision")
        registry, args = args[1], args[2:]
    for n in args or ['3', '4']:
        last = pack(tar.read_bytes(), exe.read_bytes(), folder, int(n), registry)
    (folder/'catalog.json').write_bytes(encode(dict(target=last)))
