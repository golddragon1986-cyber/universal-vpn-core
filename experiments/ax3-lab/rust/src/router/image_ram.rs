//! The job receipt lives on tmpfs for every strategy. A second root can be
//! staged on USB or internal storage. Smaller volumes use a snapshot in RAM.
use super::*;
use crate::upgrade::github::ReleaseRef;
use std::time::Instant;
#[path="image_diagnostics.rs"]
pub(crate) mod diagnostics;

const MIB: u64 = 1024 * 1024;
const STREAM_MIN: u64 = 80 * MIB;
const INVALID: &str = "Невозможно подтвердить параметры образа для этой платформы";
const MEMORY: &str = "Недостаточно свободной ОЗУ для резерва и его проверки";
const HOST_ERROR: &str = "Нужна штатная установка UvpnC с доступом к RouterOS";
const RECEIPT: &str = r#":local f [/file find where name="uvpn-upgrade/state.txt"]; :local d [/disk find where slot="uvpn-upgrade" and type="tmpfs" and mounted=yes and mount-point="uvpn-upgrade"]; :if ([:len $f]=1 && [:len $d]=1) do={:if ([/file get $f size]<=512) do={:put [/file get $f contents]} else={:put "invalid"}} else={:put "none"}"#;
const SNAPSHOT: &str = r#":local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]; :if ([:len $c]=1) do={:put ([:tostr [/container get $c image-id]] . "|" . [:tostr [/container get $c container-size]] . "|" . [:tostr [/system resource get free-memory]])}"#;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Stream {
    #[serde(default)]
    platform: String,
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
    #[serde(default,skip_serializing_if="Option::is_none")]
    layers: Option<Vec<Layer>>,
    #[serde(skip)]
    reuse: Vec<String>,
    #[serde(default)]
    archive: bool,
    #[serde(default)]
    asset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    release: Option<ReleaseRef>,
    #[serde(default)]
    downgrade: bool,
    #[serde(default)]
    legacy_health: bool,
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
    staging: Option<StagingDisk>,
}

#[derive(Debug, Clone)]
struct StagingDisk {
    cached:Vec<String>,
    internal: bool,
    location: String,
    volume: String,
    free: u64,
}
#[derive(Debug,Clone,Deserialize,Serialize)]
struct Layer {
    name:String,
    sha256:String,
    diff_id:String,
    bytes:u64,
    blocks_4k:u64,
}

struct Resources {
    staging: Option<StagingDisk>,
    volume: String,
    disk: u64,
    flash: u64,
    data: u64,
    total: u64,
    free: u64,
}
impl Resources {
    fn describe(&self, image: &Candidate) -> Value {
        let need_ram = image.after_stop();
        let lack = |needed: u64, available: u64| needed.saturating_sub(available).div_ceil(MIB);
        json!({"free_ram":self.free,"total_ram":self.total,"volume":self.volume,
          "disk":self.disk,"flash":self.flash,"data":self.data,"usb":self.staging.as_ref().is_some_and(|d| !d.internal),
          "usb_need":image.disk_need(),"usb_lack":lack(image.disk_need(),self.disk),
          "start_lack":lack(image.start_min(),self.free),"start_mib":image.start_min()/MIB,"disk_lack":lack(MIB,self.disk.min(self.data)),
          "stop_lack":lack(need_ram,self.free),"capacity_lack":lack(need_ram,self.total),
          "launch_mib":launch_min(&image.platform)/MIB,"blocked":self.blocked(image).is_some()})
    }
    fn blocked(&self, image: &Candidate) -> Option<&'static str> {
        if self.disk.min(self.data) < MIB {
            return Some("Нужен 1 МиБ на диске контейнера и томе данных");
        }
        if self.free < image.start_min() {
            if image.internal() || image.archive {
                return Some("Для загрузки через RAM-диск нужно 96 МиБ свободной ОЗУ");
            }
            return Some("Для запуска обновления нужно 32 МиБ свободной ОЗУ");
        }
        if self.total < image.after_stop() {
            return Some(MEMORY);
        }
        None
    }
}

impl StagingDisk {
    fn mode(&self) -> &'static str {
        if self.internal { "internal" } else { "usb" }
    }

    fn probe(api: &Session, free: u64) -> Checked<Resources> {
        let query = concat!(
            "{\n",
            include_str!("image_usb_disk.rsc"),
            r#"
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth" and running=yes]
:if ([:len $c]!=1) do={:error "service unavailable"}
:local rootPath [:tostr [/container get $c root-dir]]
:local diskId [$uxUsbDisk path=$rootPath localRoot=false]
:local internal [/system resource get free-hdd-space]
:local volName "internal"
:local volFree $internal
:if ([:pick $rootPath 0 15]!="/universal-vpn/" && [:pick $rootPath 0 7]!="/flash/") do={
    :set volName [:pick $rootPath 1 [:find $rootPath "/" 1]]
    :local mountedDisk [/disk find where mount-point=$volName and mounted=yes and mount-filesystem=yes]
    :if ([:len $mountedDisk]!=1 || [/disk get $mountedDisk mount-read-only]!=false || [/disk get $mountedDisk type]="tmpfs") do={:error "invalid volume"}
    :set volFree [/disk get $mountedDisk free]
}
:local cache ""
:local baseDir ([:pick $rootPath 0 [:find $rootPath "/rootfs"]] . "/layers")
:if ([:tostr [/container get $c layer-dir]]=$baseDir && [:tostr [/container config get layer-dir]]!=$baseDir) do={
    :foreach key in=[/container get $c layers] do={
        :if ([:len $key]=64 && $key~"^[a-f0-9]+\$") do={:set cache ($cache . $key . ",")}
    }
}
:local storage ($volName . "|" . $volFree . "|" . $internal . "|" . [/system resource get total-memory] . "|" . $cache . "|")
:if ([:typeof $diskId]="id") do={
    :put ($storage . [:tostr $diskId] . "|" . $rootPath . "|" . [/disk get $diskId free])
} else={
    :if ($rootPath~"^/(flash/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$") do={
        :put ($storage . "internal|" . $rootPath . "|" . $internal)
    } else={:put ($storage . "none")}
}
}"#
        );
        let raw = execute(api, query, true)?;
        let mut fields = raw.splitn(6, '|');
        let volume = fields
            .next()
            .filter(|s| name(s))
            .ok_or(HOST_ERROR)?
            .to_owned();
        let mut number = || {
            fields
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or(HOST_ERROR)
        };
        let (disk, flash, total) = (number()?, number()?, number()?);
        let hashes=fields.next().ok_or(HOST_ERROR)?;
        let mut staging = Self::parse(fields.next().ok_or(HOST_ERROR)?)?;
        if let Some(disk)=staging.as_mut() {
            disk.cached=hashes.split(',').filter(|v|hex(v,64)).map(str::to_owned).collect();
        }
        Ok(Resources {
            staging,
            volume,
            disk,
            flash,
            total,
            free,
            data: crate::storage::available(crate::storage::Target::Data)?,
        })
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
        let internal = disk == "internal";
        let (volume, leaf) = if internal {
            let leaf = root.strip_prefix("/universal-vpn/")
                .or_else(|| root.strip_prefix("/flash/universal-vpn/"))
                .ok_or(HOST_ERROR)?;
            ("internal", leaf)
        } else {
            root.strip_prefix('/')
                .and_then(|p| p.split_once("/universal-vpn/"))
                .ok_or(HOST_ERROR)?
        };
        if fields.next().is_some()
            || !internal && !disk.strip_prefix('*').is_some_and(|s| {
                !s.is_empty() && s.len() <= 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
            })
            || !name(volume)
            || matches!(volume, "." | ".." | "flash")
            || !(matches!(leaf, "rootfs" | "rootfs-usb-a" | "rootfs-usb-b")
                || leaf.strip_prefix("rootfs-").is_some_and(|v|
                    (2..=6).contains(&v.len()) && v.bytes().all(|c| c.is_ascii_digit())))
        {
            return Err(HOST_ERROR);
        }
        Ok(Some(Self {
            cached:vec![],
            internal,
            location: format!("{disk}|{root}"),
            volume: volume.to_owned(),
            free,
        }))
    }
}

impl Candidate {
    fn valid_layers(&self)->bool {
        let Some(layers)=&self.layers else{return true};
        if layers.len()!=3{return false}
        let mut size=0;
        let mut blocks=0;
        for (i,(d,role)) in layers.iter().zip(["base","core","panel"]).enumerate(){
            if d.name!=role || !hex(&d.sha256,64) || !hex(&d.diff_id,64) ||
                !(2..=48*MIB).contains(&d.bytes) || !(4096..=104*MIB).contains(&d.blocks_4k) ||
                d.blocks_4k%4096!=0 || layers[..i].iter().any(|x|x.sha256==d.sha256){return false}
            size+=d.bytes;blocks+=d.blocks_4k;
        }
        size<self.size && blocks==self.blocks
    }
    fn download_bytes(&self)->u64 {
        if !self.archive {
            if let Some(parts)=&self.layers {
                return parts.iter().filter(|d|!self.reuse.contains(&d.sha256)).fold(0u64,|sum,d|sum.saturating_add(d.bytes))
            }
        }
        self.size
    }
    fn internal(&self) -> bool {
        self.staging.as_ref().is_some_and(|d| d.internal)
    }
    fn start_min(&self) -> u64 {
        // Allow a 64 MiB pull directory in tmpfs plus the normal startup margin.
        if self.internal() || self.archive { 96 * MIB } else { 32 * MIB }
    }
    fn after_stop(&self) -> u64 {
        if self.staging.is_some() {
            return launch_min(&self.platform);
        }
        let base = if self.stream.is_some() {
            STREAM_MIN
        } else {
            need(&self.platform)
        };
        base.max(launch_min(&self.platform) + 40 * MIB)
    }
    fn disk_need(&self) -> u64 {
        let credit=self.layers.iter().flatten().filter(|d|self.reuse.contains(&d.sha256))
            .fold(0u64,|sum,d|sum.saturating_add(d.blocks_4k));
        self.download_bytes()
            .saturating_add(self.blocks.saturating_sub(credit))
            .saturating_add(16 * MIB)
    }
    fn choose(&mut self, disk: Option<StagingDisk>, old: &str) {
        self.reuse.clear();
        if !self.archive && self.valid_layers(){
            if let (Some(d),Some(layers))=(&disk,&self.layers){
                self.reuse=layers.iter().filter(|l|d.cached.contains(&l.sha256)).map(|l|l.sha256.clone()).collect();
            }
        }
        self.staging = disk.filter(|d| d.free >= self.disk_need());
        if self.staging.is_some()
            || self
                .stream
                .as_ref()
                .is_some_and(|v| v.platform != self.platform || v.source != old || !v.panel_ack)
        {
            self.stream = None;
        }
    }
    fn confirmed(&self, args: &Value) -> bool {
        let matching_disk = match &self.staging {
            Some(d) => args["mode"] == d.mode() && args["location"] == d.location,
            None => args["mode"] == "ram",
        };
        matching_disk && args["stream"].as_bool().unwrap_or(false) == self.stream.is_some()
            && args["downgrade"].as_bool().unwrap_or(false) == self.downgrade
            && args["archive"].as_bool().unwrap_or(false) == self.archive
    }
}

fn platform() -> Checked<String> {
    let machine = match crate::components::GOARCH {
        "arm" => "armv7",
        "arm64" => "arm64",
        "386" => "386",
        "amd64" => "amd64",
        _ => return Err("IMG_PLATFORM"),
    };
    let label = fs::read_to_string("/usr/local/lib/mihomo-panel/VERSION").map_err(|_| "IMG_PLATFORM")?;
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

// Packed binaries inflate on startup. Reuse the installer's conservative
// UPX headroom and measure it again after staging the rollback payload.
fn launch_min(cpu: &str) -> u64 {
    match cpu {
        "armv7-upx" => 100 * MIB,
        "arm64-upx" => 120 * MIB,
        "386-upx" | "amd64-upx" => 256 * MIB,
        _ => 0,
    }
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
    if next.archive {
        if next.pinned || next.release.is_none() || next.asset.is_none_or(|v| v==0 || v>i64::MAX as u64) {
            return Err("IMG_GH_ASSET");
        }
        if next.staging.is_none() {
            return Err("Для установки с GitHub освободите место для второго образа на диске контейнера");
        }
    }
    let expected = format!("golddragon86/universal-vpn-core:{}-{}", next.build, cpu);
    if !matches!(
        cpu.strip_suffix("-upx").unwrap_or(cpu),
        "armv7" | "arm64" | "386" | "amd64"
    ) || next.platform != cpu {
        return Err("IMG_PLATFORM");
    }
    if !hex(previous, 64) { return Err(HOST_ERROR); }
    if !hex(&next.id,64) || next.id == previous { return Err("IMG_TARGET_ID"); }
    if !name(&next.build) || next.remote != expected { return Err("IMG_REF"); }
    if !(MIB..=48 * MIB).contains(&next.size)
        || !(MIB..=96 * MIB).contains(&next.files)
        || !(next.files..=104 * MIB).contains(&next.blocks)
        || next.blocks % 4096 != 0
    {
        return Err("IMG_TARGET_SIZE");
    }
    if !next.valid_layers(){return Err("IMG_LAYERS")}
    if let Some(stream) = &next.stream {
        if stream.platform != cpu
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
            return Err("IMG_STREAM");
        }
    }
    // Only the snapshot path saves and imports the current container into RAM.
    // The side-by-side path keeps it intact and budgets the new image instead.
    if next.staging.is_none() && bytes < MIB {return Err("IMG_SOURCE_SIZE");}
    if next.staging.is_none() && bytes > 96 * MIB {
        return Err("Контейнер больше 96 МиБ. Для обновления освободите место для второго образа на диске контейнера");
    }
    Ok(())
}

fn candidate(cpu: &str, id: &str, selected: Option<&ReleaseRef>, archive:bool) -> Checked<Option<Candidate>> {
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
                if selected.is_some() {
                    return Err("Администратор закрепил локальную сборку. Выбор выпуска недоступен");
                }
                let mut desc: Candidate = load(&format!("{pin}.json"))?;
                if desc.id != pin || desc.platform != cpu {
                    return Err(INVALID);
                }
                desc.pinned = true;
                return Ok(Some(desc));
            }
        }
    }
    crate::upgrade::github::ram_image_offer(selected,archive)?
        .map(Candidate::deserialize)
        .transpose()
        .map_err(|_| "IMG_MANIFEST_FORMAT")
}

fn offer(args: &Value) -> Checked<(String, String, Option<Candidate>, Resources, u64)> {
    if !supported() {
        return Err(HOST_ERROR);
    }
    let cpu = platform()?;
    let api = Session::new()?;
    let (id, bytes, available) = snapshot(&api)?;
    let selected = args.get("release").map(ReleaseRef::deserialize).transpose().map_err(|_| STALE)?;
    let mut next = candidate(&cpu, &id, selected.as_ref(),args["archive"]==true)?;
    let resources = StagingDisk::probe(&api, available)?;
    if let Some(im) = next.as_mut() {
        im.archive |= args["archive"] == true;
        im.choose(resources.staging.clone(), &id);
    }
    Ok((id, cpu, next, resources, bytes))
}

pub(super) fn check(args: &Value) -> Checked<Value> {
    if busy() || execute(&Session::new()?, RECEIPT, true)? != "none" {
        return Err("Есть незавершённое задание. Не перезагружайте роутер. Проверьте uvpn-upgrade и журнал RouterOS");
    }
    let (id, cpu, next, limits, bytes) = offer(args)?;
    let free = limits.free;
    let mut resources = next.as_ref().map(|n| limits.describe(n));
    let mut terminal_only=false;
    if let Some(target)=&next {
        let shortage = target.staging.is_none() && (bytes>96*MIB || target.archive ||
            limits.staging.as_ref().is_some_and(|d| !d.cached.is_empty()));
        if shortage {
            let mut issue=diagnostics::issue(if limits.staging.is_none() {"ROS_STORAGE"} else {"IMG_SPACE"});
            issue["required"]=target.disk_need().into();
            issue["free"]=limits.disk.into();
            return Ok(json!({"ok":true,"current":build(),"previous":id,"candidate":target,
                "resources":resources,"blocked":true,"issue":issue}));
        }
        validate(target,&cpu,&id,bytes)?;
        if let Some(msg) = limits.blocked(target) {
            if let Some(r)=resources.as_mut() {r["issue"]=diagnostics::error_issue(msg);}
        } else {
            let api=Session::new()?;
            if crate::migrate083::health()["ready"]!=true {return Err("UPD_HEALTH")}
            let probe = worker(&"0".repeat(32),&id,target)?;
            terminal_only=(target.legacy_health || target.archive) && !fetch_available(&api);
            if !terminal_only {
                diagnostics::verify(&api,&probe)?;
            }
            // Check the registry and uncached blobs before asking a person to
            // confirm a switch. Revalidate again at install time, even when
            // the browser just saw a successful probe.
            if args["verify_source"] == true { check_source(target)?; }
        }
    }
    let source = if next.as_ref().is_some_and(|im| im.archive) {
        "GitHub Releases"
    } else if next.as_ref().is_some_and(|im| im.pinned) {
        "Registry"
    } else {
        "Docker Hub"
    };
    if let Some((target, disk)) = next.as_ref().and_then(|v| v.staging.as_ref().map(|d| (v, d))) {
        return Ok(
            json!({"ok":true,"current":build(),"previous":id,"candidate":target,"source":source,
            "mode":disk.mode(),"stream":false,"platform":cpu,"available_mib":free/MIB,"resources":resources,"terminal_only":terminal_only,
            "location":disk.location,"volume":disk.volume,"disk_mib":target.disk_need().div_ceil(MIB),
            "download_bytes":target.download_bytes(),"reuse":target.reuse.len(),
            "free_disk_mib":disk.free/MIB}),
        );
    }
    let streaming = next.as_ref().is_some_and(|v| v.stream.is_some());
    let required = next.as_ref().map(Candidate::after_stop).unwrap_or_default();
    Ok(
        json!({"ok":true,"current":build(),"previous":id,"candidate":next,"source":source,
        "mode":"ram","stream":streaming,"platform":cpu,"ram_mib":required/MIB,"available_mib":free/MIB,"resources":resources,"terminal_only":terminal_only}),
    )
}

fn worker(id: &str, old: &str, next: &Candidate) -> Checked<String> {
    if !hex(id, 32) {
        return Err(STALE);
    }
    validate(next, &next.platform, old, 96 * MIB)?;
    let mut script = include_str!("image_worker.rsc").to_owned();
    if next.staging.is_none() {
        script = script.replace("@TRANSITION@", include_str!("image_switch.rsc"));
    }
    let sections = if next.staging.is_some() {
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
    // Older targets cannot acknowledge a receipt. Use their existing
    // local VETH probe only for the trial. Recovery always uses the
    // original panel's receipt and job ID.
    let preflight = if next.legacy_health || next.archive {
        fetch_preflight()
    } else {
        String::new()
    };
    let trial = if next.legacy_health {
        if next.stream.is_some() || next.pinned || next.release.is_none() {
            return Err("IMG_STREAM");
        }
        format!(r#"$uxHealth item=$uxCurrent url=$uxUrl version="{}" digest=$uxNew"#, next.build)
    } else {
        r#"$uxReady item=$uxCurrent receipt=$uxReceipt expected=($uxPrefix . "trial")"#.to_owned()
    };
    script = script.replace("@LEGACY_PREFLIGHT@", &preflight).replace("@TRIAL_READY@", &trial);
    let mut required = next.after_stop();
    if let Some(disk) = &next.staging {
        if next.stream.is_some() || disk.free < next.disk_need() {
            return Err(STALE);
        }
        required = next.disk_need();
        let load = if next.archive {
            include_str!("image_github.rsc").replace("@RESOLVE_ASSET@",
                &format!(":set uxAsset {}", next.asset.ok_or("IMG_GH_ASSET")?))
        } else {
            include_str!("image_registry.rsc").to_owned()
        };
        let setup = if next.archive {
            format!(":local uxTarSize {}\n:set uxStartMin 100663296\n:set uxTmpSize 67108864", next.size)
        } else {
            ":if ($uxInternal) do={:set uxStartMin 100663296; :set uxTmpSize 67108864}".to_owned()
        };
        let mut check_cache=String::new();
        for key in &next.reuse {
            if !hex(key,64){return Err("IMG_LAYERS")}
            check_cache.push_str(&format!(":if ([:typeof [:find $uxPreviousLayers \"{key}\"]]!=\"num\" || [:len [/file find where name=($uxCacheFile . \"/{key}\") and type=\"container store\"]]!=1) do={{:error \"layer cache changed\"}}\n"));
        }
        script = script
            .replace("@CHECK_REUSE@", &check_cache)
            .replace("@DISK_SETUP@", &setup)
            .replace("@DISK_LOAD@", &load)
            .replace("@CLEAN_ARCHIVE@", if next.archive { r#" && [/file get $f name]!="uvpn-upgrade/target.tar""# } else { "" })
            .replace("@USB_DISK@", include_str!("image_usb_disk.rsc"))
            .replace("@USB_LOCATION@", &disk.location);
    } else if let Some(v) = &next.stream {
        script = script
            .replace("@HELPER@", &v.helper)
            .replace("@SEED@", &v.seed)
            .replace("@OLD_LAYER@", &v.old_layer)
            .replace("@BUILD@", &next.build)
            .replace("@PLATFORM@", &next.platform)
            .replace("@ARCH@", next.platform.trim_end_matches("-upx"))
            .replace(
                "@ENTRY@",
                if matches!(next.platform.trim_end_matches("-upx"), "386" | "amd64") {
                    "pc-ingress.sh"
                } else {
                    "native-entrypoint.sh"
                },
            )
            .replace("@STAGED@", "false")
            .replace("@SOURCE_BLOCKS@", &v.old_blocks.to_string());
    }
    let script = script
        .replace("@LAUNCH@", &launch_min(&next.platform).to_string())
        .replace("@USE_REGISTRY@", if next.archive { "false" } else { "true" })
        .replace("@DIRECT_CHECK@", include_str!("image_direct.rsc"))
        .replace("@TAG@", &format!("{}-{}", next.build, next.platform))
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

fn fetch_preflight() -> String {
    format!("{}\n{}\n:if (($uxStatus->\"version\")!=\"{}\") do={{:error \"panel changed\"}}",
        include_str!("image_health.rsc"), include_str!("image_health_preflight.rsc"),
        crate::native::PANEL_VERSION)
}
fn fetch_available(api:&Session)->bool {
    let probe = format!("{{\n{}\n:put \"validated\"\n}}",fetch_preflight());
    execute(api,&probe,true).as_deref()==Ok("validated")
}

// An administrator can run the exact same pinned job when the panel's REST
// account cannot use Fetch. A plain import only runs the read-only checks.
fn terminal_job(script: &str, id: &str) -> Checked<Value> {
    let (checks, changes) = script.split_once(":onerror uxWhy in={").ok_or(STATE)?;
    if !hex(id, 32) { return Err(STALE); }
    let name = format!("uvpn-{id}.rsc");
    let key = "uvpnVersionConfirm";
    let code = format!(r#"{{
:global {key}
:local uxConfirmed (${key}="{id}")
:set {key}
{pre}
:if (!$uxConfirmed) do={{:error "Check only. Confirm this exact job before switching."}}
:onerror uxWhy in={{{changes}"#,
        pre=checks.strip_prefix('{').ok_or(STATE)?);
    if code.len() >= 60000 { return Err(STATE); }
    let command = format!(r#":put [:execute {{ :global {key} "{id}"; /import file-name="{name}" }}]"#);
    Ok(json!({"ok":true,"terminal":{"name":name,"script":code,"command":command}}))
}

fn check_source(target: &Candidate) -> Checked<()> {
    if target.pinned || target.archive {return Ok(());}
    let tag = format!("{}-{}", target.build, target.platform);
    let expected=target.layers.as_ref().map(|layers|layers.iter()
        .map(|d|(d.sha256.as_str(),d.bytes,target.reuse.contains(&d.sha256))).collect::<Vec<_>>());
    super::probe::check_layers(&tag, &target.id, expected.as_deref())?;
    if let Some(loader) = &target.stream {
        super::probe::check(&format!("{}-stream-{}",target.build,target.platform), &loader.helper)?;
    }
    Ok(())
}

pub(super) fn install(args: &Value) -> Checked<Value> {
    if busy() || args["confirm"] != true {
        return Err(STALE);
    }
    let (old, cpu, next, limits, source_bytes) = offer(args)?;
    let target = next.ok_or(STALE)?;
    validate(&target,&cpu,&old,source_bytes)?;
    if let Some(message) = limits.blocked(&target) {
        return Err(message);
    }
    let id = s(args, "id");
    if args["previous"] != old || args["target"] != target.id || !target.confirmed(args) {
        return Err(STALE);
    }
    if target.staging.is_none() && limits.staging.as_ref().is_some_and(|d| !d.cached.is_empty()) {
        return Err("Для безопасной замены слоёв освободите место на диске контейнера");
    }
    check_source(&target)?;
    let script = worker(id, &old, &target)?;
    let _writer = crate::storage::writer()?;
    let api = Session::new()?;
    if execute(&api, RECEIPT, true)? != "none" {
        return Err("Проверьте незавершённое обновление на RAM-диске uvpn-upgrade");
    }
    let (actual, bytes, free) = snapshot(&api)?;
    if actual != old || free < target.start_min() {
        return Err(STALE);
    }
    validate(&target, &cpu, &old, bytes)?;
    if crate::migrate083::health()["ready"] != true {
        return Err("Проверьте состояние ядра перед обновлением");
    }
    if (target.legacy_health || target.archive) && (args["terminal_only"]==true || !fetch_available(&api)) {
        return terminal_job(&script, id);
    }
    // Run the same preflight synchronously. No change is made above the
    // boundary, and the worker repeats these tests just before stopping.
    diagnostics::verify(&api,&script)?;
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
    if matches!(r.phase, "rollback" | "restoring") && !hex(r.backup, 64)
        || r.flag == "ok" && !matches!(r.phase, "trial" | "restoring")
        || r.flag == "seen" && !matches!(r.phase, "ready" | "rollback" | "failed")
        || r.flag.is_empty() && raw.ends_with('/')
    {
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

const HISTORY: &str = r##"{
:local c [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]
:if ([:len $c]=1) do={
    :local p [:tostr [/container get $c root-dir]]
    :if ($p~"^/([a-zA-Z0-9._-]+/)?universal-vpn/rootfs(-[0-9][0-9][0-9]?[0-9]?[0-9]?[0-9]?|-usb-a|-usb-b)?\$" && !($p~"/[.][.]?/")) do={
        :local basePath [:pick $p 1 [:find $p "/rootfs"]]
        :local f [/file find where name=($basePath . "/image-update.txt")]
        :local proof [/file find where name=($basePath . "/image-proof.txt")]
        :if ([:len $f]=1) do={
            :if ([/file get $f size]>512) do={:error "invalid journal"}
            :local record [:tostr [/file get $f contents]]
            :if ([:len $proof]=1) do={:if ([/file get $proof size]<=512) do={:set record ($record . "#" . [/file get $proof contents])}}
            :put $record
        }
    }
}
}"##;
fn history(raw: &str, wanted: Option<&str>) -> Option<Value> {
    let raw = raw.split('#').next()?;
    let fields = raw.split('|').collect::<Vec<_>>();
    let ["UVPN1", job, result, reason, step, attempts, free, need, date] = fields.as_slice() else {
        return None;
    };
    if !hex(job, 32)
        || wanted.is_some_and(|s| s != *job)
        || !matches!(*result, "ready" | "rollback" | "failed")
        || !matches!(
            *reason,
            "ok" | "unfinished"
                | "ram"
                | "disk"
                | "integrity"
                | "direct"
                | "startup"
                | "download"
                | "backup"
                | "verifier"
                | "switch"
                | "recovery"
        )
        || !step.bytes().all(|c| c.is_ascii_alphanumeric() || c == b' ')
        || step.len() > 64
        || date.len() > 32
        || !date
            .bytes()
            .all(|c| c.is_ascii_digit() || b"-: ".contains(&c))
    {
        return None;
    }
    let free = free.parse::<u64>().ok()?;
    let need = need.parse::<u64>().ok()?;
    let attempts = attempts.parse::<u8>().ok()?;
    if attempts > 3 {
        return None;
    }
    Some(
        json!({"job":job,"result":result,"reason":reason,"step":step,"attempts":attempts,
        "free":free,"need":need,"date":date}),
    )
}
// The journal survives the temporary disk. It is read-only evidence: it
// must never acknowledge a trial, start a worker or authorize a deletion.
fn recover_log(raw: &str, wanted: Option<&str>, live: impl FnOnce(&Receipt) -> Checked<String>) -> Option<Value> {
    let log = history(raw, wanted)?;
    let id = log["job"].as_str()?;
    let result = log["result"].as_str()?;
    if result == "failed" && log["reason"] != "unfinished" {
        return Some(json!({"id":id,"state":"failed","healthy":false,"log":log}));
    }
    let proof = raw.split_once('#').and_then(|(_,p)| p.strip_prefix("UVPN1|"))
        .and_then(|p| parse(p).ok())
        .filter(|r| r.id==id && r.phase==result && r.flag.is_empty()
            && matches!(r.phase,"ready"|"rollback"));
    if let Some(r) = proof {
        let expected = if result == "ready" { r.target } else { r.backup };
        if let Ok(digest) = live(&r) {
            if digest == expected {
                return Some(json!({"id":id,"state":result,"healthy":true,"digest":digest,
                    "target":r.target,"previous":r.old,"restored_digest":r.backup,"log":log}));
            }
        }
    }
    // A pre-proof log still provides useful context on a normal boot.
    let state = if wanted.is_some() || log["reason"]=="unfinished" { "unknown" } else { "idle" };
    Some(json!({"id":id,"state":state,"healthy":false,"log":log}))
}

fn verified_live(api: &Session, r: &Receipt) -> Checked<(String,String)> {
    let expected = if matches!(r.phase,"trial"|"ready") { r.target } else { r.backup };
    let physical = snapshot(api)?.0;
    let marker = if physical == expected {
        String::new()
    } else {
        fs::read_to_string("/.uvstream-installed").map_err(|_| STATE)?
    };
    let digest = installed_digest(&physical,expected,r.phase,&marker)?;
    if crate::migrate083::health()["ready"] != true { return Err(STATE); }
    Ok((physical,digest))
}

fn read_log(api: &Session, wanted: Option<&str>) -> Option<Value> {
    let raw = execute(api,HISTORY,true).ok()?;
    recover_log(&raw,wanted,|r| verified_live(api,r).map(|(_,digest)|digest))
}

fn observe_ram(wanted: Option<&str>) -> Checked<Option<bool>> {
    let api = Session::new()?;
    let raw = execute(&api, RECEIPT, true)?;
    if raw == "none" { return Ok(None); }
    // 0.93b could omit the backup placeholder on an early failure.
    // Read that legacy error, without ever writing a synthetic receipt.
    let repaired;
    let legacy_error = raw.ends_with("/failed") && raw.matches('/').count()==3;
    let raw = if legacy_error {
        repaired = format!("{}/-/failed",raw.strip_suffix("/failed").ok_or(STATE)?);
        repaired.as_str()
    } else { raw.as_str() };
    let r = parse(raw)?;
    if wanted.is_some_and(|id| id != r.id) { return Err(STALE); }
    let terminal = matches!(r.phase, "ready" | "rollback" | "failed");
    let mut current = json!({"id":r.id,"state":r.phase,"previous":r.old,"target":r.target,
        "restored_digest":r.backup,"healthy":false});
    if matches!(r.phase, "trial" | "restoring" | "ready" | "rollback") {
        let (physical,digest) = verified_live(&api,&r)?;
        current["digest"]=digest.into();
        current["router_image_id"]=physical.into();
        current["healthy"]=true.into();
        if !terminal && r.flag.is_empty() {
            acknowledge(&api,raw,"ok")?;
        }
    }
    if terminal {
        if let Some(log) = execute(&api,HISTORY,true).ok()
            .and_then(|v|history(&v,Some(r.id))).filter(|v|v["result"]==r.phase) {
            current["log"]=log;
        }
    }
    *LAST.lock().unwrap() = Some(current);
    if terminal && !legacy_error && r.flag.is_empty() { let _ = acknowledge(&api,raw,"seen"); }
    Ok(Some(terminal))
}

fn follow(wanted: Option<String>) {
    thread::spawn(move || {
        let start = Instant::now();
        let startup = wanted.is_none();
        let mut job = wanted;
        let mut observed = false;
        loop {
            let seconds = start.elapsed().as_secs();
            match observe_ram(job.as_deref()) {
                Ok(Some(true)) => break,
                Ok(Some(false)) => {
                    observed=true;
                    if job.is_none() {
                        job = LAST.lock().unwrap().as_ref().and_then(|v|v["id"].as_str().map(str::to_owned));
                    }
                }
                Ok(None) if startup || seconds >= 15 => {
                    let recovered = Session::new().ok().and_then(|api| read_log(&api,job.as_deref()));
                    if let Some(value) = recovered {
                        *LAST.lock().unwrap()=Some(value);
                    }
                    break;
                }
                Err(_) if !observed && startup && seconds >= 65 => break,
                _ => {}
            }
            if seconds >= 2100 { break; }
            thread::sleep(Duration::from_secs(2));
        }
        let mut last=LAST.lock().unwrap();
        if let Some(id) = job {
            if !last.as_ref().is_some_and(|v| v["id"]==id &&
                matches!(s(v,"state"),"ready"|"rollback"|"failed"|"unknown")) {
                *last=Some(json!({"id":id,"state":"unknown","healthy":false}));
            }
        }
        ACTIVE.store(false,Ordering::Release);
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
    v["busy"] = busy().into();
    v["last_issue"] = diagnostics::reason(&v["log"]);
    v["mode"] = "auto".into();
    v["build"] = build().into();
    v["panel"] = crate::native::PANEL_VERSION.into();
    v["platform"] = platform().unwrap_or_default().into();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate_for(cpu: &str) -> Candidate {
        Candidate {
            layers:None,
            reuse:vec![],
            asset: None,
            archive: false,
            release: None,
            downgrade: false,
            legacy_health: false,
            build: "0.93b".into(),
            id: "a".repeat(64),
            size: 26 * MIB,
            files: 67 * MIB,
            blocks: 69 * MIB,
            platform: cpu.into(),
            stream: None,
            staging: None,
            pinned: false,
            remote: format!("golddragon86/universal-vpn-core:0.93b-{cpu}"),
        }
    }
    #[test]
    fn image_update_rb4011_registry_to_rc_and_partial_source_counter() {
        let current:Value=serde_json::from_str(include_str!("../../../../../version/0.94b/universal-vpn/BUILD-INFO.json")).unwrap();
        let rc:Value=serde_json::from_str(include_str!("../../../../../version/0.95rc/universal-vpn/BUILD-INFO.json")).unwrap();
        let arm="universal-vpn-core-armv7.tar";
        let old=&current["images"][arm]["registry"];
        let prev=old["image_id"].as_str().unwrap();
        let row=&rc["images"][arm];
        let mut next:Candidate=serde_json::from_value(json!({
            "release":{"tag":"v0.95rc","manifest":"c".repeat(64)},"build":"0.95rc","id":row["image_id"],
            "size":row["bytes"],"files":row["sizes"]["files"],"blocks":row["sizes"]["blocks_4k"],
            "platform":"armv7","layers":row["layers"],"remote":"golddragon86/universal-vpn-core:0.95rc-armv7",
            "asset":11
        })).unwrap();
        let mut disk=StagingDisk::parse("internal|/universal-vpn/rootfs-usb-b|312541184").unwrap().unwrap();
        disk.cached=old["layers"].as_array().unwrap().iter().map(|l|s(l,"sha256").to_owned()).collect();
        next.choose(Some(disk.clone()),prev);
        assert_eq!(next.reuse.len(),1);
        assert_eq!(next.disk_need().div_ceil(MIB),101);
        for bytes in [0,MIB-1,68156801] {
            assert_eq!(validate(&next,"armv7",prev,bytes),Ok(()));
        }
        let script=worker(&"a".repeat(32),prev,&next).unwrap();
        assert!(script.replace('\r',"").contains(":if (!$uxSideBySide) do={\n    :set uxSize"));
        assert_eq!(validate(&next,"arm64",prev,0),Err("IMG_PLATFORM"));
        assert_eq!(validate(&next,"armv7",&next.id,0),Err("IMG_TARGET_ID"));
        next.archive=true;
        next.choose(Some(disk),prev);
        assert_eq!(next.disk_need().div_ceil(MIB),117);
        assert!(next.reuse.is_empty());
        next.archive=false;
        next.choose(None,prev);
        assert_eq!(validate(&next,"armv7",prev,0),Err("IMG_SOURCE_SIZE"));
        next.layers.as_mut().unwrap().swap(0,1);
        assert_eq!(validate(&next,"armv7",prev,68156801),Err("IMG_LAYERS"));
    }

    #[test]
    fn image_update_reuse_pins_and_archive_fallback() {
        let mut next = candidate_for("arm64");
        let old="b".repeat(64);
        let mut disk=StagingDisk::parse("internal|/universal-vpn/rootfs|33554432").unwrap().unwrap();
        let layers:Vec<Layer>=["base","core","panel"].iter().enumerate().map(|(i,name)|Layer{
            name:name.to_string(),sha256:format!("{:064x}", i+1),diff_id:format!("{:064x}",i+4),
            bytes:[4,17,4][i]*MIB,blocks_4k:[11,51,7][i]*MIB
        }).collect();
        disk.cached=layers[..2].iter().map(|p|p.sha256.clone()).collect();
        next.layers=Some(layers.clone());
        next.choose(Some(disk.clone()), &old);
        assert!(next.staging.is_some());
        assert_eq!(next.download_bytes(),4*MIB);
        assert_eq!(next.disk_need(),27*MIB);
        let body=worker(&"1".repeat(32), &old,&next).unwrap();
        assert!(body.contains("layer cache changed"));
        assert!(body.find("image confirmed").unwrap() < body.find("/file remove $orphan").unwrap());
        next.archive=true;
        next.choose(Some(disk.clone()), &old);
        assert!(next.staging.is_none() && next.reuse.is_empty());
        next.layers.as_mut().unwrap().swap(0,1);
        assert!(!next.valid_layers());
        next.layers=Some(layers);
        next.layers.as_mut().unwrap()[2].bytes=u64::MAX;
        assert!(!next.valid_layers());
    }

    // Explicit isolated CHR harness. Never consult a live router from tests.
    #[test]
    fn image_update_chr_fixture() {
        let Some(folder)=std::env::var_os("UVPNC_CHR_LAYERS") else{return};
        let folder=Path::new(&folder);
        let load_doc=|name:&str|->Value{
            serde_json::from_slice(&fs::read(folder.join(name).join("BUILD-INFO.json")).unwrap()).unwrap()
        };
        let before=load_doc("split-0.93b");
        let after=load_doc("kits/release-0.94b");
        for arch in ["arm64","amd64"] {
            let key=format!("universal-vpn-core-{arch}.tar");
            let prev=&before["images"][&key];let new=&after["images"][&key];
            let mut next=candidate_for(arch);
            next.id=s(new,"image_id").to_owned();
            next.build=s(&after,"version").to_owned();
            next.remote=format!("golddragon86/universal-vpn-core:{}-{arch}",next.build);
            next.size=new["bytes"].as_u64().unwrap();
            next.files=new["sizes"]["files"].as_u64().unwrap();
            next.blocks=new["sizes"]["blocks_4k"].as_u64().unwrap();
            next.layers=Some(serde_json::from_value(new["layers"].clone()).unwrap());
            let mut disk=StagingDisk::parse("internal|/universal-vpn/rootfs-usb-a|33554432").unwrap().unwrap();
            disk.cached=prev["layers"].as_array().unwrap().iter().map(|v|s(v,"sha256").to_owned()).collect();
            next.pinned=true;
            let old=s(prev,"image_id");
            next.choose(Some(disk),old);
            assert_eq!(next.reuse.len(),2);
            let script=worker(&"9".repeat(32),old,&next).unwrap();
            assert!(!script.contains("/tool fetch"));
            let share=folder.join(arch).join("share");
            fs::write(share.join("native-pre.rsc"),diagnostics::preflight(&script).unwrap()).unwrap();
            fs::write(share.join("native.rsc"),script).unwrap();
        }
    }
    #[test]
    fn image_update_journal_fallback_requires_job_result_digest_and_health() {
        let job="e".repeat(32);
        let old="b".repeat(64);
        let next="c".repeat(64);
        let backup="d".repeat(64);
        let log=format!("UVPN1|{job}|ready|ok|trial|1|0|0|2026-12-28 19:25:06");
        let proof=format!("{log}#UVPN1|{job}/{old}/{next}/{backup}/ready");
        let read=|raw:&str, live:&str|recover_log(raw,Some(&job),|_|Ok(live.to_owned())).unwrap();
        assert_eq!(read(&proof,&next)["state"],"ready");
        assert_eq!(read(&proof,&old)["state"],"unknown");
        assert_eq!(read(&log,&next)["state"],"unknown");
        assert_eq!(recover_log(&log,None,|_|panic!()).unwrap()["state"],"idle");
        assert!(recover_log(&proof,Some(&"1".repeat(32)),|_|panic!()).is_none());
        assert_eq!(recover_log(&proof,Some(&job),|_|Err(STATE)).unwrap()["state"],"unknown");
        assert_eq!(read(&proof.replace("/ready","/rollback"),&next)["state"],"unknown");
        assert_eq!(read(&proof.replace("ready","rollback"),&backup)["state"],"rollback");
        assert_eq!(read(&proof.replace("ready","rollback"),&next)["state"],"unknown");
        assert_eq!(read(&log.replace("ready|ok","failed|unfinished"),&next)["state"],"unknown");
        assert_eq!(read(&log.replace("ready|ok","failed|disk"),&old)["state"],"failed");
    }

    #[test]
    fn image_update_preflight_has_no_switch_or_write() {
        let next=candidate_for("arm64");
        let plan=worker(&"a".repeat(32),&"b".repeat(64),&next).unwrap();
        let pre=diagnostics::preflight(&plan).unwrap();
        assert!(pre.contains("denied|") && pre.contains("validated"));
        for forbidden in ["/disk add","/container save","/container start","/container add","/container stop $uxOriginal","$uxJournal fileName="] {
            assert!(!pre.contains(forbidden),"{forbidden}");
        }
        assert!(plan.contains("[:len $uxPrefix]=163"));
        assert!(plan.contains("image-proof.txt"));
        assert_eq!(diagnostics::denial("registry credentials without URL (:error; line 136)"),"ROS_REGISTRY_AUTH");
        assert_eq!(diagnostics::denial("different registry"),"ROS_REGISTRY");
        assert_eq!(diagnostics::denial("not a dedicated VETH (:error; line 139)"),"ROS_BINDINGS");
        assert_eq!(diagnostics::denial("different registry (:error; line 125)"),"ROS_REGISTRY");
        assert_eq!(diagnostics::denial("unexpected root"),"ROS_LAYOUT");
        assert_eq!(diagnostics::denial("password=secret"),"IMG_PREFLIGHT");
        let err=diagnostics::error_issue("secret token GitHub");
        assert!(!err.to_string().contains("secret"));
        assert_eq!(err["code"],"NET_GITHUB");
        for code in ["IMG_RECEIPT","IMG_ACTIVE","IMG_UNKNOWN","ROS_AUTH","IMG_SPACE"] {
            let i=diagnostics::error_issue(code);
            assert_eq!(i["code"],code);
            assert!(i["message_en"].is_string() && i["action"].is_string() && i["blocking"]==true);
        }
        if let Some(dir) = std::env::var_os("UVPNC_TEST_PLANS") {
            let dir=Path::new(&dir);
            for (file,body) in [("preflight.rsc",pre.as_str()),("proof.rsc",HISTORY),("receipt.rsc",RECEIPT)] {
                std::fs::write(dir.join(file),body).unwrap();
            }
        }
    }

    #[test]
    fn image_update_rollback_to_pre_receipt_release() {
        let job = "e".repeat(32);
        let old = "c".repeat(64);
        let mut next = candidate_for("arm64");
        next.build = "0.92b".into();
        next.remote = "golddragon86/universal-vpn-core:0.92b-arm64".into();
        next.release = Some(serde_json::from_value(json!({"tag":"v0.92b","manifest":"b".repeat(64)})).unwrap());
        next.legacy_health = true;
        next.downgrade = true;
        next.asset = Some(12345);
        let test = |target: &Candidate| {
            let script = worker(&job, &old, target).unwrap();
            assert!(!script.contains('@'));
            assert!(script.contains(r#"url=$uxUrl version="0.92b" digest=$uxNew"#));
            assert!(script.contains(r#"expected=($uxPrefix . "restoring")"#));
            assert!(script.contains("$hits=3"));
            assert!(script.find("/api/native/upgrade-check").unwrap() < script.find(":onerror uxWhy").unwrap());
            let fallback = terminal_job(&script,&job).unwrap();
            let code = fallback["terminal"]["script"].as_str().unwrap();
            if let Some(dir) = std::env::var_os("UVPNC_TEST_PLANS") {
                let mode = target.staging.as_ref().map(StagingDisk::mode).unwrap_or("ram");
                std::fs::write(Path::new(&dir).join(format!("panel-{mode}.rsc")),code).unwrap();
            }
            assert!(code.find("Check only").unwrap()<code.find("/disk add").unwrap());
            assert!(code.contains(&format!(r#"$uvpnVersionConfirm="{job}""#)));
            assert!(code.contains(&target.id) && code.contains(&old));
            assert!(fallback["terminal"]["command"].as_str().unwrap().contains(&job));
            script
        };
        assert!(test(&next).contains("/container save"));
        assert!(!next.confirmed(&json!({"mode":"ram"})));
        assert!(next.confirmed(&json!({"mode":"ram","downgrade":true})));
        next.archive=true;
        assert!(worker(&job,&old,&next).is_err());
        for loc in ["*2|/disk/universal-vpn/rootfs","internal|/universal-vpn/rootfs-09"] {
            next.choose(StagingDisk::parse(&format!("{loc}|240000000")).unwrap(),&old);
            assert!(!next.confirmed(&json!({"mode":next.staging.as_ref().unwrap().mode(),"location":loc,"downgrade":true})));
            assert_eq!(next.start_min(),96*MIB);
            let script=test(&next);
            assert!(script.contains(":set uxAsset 12345") && script.contains("file=$uxTar"));
            assert!(!script.contains("remote-image="));
            assert!(script.find("digest=$uxNew").unwrap()<script.find("$uxStop item=$uxOriginal").unwrap());
            assert!(script.find("startup not confirmed").unwrap()<script.find("$uxRemove item=$uxOriginal").unwrap());
        }
    }

    #[test]
    fn image_update_limits_and_journal() {
        let job = "a".repeat(32);
        let entry =
            format!("UVPN1|{job}|rollback|ram|stop|0|78979072|83886080|2026-12-28 19:25:06");
        assert_eq!(history(&entry, Some(&job)).unwrap()["reason"], "ram");
        assert!(history(&entry, Some(&"b".repeat(32))).is_none());
        assert!(history(&(entry + "|secret"), None).is_none());
        let mut v = candidate_for("amd64");
        let mut r = Resources {
            staging: StagingDisk::parse("*2|/disk/universal-vpn/rootfs|200000000").unwrap(),
            volume: "disk".into(),
            disk: 200000000,
            flash: 384 * 1024,
            data: 200000000,
            total: 256 * MIB,
            free: 63 * MIB,
        };
        v.choose(r.staging.clone(), &job);
        assert!(r.blocked(&v).is_none());
        assert_eq!(r.describe(&v)["stop_lack"], 0);
        r.free = 28 * MIB;
        assert_eq!(r.describe(&v)["start_lack"], 4);
        assert!(r.blocked(&v).is_some());
        r.free = 63 * MIB;
        r.disk = 20 * MIB;
        r.staging.as_mut().unwrap().free = r.disk;
        v.choose(r.staging.clone(), &job);
        assert_eq!(r.describe(&v)["stop_lack"], 97);
        assert_eq!(r.describe(&v)["usb_lack"], 91);
        assert!(r.blocked(&v).is_none());
        r.total = 128 * MIB;
        assert!(r.blocked(&v).is_some());
        r.total = 256 * MIB;
        r.disk = 500000;
        assert_eq!(r.describe(&v)["disk_lack"], 1);
        assert!(r.blocked(&v).is_some());
    }
    #[test]
    fn image_update_093_after_panel_only_upgrade_on_09() {
        let manifest = |raw: &str| serde_json::from_str::<Value>(raw).unwrap();
        let base = manifest(include_str!("../../../../../version/0.9b/universal-vpn/BUILD-INFO.json"));
        let panel = manifest(include_str!("../../../../../version/0.92b/universal-vpn/BUILD-INFO.json"));
        let release = manifest(include_str!("../../../../../version/0.93b/universal-vpn/BUILD-INFO.json"));
        assert_eq!(release["min_image_version"], base["version"]);
        assert_eq!(release["component_updates"], true);
        for platform in ["armv7", "armv7-upx", "arm64", "arm64-upx"] {
            let file = format!("universal-vpn-core-{platform}.tar");
            let old = &base["images"][&file];
            let mid = &panel["images"][&file];
            let row = &release["images"][&file];
            let source = old["image_id"].as_str().unwrap();
            let packed = platform.ends_with("-upx");
            let key = if packed { "packed_panel_sha256" } else { "panel_sha256" };
            assert_ne!(mid[key].as_str().unwrap(), row[key].as_str().unwrap());
            assert_ne!(source, mid["image_id"]);
            let mut next: Candidate = serde_json::from_value(json!({
                "build":release["version"], "id":row["image_id"], "size":row["bytes"],
                "files":row["sizes"]["files"], "blocks":row["sizes"]["blocks_4k"],
                "platform":platform, "remote":format!("golddragon86/universal-vpn-core:0.93b-{platform}"),
                "stream":row["stream"]
            })).unwrap();
            // A component upgrade leaves the original RouterOS image ID intact.
            for usb in [false, true] {
                let disk = if usb {
                    StagingDisk::parse("*A|/usb1/universal-vpn/rootfs|268435456").unwrap()
                } else {
                    None
                };
                next.choose(disk, source);
                assert!(next.stream.is_none());
                assert_eq!(next.staging.is_some(), usb);
                let plan = worker(&"1".repeat(32), source, &next).unwrap();
                for expected in [source, &next.id, &next.remote] {
                    assert!(plan.contains(expected));
                }
                assert!(!plan.contains(mid["image_id"].as_str().unwrap()));
                assert_eq!(plan.contains("/container save"), !usb);
                assert!(plan.contains("restoring"));
                assert!(worker(&"1".repeat(32), &next.id, &next).is_err());
            }
        }
    }

    #[test]
    fn image_update_internal_after_component_upgrades() {
        let old = "19425c74246e333bd5ca78d54066827195fcbc3f9d8ec4a64f4f68829bbf482c";
        let mut next = candidate_for("armv7");
        next.id = "29032a19b652a349ed7f4c4007e6c0678c9c43fd48afbc3ab8809c737bfef192".into();
        next.size = 26839040;
        next.files = 67990999;
        next.blocks = 70852608;
        let bytes = 197899923;
        let location = "internal|/universal-vpn/rootfs-09";
        let disk = |free: u64| StagingDisk::parse(&format!("{location}|{free}")).unwrap();
        let confirmation = json!({"mode":"internal","location":location,"stream":false});
        next.choose(disk(next.disk_need() - 1), old);
        assert!(validate(&next, "armv7", old, bytes).unwrap_err().contains("96 МиБ"));
        assert!(!next.confirmed(&confirmation));
        next.choose(disk(next.disk_need()), old);
        assert!(validate(&next, "armv7", old, bytes).is_ok());
        assert!(next.confirmed(&confirmation));
        assert_eq!(next.start_min(), 96 * MIB);
        assert!(validate(&next, "arm64", old, bytes).is_err());
        assert!(validate(&next, "armv7", &next.id, bytes).is_err());
        assert!(!next.confirmed(&json!({"mode":"usb","location":location})));
        assert!(!next.confirmed(&json!({"mode":"internal","location":"internal|/universal-vpn/rootfs"})));
        for unknown in ["internal|/usb1/universal-vpn/rootfs|200000000",
                        "internal|/universal-vpn/../rootfs|200000000",
                        "internal|/universal-vpn/rootfs-evil|200000000"] {
            assert!(StagingDisk::parse(unknown).is_err());
        }
        let script = worker(&"c".repeat(32), old, &next).unwrap();
        assert!(script.contains(location) && script.contains("uxTmpSize 67108864"));
        assert!(!script.contains("/container save") && !script.contains('@'));
        let pos = |key: &str| script.find(key).unwrap();
        assert!(pos("verify new USB image") < pos("$uxStop item=$uxOriginal"));
        assert!(pos("startup not confirmed") < pos("$uxRemove item=$uxOriginal"));
        assert!(script.contains("/container start $uxOriginal"));
        if let Some(path) = std::env::var_os("UVPNC_TEST_INTERNAL_PLAN") {
            std::fs::write(path, script).unwrap();
        }
    }

    #[test]
    fn image_update_usb_precedes_ram_for_every_release_platform() {
        let old = "b".repeat(64);
        for arch in ["armv7", "arm64", "386", "amd64"] {
            for suffix in ["", "-upx"] {
                let mut v = candidate_for(&format!("{arch}{suffix}"));
                let location = "*A|/Media/universal-vpn/rootfs";
                let disk = |n| StagingDisk::parse(&format!("{location}|{n}")).unwrap();
                let needed = 111 * MIB;
                let confirmation = json!({"mode":"usb","location":location,"stream":false});
                v.choose(disk(needed - 1), &old);
                assert!(v.staging.is_none() && !v.confirmed(&confirmation));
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
                assert!(v.staging.is_none() && !v.confirmed(&confirmation));
            }
        }
        for input in [
            "*1|/../universal-vpn/rootfs|42",
            "*1|/flash/universal-vpn/rootfs|42",
            "*1|/usb1/universal-vpn/rootfs-redir83|42",
            "*2|/u\"sb/universal-vpn/rootfs|42",
            "*1|/a/universal-vpn/rootfs|42|bad",
        ] {
            assert!(StagingDisk::parse(input).is_err());
        }
        assert!(StagingDisk::parse("none").unwrap().is_none());
        for suffix in ["09","092","093","1000","123456"] {
            assert!(StagingDisk::parse(&format!("internal|/flash/universal-vpn/rootfs-{suffix}|100")).is_ok());
        }
        for suffix in ["","9","0000000","09/..","abc","093-test"] {
            assert!(StagingDisk::parse(&format!("internal|/universal-vpn/rootfs-{suffix}|100")).is_err());
        }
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
            platform: v.platform.clone(),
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
            StagingDisk::parse("*A|/storage/universal-vpn/rootfs-usb-a|200000000").unwrap(),
            &old,
        );
        assert!(both.stream.is_none() && both.staging.is_some());
        assert!(run(&both).unwrap().contains("remote-image=$uxImage"));
        for arch in ["armv7", "arm64", "386", "amd64"] {
            for suffix in ["", "-upx"] {
                let part = format!("{arch}{suffix}");
                let mut other = candidate_for(&part);
                other.stream = v.stream.clone();
                other.stream.as_mut().unwrap().platform = part.clone();
                other.choose(None, &old);
                let body = run(&other).unwrap();
                assert!(body.contains(&format!("0.93b-stream-{part}")));
                assert_eq!(
                    body.contains("cmd=/usr/local/bin/pc-ingress.sh"),
                    matches!(arch, "386" | "amd64")
                );
                other.stream.as_mut().unwrap().platform = "unknown".into();
                assert!(run(&other).is_err());
            }
        }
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
