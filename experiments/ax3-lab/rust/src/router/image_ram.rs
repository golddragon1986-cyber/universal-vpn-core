//! The job and receipt live on a RouterOS tmpfs. The old panel dies on stop;
// the new process acknowledges its own configuration ID over the pinned REST connection.
use super::*;
use std::time::Instant;

const MIB: u64 = 1024 * 1024;
const INVALID: &str = "Невозможно подтвердить параметры образа ARM или ARM64";
const MEMORY: &str = "Недостаточно свободной ОЗУ для резерва и его проверки";
const HOST_ERROR: &str = "Нужна штатная установка UvpnC с доступом к RouterOS";
const RECEIPT: &str = r#":local f [/file find where name="uvpn-upgrade/state.txt"]; :local d [/disk find where slot="uvpn-upgrade" and type="tmpfs" and mounted=yes and mount-point="uvpn-upgrade"]; :if ([:len $f]=1 && [:len $d]=1) do={:put [/file get $f contents]} else={:put "none"}"#;
const SNAPSHOT: &str = r#":local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]; :if ([:len $c]=1) do={:put ([:tostr [/container get $c image-id]] . "|" . [:tostr [/container get $c container-size]] . "|" . [:tostr [/system resource get free-memory]])}"#;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Candidate {
    build: String,
    id: String,
    size: u64,
    files: u64,
    blocks: u64,
    platform: String,
    remote: String,
    #[serde(skip)]
    pinned: bool,
}

fn platform() -> Checked<String> {
    let machine = match crate::components::GOARCH {
        "arm" => "armv7",
        "arm64" => "arm64",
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
    cfg!(any(target_arch = "aarch64", target_arch = "arm"))
        && crate::veth::managed()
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
    if !matches!(cpu, "armv7" | "armv7-upx" | "arm64" | "arm64-upx")
        || !hex(previous, 64)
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
    // A cached source size can describe a partial extraction. The verified
    // tmpfs allocation, checked before removal, is the authoritative limit.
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
    let next = candidate(&cpu, &id)?;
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
    Ok(
        json!({"ok":true,"current":build(),"previous":id,"candidate":next,"source":source,
        "mode":"ram","platform":cpu,"ram_mib":need(&cpu)/MIB,"available_mib":free/MIB}),
    )
}

fn worker(id: &str, old: &str, next: &Candidate) -> Checked<String> {
    if !hex(id, 32) {
        return Err(STALE);
    }
    validate(next, &next.platform, old, 96 * MIB)?;
    Ok(include_str!("image_ram.rsc")
        .replace("@JOB@", id)
        .replace("@OLD@", old)
        .replace("@NEW@", &next.id)
        .replace("@IMAGE@", &next.remote)
        .replace("@BLOCKS@", &next.blocks.to_string())
        .replace("@PINNED@", if next.pinned { "true" } else { "false" })
        .replace("@NEED@", &need(&next.platform).to_string())
        .replace("@PAYLOAD@", &next.files.to_string()))
}

pub(super) fn install(args: &Value) -> Checked<Value> {
    if busy() || args["confirm"] != true || args["mode"] != "ram" {
        return Err(STALE);
    }
    let (old, cpu, next, _) = offer()?;
    let target = next.ok_or(STALE)?;
    let id = s(args, "id");
    if args["previous"] != old || args["target"] != target.id {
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
    let mut digest = String::new();
    let mut healthy = false;
    if matches!(r.phase, "trial" | "restoring" | "ready" | "rollback") {
        let expected = if matches!(r.phase, "trial" | "ready") {
            r.target
        } else {
            r.backup
        };
        digest = snapshot(&api)?.0;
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
      "restored_digest":r.backup,"digest":digest,"healthy":healthy}),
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
    v["mode"] = "ram".into();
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
            pinned: false,
            remote: format!("golddragon86/universal-vpn-core:0.93b-{cpu}"),
        }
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
            assert!(validate(&v, cpu, &old, 0).is_err());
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
            assert!(script.find("Registry DNS depends").unwrap() < script.find("$uxStop item=$uxOriginal").unwrap());
            assert!(
                script.find("snapshot verification failed").unwrap()
                    < script.find("$uxRemove item=$uxOriginal").unwrap()
            );
            assert!(script.find("$uxTargetBlocks>$uxBlocks").unwrap()
                < script.find("$uxRemove item=$uxOriginal").unwrap());
            assert!(script.contains("$uxLen + 4095") && script.contains("unexpected disk usage"));
            v.remote.push_str("\"; /system reboot");
            assert!(worker(&"c".repeat(32), &old, &v).is_err());
        }
    }
}
