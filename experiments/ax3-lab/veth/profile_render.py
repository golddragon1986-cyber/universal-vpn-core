"""Installation identity for new kits. Published versioned files stay immutable."""
from pathlib import Path
import hashlib
import io
import json
import re
import zipfile

HERE = Path(__file__).resolve().parent
WORKER = "05-profile.rsc"
UPGRADE_097 = "upgrade-profile-0.97b.zip"
NAMES = (
    ("uvpnContainerName", "Container", "universal-vpn-core"),
    ("uvpnVethName", "VETH", "uvpn-main-veth"),
    ("uvpnBridgeName", "Bridge", "uvpn-main-br"),
    ("uvpnMountList", "Mount list", "uvpn-main"),
    ("uvpnEnvList", "Environment list", "uvpn-main"),
    ("uvpnAddressList", "LAN client address list", "uvpn-main-lan"),
    ("uvpnRestUser", "REST user", "uvpn-main-panel"),
)


def read(name):
    return (HERE / name).read_text(encoding="utf-8").strip()


def enabled(info, release):
    major, minor = release.removesuffix('rc').removesuffix('b').split('.')
    flag = info.get("installation_profile", (int(major), int(minor.ljust(6, "0"))) > (0, 970000))
    if type(flag) is not bool:
        raise ValueError("installation_profile must be boolean")
    return flag


def names_prompt():
    lines = []
    for i, (var, _, _) in enumerate(NAMES):
        lines.extend([f":global {var}", f":local pfVal{i} [:tostr ${var}]", f":set {var}"])
    lines.append(':local pf [:toarray ""]')
    for i, (_, label, default) in enumerate(NAMES):
        lines.append(f':set pf ($pf,[$pfAsk $pfVal{i} "{label}" "{default}" $pfSilent])')
    return read("profile-validate.rsc") + "\n" + read("profile-prompt.rsc").replace(
        "#@PROFILE_NAMES@", "\n".join(lines))


def bind(source):
    """Match complete names only. Never change image paths, tags or worker IDs."""
    def line_rewrite(line):
        def replace(m):
            name = m[0].strip('"')
            if name == "uvpn-main":
                before = line[:m.start()]
                env = max(before.rfind("envlists"), before.rfind("/container envs"))
                mount = max(before.rfind("mountlists"), before.rfind("/container mounts"))
                if env == mount:
                    raise ValueError("Ambiguous list namespace: " + line)
                index = 4 if env > mount else 3
            else:
                index = next(i for i, (_, _, val) in enumerate(NAMES) if val == name)
            return "($pf->" + str(index) + ")"
        pattern = "|".join(re.escape(x[2]) for x in NAMES)
        return re.sub(r'"(?:' + pattern + r')"|(?<==)(?:' + pattern + r')(?=\s|$|\])', replace, line)
    return "\n".join(map(line_rewrite, source.splitlines()))


def monitor_lines(body):
    lines = [':local pfWatch ""']
    for line in body.splitlines():
        escaped = line.replace('\\', '\\\\').replace('"', '\\"').replace('$', '\\$')
        for index in (0, 1, 5):
            escaped = escaped.replace(NAMES[index][2], '" . ($pf->' + str(index) + ') . "')
        lines.append(':set pfWatch ($pfWatch . "' + escaped + '\\n")')
    return "\n".join(lines)


def watch(script):
    # The Netwatch callback runs in a later scope. Materialize the exact
    # trusted source with validated identifiers, retaining its line breaks.
    head, rest = script.split('test-script={', 1)
    body, tail = rest.split('\n    }\n} do={', 1)
    start = head.rindex("/tool netwatch add")
    # Bind the outer program first. Keep the escaped monitor out of that pass.
    return bind(head[:start]) + "\n" + monitor_lines(body) + "\n" + head[start:] + 'test-script=$pfWatch\n} do={' + bind(tail)


def maintenance(script):
    script = watch(script) if 'test-script={' in script else bind(script)
    script = script.replace('$checkVeth true]', '$checkVeth true pf=$pf]').replace(
        '$checkVeth $strictVeth]', '$checkVeth $strictVeth pf=$pf]')
    script = script.replace('$envKey != "UVPNC_WWW_SSL_SHA512"', '$envKey != "UVPNC_INSTALL_PROFILE" && $envKey != "UVPNC_WWW_SSL_SHA512"')
    return script.replace(':local folders ', read('profile-validate.rsc') + '\n' +
                          read('profile-load.rsc') + '\n:local folders ', 1).replace(
        ':local clients ($pf->5)\n', '').replace(':local pfChecked [$pfValid $pf]',
        ':local pfChecked [$pfValid $pf]\n:local clients ($pf->5)')


def setup(script, worker, *, loader=False, hub=False):
    if not loader:
        begin = script.index('/ip firewall address-list add list=uvpn-main-veth-request')
        end = script.index('/container set $instance mountlists=' if hub else '/container add name=universal-vpn-core file=', begin)
        digest = hashlib.sha512(worker).hexdigest()
        script = script[:begin] + f''':local pfWorker ($base . "/{WORKER}")
    :if ([:convert [/file get [find where name=$pfWorker] contents] from=raw to=hex transform=sha512]!="{digest}") do={{ :error "Profile worker checksum mismatch" }}
    /container envs add list=uvpn-main key=UVPNC_INSTALL_PROFILE value=[:serialize value=$pf to=dsv delimiter=","]
    /import file-name=$pfWorker
    ''' + script[end:]
    script = bind(script)
    script = script.replace('$validateVeth cidr=', '$validateVeth pf=$pf cidr=')
    script = script.replace('$hubDiscard cid=', '$hubDiscard pf=$pf cid=')
    script = script.replace(':global uvpnVethNoPrompt\n', '')
    script = script.replace(':if ([:len $vRequest] = 0) do={ :set vRequest "172.31.41.2/24" }',
        ''':set vRequest [$pfAsk $vRequest "Container IPv4/prefix" "172.31.41.2/24" $pfSilent]
:set vRequestedGw [$pfAsk $vRequestedGw "Router IPv4 (empty selects automatically)" "" $pfSilent]''')
    # Bind once, then carry all seven values across the verified /import.
    if loader:
        handoff = [f"    :set {name} ($pf->{i})" for i,(name,_,_) in enumerate(NAMES)]
        clear = [f"    :set {name}" for name,_,_ in NAMES]
        script = script.replace('    /import file-name=$setupFile', '\n'.join(handoff) +
            '\n    :set uvpnProfileNoPrompt true\n    /import file-name=$setupFile')
        script = script.replace('    :set uvpnVethAddress\n', '\n'.join(clear) +
            '\n    :set uvpnProfileNoPrompt\n    :set uvpnVethAddress\n')
    script = script.replace(':put "Image verified. Next: /container start [find where name=\\"universal-vpn-core\\" and interface=\\"uvpn-main-veth\\"]"',
        ':put ("Image verified. Next: /container start [find where name=\\"" . ($pf->0) . "\\" and interface=\\"" . ($pf->1) . "\\"]")')
    anchor = ':local clients ' if not loader and not hub else ':if ([:len [/container find where name=($pf->0)'
    if anchor not in script:
        raise ValueError("Missing installation identity boundary")
    return script.replace(anchor, names_prompt() + "\n" + anchor, 1)


def rename_functions():
    checks, updates = [], []
    for table in ("filter", "nat", "mangle", "raw"):
        hook = {"filter": "wan", "nat": "dns", "mangle": "route", "raw": "raw"}[table]
        checks.append(f'''            :local pfRows [/ip firewall {table} find where src-address-list=$old or dst-address-list=$old or src-address-list=$new or dst-address-list=$new or src-address-list=("!" . $old) or dst-address-list=("!" . $old) or src-address-list=("!" . $new) or dst-address-list=("!" . $new) or address-list=$new or address-list=$old]
            :foreach id in=$pfRows do={{
                :local r [/ip firewall {table} get $id]
                :if ((!(($r->"comment")~"^uvpn-main: (base\\$|routing\\$|rust clients )") && ([:len $guardId]!=1 || ($r->"comment")!="uvpn-guard/v1 {hook}")) || [:len [:tostr ($r->"address-list")]]>0) do={{ :error "Shared firewall list" }}
                :foreach field in={{"src-address-list";"dst-address-list"}} do={{
                    :local value ($r->$field)
                    :if ($value=("!" . $old) || $value=("!" . $new) || (!$retry && !$repair && $value=$new)) do={{ :error "List reference conflict" }}
                }}
            }}
            :set ($out->"{table}") $pfRows''')
        updates.append(f'''            :foreach id in=($ids->"{table}") do={{
                :local r [/ip firewall {table} get $id]
                :if (!(($r->"comment")~"^uvpn-main: (base\\$|routing\\$|rust clients )") && ([:typeof ($ids->"guard")]!="id" || ($r->"comment")!="uvpn-guard/v1 {hook}")) do={{ :error "Rule changed" }}
                :if (($r->"src-address-list")=$old) do={{ /ip firewall {table} set $id src-address-list=$new }}
                :if (($r->"dst-address-list")=$old) do={{ /ip firewall {table} set $id dst-address-list=$new }}
            }}''')
    body = read('guard.rsc').split('test-script={', 1)[1].split('\n    }\n} do={', 1)[0]
    return read("profile-worker.rsc").replace("#@LAN_CHECK@", "\n".join(checks)).replace(
        "#@LAN_APPLY@", "\n".join(updates)).replace(
            "#@MONITOR@", monitor_lines(body).replace('\\n")', '" . $ending)'))


def profile_worker(release):
    # Reuse the published VETH validation, address switch, rollback and health
    # checks. The extra identity checks run before stopping the container.
    body = read('worker.rsc.in').replace('#@VALIDATOR@', read('validate.rsc'))
    body = bind(body)
    body = body.replace('($vC=$vOC && $vG=$vOG)', '($vC=$vOC && $vG=$vOG && $renaming!=true)')
    body = body.replace('oldgw=($wOld->"gateway") owned=true',
                        'oldgw=($wOld->"gateway") owned=true renaming=([:tostr $pfFrom]!=[:tostr $pfTo])')
    body = body.replace('[:len $wFields]!=6', '([:len $wFields]!=20 && ([:len $wFields]!=21 || ($wFields->20)!="repair"))')
    body = body.replace('    :local wRetry ', read("profile-validate.rsc") + '\n' +
                        rename_functions() + '\n    :local wRetry ')
    body = body.replace('    :local wOwned false', '    :local wOwned false\n    :local pf $pfFrom')
    body = body.replace('        :local wOldIP ($wOld->"ip")',
                        '        :local pfOwned [$pfInspect $pfFrom $pfTo $wRetry]\n        :local wOldIP ($wOld->"ip")')
    body = body.replace('        :local wId [/container find where interface=($pf->1)]',
        '''        :if ($wRetry) do={
            :set wOwned true
            :error "Interrupted profile change"
        }
        :local wId [/container find where interface=($pf->1)]''')
    body = body.replace('        :local wId [/container find where name=($pf->0) and interface=($pf->1)]',
                        '        :local wId ($pIds->"core")')
    for prop, index in (("envlists", 4), ("mountlists", 3)):
        binding = f'[:tostr [/container get $wId {prop}]]'
        body = body.replace(binding+f'!=($pf->{index})',
                            f'({binding}!=($pf->{index}) && (!$pfRepair || {binding}!=($pfTo->{index})))')
    body = body.replace('[:len $wId]!=1) do={ :error "Container ownership changed"',
                        '[:typeof $wId]!="id") do={ :error "Container ownership changed"')
    body = body.replace('[:len [/container find where name=($pf->0) and stopped=yes]]=0',
                        '[/container get $wId stopped]!=true')
    body = body.replace('        :local wIf [/interface veth find',
        '        :local done [$pRename $pIds $pBefore $pf]\n        :local wIf [/interface veth find', 1)
    body = body.replace('$validateVeth cidr=', '$validateVeth pf=$pf cidr=')
    body = body.replace('    :local wOwned false', '    :local ids\n    :local wOwned false')
    body = body.replace(':local pfOwned [$pfInspect $pfFrom $pfTo $wRetry]',
                        ':set wCode "profile"\n        :set ids [$pfInspect $pfFrom $pfTo $wRetry $wToken repair=$pfRepair monitor=$pfMonitor oldNet=$wOld newNet=$wNew sameNet=(($wFields->2)=($wFields->4) && ($wFields->3)=($wFields->5))]\n        :set wCode "stale"')
    for old,new,src,dst in [('wOld','wNew','pfFrom','pfTo'),('wNew','wOld','pfTo','pfFrom')]:
        switch = f'$wSwitch ${old} ${new}'
        body = body.replace(switch, switch + f' pIds=$ids pBefore=${src} pf=${dst} pRename=$pfRename')
        ready = f'$wReady ${new} $wToken'
        target = 'pfReady' if dst == 'pfFrom' else dst
        body = body.replace(ready, ready + f' [:serialize value=${target} to=dsv delimiter=","]')
    body = body.replace('($wState->"id")=$2 &&', '($wState->"id")=$2 && ($wState->"profile_hash")=[:convert $3 from=raw to=hex transform=sha512] &&')
    body = body.replace('        /ip firewall address-list set $wSlot comment=("applied,"',
                        '        $pfFinish $pfFrom $pfTo $ids "commit"\n        /ip firewall address-list set $wSlot comment=("applied,"')
    body = body.replace('do={ :set wCode "rollback" }', 'do={ $pfFinish $pfTo $pfFrom $ids "undo"; :set wCode "rollback" }')
    return "{\n# Universal VPN Core " + release + " profile worker\n" + body + "\n}"


def registry_default(script, release, *, hub=False):
    # Keep the 0.97b profile migration and previously published kits intact.
    major, minor = release.removesuffix('rc').removesuffix('b').split('.')
    if (int(major), int(minor.ljust(6, "0"))) < (0, 971000):
        return script
    # Hub restores its temporary pull settings on error and before activation.
    # TAR also supports a standalone, offline 01-install step.
    anchor = '/import file-name=$enableFile' if hub else '/container set $instance start-on-boot=yes'
    if script.count(anchor) != 1:
        raise ValueError("Missing or repeated registry initialization point")
    return script.replace(anchor, anchor + "\n" + read("registry-default.rsc"))


def build(raw, release, encode, mapping):
    result = {}
    for name in ('02-enable-routing.rsc', '03-disable-routing.rsc', '04-uninstall.rsc'):
        step = maintenance(raw[name].decode().rstrip())
        result[name] = encode(name, re.sub(r'(?m)^[ \t]+$', '', step), release)
    result[WORKER] = encode(WORKER, profile_worker(release), release)
    install = setup(raw['01-install.rsc'].decode().rstrip(), result[WORKER])
    install = registry_default(install, release)
    remove = '04-uninstall.rsc'
    install = install.replace(hashlib.sha512(raw[remove]).hexdigest(), hashlib.sha512(result[remove]).hexdigest())
    result['01-install.rsc'] = encode('01-install.rsc', install, release)
    loader = setup(raw['install-latest.rsc'].decode().rstrip(), result[WORKER], loader=True)
    for var, values in [('stepBytes', {k: len(v) for k,v in result.items()}),
                        ('stepHashes', {k: hashlib.sha512(v).hexdigest() for k,v in result.items()})]:
        loader = re.sub(r':local '+var+r' [^\n]+', ':local '+var+' '+mapping(values),loader)
    loader = loader.replace('"04-uninstall.rsc";"01-install.rsc"', '"04-uninstall.rsc";"05-profile.rsc";"01-install.rsc"')
    if any(len(step) >= 60 * 1024 for step in result.values()):
        raise ValueError('Profile kit exceeds the RouterOS file size limit')
    result['install-latest.rsc'] = encode('install-latest.rsc', loader, release)
    return result


def migration(files, release, mapping):
    """Optional admin import for the original managed 0.97b layout only."""
    if release != "0.97b":
        raise ValueError("No matching legacy profile migration")
    old = read("worker.rsc.in").replace("#@VALIDATOR@", read("validate.rsc"))
    def source(worker):
        return worker.split(" source={", 1)[1].split("\n}\n:if ([/system device-mode get scheduler]", 1)[0]
    legacy = source(old)
    acceptable = sorted({hashlib.sha512(text.replace("\n", end).encode()).hexdigest()
                         for text in (legacy, legacy+"\n", legacy.strip()) for end in ("\n","\r\n")})
    checks = mapping({name:hashlib.sha512(files[name]).hexdigest()
                      for name in ("02-enable-routing.rsc","03-disable-routing.rsc","04-uninstall.rsc")})
    script = read("profile-upgrade.rsc.in").replace("@RELEASE@",release).replace("@HASHES@",checks)
    script = script.replace("@DEFAULTS@", ",".join(name for _,_,name in NAMES))
    script = script.replace("@WORKER_CHECK@", " || ".join(f'$oldHash="{h}"' for h in acceptable))
    script = script.replace("@WORKER@",source(files[WORKER].decode("ascii")))
    if len(script) >= 60 * 1024:
        raise ValueError("Profile migration exceeds RouterOS file size limit")
    return (script+"\n").encode("ascii")


def archive_097(render, mapping):
    """Keep 0.97b's marker and companion files separate from a fresh install."""
    directory = HERE.parents[2] / "version/0.97b/universal-vpn"
    info = json.loads((directory / "BUILD-INFO.json").read_bytes())
    if info["version"] != "0.97b":
        raise ValueError("Unexpected upgrade source")
    files = render(dict(info, installation_profile=True), "0.97b")
    package = {name: files[name] for name in
               ("02-enable-routing.rsc", "03-disable-routing.rsc", "04-uninstall.rsc", WORKER)}
    package["upgrade-profile.rsc"] = migration(files, "0.97b", mapping)
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as archive:
        for name, body in sorted(package.items()):
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            archive.writestr(entry, body, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    return buf.getvalue()
