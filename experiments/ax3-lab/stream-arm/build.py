"""Build a version- and platform-specific stream helper and release descriptor."""
import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
KIT = HERE.parents[2] / "version"
sys.path.insert(0,str(HERE.parent))
from oci_layers import read_layers, registry_row, image_path
MACHINES = {"armv7":("arm",1,40), "arm64":("arm64",2,183),
            "386":("386",1,3), "amd64":("amd64",2,62)}
PLATFORMS = [cpu+suffix for cpu in MACHINES for suffix in ("","-upx")]


def has_receipt(panel, packed):
    if packed:
        # Verify the original release before inspecting a temporary, unpacked
        # copy. Keep the actual compressed bytes and their pins unchanged.
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"panel"
            path.write_bytes(panel)
            subprocess.run([args.upx, "-d", str(path)],check=True,stdout=subprocess.DEVNULL)
            panel=path.read_bytes()
    return all(key in panel for key in (b"uvpn-upgrade/state.txt", b"/.uvstream-installed", b"uvpn-stream-verify"))


def sha(body):
    return hashlib.sha256(body).hexdigest()


def encode(obj):
    return json.dumps(obj,separators=(",",":"),sort_keys=True).encode()


def read(version, kits):
    name=f"universal-vpn-core-{args.platform}.tar"
    pins_path=KIT/version/"universal-vpn/BUILD-INFO.json"
    if not pins_path.exists():
        pins_path=kits/("release-"+version)/"BUILD-INFO.json"
    info=json.loads(pins_path.read_bytes())
    assert info["version"]==version
    item=info["images"][name]
    directory=kits/("release-"+version)
    if version==args.target:
        file=image_path(directory,name,item)
        item=registry_row(item)
    else:
        file=directory/name
    if sha(file.read_bytes())!=item["sha256"]:
        raise ValueError("archive mismatch")
    with tarfile.open(file) as src:
        def blob(d):
            key=d["digest"][7:]
            b=src.extractfile("blobs/sha256/"+key).read()
            assert sha(b)==key and len(b)==d["size"]
            return b
        [ref]=json.load(src.extractfile('index.json'))["manifests"]
        m=json.loads(blob(ref))
        cfg=json.loads(blob(m["config"]))
        assert cfg["architecture"]==arch and cfg["os"]=="linux" and cfg.get("variant","")==platform.get("variant","")
        assert m["config"]["digest"][7:]==item["image_id"]
        pins=dict(Arch=arch,Manifest=ref["digest"][7:],Config=item["image_id"],Layers=[])
        ca=panel=None
        for layer,root in read_layers(m,cfg,item,blob):
            with tarfile.open(fileobj=io.BytesIO(root)) as t:
                entries=[]
                for e in t:
                    assert e.uid==0 and e.type in [b"0",b"2",b"5"]
                    assert e.gid==0 or (e.gid==42 and arch in ("386","amd64") and e.isfile() and e.name in ("etc/shadow","etc/shadow-"))
                    assert all(x not in ("",".","..","tools") for x in e.name.split("/"))
                    entries.append(dict(Name=e.name,Kind=e.type[0],Mode=e.mode,GID=e.gid,Link=e.linkname,
                                        Size=e.size,SHA=sha(t.extractfile(e).read()) if e.isfile() else ""))
                pins["Layers"].append(dict(Layer=sha(layer),Bytes=len(layer),Uncompressed=sha(root),Files=entries))
                if "etc/ssl/certs/ca-certificates.crt" in t.getnames():
                    ca=t.extractfile("etc/ssl/certs/ca-certificates.crt").read()
                if "usr/local/bin/uvpnc-lab" in t.getnames():
                    panel=t.extractfile("usr/local/bin/uvpnc-lab").read()
        assert ca and panel
        ack=args.panel_ack and has_receipt(panel,args.platform.endswith("-upx"))
        return cfg,ca,pins,ack


def put(t,name,content,mode=0o644):
    e=tarfile.TarInfo(name)
    e.size=len(content)
    e.mode=mode
    t.addfile(e,io.BytesIO(content))


def wrap(label,binary,defaults):
    payload=io.BytesIO()
    with tarfile.open(fileobj=payload,mode='w') as t:
        for folder in ("etc","etc/mihomo","tmp","tools","cache","dev","proc","sys"):
            d=tarfile.TarInfo(folder)
            d.type=tarfile.DIRTYPE
            d.mode=0o755
            t.addfile(d)
        if binary:
            put(t,"uvstage",binary,0o755)
        put(t,".uvstream-seed",pins["Config"].encode())
    raw=payload.getvalue()
    cfg=dict(**platform,
             rootfs=dict(type='layers',diff_ids=['sha256:'+sha(raw)]),
             config=dict(Env=defaults['Env'],Entrypoint=['/uvstage'] if binary else defaults['Entrypoint'],
                         WorkingDir='/' if binary else defaults['WorkingDir'],
                         Labels={'io.uvpnc.stream':label}))
    blobs={}
    def add(data,kind):
        blobs[sha(data)]=data
        return dict(mediaType="application/vnd.oci.image."+kind,size=len(data),digest='sha256:'+sha(data))
    conf=add(encode(cfg),'config.v1+json')
    layer=add(gzip.compress(raw,compresslevel=5,mtime=0),'layer.v1.tar+gzip')
    manifest=add(encode(dict(schemaVersion=2,mediaType='application/vnd.oci.image.manifest.v1+json',config=conf,layers=[layer])),'manifest.v1+json')
    manifest['platform']=platform
    with tarfile.open(OUT/(label+".tar"),"w") as tar:
        put(tar,"oci-layout",b'{"imageLayoutVersion":"1.0.0"}')
        put(tar,"index.json",encode(dict(schemaVersion=2,manifests=[manifest])))
        for key,b in blobs.items():
            put(tar,"blobs/sha256/"+key,b)
    return conf['digest'][7:]


if __name__=="__main__":
    if not __debug__:
        sys.exit("Run the packer with Python validation enabled")
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out",type=Path)
    parser.add_argument("kits",type=Path)
    parser.add_argument("step",choices=["prepare","pack"],nargs="?",default="prepare")
    parser.add_argument("--source",default="0.91b")
    parser.add_argument("--target",default="0.93b")
    parser.add_argument("--platform",choices=PLATFORMS,default="armv7")
    parser.add_argument("--upx",default="upx",help="UPX executable for inspecting packed panels")
    parser.add_argument("--panel-ack",action="store_true",help="Require both panels to acknowledge stream jobs")
    args=parser.parse_args()
    cpu=args.platform.removesuffix("-upx")
    arch,elf,machine=MACHINES[cpu]
    platform=dict(os="linux",architecture=arch)
    if arch=="arm":
        platform["variant"]="v7"
    boot="usr/local/bin/"+("pc-ingress.sh" if cpu in ("386","amd64") else "native-entrypoint.sh")
    OUT=args.out
    OUT.mkdir(exist_ok=True,parents=True)
    source,target=args.source,args.target
    if not all(re.fullmatch(r'[0-9]{1,4}\.[0-9]{1,6}(?:b|rc)', v) for v in (source,target)) or source==target:
        raise ValueError("use two distinct release versions")
    cfg,ca,pins,target_ack=read(target,args.kits)
    _,_,old,source_ack=read(source,args.kits)
    if args.panel_ack and not (source_ack and target_ack):
        sys.exit("Both images must provide panel acknowledgement")
    if cfg["config"]["Entrypoint"]!=["/bin/sh","/"+boot]:
        sys.exit("Unsupported native entrypoint")
    pins["Tag"]=target+"-"+args.platform
    seed=wrap('seed',None,cfg["config"])
    pins["Seed"]=seed
    def files(image):
        return (f for layer in image["Layers"] for f in layer["Files"])
    def blocks(image):
        return sum(((f["Size"]+4095)//4096)*4096 for f in files(image))
    if blocks(pins)+65536>blocks(old):
        raise ValueError("target and seed do not fit the old allocation")
    pins["Old"]={e['Name']:e["SHA"] for e in files(old) if e['Name'] in ('mihomo','usr/local/bin/uvpnc-lab',boot,'usr/local/lib/mihomo-panel/VERSION')}
    if len(pins["Old"])!=4:
        sys.exit("Missing source image files")
    inputs={'roots.pem':ca, 'trusted.json.gz':gzip.compress(encode(pins),mtime=0),
            'main.go':(HERE/'main.go').read_bytes(), 'transport.go':(HERE/'transport.go').read_bytes()}
    for name,data in inputs.items():
        if args.step=="prepare":
            (OUT/name).write_bytes(data)
        elif (OUT/name).read_bytes()!=data:
            sys.exit("Stale helper inputs. Prepare and compile again")
    print('validated',len(pins['Layers']),sum(1 for _ in files(pins)),len(pins['Old']))
    if args.step=="pack":
        binary=(OUT/'uvstage').read_bytes()
        assert binary[:6]==b'\x7fELF'+bytes([elf,1]) and int.from_bytes(binary[18:20],"little")==machine
        assert inputs['trusted.json.gz'] in binary and (OUT/'seed.tar').read_bytes() in binary
        ids=dict(helper=wrap('helper',binary,cfg["config"]),seed=seed,
                 source=old["Config"],old_layer=old["Layers"][0]["Layer"],target=pins["Config"],
                 source_build=source,build=target,blocks=blocks(pins),old_blocks=blocks(old),
                 platform=args.platform,panel_ack=args.panel_ack)
        (OUT/'ids.json').write_bytes(encode(ids))
        print(ids)
