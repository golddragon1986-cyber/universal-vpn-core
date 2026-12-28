"""Build the isolated hAP ac3 test fixture from pinned public Full images."""
import gzip
import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile

HERE = Path(__file__).resolve().parent
KIT = HERE.parents[2] / "version"
OUT = Path(sys.argv[1])
OUT.mkdir(exist_ok=True,parents=True)


def sha(body):
    return hashlib.sha256(body).hexdigest()


def encode(obj):
    return json.dumps(obj,separators=(",",":"),sort_keys=True).encode()


def read(version):
    name="universal-vpn-core-armv7.tar"
    item=json.loads((KIT/version/"universal-vpn/BUILD-INFO.json").read_bytes())["images"][name]
    file=Path(sys.argv[2])/("release-"+version)/name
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
        layer=blob(m["layers"][0])
        assert sha(layer)==item["layer_sha256"] and m["config"]["digest"][7:]==item["image_id"]
        root=gzip.decompress(layer)
        assert cfg["rootfs"]["diff_ids"]==["sha256:"+sha(root)]
        pins=dict(Manifest=ref["digest"][7:],Config=item["image_id"],Layer=sha(layer),Bytes=len(layer),Uncompressed=sha(root))
        with tarfile.open(fileobj=io.BytesIO(root)) as t:
            entries=[]
            for e in t:
                assert e.uid==e.gid==0 and e.type in [b"0",b"2",b"5"]
                assert all(x not in ("",".","..","tools") for x in e.name.split("/"))
                entries.append(dict(Name=e.name,Kind=e.type[0],Mode=e.mode,Link=e.linkname,
                                    Size=e.size,SHA=sha(t.extractfile(e).read()) if e.isfile() else ""))
            pins["Files"]=entries
            ca=t.extractfile("etc/ssl/certs/ca-certificates.crt").read()
        return cfg,ca,pins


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
        put(t,".uvstream-lab",b"ARMv7 Full test fixture\n")
    raw=payload.getvalue()
    cfg=dict(os='linux',architecture='arm',variant='v7',
             rootfs=dict(type='layers',diff_ids=['sha256:'+sha(raw)]),
             config=dict(Env=defaults['Env'],Entrypoint=['/uvstage'] if binary else defaults['Entrypoint'],
                         WorkingDir='/' if binary else defaults['WorkingDir'],
                         Labels={'io.uvpnc.test':label}))
    blobs={}
    def add(data,kind):
        blobs[sha(data)]=data
        return dict(mediaType="application/vnd.oci.image."+kind,size=len(data),digest='sha256:'+sha(data))
    conf=add(encode(cfg),'config.v1+json')
    layer=add(gzip.compress(raw,compresslevel=5,mtime=0),'layer.v1.tar+gzip')
    manifest=add(encode(dict(schemaVersion=2,mediaType='application/vnd.oci.image.manifest.v1+json',config=conf,layers=[layer])),'manifest.v1+json')
    manifest['platform']=dict(architecture='arm',variant='v7',os='linux')
    with tarfile.open(OUT/(label+".tar"),"w") as tar:
        put(tar,"oci-layout",b'{"imageLayoutVersion":"1.0.0"}')
        put(tar,"index.json",encode(dict(schemaVersion=2,manifests=[manifest])))
        for key,b in blobs.items():
            put(tar,"blobs/sha256/"+key,b)
    return conf['digest'][7:]


if __name__=="__main__":
    cfg,ca,pins=read('0.92b')
    old=read('0.91b')[2]
    pins["Old"]={e['Name']:e["SHA"] for e in old['Files'] if e['Name'] in ('mihomo','usr/local/bin/uvpnc-lab','usr/local/bin/native-entrypoint.sh','usr/local/lib/mihomo-panel/VERSION')}
    (OUT/'roots.pem').write_bytes(ca)
    (OUT/'trusted.json.gz').write_bytes(gzip.compress(encode(pins),mtime=0))
    (OUT/'main.go').write_bytes((HERE/'main.go').read_bytes())
    print('validated',len(pins['Files']),pins["Layer"],len(pins['Old']))
    if 'pack' in sys.argv[3:]:
        binary=(OUT/'uvstage').read_bytes()
        assert binary[:6]==b'\x7fELF\x01\x01' and binary[18:20]==b'(\0'
        ids={'helper':wrap('helper',binary,cfg["config"]),'seed':wrap('seed',None,cfg["config"])}
        (OUT/'ids.json').write_bytes(encode(ids))
        print(ids)
