"""Publish the verified bundled Mihomo ELF on executable tmpfs."""
import fcntl
import hashlib
import json
import lzma
import os
import stat
import subprocess
import tempfile
from pathlib import Path


PACKAGE = Path(__file__).parent
ENTRY = Path('/mihomo')
RAM = Path('/dev/shm/uvpnc-mihomo')
EXECUTABLE = RAM / 'mihomo'
CHUNK = 256 * 1024


def matches(path, manifest):
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid() or info.st_size != manifest['size']:
        return False
    with path.open('rb') as binary:
        return hashlib.file_digest(binary, 'sha256').hexdigest() == manifest['sha256']


def publish():
    if not ENTRY.is_symlink():
        # A validated component update atomically replaces the image symlink
        # with its persistent ELF. Never overwrite that explicit selection.
        if not ENTRY.is_file() or not os.access(ENTRY, os.X_OK):
            raise RuntimeError('No executable Mihomo component at /mihomo')
        return
    if os.readlink(ENTRY) != str(EXECUTABLE):
        raise RuntimeError('Unexpected Mihomo runtime symlink')
    RAM.mkdir(mode=0o700, exist_ok=True)
    info = RAM.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise RuntimeError('The Mihomo tmpfs directory is not private')
    manifest = json.loads((PACKAGE / 'mihomo-xz.json').read_bytes())
    with (RAM / '.lock').open('ab') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if matches(EXECUTABLE, manifest) and os.access(EXECUTABLE, os.X_OK):
            return
        with tempfile.NamedTemporaryFile(dir=RAM, prefix='.decode-', delete=False) as target:
            output = Path(target.name)
            try:
                written = 0
                digest = hashlib.sha256()
                with lzma.open(PACKAGE / 'mihomo.xz') as packed:
                    while chunk := packed.read(CHUNK):
                        written += len(chunk)
                        if written > manifest['size']:
                            raise ValueError('Decoded Mihomo exceeds the verified size')
                        digest.update(chunk)
                        target.write(chunk)
                if written != manifest['size'] or digest.hexdigest() != manifest['sha256']:
                    raise ValueError('Decoded Mihomo SHA-256 does not match the image')
                target.flush()
                output.chmod(0o500)
                target.close()
                subprocess.run([str(output), '-v'], capture_output=True, check=True, timeout=15)
                os.replace(output, EXECUTABLE)
            finally:
                output.unlink(missing_ok=True)
    print('Mihomo executable prepared in /dev/shm', flush=True)


if __name__ == '__main__':
    publish()
