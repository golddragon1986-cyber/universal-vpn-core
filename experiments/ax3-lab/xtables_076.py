"""Repackage Alpine's ARM64 xtables extensions for a 4 KiB page target."""
import shutil
import struct
import subprocess
import tarfile
from pathlib import Path


def check(ok, message):
    if not ok:
        raise ValueError(message)

def compact(blob):
    # Only the two-load, no-TLS layout of the locked iptables APK is supported.
    check(blob[:6] == b'\x7fELF\x02\x01' and struct.unpack_from('<HH',blob,16)==(3,183),'Expected AArch64 ET_DYN')
    ph, sh = struct.unpack_from('<QQ',blob,32)
    ps, pn, ss, sn = struct.unpack_from('<4H',blob,54)
    check(ph==64 and ps==56 and ss==64 and sh+sn*ss==len(blob), 'unexpected tables')
    segs = [struct.unpack_from('<II6Q',blob,ph+i*ps) for i in range(pn)]
    check([s[0] for s in segs]==[1,1,2,4,0x6474e550,0x6474e551,0x6474e552], 'unexpected segments')
    x,w=segs[:2]
    check(x[1:4]==(5,0,0) and w[1]==6 and x[7]==w[7]==65536, 'unexpected LOAD')
    first,end = x[5],w[2]
    shift=(end-first)//4096*4096
    check(shift>0 and sh>end and not any(blob[first:end]), 'unexpected padding')
    cut=end-shift
    def newoff(off):
        check(not cut <= off < end, 'offset in padding')
        return off-shift if off>=end else off
    b=bytearray(blob[:cut]+blob[end:])
    struct.pack_into('<Q',b,40,newoff(sh))
    for i,(typ,flags,off,va,pa,fs,ms,align) in enumerate(segs):
        pos=ph+i*ps
        new=newoff(off)
        struct.pack_into('<Q',b,pos+8,new)
        if typ==1:
            check(new%4096==va%4096 and (off==0 or new>=first),'misaligned load')
            struct.pack_into('<Q',b,pos+48,4096)
        check((not fs or off+fs<=cut or off>=end),'split segment')
    for i in range(sn):
        pos=sh+i*ss
        _,kind,flags,va,off,size,link,info,align,_=struct.unpack_from('<II4QII2Q',blob,pos)
        new=newoff(off)
        struct.pack_into('<Q',b,newoff(pos)+24,new)
        if kind!=8 and size:
            check((not align or new%align==off%align) and blob[off:off+size]==b[new:new+size],
                  'changed section contents or alignment')
    check(b[ph+pn*ps:first]==blob[ph+pn*ps:first] and b[cut:newoff(sh)]==blob[end:sh],'changed payload')
    return bytes(b)


def package(stock: Path, work: Path, keys: Path) -> Path:
    """Rebuild only iptables. All inputs come from an apk-verified installation."""
    records = (stock / "lib/apk/db/installed").read_text().strip().split("\n\n")
    record, = (r for r in records if "\nP:iptables\n" in r)
    props = {line[0]: line[2:] for line in record.splitlines()}
    check(props["A"] == "aarch64" and props["V"] == "1.8.13-r0", "Unexpected iptables version")
    files = work / "pkg"
    modules = 0
    for line in record.splitlines():
        if line.startswith("F:"):
            directory = Path(line[2:])
            check(not directory.is_absolute() and ".." not in directory.parts, "Bad APK directory")
            (files / directory).mkdir(parents=True, exist_ok=True)
        if line.startswith("R:"):
            check(Path(line[2:]).name == line[2:], "Bad APK filename")
            path = directory / line[2:]
            src, dst = stock / path, files / path
            shutil.copy2(src, dst, follow_symlinks=False)
            if str(directory) == "usr/lib/xtables" and not dst.is_symlink():
                check(dst.is_file(), "Unexpected xtables file")
                dst.write_bytes(compact(src.read_bytes()))
                modules += 1
    check(modules == 115, "Unexpected number of xtables modules")
    hook = work / "post-upgrade"
    with tarfile.open(stock / "lib/apk/db/scripts.tar.gz") as t:
        m, = (m for m in t if m.name.startswith("iptables-") and m.name.endswith(".post-upgrade"))
        hook.write_bytes(t.extractfile(m).read())
    private = work / "local.rsa"
    public = keys / "local.rsa.pub"
    subprocess.run(["openssl", "genrsa", "-out", private, "2048"], check=True)
    subprocess.run(["openssl", "rsa", "-in", private, "-pubout", "-out", public], check=True)
    result = work / "iptables.apk"
    cmd = ["apk", "mkpkg", "--files", files, "--output", result, "--sign-key", private,
           "--script", "post-upgrade:" + str(hook)]
    for key, tag in (("name","P"), ("version","V"), ("arch","A"), ("license","L"),
                     ("url","U"), ("origin","o"), ("description","T"),
                     ("depends","D"), ("provides","p")):
        val = props[tag] + (" (UvpnC 4K ELF layout)" if tag == "T" else "")
        cmd += ["-I", key + ":" + val]
    subprocess.run(cmd, check=True)
    private.unlink()
    subprocess.run(["apk", "--keys-dir", keys, "--no-network", "verify", result], check=True)
    return result
