"""Build the architecture-locked helpers offline from two local kits."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from build import HERE, MACHINES, PLATFORMS

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out",type=Path)
    parser.add_argument("kits",type=Path)
    parser.add_argument("--go",default="go")
    parser.add_argument("--source",default="0.91b")
    parser.add_argument("--target",default="0.93b")
    parser.add_argument("--platform",action="append",choices=PLATFORMS)
    parser.add_argument("--panel-ack",action="store_true")
    parser.add_argument("--upx",default="upx")
    args=parser.parse_args()
    descriptors={}
    for variant in (args.platform or PLATFORMS):
        out=(args.out/variant).resolve()
        cpu=variant.removesuffix("-upx")
        opts=["--platform",variant,"--target",args.target,"--source",args.source,"--upx",args.upx]
        if args.panel_ack:
            opts.append("--panel-ack")
        pack=[sys.executable,str(HERE/"build.py"),str(out),str(args.kits.resolve())]
        subprocess.run(pack+["prepare"]+opts,check=True)
        env=dict(os.environ,GOOS="linux",GOARCH=MACHINES[cpu][0],GOARM="7",GO386="softfloat",
                 CGO_ENABLED="0",GOTOOLCHAIN="local",GOPROXY="off")
        subprocess.run([args.go,"build","-trimpath","-ldflags","-s -w","-o","uvstage","main.go","transport.go"],
                       cwd=out,env=env,check=True)
        subprocess.run(pack+["pack"]+opts,check=True)
        desc=json.loads((out/"ids.json").read_bytes())
        descriptors["universal-vpn-core-"+variant+".tar"]={"stream":desc}
        if not args.panel_ack:
            subprocess.run([sys.executable,str(HERE.parent/"build_ram_upgrade.py"),str(out/"update-stream.rsc"),
                            "--kit-root",str(args.kits.resolve()),"--source",args.source,"--target",args.target,
                            "--stream",str(out/"ids.json")],check=True)
    (args.out/"streams.json").write_text(json.dumps(descriptors,indent=2)+"\n",encoding="ascii")

if __name__=="__main__":
    main()
