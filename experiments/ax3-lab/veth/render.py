"""Assemble the matching offline and release-asset installers for the native VETH build."""
from pathlib import Path
import argparse, hashlib,json,re
HERE=Path(__file__).resolve().parent
VERSION="0.76b-veth1"
def read(name):return (HERE/name).read_text(encoding="utf-8").strip()
def swap(s,key,value):
    if s.count(key)!=1:raise ValueError("Missing or repeated template token "+key)
    return s.replace(key,value)
def render(info):
    if info["version"]!=VERSION:raise ValueError("Mismatched version")
    images=info["images"]
    if set(images)!={f"universal-vpn-core-{a}{v}.tar" for a in ('armv7','arm64') for v in ('','-upx')}:
        raise ValueError("Incomplete image set")
    validate=read('validate.rsc')
    prompt=validate+'\n'+read('prompt.rsc')
    worker=swap(read('worker.rsc.in'),'#@VALIDATOR@',validate)
    # The loader runs preflight before downloading. 01 must re-check the
    # actual target even if a different device claimed it during download.
    loader=swap(read('install-latest.rsc.in'),'#@VETH_PROMPT@',prompt)
    handoff='''    :set uvpnVethAddress $vCidr
    :set uvpnVethGateway $vGw
    :set uvpnVethNoPrompt $vQuiet
'''
    call='    /import file-name=($target . "/01-install.rsc")'
    loader=swap(loader,call,handoff+call)
    setup=swap(read('01-install.rsc.in'),'#@VETH_PROMPT@',prompt)
    setup=swap(setup,'#@VETH_WORKER@',worker)
    mapping=[]
    for name in sorted(images):
        item=images[name]
        if not re.fullmatch('[a-f0-9]{64}',item['image_id']):raise ValueError(name)
        mapping.append('"'+name+'"="'+item['image_id']+'"')
    setup=swap(setup, next(line for line in setup.splitlines() if line.startswith(':local digests ')),
               ':local digests {'+';'.join(mapping)+'}')
    for arch,op in [('armv7','local'),('arm64','set')]:
        size=images['universal-vpn-core-'+arch+'-upx.tar']['bytes']
        if not 0<size<=33554432:raise ValueError('UPX budget')
        key=':'+op+' packedBytes '
        setup=swap(setup,re.search(key+r'\d+',setup)[0],key+str(size))
    result={'01-install.rsc':setup,'install-latest.rsc':loader}
    for path in ('02-enable-routing.rsc','03-disable-routing.rsc','04-uninstall.rsc'):
        result[path]=swap(read(path+'.in'),'#@VETH_CHECK@',read('check-owned.rsc'))
    for name,script in result.items():
        if '#@' in script or len(script.encode())>=65535 or VERSION not in script:raise ValueError(name)
        result[name]=(script+'\n').encode('ascii')
    return result

def main(folder,github=False):
    info=json.loads((folder/'BUILD-INFO.json').read_text())
    for name,item in info['images'].items():
        file=folder/name
        if file.stat().st_size!=item['bytes'] or hashlib.sha256(file.read_bytes()).hexdigest()!=item['sha256']:
            raise ValueError(name)
    for name,data in render(info).items():
        if name=='install-latest.rsc' and not github:
            continue  # The bootstrap requires published assets matching this exact tag.
        print(name,len(data))
        (folder/name).write_bytes(data)
    (folder/'README.md').write_bytes((read('README.md')+'\n').encode())
    (folder/'SHA256SUMS').write_bytes(''.join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in sorted(folder.iterdir()) if p.is_file() and p.name!='SHA256SUMS').encode())
if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument('images',type=Path)
    cli.add_argument('--github',action='store_true',help='Also render the bootstrap for a matching GitHub release')
    args=cli.parse_args()
    main(args.images,args.github)
