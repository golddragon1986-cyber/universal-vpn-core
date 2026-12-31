"""Pin the original installation files. Do not fetch code on the router."""
import gzip
import hashlib
import json
from pathlib import Path
import re
if __package__:
    from . import profile_render as profile
else:
    import profile_render as profile

ROOT = Path(__file__).resolve().parents[3]
STEPS = ("02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc")
VERSIONS = ("0.91b", "0.92b", "0.93b", "0.94b", "0.95rc", "0.95b", "0.96b", "0.97b")
BUNDLE = profile.HERE.parent / "rust/src/router/profile_catalog.gz"


def sha(data):
    return hashlib.sha512(data).hexdigest()


def worker(script):
    return script.split('policy=read,write,test,policy,sensitive source={', 1)[1].split(
        '\n}\n:if ([/system device-mode get scheduler]', 1)[0] + '\n'


def catalog():
    entries = {}
    original = worker(profile.read("worker.rsc.in").replace("#@VALIDATOR@",profile.read("validate.rsc")))
    for version in VERSIONS:
        src = ROOT / 'version' / version / 'universal-vpn'
        sums = dict(line.split('  ',1)[::-1] for line in (src/'SHA256SUMS').read_text().splitlines() if line)
        def blob(name):
            data = (src/name).read_bytes().replace(b'\r\n', b'\n')
            if hashlib.sha256(data).hexdigest() != sums[name]:
                raise ValueError(f'Unpinned input {version} {name}')
            return data.decode('ascii')
        installer = blob("01-install.rsc")
        if worker(installer) != original or f'contents="uvpnc-{version}"' not in installer:
            raise ValueError("Check old handler " + version)
        old, files = [], []
        for name in STEPS:
            text = blob(name)
            old.append([sha(text.encode()),sha(text.replace('\n','\r\n').encode())])
            changed = re.sub(r'(?m)^[ \t]+$', '', profile.maintenance(text.rstrip())) + '\n'
            if len(changed)>=60000 or ':local pfChecked' not in changed or 'uvpnc-'+version not in changed:
                raise ValueError("Invalid generated management step "+version+" "+name)
            files.append(changed)
        entries['uvpnc-'+version] = dict(old=old,files=files)
    step = profile.profile_worker('0.971b')+'\n'
    assert len(step)<60000
    known = sorted({sha(body.replace('\n',end).encode()) for end in ('\n','\r\n')
                    for body in (original,original.rstrip('\n'),original.strip())})
    return dict(versions=entries, worker=worker(step), step=step, known=known)


if __name__ == '__main__':
    data = json.dumps(catalog(),sort_keys=True,separators=(',',':')).encode('ascii')
    BUNDLE.write_bytes(gzip.compress(data,compresslevel=9,mtime=0))
    print(len(VERSIONS), 'originals, compressed bytes',BUNDLE.stat().st_size)
