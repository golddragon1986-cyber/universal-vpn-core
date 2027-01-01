//! Native components come from a single official OCI image. No URL, archive
//! path, binary or release manifest supplied by a browser is trusted.
use super::*;
use crate::{components, native, system};
use std::io::{BufReader, Write};

const REPO: &str = "golddragon1986-cyber/universal-vpn-core";
const INVALID: &str = "Не удалось подтвердить выпуск Universal VPN Core";
const GH_RESPONSE: &str = "IMG_GH_RESPONSE";
const GH_ASSET: &str = "IMG_GH_ASSET";
const MANIFEST_SIZE: &str = "IMG_MANIFEST_SIZE";
const MANIFEST_HASH: &str = "IMG_MANIFEST_HASH";
const MANIFEST_FORMAT: &str = "IMG_MANIFEST_FORMAT";
const PLATFORM: &str = "IMG_PLATFORM";
const TAR_MISMATCH: &str = "IMG_TAR_MISMATCH";
const CHANGED: &str = "Состав выпуска изменился. Проверьте доступные версии заново.";
const ARCHIVE: &str = "Архив не соответствует выпуску Universal VPN Core";
const STAGED: &str = "Файлы обновления уже есть. Проверьте подготовленную сборку.";
const INCOMPLETE: &str = "Подготовка не завершена. Отсутствует файл сборки или его контрольная сумма.";
const ACCESS: &str = "У панели нет доступа к каталогу /usr/local/lib/uvpnc-updates. Проверьте владельца и права доступа.";
const PHASE: &str = "Загрузка выпуска с GitHub";
const MIB: u64 = 1024 * 1024;
const MAX_TAR: u64 = 96 * MIB;
const IMAGE_ONLY: &str = "Для этого выпуска требуется обновление образа контейнера";
const MIGRATION: &str = "Формат данных отличается или не подтверждён. Нужен отдельный переход с переносом настроек";
const DOWNGRADE: &str = "Подтвердите переход на более раннюю версию";
const CONTRACT: &str = include_str!("../../../update-contract.json");
mod versions;
pub(crate) use versions::{list, preview, ReleaseRef};

#[derive(Clone, Debug)]
struct Asset {
    name: String,
    size: u64,
    hash: String,
}
#[derive(Debug)]
struct Release {
    asset_id: Option<u64>,
    manifest: String,
    health: Option<String>,
    allow_downgrade: bool,
    image_id: Option<String>,
    image_files: Option<u64>,
    image_blocks: Option<u64>,
    image_layers: Value,
    registry: Option<Value>,
    image_stream: Value,
    tag: String,
    tar: Asset,
    core: String,
    patched_core: bool,
    version: String,
    upx: bool,
    component_updates: bool,
    min_image: Option<Version>,
    panel: Asset,
    mihomo: Asset,
}

// At equal numeric versions a release candidate sorts before the regular b build.
type Version = (u32,u32,bool);
const MIN_VERSION: Version = (0, 800000, true);
const REDIRECT: Version = (0, 900000, true);
fn version(raw: &str) -> Option<Version> {
    // Project versions 0.75b, 0.77b, 0.8b, 0.81b use a decimal fraction.
    let (a, b) = raw.strip_suffix('b').or_else(||raw.strip_suffix("rc"))?.split_once('.')?;
    if a.is_empty()
        || b.is_empty()
        || a.len() > 4
        || b.len() > 6
        || !a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some((
        a.parse().ok()?,
        b.parse::<u32>().ok()? * 10u32.pow(6 - b.len() as u32),
        raw.ends_with('b'),
    ))
}
fn normal_version(text: &str) -> bool {
    let Some(t) = text.strip_prefix('v') else {
        return false;
    };
    let fields: Vec<_> = t.split('.').collect();
    fields.len() == 3
        && fields
            .iter()
            .all(|n| !n.is_empty() && n.len() <= 6 && n.bytes().all(|c| c.is_ascii_digit()))
}
fn asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{name}")
}
// Do not forward the response or parser's error text to the update report.
fn github_json<T: serde::de::DeserializeOwned>(reader: impl Read) -> Checked<T> {
    serde_json::from_reader(BufReader::new(reader)).map_err(|_| GH_RESPONSE)
}

fn read_manifest(reader: impl Read, expected: u64) -> Checked<Vec<u8>> {
    let mut body = Vec::new();
    reader.take(expected + 1).read_to_end(&mut body).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof { MANIFEST_SIZE } else { GH_RESPONSE }
    })?;
    if body.len() as u64 != expected { return Err(MANIFEST_SIZE); }
    Ok(body)
}

fn asset(meta: &Value, tag: &str, name: &str, cap: u64) -> Checked<Asset> {
    let mut hits = meta["assets"]
        .as_array()
        .ok_or(GH_RESPONSE)?
        .iter()
        .filter(|a| a["name"] == name);
    let a = hits.next().ok_or(GH_ASSET)?;
    let hash = a["digest"]
        .as_str()
        .and_then(|v| v.strip_prefix("sha256:"))
        .filter(|v| valid(v))
        .ok_or(GH_ASSET)?;
    let size = a["size"]
        .as_u64()
        .filter(|v| (1..=cap).contains(v))
        .ok_or(GH_ASSET)?;
    if hits.next().is_some()
        || a["state"] != "uploaded"
        || a["browser_download_url"] != asset_url(tag, name)
    {
        return Err(GH_ASSET);
    }
    Ok(Asset {
        name: name.into(),
        hash: hash.into(),
        size,
    })
}
fn release_tag(meta: &Value) -> Checked<&str> {
    let tag = meta["tag_name"].as_str().ok_or(GH_RESPONSE)?;
    let ver = tag.strip_prefix('v').and_then(version).ok_or(GH_RESPONSE)?;
    if ver < MIN_VERSION || meta["draft"] != false
        || !(meta["prerelease"] == false || (tag.ends_with("rc") && meta["prerelease"]==true)) {
        return Err(GH_RESPONSE);
    }
    Ok(tag)
}
#[cfg(test)]
fn parse(meta: &Value, manifest: &[u8], armv7: bool, upx: bool) -> Checked<Release> {
    parse_target(meta, manifest, if armv7 { "arm" } else { "arm64" }, upx)
}
// A verified full-image release may be listed without authorizing an install.
// 0.9b checks the base ABI in the catalog but probes native-redirect-abi at
// startup. A dual-mode panel advertises both contracts separately.
fn update_policy(doc: &Value, rev: &str) -> Checked<(bool, Option<Version>)> {
    let release = version(rev).ok_or(INVALID)?;
    let legacy = release < REDIRECT;
    let abi = match doc.get("component_abi") {
        None if rev == "0.8b" => ABI,
        Some(Value::String(s)) if s == ABI || s == REDIRECT_ABI => s,
        _ => return Err(INVALID),
    };
    let enabled = match doc.get("component_updates") {
        None if rev == "0.8b" => true,
        Some(Value::Bool(b)) => *b,
        _ => return Err(INVALID),
    };
    let minimum = doc.get("min_image_version")
        .map(|s| s.as_str().and_then(version).filter(|v| *v <= release).ok_or(INVALID))
        .transpose()?;
    let redirect = doc.get("redirect_abi");
    if redirect.is_some_and(|s| s != REDIRECT_ABI)
        || (enabled && !legacy && (minimum < Some(REDIRECT)
            || (abi != REDIRECT_ABI && redirect.is_none())))
    {
        return Err(INVALID);
    }
    Ok((enabled, minimum))
}

fn parse_target(meta: &Value, manifest: &[u8], cpu: &str, upx: bool) -> Checked<Release> {
    let tag = release_tag(meta)?;
    let info = asset(meta, tag, "BUILD-INFO.json", 128 * 1024)?;
    if info.size != manifest.len() as u64 { return Err(MANIFEST_SIZE); }
    if info.hash != format!("{:x}", Sha256::digest(manifest)) { return Err(MANIFEST_HASH); }
    let mut release = manifest_target(tag, manifest, cpu, upx)?;
    let tar = asset(meta, tag, &release.tar.name, MAX_TAR)?;
    if release.tar.hash != tar.hash || release.tar.size != tar.size {
        return Err(TAR_MISMATCH);
    }
    release.asset_id = meta["assets"].as_array().and_then(|items| items.iter()
        .find(|a| a["name"] == tar.name)).and_then(|a| a["id"].as_u64())
        .filter(|id| (1..=i64::MAX as u64).contains(id));
    Ok(release)
}

// Embedded release manifests seed the offline picker only. Installation
// always goes through parse_target and verifies GitHub's assets again.
fn manifest_target(tag: &str, manifest: &[u8], cpu: &str, upx: bool) -> Checked<Release> {
    let doc: Value = serde_json::from_slice(manifest).map_err(|_| MANIFEST_FORMAT)?;
    let rev = tag.strip_prefix('v').ok_or(INVALID)?;
    let (arch, platform) = match cpu {
        "arm" => ("armv7", "linux/arm/v7"),
        "arm64" => ("arm64", "linux/arm64"),
        "386" => ("386", "linux/386"),
        "amd64" => ("amd64", "linux/amd64"),
        _ => return Err(PLATFORM),
    };
    let suffix = if upx { "-upx" } else { "" };
    let name = format!("universal-vpn-core-{arch}{suffix}.tar");
    let row = &doc["images"][&name];
    let core = doc["mihomo"]
        .as_str()
        .filter(|s| normal_version(s))
        .ok_or(MANIFEST_FORMAT)?;
    if doc["version"] != rev || !doc["images"].is_object() {
        return Err(MANIFEST_FORMAT);
    }
    if row["platform"] != platform
        || row["version"] != format!("{rev}{suffix}")
        || (cpu == "arm64" && doc["arm64_page_kib"] != 4)
    {
        return Err(PLATFORM);
    }
    let tar = Asset {
        name: name.clone(),
        hash: row["sha256"].as_str().filter(|s| valid(s)).ok_or(TAR_MISMATCH)?.into(),
        size: row["bytes"].as_u64().filter(|n| (1..=MAX_TAR).contains(n)).ok_or(TAR_MISMATCH)?,
    };
    let file = |item: &str, member: &str| -> Checked<Asset> {
        let prefix = if upx { "packed_" } else { "" };
        let hash = row[format!("{prefix}{item}_sha256")]
            .as_str()
            .filter(|s| valid(s))
            .ok_or(MANIFEST_FORMAT)?;
        let size = row["sizes"][item]
            .as_u64()
            .filter(|v| (4096..=160 * MIB).contains(v))
            .ok_or(MANIFEST_FORMAT)?;
        Ok(Asset {
            name: member.into(),
            size,
            hash: hash.into(),
        })
    };
    let (component_updates, min_image) = update_policy(&doc, rev).map_err(|_| MANIFEST_FORMAT)?;
    let registry = row.get("registry").cloned();
    if let Some(hub) = &registry {
        if row.get("layers").is_some() || !row["layer_sha256"].as_str().is_some_and(valid)
            || !hub["image_id"].as_str().is_some_and(valid) || hub["image_id"]==row["image_id"]
            || !hub["sha256"].as_str().is_some_and(valid) || hub["sha256"]==row["sha256"]
            || !hub["bytes"].as_u64().is_some_and(|s|(MIB..=48*MIB).contains(&s))
            || hub["layers"].as_array().map(Vec::len)!=Some(3) {return Err(MANIFEST_FORMAT)}
    }
    let (health, allow_downgrade) = versions::contract(&doc, rev).map_err(|_| MANIFEST_FORMAT)?;
    Ok(Release {
        asset_id: None,
        manifest: format!("{:x}", Sha256::digest(manifest)),
        patched_core: doc["core_patches"].as_array().is_some_and(|patches| patches.iter()
            .any(|p| p.as_str().is_some_and(|s| s.starts_with("patches/mihomo-") && s.ends_with("-accounting-dns.patch")))),
        health,
        allow_downgrade,
        image_id:row["image_id"].as_str().filter(|v|valid(v)).map(str::to_owned),
        image_files:row["sizes"]["files"].as_u64(),
        image_blocks:row["sizes"]["blocks_4k"].as_u64(),
        image_layers:row["layers"].clone(),
        registry,
        image_stream:row["stream"].clone(),
        tag: tag.into(),
        tar,
        core: core.into(),
        version: rev.into(),
        upx,
        component_updates,
        min_image,
        panel: file("panel", "usr/local/bin/uvpnc-lab")?,
        mihomo: file("core", "mihomo")?,
    })
}
impl Release {
    fn file(&self, kind: Kind) -> &Asset {
        match kind {
            Kind::Panel => &self.panel,
            Kind::Mihomo => &self.mihomo,
        }
    }
    fn public(&self) -> Value {
        json!({"tag":self.tag,"version":self.version,"core":self.core,"upx":self.upx,
          "manifest":self.manifest,"patched_core":self.patched_core,
          "component_updates":self.component_updates,"sizes":{"panel":self.panel.size,"mihomo":self.mihomo.size},
          "size":self.tar.size,"panel":self.panel.hash,"mihomo":self.mihomo.hash})
    }
}
fn installed() -> Checked<(String, bool)> {
    let image = fs::read_to_string("/usr/local/lib/mihomo-panel/VERSION").map_err(|_| INVALID)?;
    let label = image.trim();
    let upx = label.ends_with("-upx");
    let base = label.strip_suffix("-upx").unwrap_or(label);
    if version(base).is_none() {
        return Err("Неизвестный вариант образа контейнера");
    }
    Ok((base.into(), upx))
}

fn latest() -> Checked<Release> {
    let (base, upx) = installed()?;
    resolve(&base, components::GOARCH, upx)
}

fn resolve(base: &str, cpu: &str, upx: bool) -> Checked<Release> {
    let release = fetch_release(base, cpu, upx, None)?;
    if version(&release.version) < version(base)
        || version(&release.version) < version(native::PANEL_VERSION)
    {
        return Err("На GitHub опубликован более ранний выпуск");
    }
    Ok(release)
}

fn fetch_release(base: &str, cpu: &str, upx: bool, selected: Option<&ReleaseRef>) -> Checked<Release> {
    let endpoint = match selected {
        Some(key) => key.endpoint()?,
        None => "latest".into(),
    };
    let mut reply = components::github::get(
        &format!("https://api.github.com/repos/{REPO}/releases/{endpoint}"), 18, None,
    )?;
    if reply.status().as_u16() != 200 {
        return Err(GH_RESPONSE);
    }
    let meta: Value = github_json(reply.body_mut().with_config().limit(MIB).reader())?;
    let tag = release_tag(&meta)?;
    // A pre-release can only be installed from an explicitly selected,
    // fingerprinted entry. Never promote it through the latest channel.
    if selected.is_none() && tag.ends_with("rc") {return Err(GH_RESPONSE)}
    let build = asset(&meta, tag, "BUILD-INFO.json", 128 * 1024)?;
    if let Some(key) = selected {
        key.verify(tag, &build.hash)?;
    }
    let mut response = components::release_response(&asset_url(tag, &build.name), 18)?;
    let manifest = read_manifest(response.body_mut().as_reader(), build.size)?;
    let mut release = parse_target(&meta, &manifest, cpu, upx)?;
    release.restrict(base);
    Ok(release)
}
pub(crate) fn catalog() -> Checked<Value> {
    Ok(latest()?.public())
}

// One stable release per distinct patched binary. The latest live release
// and an explicitly previewed release are also eligible in the picker.
const CORE_KITS: &[(&str, &[u8])] = &[
    ("v0.971b", include_bytes!("../../../../../version/0.971b/universal-vpn/BUILD-INFO.json")),
    ("v0.94b", include_bytes!("../../../../../version/0.94b/universal-vpn/BUILD-INFO.json")),
    ("v0.93b", include_bytes!("../../../../../version/0.93b/universal-vpn/BUILD-INFO.json")),
    ("v0.91b", include_bytes!("../../../../../version/0.91b/universal-vpn/BUILD-INFO.json")),
];

fn mark_direction(entry: &mut Value, base: &str, panel: &str) {
    if let Some(target) = entry["version"].as_str().and_then(version) {
        entry["downgrade"] = (Some(target) < version(base) || Some(target) < version(panel)).into();
    }
}

fn core_kits(base: &str, cpu: &str, upx: bool) -> Vec<Value> {
    CORE_KITS.iter().filter_map(|(tag, manifest)| {
        let mut r = manifest_target(tag, manifest, cpu, upx).ok()?;
        r.restrict(base);
        if !r.component_updates || !r.patched_core { return None; }
        let mut item = r.public();
        mark_direction(&mut item, base, native::PANEL_VERSION);
        Some(item)
    }).collect()
}

pub(crate) fn component_choices(cache: &mut Value) -> Vec<Value> {
    let Ok((base, upx)) = installed() else { return Vec::new() };
    // A cached latest response predates a manual panel or image upgrade.
    if let Some(saved) = cache.get_mut("uvpnc") {
        mark_direction(saved, &base, native::PANEL_VERSION);
        if saved["upx"] != upx { saved["component_updates"] = false.into(); }
    }
    core_kits(&base, components::GOARCH, upx)
}

pub(crate) fn ram_image_offer(selected: Option<&ReleaseRef>, archive:bool) -> Checked<Option<Value>> {
    let (base, upx) = installed()?;
    let r = match selected {
        Some(key) => fetch_release(&base, components::GOARCH, upx, Some(key))?,
        None => resolve(&base, components::GOARCH, upx)?,
    };
    image_plan_for(r, &base, selected.is_some(),archive)
}

#[cfg(test)]
fn image_plan(r: Release, base: &str, explicit: bool) -> Checked<Option<Value>> {
    image_plan_for(r,base,explicit,false)
}

fn image_plan_for(r: Release, base: &str, explicit: bool, force_archive:bool) -> Checked<Option<Value>> {
    let lower = version(&r.version) < version(base);
    if version(&r.version) == version(base) || lower && !explicit {
        return Ok(None);
    }
    r.image_allowed(base)?;
    let files = r.image_files.ok_or(INVALID)?;
    let blocks = r.image_blocks.ok_or(INVALID)?;
    let id = r.image_id.ok_or(INVALID)?;
    let platform = r.tar.name.strip_prefix("universal-vpn-core-")
        .and_then(|v| v.strip_suffix(".tar")).ok_or(INVALID)?;
    let archive = force_archive || versions::github_only(&r.version)?;
    let (id,bytes,layers)=match r.registry.filter(|_|!archive) {
        Some(hub)=>(hub["image_id"].as_str().ok_or(INVALID)?.to_owned(),
                    hub["bytes"].as_u64().ok_or(INVALID)?,hub["layers"].clone()),
        None=>(id,r.tar.size,r.image_layers),
    };
    Ok(Some(json!({"build":r.version,"id":id,"size":bytes,"files":files,"blocks":blocks,
         "asset":r.asset_id,"archive":archive,
         "release":{"tag":r.tag,"manifest":r.manifest},"downgrade":lower,
         "legacy_health":r.health.as_deref()==Some("upgrade-check-v1"),
         "stream":r.image_stream,"layers":layers,
         "platform":platform,"remote":format!("golddragon86/universal-vpn-core:{}-{platform}",r.version)})))
}

// Keep full-image downloads on the same origin and validation path as
// component updates. The browser never supplies a URL or archive name.
pub(crate) fn image_offer() -> Checked<Option<(String,String,String,u64,String)>> {
    let r=latest()?;
    if r.upx || components::GOARCH!="arm64" {return Err(INVALID)}
    if version(&r.version)<=version(native::PANEL_VERSION) {return Ok(None)}
    Ok(Some((r.version,r.image_id.ok_or(INVALID)?,r.tar.hash,r.tar.size,asset_url(&r.tag,&r.tar.name))))
}

struct Stream<R> {
    source: R,
    total: u64,
    count: u64,
    sha: Sha256,
}
impl<R: Read> Read for Stream<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.source.read(buf)?;
        self.count += n as u64;
        self.sha.update(&buf[..n]);
        components::progress(PHASE, self.count, self.total);
        Ok(n)
    }
}

// Stream each disjoint layer into a single private, non-executable file.
// Nothing is published until the *entire* TAR and the selected ELF match.
fn extract(input: impl Read, tarball: &Asset, file: &Asset, out: &mut impl Write) -> Checked<()> {
    let mut stream = Stream {
        source: input.take(tarball.size + 1),
        total: tarball.size,
        count: 0,
        sha: Sha256::new(),
    };
    let mut outer = tar::Archive::new(BufReader::with_capacity(128 * 1024, &mut stream));
    let mut found = false;
    let mut layers = 0;
    let mut budget = 256 * MIB;
    for member in outer.entries().map_err(|_| ARCHIVE)? {
        let member = member.map_err(|_| ARCHIVE)?;
        // Do not guess which layer holds a component by its size. Even a
        // small layer must be checked for duplicate component paths.
        let path = member.path_bytes();
        let blob = path
            .strip_prefix(b"blobs/sha256/")
            .and_then(|v| std::str::from_utf8(v).ok());
        if !member.header().entry_type().is_file() || member.size() > tarball.size {
            return Err(ARCHIVE);
        }
        if !blob.is_some_and(valid) {
            if member.size() >= MIB {return Err(ARCHIVE)}
            continue;
        }
        let length=member.size();
        let mut reader=BufReader::new(member);
        if !std::io::BufRead::fill_buf(&mut reader).map_err(|_|ARCHIVE)?.starts_with(&[31,139]) {
            if length >= MIB {return Err(ARCHIVE)}
            continue;
        }
        layers += 1;
        if layers>3 {return Err(ARCHIVE)}
        let gz = flate2::read::GzDecoder::new(reader).take(budget);
        let mut inner = tar::Archive::new(gz);
        for entry in inner.entries().map_err(|_| ARCHIVE)? {
            let mut item = entry.map_err(|_| ARCHIVE)?;
            if item.path_bytes().as_ref() != file.name.as_bytes() {
                continue;
            }
            if found || !item.header().entry_type().is_file() || item.size() != file.size {
                return Err(ARCHIVE);
            }
            found = true;
            if std::io::copy(&mut item, out).map_err(|_| IO)? != file.size {
                return Err(ARCHIVE);
            }
        }
        let mut gz = inner.into_inner();
        std::io::copy(&mut gz, &mut std::io::sink()).map_err(|_| ARCHIVE)?;
        if gz.limit() == 0 {
            return Err(ARCHIVE);
        }
        budget=gz.limit();
    }
    let mut input = outer.into_inner();
    std::io::copy(&mut input, &mut std::io::sink()).map_err(|_| ARCHIVE)?;
    drop(input);
    if !found || !matches!(layers,1|3)
        || stream.count != tarball.size
        || format!("{:x}", stream.sha.finalize()) != tarball.hash
    {
        return Err(ARCHIVE);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    component: Kind,
    current: String,
    digest: String,
    tag: String,
    #[serde(default)]
    manifest: Option<String>,
    #[serde(default)]
    downgrade: bool,
    #[serde(default)]
    reinstall: bool,
}
impl Selection {
    fn check(&self) -> Checked<()> {
        if !valid(&self.current)
            || !valid(&self.digest)
            || self.current == self.digest
            || self.tag.strip_prefix('v').and_then(version).is_none()
        {
            return Err(BAD);
        }
        if digest(self.component.live())? != self.current {
            return Err(CHANGED);
        }
        self.intent(native::PANEL_VERSION, &installed()?.0)?;
        Ok(())
    }
}
fn clean() -> Checked<()> {
    if pending()
        || crate::queue::busy()
        || crate::veth::moving()
        || system::packages_busy()
        || Path::new("/etc/mihomo/native/router-pending.json").exists()
    {
        return Err(BUSY);
    }
    let state = native::read(native::ACTIVE)?;
    if state["staged"].is_object()
        || state["view"]["draft"].is_object()
        || state["restore"].is_object()
    {
        return Err("Примените или отмените черновик перед обновлением");
    }
    Ok(())
}
fn vacant(k: Kind) -> Checked<()> {
    for next in [k.slot("next"),ram_slot(k,"next")] {
        check_slot([&next, &suffix(&next, "sha256")].map(|p| fs::symlink_metadata(p).map(|_| ())))?;
    }
    Ok(())
}
// Only ENOENT proves a path is vacant. Never overwrite an unreadable slot.
fn check_slot(paths: [std::io::Result<()>; 2]) -> Checked<()> {
    use std::io::ErrorKind;
    let mut present = 0;
    for path in paths {
        match path {
            Ok(()) => present += 1,
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(ACCESS),
            Err(_) => return Err(IO),
        }
    }
    match present {
        0 => Ok(()),
        1 => Err(INCOMPLETE),
        _ => Err(STAGED),
    }
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
// Check the authenticated candidate against the applied configuration while
// the current core is still serving clients. Never expose config lines in logs.
fn check_core_config(path: &Path) -> Checked<()> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new(path)
        .args(["-t", "-d", "/etc/mihomo", "-f", "/etc/mihomo/native/run.json"])
        .env_clear()
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|_| "Не удалось запустить проверку сборки Mihomo")?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("Сборка Mihomo не прошла проверку действующей конфигурации"),
            Ok(None) if start.elapsed() < Duration::from_secs(30) =>
                std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Не удалось завершить проверку конфигурации Mihomo вовремя");
            }
        }
    }
}
fn download(sel: &Selection, ticket: &mut Option<system::Ticket>) -> Checked<()> {
    let release = match &sel.manifest {
        Some(hash) => {
            let key = ReleaseRef { tag: sel.tag.clone(), manifest: hash.clone() };
            let (base, upx) = installed()?;
            let release = fetch_release(&base, components::GOARCH, upx, Some(&key))?;
            if sel.downgrade && !release.allow_downgrade { return Err(MIGRATION); }
            release
        }
        None => latest()?,
    };
    if !release.component_updates {
        return Err(IMAGE_ONLY);
    }
    let kind = sel.component;
    if kind == Kind::Mihomo && !release.patched_core {
        return Err("Не подтверждён патч учёта и DNS для Mihomo");
    }
    let file = release.file(kind);
    if sel.tag != release.tag || sel.digest != file.hash {
        return Err(CHANGED);
    }
    let writer = crate::storage::writer()?;
    let target = crate::storage::Target::Upgrade;
    let ram = low::needed(target,file.size)?;
    if ram {
        if !ram_capable(){return Err(RESTART_RAM);}
        low::space(target,kind.live(),file.size)?;
        low::dir(file.size)?;
        crate::storage::ram::check(file.size.saturating_add(regular(kind.live(),160*MIB)?.len()).saturating_add(2*MIB))?;
    }
    let slot = |label:&str| if ram {ram_slot(kind,label)} else {kind.slot(label)};
    let path = slot("github-tmp");
    // A previous interrupted download can only leave this unlinked scratch file.
    if path.exists() {
        fs::remove_file(&path).map_err(|_| IO)?
    }
    // The OCI tar is streamed and the previous binary is hard-linked.
    if !ram { target.check(file.size)?; }
    if ram {components::job()["ram"]=true.into();}
    let mut dst = File::create_new(&path).map_err(|_| IO)?;
    let tmp = Temp(path);
    let mut response =
        components::release_response(&asset_url(&release.tag, &release.tar.name), 240)?;
    extract(
        response.body_mut().as_reader(),
        &release.tar,
        file,
        &mut dst,
    )?;
    dst.sync_all().map_err(|_| IO)?;
    drop(dst);
    drop(writer);
    components::progress("Проверка сборки", 0, 0);
    if digest(&tmp.0)? != file.hash {
        return Err(BAD);
    }
    components::check_elf(&tmp.0)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp.0, fs::Permissions::from_mode(0o755)).map_err(|_| IO)?;
    }
    let _guard = native::CHANGE.try_lock().map_err(|_| BUSY)?;
    clean()?;
    sel.check()?;
    vacant(kind)?;
    if kind == Kind::Mihomo {
        components::progress("Проверка конфигурации Mihomo", 0, 0);
        check_core_config(&tmp.0)?;
        clean()?;
    }
    let next = slot("next");
    let sum = suffix(&next, "sha256");
    fs::hard_link(&tmp.0, &next).map_err(|_| IO)?;
    let result = (|| {
        write(&sum, file.hash.as_bytes())?;
        let job = Job {
            component: kind,
            current: sel.current.clone(),
            digest: sel.digest.clone(),
            rollback: false,
            ram,
        };
        job.verify()?;
        submit(ticket, &serde_json::to_value(job).map_err(|_| IO)?)
    })();
    if result.is_err() && !pending() {
        let _ = fs::remove_file(&sum);
        let _ = fs::remove_file(&next);
    }
    result
}
pub(super) fn install(args: &Value, log: &mut Option<system::Ticket>) -> Checked<Value> {
    let sel: Selection = serde_json::from_value(args.clone()).map_err(|_| BAD)?;
    clean()?;
    sel.check()?;
    vacant(sel.component)?;
    let ticket = log.ok_or("Журнал операций недоступен")?;
    let mut job = components::job();
    if job["running"] == true {
        return Err(BUSY);
    }
    *job = json!({"key":ticket.0,"running":true,"action":"github","component":sel.component,
        "digest":sel.digest,"phase":"Проверка выпуска GitHub"});
    let spawned = std::thread::Builder::new()
        .name("native-upgrade".into())
        .spawn(move || {
            let mut receipt = Some(ticket);
            let result = download(&sel, &mut receipt);
            if let Some(t) = receipt {
                system::finish(t, result.err())
            }
            let mut job = components::job();
            job["running"] = false.into();
            let phase = result.err().unwrap_or("Сборка передана супервизору");
            job["phase"] = crate::storage::message(phase).as_ref().into();
            if result.is_err() {
                job["success"] = false.into()
            }
        });
    if spawned.is_err() {
        *job = json!({"running":false});
        return Err("Не удалось запустить загрузку сборки");
    }
    *log = None;
    Ok(json!({"ok":true,"key":ticket.0}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inaccessible_files_are_not_reported_as_another_build() {
        use std::io::ErrorKind::{NotFound, PermissionDenied, Other};
        let missing = || Err(NotFound.into());
        assert_eq!(check_slot([missing(), missing()]), Ok(()));
        assert_eq!(check_slot([Err(PermissionDenied.into()), missing()]), Err(ACCESS));
        assert_eq!(check_slot([Ok(()), Err(PermissionDenied.into())]), Err(ACCESS));
        assert_eq!(check_slot([missing(), Err(Other.into())]), Err(IO));
        assert_eq!(check_slot([missing(), Ok(())]), Err(INCOMPLETE));
        assert_eq!(check_slot([Ok(()), missing()]), Err(INCOMPLETE));
        assert_eq!(check_slot([Ok(()), Ok(())]), Err(STAGED));
    }
    const DOC: &[u8] = include_bytes!("../../../../../version/0.8b/universal-vpn/BUILD-INFO.json");

    fn meta() -> Value {
        release_meta("v0.8b", DOC)
    }
    fn release_meta(tag: &str, body: &[u8]) -> Value {
        let d: Value = serde_json::from_slice(body).unwrap();
        let mut assets = vec![json!({"state":"uploaded","name":"BUILD-INFO.json",
            "size":body.len(),"digest":format!("sha256:{:x}",Sha256::digest(body)),
            "browser_download_url":asset_url(tag,"BUILD-INFO.json")})];
        for (name, row) in d["images"].as_object().unwrap() {
            assets.push(json!({"state":"uploaded","name":name,"id":123,"size":row["bytes"],
              "digest":format!("sha256:{}",row["sha256"].as_str().unwrap()),
              "browser_download_url":asset_url(tag,name)}))
        }
        json!({"tag_name":tag,"draft":false,"prerelease":false,"assets":assets})
    }

    #[test]
    fn image_update_catalog_rejects_bad_response_and_ambiguous_assets() {
        for data in [b"{".as_slice(), b"<html>not JSON</html>", b"{}{}"] {
            assert_eq!(github_json::<Value>(data).unwrap_err(), GH_RESPONSE);
        }
        assert_eq!(release_tag(&json!({"tag_name":"v0.94b"})), Err(GH_RESPONSE));
        let mut m = meta();
        m["assets"] = Value::Null;
        assert_eq!(parse(&m, DOC, true, false).unwrap_err(), GH_RESPONSE);
        let mut m = meta();
        let dup = m["assets"][0].clone();
        m["assets"].as_array_mut().unwrap().push(dup);
        assert_eq!(parse(&m, DOC, true, false).unwrap_err(), GH_ASSET);
        for field in ["digest", "browser_download_url", "size", "state"] {
            let mut m = meta();
            m["assets"][0][field] = "invalid".into();
            assert_eq!(parse(&m, DOC, true, false).unwrap_err(), GH_ASSET);
        }
    }

    #[test]
    fn image_update_manifest_size_hash_and_structure_are_distinct() {
        let m = meta();
        let size = DOC.len() as u64;
        assert_eq!(read_manifest(DOC, size).unwrap(), DOC);
        for wrong in [size - 1, size + 1] {
            assert_eq!(read_manifest(DOC, wrong).unwrap_err(), MANIFEST_SIZE);
        }
        assert_eq!(parse(&m, &DOC[1..], true, false).unwrap_err(), MANIFEST_SIZE);
        let mut changed = DOC.to_vec();
        changed[0] = b'!';
        assert_eq!(parse(&m, &changed, true, false).unwrap_err(), MANIFEST_HASH);
        let mut matching = m;
        matching["assets"][0]["digest"] = format!("sha256:{:x}", Sha256::digest(&changed)).into();
        assert_eq!(parse(&matching, &changed, true, false).unwrap_err(), MANIFEST_FORMAT);
    }

    #[test]
    fn image_update_armv7_tar_identity_and_variant_are_distinct() {
        let name = "universal-vpn-core-armv7.tar";
        for (key,value,expected) in [
            ("platform",json!("linux/arm64"),PLATFORM),
            ("version",json!("0.8b-upx"),PLATFORM),
            ("sha256",json!("a".repeat(64)),TAR_MISMATCH),
            ("bytes",json!(42),TAR_MISMATCH),
        ] {
            let mut d: Value = serde_json::from_slice(DOC).unwrap();
            d["images"][name][key] = value;
            let body = serde_json::to_vec(&d).unwrap();
            let mut m = meta();
            m["assets"][0] = release_meta("v0.8b",&body)["assets"][0].clone();
            assert_eq!(parse(&m, &body, true, false).unwrap_err(), expected);
        }
    }

    #[test]
    fn core_picker_uses_patched_distinct_archives_and_rechecks_direction() {
        for cpu in ["arm", "arm64", "386", "amd64"] {
            for upx in [true, false] {
                let rows = core_kits("0.971b", cpu, upx);
                assert_eq!(rows.len(), 4);
                let mut seen = std::collections::BTreeSet::new();
                for (item, (tag, body)) in rows.iter().zip(CORE_KITS) {
                    let meta = release_meta(tag, body);
                    let mut r = parse_target(&meta, body, cpu, upx).unwrap();
                    r.restrict("0.971b");
                    assert!(r.patched_core && r.component_updates && seen.insert(r.mihomo.hash.clone()));
                    assert_eq!(item["manifest"], r.manifest);
                    assert_eq!(item["mihomo"], r.mihomo.hash);
                    assert_eq!(item["upx"], upx);
                    // This fixture fixes the image at 0.971b. A newer panel also
                    // makes the newest historical core a downgrade.
                    let lower = *tag != "v0.971b" || version(native::PANEL_VERSION) > version("0.971b");
                    assert_eq!(item["downgrade"], lower);
                    let mut selection = Selection {component:Kind::Mihomo, tag:tag.to_string(),
                        manifest:Some(r.manifest.clone()), digest:r.mihomo.hash.clone(),
                        current:"f".repeat(64), downgrade:lower, reinstall:false};
                    selection.intent(native::PANEL_VERSION,"0.971b").unwrap();
                    selection.downgrade = !selection.downgrade;
                    assert_eq!(selection.intent(native::PANEL_VERSION,"0.971b"), Err(DOWNGRADE));
                    if let Some(root) = std::env::var_os("UVPNC_TEST_CORE_KITS") {
                        let path = Path::new(&root).join(format!("release-{}",r.version)).join(&r.tar.name);
                        check_binary(File::open(path).unwrap(), &r, Kind::Mihomo);
                    }
                }
            }
        }
        assert!(core_kits("0.83b","arm64",false).is_empty());
        let mut cached = json!({"version":"0.97b"});
        mark_direction(&mut cached,"0.97b","0.971b");
        assert_eq!(cached["downgrade"],true);
        mark_direction(&mut cached,"0.97b","0.97b");
        assert_eq!(cached["downgrade"],false);
    }

    #[test]
    fn version_manager_matrix_and_real_archives() {
        let releases: [(&str, &[u8]); 4] = [
            ("0.9b", include_bytes!("../../../../../version/0.9b/universal-vpn/BUILD-INFO.json")),
            ("0.91b", include_bytes!("../../../../../version/0.91b/universal-vpn/BUILD-INFO.json")),
            ("0.92b", include_bytes!("../../../../../version/0.92b/universal-vpn/BUILD-INFO.json")),
            ("0.93b", include_bytes!("../../../../../version/0.93b/universal-vpn/BUILD-INFO.json")),
        ];
        let mut plans = 0;
        for (rev, body) in releases {
            let meta = release_meta(&format!("v{rev}"), body);
            for cpu in ["arm", "arm64", "386", "amd64"] {
                for upx in [true, false] {
                    if rev=="0.9b" && matches!(cpu,"386"|"amd64") {
                        assert!(parse_target(&meta, body, cpu, upx).is_err());
                        continue;
                    }
                    let parse = || parse_target(&meta, body, cpu, upx).unwrap();
                    if let Some(root) = std::env::var_os("UVPNC_TEST_VERSION_KITS") {
                        let r = parse();
                        let path = Path::new(&root).join(format!("release-{rev}")).join(&r.tar.name);
                        for k in [Kind::Panel, Kind::Mihomo] {
                            check_binary(File::open(&path).unwrap(), &r, k);
                        }
                    }
                    for (base, _) in releases {
                        if base=="0.9b" && matches!(cpu,"386"|"amd64") { continue; }
                        let mut r = parse();
                        r.restrict(base);
                        assert_eq!(r.component_updates, rev!="0.9b");
                        assert_eq!(image_plan(parse(), base, false).unwrap().is_some(), version(rev)>version(base));
                        let plan = image_plan(r, base, true).unwrap();
                        if base == rev { assert!(plan.is_none()); continue; }
                        let plan = plan.unwrap();
                        plans += 1;
                        assert_eq!(plan["downgrade"],version(rev)<version(base));
                        assert_eq!(plan["archive"],matches!(rev,"0.9b"|"0.91b"));
                        assert_eq!(plan["legacy_health"],rev!="0.93b");
                        assert_eq!(plan["release"]["tag"],format!("v{rev}"));
                        assert_eq!(plan["asset"],123);
                    }
                    assert_eq!(image_plan(parse(),"0.83b",true),Err(MIGRATION));
                }
            }
        }
        assert_eq!(plans,72);
    }

    #[test]
    fn version_manager_does_not_infer_future_compatibility() {
        let mut doc = json!({"min_image_version":"0.9b","clean_install_required":false});
        assert_eq!(versions::contract(&doc,"0.94b"),Ok((None,false)));
        doc["update"] = serde_json::from_str::<Value>(CONTRACT).unwrap()["template"].clone();
        assert_eq!(versions::contract(&doc,"0.94b"),Ok((Some("receipt-v1".into()),true)));
        for key in ["schema","data","health","allow_downgrade"] {
            let mut bad = doc.clone();
            bad["update"][key] = Value::Null;
            assert_eq!(versions::contract(&bad,"0.94b"),Ok((None,false)));
        }
        doc["clean_install_required"]=true.into();
        assert_eq!(versions::contract(&doc,"0.94b"),Ok((None,false)));
        let mut sel:Selection=serde_json::from_value(json!({"component":"panel",
            "current":"a".repeat(64),"digest":"b".repeat(64),"tag":"v0.92b"})).unwrap();
        assert_eq!(sel.intent("0.93b","0.9b"), Err(DOWNGRADE));
        sel.downgrade=true;
        assert_eq!(sel.intent("0.93b","0.9b"), Err(DOWNGRADE));
        sel.manifest=Some("d".repeat(64));
        assert!(sel.intent("0.93b","0.9b").is_ok());
        assert!(sel.intent("0.92b","0.9b").is_err());
        assert!(sel.intent("0.91b","0.9b").is_err());
        sel.downgrade=false;
        assert!(sel.intent("0.92b","0.9b").is_err());
        sel.reinstall=true;
        assert!(sel.intent("0.92b","0.9b").is_ok());
        assert!(sel.intent("0.91b","0.9b").is_err());
        sel.manifest=None;
        assert!(sel.intent("0.92b","0.9b").is_err());
    }

    #[test]
    fn stock_redirect_is_verified_but_image_only() {
        let body = include_bytes!("../../../../../version/0.9b/universal-vpn/BUILD-INFO.json");
        let meta = release_meta("v0.9b", body);
        for arm in [true,false] {
            for upx in [true,false] {
                let r = parse(&meta, body, arm, upx).unwrap();
                assert_eq!(r.public()["component_updates"],false);
            }
        }
        let mut bad = meta;
        bad["assets"][1]["size"] = 1.into();
        let armv7 = bad["assets"][1]["name"].as_str().unwrap().contains("armv7");
        let upx = bad["assets"][1]["name"].as_str().unwrap().ends_with("-upx.tar");
        assert!(parse(&bad, body, armv7, upx).is_err());
    }

    #[test]
    fn dual_abi_is_explicit_and_requires_a_compatible_image() {
        let v = json!({"component_abi":ABI,"component_updates":true,
            "redirect_abi":REDIRECT_ABI,"min_image_version":"0.9b"});
        assert!(version("0.91b") > version("0.9b"));
        assert_eq!(update_policy(&v,"0.91b"), Ok((true, version("0.9b"))));
        for field in ["component_abi","component_updates","redirect_abi","min_image_version"] {
            let mut bad = v.clone();
            bad.as_object_mut().unwrap().remove(field);
            assert!(update_policy(&bad,"0.91b").is_err());
            for value in [Value::Null,json!("bad")] {
                bad[field] = value;
                assert!(update_policy(&bad,"0.91b").is_err());
            }
        }
    }

    #[test]
    fn beta_bridge_and_explicit_release_candidate_have_distinct_order() {
        assert!(version("0.94b") < version("0.95rc"));
        assert!(version("0.95rc") < version("0.95b"));
        assert!(version("0.95b") < version("0.96rc"));
        assert_eq!(version("0.95rc1"),None);
        assert_eq!(version("0.95rc/other"),None);
        let mut candidate=json!({"tag_name":"v0.95rc","draft":false,"prerelease":true});
        assert_eq!(release_tag(&candidate), Ok("v0.95rc"));
        candidate["tag_name"]="v0.95b".into();
        assert!(release_tag(&candidate).is_err());
    }

    #[test]
    fn dual_source_uses_the_matching_id_and_archive() {
        let raw=include_str!("../../../../../version/0.94b/universal-vpn/BUILD-INFO.json");
        let mut doc:Value=serde_json::from_str(&raw.replace("0.94b", "0.95b")).unwrap();
        let name="universal-vpn-core-arm64.tar";
        let id=doc["images"][name]["image_id"].clone();
        let bytes=doc["images"][name]["bytes"].clone();
        let registry=doc["images"][name]["registry"].clone();
        let plan=|doc:&Value,archive| {
            let body=serde_json::to_vec(doc).unwrap();
            let meta=release_meta("v0.95b",&body);
            let mut r=parse_target(&meta,&body,"arm64",false)?;
            r.restrict("0.95rc");
            assert!(r.component_updates);
            image_plan_for(r,"0.95rc",false,archive)
        };
        let a=plan(&doc,true).unwrap().unwrap();
        let b=plan(&doc,false).unwrap().unwrap();
        assert_eq!(a["id"],id);assert_eq!(a["size"],bytes);
        assert!(a["layers"].is_null() && a["archive"]==true);
        assert_eq!(b["id"],registry["image_id"]);assert_eq!(b["size"],registry["bytes"]);
        assert_eq!(b["layers"],registry["layers"]);
        assert_eq!(b["downgrade"],false);
        doc["images"][name]["registry"]["image_id"]=id;
        assert!(plan(&doc,false).is_err());
    }

    #[test]
    fn actual_candidate_for_each_platform_and_both_components() {
        let Some(folder) = std::env::var_os("UVPNC_TEST_091") else { return };
        let root = Path::new(&folder);
        let body = fs::read(root.join("BUILD-INFO.json")).unwrap();
        let version_name=serde_json::from_slice::<Value>(&body).unwrap()["version"].as_str().unwrap().to_owned();
        let meta = release_meta(&format!("v{version_name}"), &body);
        for cpu in ["arm","arm64","386","amd64"] {
            for upx in [true,false] {
                let r = parse_target(&meta,&body,cpu,upx).unwrap();
                assert_eq!(r.core,"v1.19.36");
                assert_eq!(r.min_image,version("0.9b"));
                assert!(r.component_updates);
                for kind in [Kind::Panel,Kind::Mihomo] {
                    check_binary(File::open(root.join(&r.tar.name)).unwrap(), &r, kind);
                }
            }
        }
    }

    #[test]
    fn exact_release_and_four_archives() {
        assert!(version("0.77b") < version("0.8b"));
        assert!(version("0.8b") < version("0.81b"));
        assert!(version("0.9b") < version("1.0b"));
        let m = meta();
        let mut seen = std::collections::HashSet::new();
        for arm in [true, false] {
            for upx in [true, false] {
                let release = parse(&m, DOC, arm, upx).unwrap();
                assert!(seen.insert(release.tar.name.clone()));
                assert!(seen.insert(release.mihomo.hash.clone()));
                assert!(seen.insert(release.panel.hash.clone()));
                assert_eq!(release.tar.name.ends_with("-upx.tar"), upx);
                assert_eq!(release.tar.name.contains("armv7"), arm);
                assert_eq!(release.public()["core"], "v1.19.35");
            }
        }
    }
    #[test]
    fn reject_unpublished_mismatched_and_ambiguous() {
        for flag in ["draft", "prerelease"] {
            let mut m = meta();
            m[flag] = true.into();
            assert!(parse(&m, DOC, false, false).is_err())
        }
        for tag in ["v0.77b", "v0.8b/../../", "v0.8b?test", "v0.9b", "0.8b"] {
            let mut m = meta();
            m["tag_name"] = tag.into();
            assert!(parse(&m, DOC, false, false).is_err())
        }
        for field in ["digest", "browser_download_url", "size", "state"] {
            let mut m = meta();
            m["assets"][0][field] = "bad".into();
            assert!(parse(&m, DOC, false, false).is_err());
        }
        let mut m = meta();
        let dup = m["assets"][0].clone();
        m["assets"].as_array_mut().unwrap().push(dup);
        assert!(parse(&m, DOC, false, false).is_err());
        assert!(parse(&meta(), b"{}", false, false).is_err());
        assert!(serde_json::from_value::<Selection>(json!({"component":"panel","tag":"v0.8b","current":"a","digest":"b","url":"https://other.invalid"})).is_err());
    }
    fn check_binary(data: impl Read, r: &Release, k: Kind) {
        let dir = std::env::temp_dir().join(format!(
            "uv-{}-{}-{}-{}",
            r.version,
            std::process::id(),
            r.tar.name,
            k.name()
        ));
        let mut f = File::create_new(&dir).unwrap();
        let _drop = Temp(dir.clone());
        extract(data, &r.tar, r.file(k), &mut f).unwrap();
        drop(f);
        assert_eq!(digest(&dir).unwrap(), r.file(k).hash);
    }
    #[test]
    fn real_oci_layers_and_hash_failures() {
        let Some(folder) = std::env::var_os("UVPNC_TEST_OCI") else {
            return;
        };
        for arm in [false, true] {
            for upx in [false, true] {
                let mut r = parse(&meta(), DOC, arm, upx).unwrap();
                let open = || File::open(Path::new(&folder).join(&r.tar.name)).unwrap();
                for component in [Kind::Panel, Kind::Mihomo] {
                    check_binary(open(), &r, component)
                }
                assert!(extract(open().take(100), &r.tar, &r.panel, &mut std::io::sink()).is_err());
                r.tar.hash = "0".repeat(64);
                assert!(extract(open(), &r.tar, &r.panel, &mut std::io::sink()).is_err());
            }
        }
    }
    #[test]
    #[ignore = "explicit GitHub integration check"]
    fn public_github_download() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let r = resolve("0.77b", "arm64", false).unwrap();
        for component in [Kind::Panel, Kind::Mihomo] {
            let mut response =
                components::release_response(&asset_url(&r.tag, &r.tar.name), 120).unwrap();
            check_binary(response.body_mut().as_reader(), &r, component);
        }
    }
}
