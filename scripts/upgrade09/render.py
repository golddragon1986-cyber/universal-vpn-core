"""Emit offline RouterOS scripts. Lab variants address only dedicated instances."""
import hashlib
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
LAB = {"SERVICE":"uv09-lab", "VETH":"uv09lab-v", "ROOT":"uv09-lab", "GROUP":"u09-test",
       "TEMP":"uv09-test-new", "OLD":"uv09-test-old","HOLD":"uv09lab-hold","BM":"uv09-test-back",
       "TM":"uv09-test-copy","RAM":"uv09labram","TAG":"UV09 isolated switch"}
NORMAL = {"SERVICE":"universal-vpn-core", "VETH":"uvpn-main-veth", "ROOT":"universal-vpn", "GROUP":"uvpn-main",
          "TEMP":"uvpn-09-check", "OLD":"uvpn-083-backup","HOLD":"uvpn-09-hold","BM":"uvpn-09-back",
          "TM":"uvpn-09-copy","RAM":"uvpn09ram","TAG":"UvpnC 0.83 rollback"}

def require(ok):
    if not ok:
        raise ValueError("Invalid 0.83b to 0.9b image pair or template")

def render(kit, action, lab=False):
    data=json.loads((kit/"BUILD-INFO.json").read_text())
    require(action in ("apply","rehearse","prepare","recover","discard"))
    rows=[]
    source=json.loads((HERE.parents[1]/"version/0.83b/universal-vpn/BUILD-INFO.json").read_text())
    require(data["version"]=="0.9b" and data["images"].keys()==source["images"].keys())
    require(data.get("component_updates") is False and data.get("upgrade_from")=="0.83b")
    require(data.get("component_abi")=="UVPNC-AX3-SUPERVISOR-1+REDIRECT-1")
    targets=set()
    for name,item in data["images"].items():
        base=source["images"][name]
        old=item["source_image_id"]
        require(old==base["image_id"] and item["base_sha256"]==base["sha256"])
        require(item["platform"]==base["platform"])
        require(item["version"]==("0.9b-upx" if "-upx" in name else "0.9b"))
        require(re.fullmatch("[0-9a-f]{64}",item["image_id"]))
        require(item["image_id"] not in targets and item["image_id"]!=old)
        targets.add(item["image_id"])
        require(item["tcp_ingress"]==("redirect-legacy" if "armv7" in name else "redirect"))
        require(0<item["bytes"]==(kit/name).stat().st_size<=32*1024**2)
        require(hashlib.sha256((kit/name).read_bytes()).hexdigest()==item["sha256"])
        space=50 if "-upx" in name else 100
        mem=(100 if "armv7" in name else 120) if "-upx" in name else (48 if "armv7" in name else 60)
        rows.append(f'"{old}"={{"archive"="{name}";"target"="{item["image_id"]}";"bytes"={item["bytes"]};"engine"="{item["tcp_ingress"]}";"space"={space*1048576};"memory"={mem*1048576}}}')
    src=HERE/(action+".rsc.in" if action in ("recover","discard") else "upgrade.rsc.in")
    payload=src.read_text(encoding="ascii")
    for key,value in dict(LAB if lab else NORMAL, ACTION=action, ROWS="{"+';'.join(rows)+"}").items():
        payload=payload.replace("@"+key+"@",value)
    require(not re.search("@[A-Z]+@",payload) and len(payload)<60000)
    return payload.replace("\r","").encode("ascii")

ACTIONS = (("prepare", "prepare-09"), ("apply", "upgrade-083"), ("rehearse", "rehearse-083"),
           ("recover", "recover-083"), ("discard", "discard-failed-09"))


def emit(kit, out, isolated=False):
    out.mkdir(exist_ok=True,parents=True)
    for op,file in ACTIONS:
        (out/(file+".rsc")).write_bytes(render(kit,op,isolated))

if __name__=="__main__":
    emit(Path(sys.argv[1]),Path(sys.argv[2]),"--isolated" in sys.argv)
