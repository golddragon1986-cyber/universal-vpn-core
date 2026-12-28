//! The job receipt lives on tmpfs for every strategy. USB stages a second
//! root on the same volume. Other strategies use a snapshot in RAM.
use super::*;
use std::time::Instant;

const MIB: u64 = 1024 * 1024;
const STREAM_MIN: u64 = 80 * MIB;
const INVALID: &str = "Невозможно подтвердить параметры образа для этой платформы";
const MEMORY: &str = "Недостаточно свободной ОЗУ для резерва и его проверки";
const HOST_ERROR: &str = "Нужна штатная установка UvpnC с доступом к RouterOS";
const RECEIPT: &str = r#":local f [/file find where name="uvpn-upgrade/state.txt"]; :local d [/disk find where slot="uvpn-upgrade" and type="tmpfs" and mounted=yes and mount-point="uvpn-upgrade"]; :if ([:len $f]=1 && [:len $d]=1) do={:put [/file get $f contents]} else={:put "none"}"#;
const SNAPSHOT: &str = r#":local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]; :if ([:len $c]=1) do={:put ([:tostr [/container get $c image-id]] . "|" . [:tostr [/container get $c container-size]] . "|" . [:tostr [/system resource get free-memory]])}"#;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Stream {
    helper: String,
    seed: String,
    source: String,
    old_layer: String,
    target: String,
    old_blocks: u64,
    blocks: u64,
    build: String,
    #[serde(default)]
    panel_ack: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Candidate {
    build: String,
    id: String,
    size: u64,
    files: u64,
    blocks: u64,
    platform: String,
    remote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<Stream>,
    #[serde(skip)]
    pinned: bool,
    #[serde(skip)]
    usb: Option<Usb>,
}

#[derive(Debug, Clone)]
struct Usb {
    location: String,
    volume: String,
    free: u64,
}

impl Usb {
    fn probe(api: &Session) -> Checked<Option<Self>> {
        let query = concat!(
            "{\n",
            include_str!("image_usb_disk.rsc"),
            r#"
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $c]!=1) do={:error "service unavailable"}
:local rootPath [:tostr [/container get $c root-dir]]
:local diskId [$uxUsbDisk path=$rootPath]
:if ([:typeof $diskId]="id") do={
    :put ([:tostr $diskId] . "|" . $rootPath . "|" . [/disk get $diskId free])
} else={:put "none"}
}"#
        );
        Self::parse(&execute(api, query, true)?)
    }

    fn parse(reply: &str) -> Checked<Option<Self>> {
        if reply == "none" {
            return Ok(None);
        }
        let mut fields = reply.split('|');
        let disk = fields.next().ok_or(HOST_ERROR)?;
        let root = fields.next().ok_or(HOST_ERROR)?;
        let free = fields
            .next()
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or(HOST_ERROR)?;
        let (volume, leaf) = root
            .strip_prefix('/')
            .and_then(|p| p.split_once("/universal-vpn/"))
            .ok_or(HOST_ERROR)?;
        if fields.next().is_some()
            || !disk.strip_prefix('*').is_some_and(|s| {
                !s.is_empty() && s.len() <= 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
            })
            || !name(volume)
            || matches!(volume, "." | ".." | "flash")
            || !matches!(
                leaf,
                "rootfs" | "rootfs-09" | "rootfs-092" | "rootfs-usb-a" | "rootfs-usb-b"
            )
        {
            return Err(HOST_ERROR);
        }
        Ok(Some(Self {
            location: format!("{disk}|{root}"),
            volume: volume.to_owned(),
            free,
        }))
    }
}

impl Candidate {
    fn disk_need(&self) -> u64 {
        self.size
            .saturating_add(self.blocks)
            .saturating_add(16 * MIB)
    }
    fn choose(&mut self, disk: Option<Usb>, old: &str) {
        self.usb = disk.filter(|d| d.free >= self.disk_need());
        if self.usb.is_some()
            || self
                .stream
                .as_ref()
                .is_some_and(|v| self.platform != "armv7" || v.source != old || !v.panel_ack)
        {
            self.stream = None;
        }
    }
    fn confirmed(&self, args: &Value) -> bool {
        let matching_disk = match &self.usb {
            Some(d) => args["mode"] == "usb" && args["location"] == d.location,
            None => args["mode"] == "ram",
        };
        matching_disk && args["stream"].as_bool().unwrap_or(false) == self.stream.is_some()
    }
}

fn platform() -> Checked<String> {
    let machine = match crate::components::GOARCH {
        "arm" => "armv7",
        "arm64" => "arm64",
        "386" => "386",
        "amd64" => "amd64",
        _ => return Err(INVALID),
    };
    let label = fs::read_to_string("/usr/local/lib/mihomo-panel/VERSION").map_err(|_| INVALID)?;
    Ok(format!(
        "{}{}",
        machine,
        if label.trim().ends_with("-upx") {
            "-upx"
        } else {
            ""
        }
    ))
}

fn build() -> String {
    [
        "/usr/local/lib/mihomo-panel/IMAGE_BUILD",
        "/usr/local/lib/mihomo-panel/VERSION",
    ]
    .iter()
    .filter_map(|path| fs::read_to_string(path).ok())
    .map(|s| s.trim().to_owned())
    .find(|s| name(s))
    .unwrap_or_default()
}

fn supported() -> bool {
    cfg!(all(
        target_os = "linux",
        any(
            target_arch = "aarch64",
            target_arch = "arm",
            target_arch = "x86",
            target_arch = "x86_64"
        )
    )) && crate::veth::managed()
        && super::super::env_ready()
}

fn need(cpu: &str) -> u64 {
    match cpu {
        "armv7-upx" => 128 * MIB,
        "arm64-upx" => 144 * MIB,
        _ => 160 * MIB,
    }
}

fn snapshot(api: &Session) -> Checked<(String, u64, u64)> {
    let reply = execute(api, SNAPSHOT, true)?;
    let fields = reply.split('|').collect::<Vec<_>>();
    match fields.as_slice() {
        [id, n, free] if hex(id, 64) => Ok((
            id.to_string(),
            n.parse().unwrap_or_default(),
            free.parse().map_err(|_| HOST_ERROR)?,
        )),
        _ => Err(HOST_ERROR),
    }
}

fn validate(next: &Candidate, cpu: &str, previous: &str, bytes: u64) -> Checked<()> {
    let expected = format!("golddragon86/universal-vpn-core:{}-{}", next.build, cpu);
    if !matches!(
        cpu.strip_suffix("-upx").unwrap_or(cpu),
        "armv7" | "arm64" | "386" | "amd64"
    ) || !hex(previous, 64)
        || !name(&next.build)
        || !hex(&next.id, 64)
        || next.id == previous
        || next.platform != cpu
        || next.remote != expected
        || !(MIB..=48 * MIB).contains(&next.size)
        || !(MIB..=96 * MIB).contains(&next.files)
        || !(next.files..=104 * MIB).contains(&next.blocks)
        || next.blocks % 4096 != 0
        || !(MIB..=96 * MIB).contains(&bytes)
    {
        return Err(INVALID);
    }
    if let Some(stream) = &next.stream {
        if cpu != "armv7"
            || !stream.panel_ack
            || stream.source != previous
            || stream.build != next.build
            || stream.target != next.id
            || !hex(&stream.helper, 64)
            || !hex(&stream.seed, 64)
            || !hex(&stream.old_layer, 64)
            || stream.blocks != next.blocks
            || stream.old_blocks > 104 * MIB
            || stream.old_blocks % 4096 != 0
            || stream.old_blocks < next.blocks + 65536
            || stream.seed == next.id
            || stream.helper == stream.seed
        {
            return Err(INVALID);
        }
    }
    // RouterOS can report only a partial logical size, even while running.
    // The verified snapshot's allocated blocks are the hard limit for the swap.
    Ok(())
}

fn candidate(cpu: &str, id: &str) -> Checked<Option<Candidate>> {
    // Private test images can be pinned by the administrator. The HTTP client
    // can never select a registry, repo, path, platform, size or arbitrary tag.
    if Path::new(STORE).join("catalog.json").is_file() {
        let catalog: Value = load("catalog.json")?;
        if catalog["method"] == "ram" {
            let pin = catalog["target"]
                .as_str()
                .filter(|v| hex(v, 64))
                .ok_or(INVALID)?;
            if pin != id {
                let mut desc: Candidate = load(&format!("{pin}.json"))?;
                if desc.id != pin || desc.platform != cpu {
                    return Err(INVALID);
                }
                desc.pinned = true;
                return Ok(Some(desc));
            }
        }
    }
    crate::upgrade::github::ram_image_offer()?
        .map(Candidate::deserialize)
        .transpose()
        .map_err(|_| INVALID)
}

fn offer() -> Checked<(String, String, Option<Candidate>, u64)> {
    if !supported() {
        return Err(HOST_ERROR);
    }
    let cpu = platform()?;
    let api = Session::new()?;
    let (id, bytes, available) = snapshot(&api)?;
    let mut next = candidate(&cpu, &id)?;
    if let Some(im) = next.as_mut() {
        im.choose(Usb::probe(&api)?, &id);
    }
    if let Some(target) = &next {
        validate(target, &cpu, &id, bytes)?;
        if available < 32 * MIB {
            return Err(MEMORY);
        }
        // No inactive filesystem or archive on /etc/mihomo.
        if crate::storage::available(crate::storage::Target::Data)? < MIB {
            return Err("Освободите хотя бы 1 МиБ для служебных данных");
        }
    }
    Ok((id, cpu, next, available))
}

pub(super) fn check() -> Checked<Value> {
    let (id, cpu, next, free) = offer()?;
    let source = if next.as_ref().is_some_and(|im| im.pinned) {
        "Registry"
    } else {
        "Docker Hub"
    };
    if let Some((target, disk)) = next.as_ref().and_then(|v| v.usb.as_ref().map(|d| (v, d))) {
        return Ok(
            json!({"ok":true,"current":build(),"previous":id,"candidate":target,"source":source,
            "mode":"usb","stream":false,"platform":cpu,"available_mib":free/MIB,
            "location":disk.location,"volume":disk.volume,"disk_mib":target.disk_need().div_ceil(MIB),
            "free_disk_mib":disk.free/MIB}),
        );
    }
    let streaming = next.as_ref().is_some_and(|v| v.stream.is_some());
    let required = if streaming { STREAM_MIN } else { need(&cpu) };
    Ok(
        json!({"ok":true,"current":build(),"previous":id,"candidate":next,"source":source,
        "mode":"ram","stream":streaming,"platform":cpu,"ram_mib":required/MIB,"available_mib":free/MIB}),
    )
}

fn worker(id: &str, old: &str, next: &Candidate) -> Checked<String> {
    if !hex(id, 32) {
        return Err(STALE);
    }
    validate(next, &next.platform, old, 96 * MIB)?;
    let mut script = include_str!("image_worker.rsc").to_owned();
    if next.usb.is_none() {
        script = script.replace("@TRANSITION@", include_str!("image_switch.rsc"));
    }
    let sections = if next.usb.is_some() {
        include_str!("image_usb.rsc")
    } else if next.stream.is_some() {
        include_str!("image_stream.rsc")
    } else {
        include_str!("image_ram.rsc")
    };
    for section in sections.split("#%").skip(1) {
        let (key, body) = section.split_once('\n').ok_or(STATE)?;
        script = script.replace(&format!("@{}@", key.trim()), body.trim_end());
    }
    let mut required = need(&next.platform);
    if let Some(disk) = &next.usb {
        if next.stream.is_some() || disk.free < next.disk_need() {
            return Err(STALE);
        }
        required = next.disk_need();
        script = script
            .replace("@USB_DISK@", include_str!("image_usb_disk.rsc"))
            .replace("@USB_LOCATION@", &disk.location);
    } else if let Some(v) = &next.stream {
        required = STREAM_MIN;
        script = script
            .replace("@HELPER@", &v.helper)
            .replace("@SEED@", &v.seed)
            .replace("@OLD_LAYER@", &v.old_layer)
            .replace("@BUILD@", &next.build)
            .replace("@STAGED@", "false")
            .replace("@SOURCE_BLOCKS@", &v.old_blocks.to_string());
    }
    let script = script
        .replace("@JOB@", id)
        .replace("@OLD@", old)
        .replace("@NEW@", &next.id)
        .replace("@IMAGE@", &next.remote)
        .replace("@BLOCKS@", &next.blocks.to_string())
        .replace("@PINNED@", if next.pinned { "true" } else { "false" })
        .replace("@NEED@", &required.to_string())
        .replace("@PAYLOAD@", &next.files.to_string());
    if script.contains('@') || script.len() >= 60000 {
        return Err(STATE);
    }
    Ok(script)
}

pub(super) fn install(args: &Value) -> Checked<Value> {
    if busy() || args["confirm"] != true {
        return Err(STALE);
    }
    let (old, cpu, next, _) = offer()?;
    let target = next.ok_or(STALE)?;
    let id = s(args, "id");
    if args["previous"] != old || args["target"] != target.id || !target.confirmed(args) {
        return Err(STALE);
    }
    let script = worker(id, &old, &target)?;
    let _writer = crate::storage::writer()?;
    let api = Session::new()?;
    if execute(&api, RECEIPT, true)? != "none" {
        return Err("Проверьте незавершённое обновление на RAM-диске uvpn-upgrade");
    }
    let (actual, bytes, free) = snapshot(&api)?;
    if actual != old || free < 32 * MIB {
        return Err(STALE);
    }
    validate(&target, &cpu, &old, bytes)?;
    if crate::migrate083::health()["ready"] != true {
        return Err("Проверьте состояние ядра перед обновлением");
    }
    // Run the same preflight synchronously. No change is made above the
    // boundary, and the worker repeats these tests just before stopping.
    let pre = script
        .split_once(":onerror uxWhy in={")
        .ok_or(STATE)?
        .0
        .to_owned()
        + "\n:put \"validated\"\n}";
    if execute(&api, &pre, true)? != "validated" {
        return Err("Проверьте VETH, том данных, реестр, размер образа и свободную ОЗУ");
    }
    ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| STALE)?;
    *LAST.lock().unwrap() = None;
    let receipt = execute(&api, &script, false);
    follow(Some(id.into()));
    match receipt {
        Ok(job) if job.starts_with('*') => Ok(json!({"ok":true,"job":job})),
        _ => Ok(json!({"ok":true,"uncertain":true})),
    }
}

#[derive(Debug)]
struct Receipt<'a> {
    id: &'a str,
    old: &'a str,
    target: &'a str,
    backup: &'a str,
    phase: &'a str,
    flag: &'a str,
}
fn parse(raw: &str) -> Checked<Receipt<'_>> {
    let mut parts = raw.split('/');
    let mut field = || parts.next().ok_or(STATE);
    let r = Receipt {
        id: field()?,
        old: field()?,
        target: field()?,
        backup: field()?,
        phase: field()?,
        flag: parts.next().unwrap_or(""),
    };
    if parts.next().is_some()
        || !hex(r.id, 32)
        || !hex(r.old, 64)
        || !hex(r.target, 64)
        || r.target == r.old
        || !(r.backup == "-" || hex(r.backup, 64))
        || !matches!(r.flag, "" | "ok" | "seen")
        || !matches!(
            r.phase,
            "starting"
                | "saving"
                | "verifying"
                | "switching"
                | "pulling"
                | "trial"
                | "restoring"
                | "ready"
                | "rollback"
                | "failed"
        )
    {
        return Err(STATE);
    }
    if matches!(r.phase, "rollback" | "restoring") && !hex(r.backup, 64) {
        return Err(STATE);
    }
    Ok(r)
}
fn acknowledge(api: &Session, raw: &str, flag: &str) -> Checked<()> {
    // Only canonical, validated fields can enter the compare-and-set command.
    let r = parse(raw)?;
    if !r.flag.is_empty() || !matches!(flag, "ok" | "seen") {
        return Err(STATE);
    }
    let script = format!(
        r#":local f [/file find where name="uvpn-upgrade/state.txt"]; :if ([:len $f]=1 && [/file get $f contents]="{raw}") do={{/file set $f contents="{raw}/{flag}"; :put "accepted"}}"#
    );
    if execute(api, &script, true)? != "accepted" {
        return Err(STATE);
    }
    Ok(())
}

// A streamed root keeps the seed ID in RouterOS. Only the matching root
// marker can bind that ID to a release. Never translate rollback IDs.
fn installed_digest(physical: &str, expected: &str, phase: &str, marker: &str) -> Checked<String> {
    if physical == expected
        || (matches!(phase, "trial" | "ready") && marker == format!("{physical}/{expected}"))
    {
        return Ok(expected.to_owned());
    }
    Err(STATE)
}

fn observe_ram(wanted: Option<&str>) -> Checked<Option<bool>> {
    let api = Session::new()?;
    let raw = execute(&api, RECEIPT, true)?;
    if raw == "none" {
        return Ok(None);
    }
    let r = parse(&raw)?;
    if wanted.is_some_and(|id| id != r.id) {
        return Err(STALE);
    }
    let terminal = matches!(r.phase, "ready" | "rollback" | "failed");
    let mut physical = String::new();
    let mut digest = String::new();
    let mut healthy = false;
    if matches!(r.phase, "trial" | "restoring" | "ready" | "rollback") {
        let expected = if matches!(r.phase, "trial" | "ready") {
            r.target
        } else {
            r.backup
        };
        physical = snapshot(&api)?.0;
        let marker = if physical == expected {
            String::new()
        } else {
            fs::read_to_string("/.uvstream-installed").map_err(|_| STATE)?
        };
        digest = installed_digest(&physical, expected, r.phase, &marker)?;
        healthy = digest == expected && crate::migrate083::health()["ready"] == true;
        if !healthy {
            return Err(STATE);
        }
        if !terminal && r.flag.is_empty() {
            acknowledge(&api, &raw, "ok")?
        }
    }
    *LAST.lock().unwrap() = Some(
        json!({"id":r.id,"state":r.phase,"previous":r.old,"target":r.target,
      "restored_digest":r.backup,"digest":digest,"router_image_id":physical,"healthy":healthy}),
    );
    if terminal && r.flag.is_empty() {
        let _ = acknowledge(&api, &raw, "seen");
    }
    Ok(Some(terminal))
}
fn follow(wanted: Option<String>) {
    thread::spawn(move || {
        let start = Instant::now();
        let startup = wanted.is_none();
        let mut observed = false;
        loop {
            let seconds = start.elapsed().as_secs();
            match observe_ram(wanted.as_deref()) {
                Ok(Some(true)) => break,
                Ok(Some(false)) => observed = true,
                Ok(None) if startup || seconds >= 15 => break,
                Err(_) if !observed && startup && seconds >= 65 => break,
                _ => {}
            }
            if seconds >= 1100 {
                break;
            }
            thread::sleep(Duration::from_secs(2));
        }
        let mut last = LAST.lock().unwrap();
        if let Some(ref mut v) = *last {
            if !matches!(s(v, "state"), "ready" | "rollback" | "failed") {
                v["state"] = "failed".into();
            }
        } else if let Some(id) = wanted {
            *last = Some(json!({"id":id,"state":"failed"}));
        }
        ACTIVE.store(false, Ordering::Release);
    });
}
pub(super) fn resume() {
    if supported() {
        ACTIVE.store(true, Ordering::Release);
        follow(None);
    }
}
pub(super) fn status() -> Value {
    let mut v = LAST
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| json!({"state":"idle"}));
    v["enabled"] = supported().into();
    v["mode"] = "auto".into();
    v["build"] = build().into();
    v["platform"] = platform().unwrap_or_default().into();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate_for(cpu: &str) -> Candidate {
        Candidate {
            build: "0.93b".into(),
            id: "a".repeat(64),
            size: 26 * MIB,
            files: 67 * MIB,
            blocks: 69 * MIB,
            platform: cpu.into(),
            stream: None,
            usb: None,
            pinned: false,
            remote: format!("golddragon86/universal-vpn-core:0.93b-{cpu}"),
        }
    }
    #[test]
    fn image_update_usb_precedes_ram_for_every_release_platform() {
        let old = "b".repeat(64);
        for arch in ["armv7", "arm64", "386", "amd64"] {
            for suffix in ["", "-upx"] {
                let mut v = candidate_for(&format!("{arch}{suffix}"));
                let location = "*A|/Media/universal-vpn/rootfs";
                let disk = |n| Usb::parse(&format!("{location}|{n}")).unwrap();
                let needed = 111 * MIB;
                let confirmation = json!({"mode":"usb","location":location,"stream":false});
                v.choose(disk(needed - 1), &old);
                assert!(v.usb.is_none() && !v.confirmed(&confirmation));
                v.choose(disk(needed), &old);
                assert!(v.confirmed(&confirmation));
                assert!(!v
                    .confirmed(&json!({"mode":"usb","location":"*B|/Media/universal-vpn/rootfs"})));
                assert!(!v.confirmed(&json!({"mode":"ram"})));
                let text = worker(&"a".repeat(32), &old, &v).unwrap();
                assert!(
                    !text.contains('@')
                        && !text.contains("/container save")
                        && !text.contains("/tool fetch")
                );
                assert!(text.contains(location) && text.contains(&v.remote));
                let pos = |key: &str| text.find(key).unwrap();
                assert!(pos("remote-image=$uxImage") < pos("verify new USB image"));
                assert!(pos("verify new USB image") < pos("$uxStop item=$uxOriginal"));
                assert!(pos("startup not confirmed") < pos("$uxRemove item=$uxOriginal"));
                assert!(text.contains("/container start $uxOriginal"));
                v.choose(None, &old);
                assert!(v.usb.is_none() && !v.confirmed(&confirmation));
            }
        }
        for input in [
            "*1|/../universal-vpn/rootfs|42",
            "*1|/flash/universal-vpn/rootfs|42",
            "*1|/usb1/universal-vpn/rootfs-redir83|42",
            "*2|/u\"sb/universal-vpn/rootfs|42",
            "*1|/a/universal-vpn/rootfs|42|bad",
        ] {
            assert!(Usb::parse(input).is_err());
        }
        assert!(Usb::parse("none").unwrap().is_none());
    }

    #[test]
    fn image_update_stream_receipt_is_not_a_rollback_id() {
        let (seed, target) = ("a".repeat(64), "b".repeat(64));
        let marker = format!("{seed}/{target}");
        assert_eq!(
            installed_digest(&seed, &target, "trial", &marker).unwrap(),
            target
        );
        assert!(installed_digest(&seed, &target, "restoring", &marker).is_err());
        assert!(installed_digest(&seed, &target, "ready", "").is_err());
        assert!(installed_digest(&seed, &"c".repeat(64), "ready", &marker).is_err());
        assert_eq!(
            installed_digest(&seed, &seed, "rollback", "").unwrap(),
            seed
        );
    }
    #[test]
    fn image_update_stream_is_bound_to_both_images() {
        let old = "b".repeat(64);
        let mut v = candidate_for("armv7");
        v.stream = Some(Stream {
            source: old.clone(),
            target: v.id.clone(),
            build: v.build.clone(),
            seed: "d".repeat(64),
            helper: "e".repeat(64),
            old_layer: "f".repeat(64),
            old_blocks: 74 * MIB,
            blocks: v.blocks,
            panel_ack: true,
        });
        let run = |target: &Candidate| worker(&"c".repeat(32), &old, target);
        let mut both = v.clone();
        both.choose(
            Usb::parse("*A|/storage/universal-vpn/rootfs-usb-a|200000000").unwrap(),
            &old,
        );
        assert!(both.stream.is_none() && both.usb.is_some());
        assert!(run(&both).unwrap().contains("remote-image=$uxImage"));
        let script = run(&v).unwrap();
        assert!(script.contains(":local uxNeed 83886080"));
        assert!(script.contains("0.93b-stream-armv7"));
        assert!(
            !script.contains('@')
                && !script.contains("/tool fetch")
                && !script.contains("scheduler")
        );
        let pos = |s: &str| script.find(s).unwrap();
        assert!(pos("untrusted verifier") < pos("invalid verification receipt"));
        assert!(pos("invalid verification receipt") < pos("$uxRemove item=$uxOriginal"));
        assert!(pos("incomplete stream") < pos("startup not confirmed"));
        assert!(pos("startup not confirmed") < pos("bad restored image"));
        assert!(worker(&"c".repeat(32), &"1".repeat(64), &v).is_err());
        v.stream.as_mut().unwrap().panel_ack = false;
        assert!(run(&v).is_err());
        v.stream.as_mut().unwrap().panel_ack = true;
        v.stream.as_mut().unwrap().helper.push('"');
        assert!(run(&v).is_err());
    }
    #[test]
    fn image_update_receipts_are_strict() {
        let base = format!(
            "{}/{}/{}/{}",
            "f".repeat(32),
            "a".repeat(64),
            "b".repeat(64),
            "c".repeat(64)
        );
        for suffix in ["trial", "trial/ok", "rollback", "ready/seen", "failed"] {
            assert!(parse(&format!("{base}/{suffix}")).is_ok())
        }
        for suffix in [
            "unknown",
            "ready/ok/x",
            "failed\"; /system reboot",
            "trial/yo",
        ] {
            assert!(parse(&format!("{base}/{suffix}")).is_err())
        }
        assert!(parse(&format!(
            "{}/{}/{}/-/rollback",
            "f".repeat(32),
            "a".repeat(64),
            "b".repeat(64)
        ))
        .is_err());
    }
    #[test]
    fn image_update_ram_platforms_and_guards() {
        let old = "b".repeat(64);
        for cpu in ["armv7", "arm64", "armv7-upx", "arm64-upx"] {
            let mut v = candidate_for(cpu);
            assert!(validate(&v, cpu, &old, 51 * MIB).is_ok());
            assert!(validate(&v, cpu, &old, 68 * MIB).is_ok());
            let script = worker(&"c".repeat(32), &old, &v).unwrap();
            assert!(
                script.contains("/container save")
                    && !script.contains("repull")
                    && !script.contains("/tool fetch")
                    && !script.contains("scheduler")
            );
            assert!(!script.contains('@') && !script.contains("/file remove"));
            assert!(
                script.find("$uxTargetBlocks>$uxBlocks").unwrap()
                    < script.find("$uxRemove item=$uxOriginal").unwrap()
            );
            assert!(
                script.find("snapshot verification failed").unwrap()
                    < script.find("$uxRemove item=$uxOriginal").unwrap()
            );
            v.remote.push_str("\"; /system reboot");
            assert!(worker(&"c".repeat(32), &old, &v).is_err());
        }
    }
}
