//! GitHub catalog and installers for the two optional VPN clients. No user-provided
//! URLs, shell commands, archive paths or unverified binaries reach exec.
mod history;
mod cleanup;
pub(crate) mod github;
use crate::{native, storage::{ram,low,Target}, system, vpn};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
type Checked<T> = Result<T, &'static str>;
const CLIENTS: [&str; 2] = ["xray", "sing-box"];
pub(crate) const SOURCES: [&str; 2] = CLIENTS;
// Never reuse another architecture's ETag, archive or rollback metadata.
pub(crate) const ARMV7: bool = cfg!(target_arch = "arm");
pub(crate) const I386: bool = cfg!(all(target_os = "linux", target_arch = "x86"));
pub(crate) const AMD64: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));
pub(crate) const PC: bool = I386 || AMD64;
pub(crate) const GOARCH: &str = if AMD64 { "amd64" } else if I386 { "386" }
    else if ARMV7 { "arm" } else { "arm64" };
const PLATFORM: &str = if AMD64 { "Linux x86-64" } else if I386 { "Linux x86" } else if ARMV7 { "Linux ARMv7" } else { "Linux ARM64" };
const CACHE: &str = if AMD64 {
    "/etc/mihomo/native/github-releases-amd64.json"
} else if I386 {
    "/etc/mihomo/native/github-releases-386.json"
} else if ARMV7 {
    "/etc/mihomo/native/github-releases-armv7.json"
} else {
    "/etc/mihomo/native/github-releases.json"
};
const MANIFEST: &str = if AMD64 {
    "/etc/mihomo/native/github-installed-amd64.json"
} else if I386 {
    "/etc/mihomo/native/github-installed-386.json"
} else if ARMV7 {
    "/etc/mihomo/native/github-installed-armv7.json"
} else {
    "/etc/mihomo/native/github-installed.json"
};
const LOCAL: &str = "/etc/mihomo/native/releases";
const BIN: &str = "/usr/local/bin";
const MAX: u64 = 150_000_000;
const IO: &str = "Ошибка записи. Проверьте свободное место в контейнере";
const HASH: &str = "SHA-256 архива не совпадает с опубликованной суммой";
const FORMAT: &str = "Некорректный архив клиента";
const ARCH: &str = if PC {
    "Нужен исполняемый файл Linux для текущей архитектуры x86 или x86-64 (musl или статический)"
} else if ARMV7 {
    "Нужен исполняемый файл Linux ARMv7 для musl или статической сборки"
} else {
    "Нужен исполняемый файл Linux ARM64 для musl или статической сборки"
};
const BAD: &str = "Выберите проверенную версию клиента";
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn repo(client: &str) -> &'static str {
    match client {
        "mihomo" => "MetaCubeX/mihomo",
        "xray" => "XTLS/Xray-core",
        "sing-box" => "SagerNet/sing-box",
        _ => "",
    }
}
fn valid_tag(tag: &str) -> bool {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let mut count = 0;
    for part in version.split('.') {
        if part.is_empty() || part.len() > 5 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    matches!(count, 2 | 3)
}
fn files(client: &str, tag: &str) -> Vec<String> {
    files_for(client, tag, if ARMV7 { "armv7" } else { GOARCH })
}
fn files_for(client: &str, tag: &str, arch: &str) -> Vec<String> {
    match client {
        "mihomo" if arch == "amd64" => vec![
            format!("mihomo-linux-amd64-compatible-{tag}.gz"),
            format!("mihomo-linux-amd64-v1-{tag}.gz"),
            format!("mihomo-linux-amd64-{tag}.gz"),
        ],
        "mihomo" => vec![format!("mihomo-linux-{arch}-{tag}.gz")],
        "xray" if arch == "amd64" => vec!["Xray-linux-64.zip".into()],
        "xray" if arch == "386" => vec!["Xray-linux-32.zip".into()],
        "xray" if arch == "armv7" => vec!["Xray-linux-arm32-v7a.zip".into()],
        "xray" => vec!["Xray-linux-arm64-v8a.zip".into()],
        "sing-box" => {
            let name = format!("sing-box-{}-linux-{arch}", tag.trim_start_matches('v'));
            vec![format!("{name}-musl.tar.gz"), format!("{name}.tar.gz")]
        }
        _ => vec![],
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    version: String,
    asset: String,
    size: u64,
    sha256: String,
}
impl Entry {
    fn url(&self, client: &str) -> String {
        format!(
            "https://github.com/{}/releases/download/{}/{}",
            repo(client),
            self.version,
            self.asset
        )
    }
    fn valid(&self, client: &str) -> bool {
        CLIENTS.contains(&client)
            && valid_tag(&self.version)
            && files(client, &self.version).contains(&self.asset)
            && (1..=MAX).contains(&self.size)
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    }
}
// The fallback catalog also authorizes pre-positioned archives. Never share
// a filename, size or digest across architectures, even for the same tag.
fn pinned(client: &str) -> Option<Entry> {
    pinned_for(client, if ARMV7 { "armv7" } else { GOARCH })
}
fn pinned_for(client: &str, arch: &str) -> Option<Entry> {
    let (version, size, digest) = match (client, arch) {
        ("xray", "arm64") => ("v26.12.31", 15_645_047,
            "4ec39fc76592cc756f213157852600e2b973721367f84cae63015ddffa8b3b03"),
        ("xray", "armv7") => ("v26.12.31", 16_415_909,
            "b912e3b77a1bced1ed2f5657cd6061eb6982d92ad2ec45cb35abc05b04d42fc5"),
        ("xray", "386") => ("v26.12.31", 16_449_407,
            "3182ca8f62f1cdb5e6a9c4739bb007c72159bdd8738f674241e74581fe7e1ff8"),
        ("xray", "amd64") => ("v26.12.31", 17_227_484,
            "0bbcb82064445b3bac014f36769a5edb0450572648663980b37348c4ecd2b6dd"),
        ("sing-box", "arm64") => ("v1.14.13", 28_505_210,
            "8ce379c657fb5122ca6bc1482064908913c44bebb289b3f993f2371e387300fd"),
        ("sing-box", "armv7") => ("v1.14.13", 28_683_020,
            "68aa2d3dfabb7e556664e0bec9c6d2cb58279e37598afee3b622dcaebf628449"),
        ("sing-box", "386") => ("v1.14.13", 29_969_908,
            "0db4a21d77f3a9d72647bd3fd48d877dee22e6679ae52389e15cf79100781230"),
        ("sing-box", "amd64") => ("v1.14.13", 31_199_985,
            "a80076c89e8f9fcd49c74cf8a75e3a4625fe5d0e8061d65780fba3be595e4d55"),
        _ => return None,
    };
    Some(Entry {
        version: version.into(),
        asset: files_for(client, version, arch).remove(0),
        size,
        sha256: digest.into(),
    })
}
#[derive(Deserialize)]
struct GitAsset {
    name: String,
    digest: Option<String>,
    size: u64,
    browser_download_url: String,
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitAsset>,
}
fn entry(client: &str, release: Release) -> Option<Entry> {
    let tag = release.tag_name;
    if release.draft || release.prerelease || !valid_tag(&tag) {
        return None;
    }
    for file in files(client, &tag) {
        if let Some(asset) = release.assets.iter().find(|a| a.name == file) {
            let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?.into();
            let e = Entry {
                version: tag,
                asset: file,
                size: asset.size,
                sha256,
            };
            return (e.valid(client) && asset.browser_download_url == e.url(client)).then_some(e);
        }
    }
    None
}
// Parse one release at a time. Mihomo provides hundreds of assets per release.
// Keep a stable tag for display even when GitHub has not published a digest.
// Installation still requires a fully validated Entry for an optional client.
struct Catalog<'a>(&'a str);
impl<'de> serde::de::Visitor<'de> for Catalog<'_> {
    type Value = (Vec<String>, Vec<Entry>);

    fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        out.write_str("a list of GitHub releases")
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut tags = Vec::new();
        let mut items = Vec::new();
        while let Some(r) = seq.next_element::<Release>()? {
            if tags.len() >= 100 || r.draft || r.prerelease || !valid_tag(&r.tag_name)
                || tags.contains(&r.tag_name)
            {
                continue;
            }
            let candidates = files(self.0, &r.tag_name);
            if !r.assets.iter().any(|a| {
                candidates.contains(&a.name)
                    && (1..=MAX).contains(&a.size)
                    && a.browser_download_url == format!(
                        "https://github.com/{}/releases/download/{}/{}",
                        repo(self.0), r.tag_name, a.name
                    )
            }) {
                continue;
            }
            tags.push(r.tag_name.clone());
            if CLIENTS.contains(&self.0) {
                if let Some(e) = entry(self.0, r) {
                    items.push(e)
                }
            }
        }
        Ok((tags, items))
    }
}
fn release_page(client: &str, input: impl Read) -> Checked<Value> {
    use serde::Deserializer;
    let mut de = serde_json::Deserializer::from_reader(input);
    let error = "Не удалось разобрать список GitHub";
    let (tags, items) = (&mut de).deserialize_seq(Catalog(client)).map_err(|_| error)?;
    de.end().map_err(|_| error)?;
    if tags.is_empty() {
        return Err("Нет стабильных релизов для этой архитектуры в полученной выборке");
    }
    Ok(json!({"tags":tags,"items":items}))
}
fn releases(client: &str, prior: &Value) -> Checked<Value> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=100",
        repo(client)
    );
    let etag = prior["etag"].as_str().filter(|v| {
        prior["tags"].is_array() && !v.is_empty() && v.len() < 128 && v.is_ascii() && !v.chars().any(char::is_control)
    });
    let mut response = github::get(&url, 32, etag)?;
    if response.status().as_u16() == 304 && prior["items"].is_array() {
        return Ok(prior.clone());
    }
    if response.status().as_u16() != 200 {
        return Err("Каталог GitHub недоступен");
    }
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let input = BufReader::new(response.body_mut().with_config().limit(60_000_000).reader());
    let mut data = release_page(client, input)?;
    data["etag"] = etag.into();
    Ok(data)
}

pub(crate) fn catalog() -> Checked<Value> {
    static REFRESH: Mutex<()> = Mutex::new(());
    let _guard = REFRESH.try_lock().map_err(|_| "Уже выполняется проверка GitHub")?;
    let mut cache = native::read(CACHE)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let outputs = thread::scope(|scope| {
        let mut jobs = vec![];
        for client in SOURCES {
            let prior = &cache[client];
            let h = thread::Builder::new()
                .name("release-list".into())
                .spawn_scoped(scope, move || releases(client, prior));
            jobs.push((client, h));
        }
        jobs.into_iter()
            .map(|(k, r)| {
                (
                    k,
                    r.ok()
                        .and_then(|h| h.join().ok())
                        .unwrap_or(Err("Нет ответа GitHub")),
                )
            })
            .collect::<Vec<_>>()
    });
    for (client, result) in outputs {
        match result {
            Ok(data) => {
                cache[client] = data;
                cache[client]["checked"] = now().into();
                if let Some(obj) = cache[client].as_object_mut() {
                    obj.remove("error");
                }
            }
            Err(e) => cache[client]["error"] = e.into(),
        }
    }
    native::save(CACHE, &cache)?;
    Ok(cache)
}
fn refresh() -> Checked<()> {
    let cache = catalog()?;
    if SOURCES.iter().all(|client| cache[*client]["error"].is_string()) {
        Err("Не удалось обновить каталог. Доступны сохранённые версии")
    } else {
        Ok(())
    }
}
fn available(client: &str, cache: &Value) -> Vec<Entry> {
    let mut choices: Vec<_> = pinned(client).into_iter().collect();
    for raw in cache[client]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .take(100)
    {
        if let Ok(e) = serde_json::from_value::<Entry>(raw.clone()) {
            if e.valid(client) && !choices.iter().any(|r| r.version == e.version) {
                choices.push(e);
            }
        }
    }
    choices
}
pub(crate) fn job() -> MutexGuard<'static, Value> {
    static STATE: OnceLock<Mutex<Value>> = OnceLock::new();
    STATE
        .get_or_init(|| Mutex::new(json!({"running":false})))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
pub(crate) fn progress_report() -> Value { job().clone() }

pub(crate) fn component_busy() -> bool {
    job()["running"] == true
}

fn check_exclusive() -> Checked<()> {
    if crate::upgrade::pending() {
        return Err("Дождитесь завершения обновления панели или Mihomo");
    }
    if crate::system::packages_busy() {
        return Err("Дождитесь завершения операции APK");
    }
    Ok(())
}

pub(crate) fn check_elf(path: &Path) -> Checked<()> {
    elf(&mut history::regular(path)?)
}

pub(crate) fn progress(phase: &'static str, n: u64, total: u64) {
    let mut j = job();
    j["phase"] = phase.into();
    j["bytes"] = n.into();
    j["total"] = total.into();
}
fn supported_target() -> bool {
    cfg!(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64", target_arch = "x86", target_arch = "x86_64")))
}
fn local(client: &str, e: &Entry) -> Option<PathBuf> {
    // Xray reuses the same filename for all tags. Only the pinned version
    // can be installed from the fixed local directory.
    if pinned(client).as_ref() != Some(e) {
        return None;
    }
    let path = Path::new(LOCAL).join(&e.asset);
    fs::symlink_metadata(&path)
        .ok()
        .filter(|m| m.is_file())
        .map(|_| path)
}
pub(crate) fn snapshot() -> Value {
    let cache = native::read(CACHE).unwrap_or(Value::Null);
    let installed = native::read(MANIFEST).unwrap_or(Value::Null);
    let mut rows = json!({});
    for client in CLIENTS {
        let entries = available(client, &cache);
        let path = Path::new(BIN).join(client);
        let present = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        let version = s(&installed[client]["entry"]["version"]);
        let previous = s(&installed[client]["previous"]["version"]);
        let offline = history::path(Path::new(BIN), client, s(&installed[client]["previous_digest"]))
            .is_some_and(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file()));
        let cached = entries.first().and_then(|e| local(client, e)).is_some();
        rows[client] = json!({"entries":entries,"local":cached,"offline":offline,
            "present":present,"installed":if present&&valid_tag(version){version}else{""},
            "previous":if present&&valid_tag(previous){previous}else{""},
            "checked":cache[client]["checked"],"error":cache[client]["error"],"tags":cache[client]["tags"]});
    }
    json!({"ok":true,"clients":rows,"job":job().clone(),"supported":supported_target(),"platform":PLATFORM})
}

fn release_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}
fn download(client: &str, e: &Entry) -> Checked<File> {
    if !e.valid(client) {
        return Err(BAD);
    }
    if let Some(local) = local(client, e) {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options
            .open(local)
            .map_err(|_| "Не удалось открыть локальный архив")?;
        if file.metadata().map_err(|_| IO)?.len() != e.size {
            return Err(HASH);
        }
        if transfer(&mut file, Output::Verify, e.size, "Проверка локального архива")? != e.sha256
        {
            return Err(HASH);
        }
        file.rewind().map_err(|_| IO)?;
        return Ok(file);
    }
    // Reserve disk only for the extracted program. Never create an archive
    // beside it, even when RAM or an anonymous temporary file is unavailable.
    if !Path::new(BIN).join(client).is_file() {
        Target::Client.check(binary_estimate(e.size))?;
    }
    let file = ram::archive(e.size)?;
    let mut response = release_response(&e.url(client), 180)?;
    receive_archive(file, response.body_mut().as_reader(), e)
}

fn receive_archive(mut file: File, source: impl Read, e: &Entry) -> Checked<File> {
    let digest = transfer(
        source,
        Output::Archive(&mut file),
        e.size,
        "Загрузка архива на RAM-диск",
    )?;
    if digest != e.sha256 {
        return Err(HASH);
    }
    file.rewind().map_err(|_| IO)?;
    Ok(file)
}

pub(crate) fn release_response(
    source: &str,
    timeout: u64,
) -> Checked<ureq::http::Response<ureq::Body>> {
    let mut url = url::Url::parse(source).map_err(|_| BAD)?;
    for _ in 0..5 {
        if !release_url(&url) {
            return Err("Переадресация за пределы GitHub");
        }
        let response = github::get(url.as_str(), timeout, None)?;
        if response.status().is_redirection() {
            let to = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or(BAD)?;
            url = url.join(to).map_err(|_| BAD)?;
            continue;
        }
        if response.status().as_u16() != 200 {
            return Err("Ошибка загрузки с GitHub");
        }
        return Ok(response);
    }
    Err("Слишком много перенаправлений GitHub")
}
// GitHub reports the compressed size only. Budget a 3:1 binary until
// ZIP/TAR supplies the exact size. The compressed bytes live only in RAM.
fn binary_estimate(size: u64) -> u64 {
    size.saturating_mul(3).min(MAX)
}
fn release_pages(file: &File) -> Checked<()> {
    file.sync_data().map_err(|_| IO)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: fd still belongs to this private staging file. Eviction
        // is advisory and has no effect on other files in the container.
        unsafe {
            libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
        }
    }
    Ok(())
}
enum Output<'a> {
    Verify,
    Archive(&'a mut File),
    Binary(&'a mut File),
}

fn transfer(
    input: impl Read,
    mut target: Output<'_>,
    expected: u64,
    phase: &'static str,
) -> Checked<String> {
    if !(1..=MAX).contains(&expected) {
        return Err(FORMAT);
    }
    if matches!(target, Output::Binary(_)) {
        crate::storage::Target::Client.check(expected)?;
    }
    progress(phase, 0, expected);
    let mut data = vec![0u8; 128 * 1024];
    let mut reader = input.take(expected + 1);
    let mut hasher = Sha256::new();
    let mut sum = 0;
    let mut next = 8 * 1024 * 1024;
    loop {
        let n = reader
            .read(&mut data)
            .map_err(|_| "Не удалось прочитать файл обновления")?;
        if n == 0 {
            break;
        }
        sum += n as u64;
        if sum > expected {
            return Err("Файл больше ожидаемого размера");
        }
        match &mut target {
            Output::Verify => (),
            Output::Archive(f) => {
                if sum >= next {
                    // Already written pages are charged to the cgroup.
                    ram::check(expected - (sum - n as u64))?;
                    next += 8 * 1024 * 1024;
                }
                f.write_all(&data[..n]).map_err(|_| ram::WRITE)?;
            }
            Output::Binary(f) => {
                f.write_all(&data[..n]).map_err(|_| IO)?;
                if sum >= next {
                    release_pages(f)?;
                    next += 8 * 1024 * 1024;
                }
            }
        }
        hasher.update(&data[..n]);
        progress(phase, sum, expected);
    }
    if sum != expected {
        return Err("Файл загружен не полностью");
    }
    if let Output::Binary(f) = target {
        release_pages(f)?;
    }
    Ok(format!("{:x}", hasher.finalize()))
}
#[cfg(test)]
fn unpack(client: &str, archive: File, out: &mut File) -> Checked<String> {
    extract_binary(client,archive,|part,size,phase|transfer(part,Output::Binary(out),size,phase))
}
fn extract_binary(client: &str, archive: File,
    mut extract:impl FnMut(&mut dyn Read,u64,&'static str)->Checked<String>) -> Checked<String> {
    let mut hash = None;
    if client == "xray" {
        let mut zip = zip::ZipArchive::new(BufReader::new(archive)).map_err(|_| FORMAT)?;
        if zip.len() > 512 {
            return Err(FORMAT);
        }
        for i in 0..zip.len() {
            let mut part = zip.by_index(i).map_err(|_| FORMAT)?;
            let path = part.enclosed_name().ok_or(FORMAT)?;
            if path.file_name().and_then(|s| s.to_str()) != Some(client) {
                continue;
            }
            if hash.is_some() || !part.is_file() || part.is_symlink() || part.encrypted() {
                return Err(FORMAT);
            }
            let size = part.size();
            hash = Some(extract(&mut part, size, "Распаковка Xray")?);
        }
    } else if client == "sing-box" {
        let source =
            flate2::read::GzDecoder::new(BufReader::new(archive)).take(MAX + 16 * 1024 * 1024);
        let mut tar = tar::Archive::new(source);
        for (i, item) in tar.entries().map_err(|_| FORMAT)?.enumerate() {
            if i >= 512 {
                return Err(FORMAT);
            }
            let mut part = item.map_err(|_| FORMAT)?;
            let path = part.path().map_err(|_| FORMAT)?;
            if path.components().any(|c| {
                !matches!(
                    c,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            }) {
                return Err(FORMAT);
            }
            if path.file_name().and_then(|s| s.to_str()) != Some(client) {
                continue;
            }
            if hash.is_some() || !part.header().entry_type().is_file() {
                return Err(FORMAT);
            }
            let size = part.size();
            hash = Some(extract(&mut part, size, "Распаковка sing-box")?);
        }
    }
    hash.ok_or(FORMAT)
}
// Reject glibc, scripts and archives for another architecture before exec.
fn elf(input: &mut (impl Read + Seek)) -> Checked<()> {
    elf_for(input, GOARCH)
}

fn elf_for(input: &mut (impl Read + Seek), arch: &str) -> Checked<()> {
    // Program headers have different field offsets and widths in ELF32 and ELF64.
    let (class, machine, width, loader): (u8, u8, usize, &[u8]) = match arch {
        "arm" => (1, 40, 32, b"/lib/ld-musl-armhf.so.1\0"),
        "arm64" => (2, 183, 56, b"/lib/ld-musl-aarch64.so.1\0"),
        "386" => (1, 3, 32, b"/lib/ld-musl-i386.so.1\0"),
        "amd64" => (2, 62, 56, b"/lib/ld-musl-x86_64.so.1\0"),
        _ => return Err(ARCH),
    };
    let elf32 = class == 1;
    let mut head = [0; 64];
    input.rewind().map_err(|_| ARCH)?;
    input.read_exact(&mut head).map_err(|_| ARCH)?;
    if head[..7] != [0x7f, b'E', b'L', b'F', class, 1, 1]
        || !matches!(head[7], 0 | 3)
        || !matches!(u16::from_le_bytes([head[16], head[17]]), 2 | 3)
        || head[18..20] != [machine, 0]
    {
        return Err(ARCH);
    }
    let word = |bytes: &[u8]| -> Checked<u64> {
        if elf32 {
            Ok(u32::from_le_bytes(bytes[..4].try_into().map_err(|_| ARCH)?) as u64)
        } else {
            Ok(u64::from_le_bytes(bytes[..8].try_into().map_err(|_| ARCH)?))
        }
    };
    let sizes = if elf32 { &head[42..] } else { &head[54..] };
    let n = u16::from_le_bytes([sizes[2], sizes[3]]);
    let offset = word(if elf32 { &head[28..] } else { &head[32..] })?;
    if sizes[..2] != [width as u8, 0] || n == 0 || n > 256 || offset > MAX {
        return Err(ARCH);
    }
    for i in 0..n {
        let mut header = [0; 56];
        input
            .seek(SeekFrom::Start(offset + width as u64 * u64::from(i)))
            .map_err(|_| ARCH)?;
        input.read_exact(&mut header[..width]).map_err(|_| ARCH)?;
        if header[..4] == [3, 0, 0, 0] {
            let target = word(if elf32 { &header[4..] } else { &header[8..] })?;
            let len = word(if elf32 { &header[16..] } else { &header[32..] })?;
            if len != loader.len() as u64 || target > MAX {
                return Err(ARCH);
            }
            let mut interp = [0; 32];
            input.seek(SeekFrom::Start(target)).map_err(|_| ARCH)?;
            input.read_exact(&mut interp[..loader.len()]).map_err(|_| ARCH)?;
            if &interp[..loader.len()] != loader {
                return Err(ARCH);
            }
        }
    }
    Ok(())
}

struct Stage(PathBuf);
impl Stage {
    fn new() -> Checked<Self> {
        let dir = Path::new(BIN);
        fs::create_dir_all(dir).map_err(|_| IO)?;
        if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            return Err(IO);
        }
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = dir.join(format!(".uvpnc-stage-{}-{id}", std::process::id()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut mkdir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            mkdir.mode(0o700);
        }
        mkdir.create(&path).map_err(|_| IO)?;
        Ok(Self(path))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        for name in ["binary", "release"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        // Never erase a recovery hardlink if rollback itself failed.
        let _ = fs::remove_dir(&self.0);
    }
}
fn check_version(path: &Path, client: &str, tag: &str) -> Checked<()> {
    let mut child = Command::new(path)
        .arg("version")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ARCH)?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err(ARCH),
            Ok(None) if start.elapsed() < Duration::from_secs(100) => {
                thread::sleep(Duration::from_millis(100))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Не удалось проверить версию клиента вовремя");
            }
        }
    }
    let mut text = String::new();
    child
        .stdout
        .take()
        .ok_or(ARCH)?
        .take(8192)
        .read_to_string(&mut text)
        .map_err(|_| ARCH)?;
    let prefix = if client == "xray" {
        "Xray "
    } else {
        "sing-box version "
    };
    if text
        .strip_prefix(prefix)
        .and_then(|t| t.split_whitespace().next())
        != Some(tag.trim_start_matches('v'))
    {
        return Err("Версия исполняемого файла не соответствует релизу");
    }
    Ok(())
}

fn previous_entry(raw: &Value, client: &str) -> Option<Entry> {
    let e = serde_json::from_value::<Entry>(raw.clone()).ok()?;
    e.valid(client).then_some(e)
}
fn swap(
    dest: &Path,
    candidate: Option<&Path>,
    backup: &Path,
    commit: impl FnOnce() -> Checked<()>,
    restore: impl FnOnce() -> Checked<()>,
) -> Checked<()> {
    let old = match fs::symlink_metadata(dest) {
        Ok(m) if m.is_file() => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        _ => return Err("Путь клиента занят другим файлом"),
    };
    if old {
        fs::hard_link(dest, backup).map_err(|_| "Не удалось сохранить прежнюю версию")?;
    }
    let install = if let Some(source) = candidate {
        fs::rename(source, dest)
    } else {
        fs::remove_file(dest)
    };
    if install.is_err() {
        if old {
            let _ = fs::remove_file(backup);
        }
        return Err("Не удалось заменить исполняемый файл");
    }
    if let Err(err) = commit() {
        let rollback = if old {
            fs::rename(backup, dest)
        } else {
            fs::remove_file(dest)
        };
        rollback.map_err(|_| {
            "Не удалось восстановить исполняемый файл. Проверьте прежнюю копию в каталоге клиента"
        })?;
        restore().map_err(|_| "Прежний файл восстановлен, но клиент не запустился")?;
        return Err(err);
    }
    if old {
        let _ = fs::remove_file(backup);
    }
    #[cfg(unix)]
    if let Some(dir) = dest.parent() {
        let _ = File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}
// A read-only descriptor keeps a RAM candidate alive for the version
// and configuration checks. sing-box can exceed the /dev/shm mount limit.
#[cfg(target_os = "linux")]
fn readonly_ram(file:File)->Checked<(File,PathBuf)> {
    use std::os::fd::AsRawFd;
    let path=|f:&File|PathBuf::from(format!("/proc/self/fd/{}",f.as_raw_fd()));
    let ro=File::open(path(&file)).map_err(|_|IO)?;
    let exe=path(&ro);
    drop(file);
    Ok((ro,exe))
}
#[cfg(not(target_os = "linux"))]
fn readonly_ram(_:File)->Checked<(File,PathBuf)> { Err(ARCH) }

fn install(client: &str, choice: Option<Entry>, rollback: bool) -> Checked<()> {
    check_exclusive()?;
    if !supported_target() {
        return Err(ARCH);
    }
    let writer = if choice.is_some() {
        let guard = crate::storage::writer()?;
        Some(guard)
    } else {
        None
    };
    let stage = Stage::new()?;
    let dest = Path::new(BIN).join(client);
    let mut installed = match fs::symlink_metadata(MANIFEST) {
        Ok(meta) if meta.is_file() => native::read(MANIFEST)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        _ => return Err(IO),
    };
    if !installed.is_object() {
        return Err("Повреждён журнал установленных версий");
    }
    let old = installed[client].clone();
    let current = previous_entry(&installed[client]["entry"], client);
    let present = fs::symlink_metadata(&dest).is_ok_and(|m| m.is_file());
    if present && current.is_none() {
        return Err("В каталоге уже есть клиент, установленный вне панели");
    }
    let mut ram_file=None;
    let prepared = if let Some(e) = choice {
        let mut path = stage.0.join("binary");
        if rollback && (!present || previous_entry(&old["previous"], client).as_ref() != Some(&e)) {
            return Err("Список доступных версий изменился. Откройте раздел повторно");
        }
        let prior_hash = s(&old["previous_digest"]);
        let binary_hash = if rollback && history::candidate(Path::new(BIN), client, prior_hash, &path)? {
            prior_hash.to_owned()
        } else {
            let archive = download(client, &e)?;
            let digest=extract_binary(client,archive,|part,size,phase|{
                if size==0 || size>MAX {return Err(FORMAT);}
                let memory=present && low::needed(Target::Client,size)?;
                let mut candidate=if memory {
                    low::space(Target::Client,&dest,size)?;
                    ram::archive(size)?
                } else {
                    Target::Client.check(size)?;
                    OpenOptions::new().create_new(true).write(true).read(true).open(&path).map_err(|_|IO)?
                };
                let hash=if memory {
                    transfer(part,Output::Archive(&mut candidate),size,"Распаковка клиента на RAM-диск")?
                } else {
                    transfer(part,Output::Binary(&mut candidate),size,phase)?
                };
                progress("Проверка версии и архитектуры",0,0);
                elf(&mut candidate)?;
                #[cfg(unix)] {
                    use std::os::unix::fs::PermissionsExt;
                    candidate.set_permissions(fs::Permissions::from_mode(0o755)).map_err(|_|IO)?;
                }
                candidate.sync_all().map_err(|_|IO)?;
                if memory {
                    let (file,name)=readonly_ram(candidate)?;
                    path=name;
                    ram_file=Some(file);
                }
                Ok(hash)
            })?;
            if rollback && !prior_hash.is_empty() && prior_hash!=digest {
                return Err("Сумма клиента не совпадает с версией для отката");
            }
            digest
        };
        check_version(&path, client, &e.version)?;
        let (prior, keep) = if !present {
            (None, "")
        } else if current.as_ref() == Some(&e) {
            (previous_entry(&old["previous"], client), prior_hash)
        } else {
            (current, s(&old["digest"]))
        };
        installed[client] = json!({"entry":e,"digest":binary_hash,"previous":prior,
            "previous_digest":keep,"installed":now()});
        Some(path)
    } else {
        if !present {
            return Err("Клиент уже удалён");
        }
        installed[client] = Value::Null;
        None
    };
    if ram_file.is_some(){
        installed[client]["previous"]=Value::Null;
        installed[client]["previous_digest"]="".into();
    }
    drop(writer);
    progress("Проверка действующей конфигурации", 0, 0);
    let _guard = native::CHANGE
        .lock()
        .map_err(|_| "Нет доступа к конфигурации")?;
    check_exclusive()?;
    // Verify under the configuration lock after a potentially long download.
    if present {
        history::verify(&dest, s(&old["digest"]), "Проверка установленного клиента")?;
    } else if fs::symlink_metadata(&dest).is_ok() {
        return Err("Во время загрузки изменился установленный клиент");
    }
    if let Some(path) = &prepared {
        vpn::check_client(client, path.to_str().ok_or(IO)?)?;
    } else {
        let modules = native::read("/etc/mihomo/native/active.json")?;
        if [&modules["modules"], &modules["staged"]].iter().any(|db| {
            db["vpn"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|n| n["client"] == client)
        }) {
            return Err("Сначала переведите соединения на другой клиент и примените изменения");
        }
    }
    if let Some(ref file)=ram_file {
        let _writer=crate::storage::writer()?;
        let source=prepared.as_deref().ok_or(BAD)?;
        let mark=s(&installed[client]["digest"]);
        let previous=s(&old["digest"]);
        let size=file.metadata().map_err(|_|IO)?.len();
        let mut saved=low::Backup::new(Target::Client,&dest,previous,size)?;
        progress("Обновление клиента через RAM-диск",0,0);
        let saved=std::cell::RefCell::new(&mut saved);
        return vpn::replace_client(client,
            ||{
                saved.borrow().install(source,mark)?;
                check_version(&dest,client,s(&installed[client]["entry"]["version"]))
            },
            ||history::publish(Path::new(BIN),client,&stage.0.join("old"),
                s(&old["previous_digest"]),"",||native::save(MANIFEST,&installed)),
            ||{
                if saved.borrow_mut().restore(mark).is_err(){
                    saved.borrow_mut().retain();
                    return Err(low::RESTORE);
                }
                job()["recovered"]=true.into();
                Ok(())
            }
        );
    }
    progress("Обновление клиента", 0, 0);
    swap(
        &dest,
        prepared.as_deref(),
        &stage.0.join("old"),
        || {
            vpn::restart(client)?;
            history::publish(
                Path::new(BIN),
                client,
                &stage.0.join("old"),
                s(&old["previous_digest"]),
                s(&installed[client]["previous_digest"]),
                || native::save(MANIFEST, &installed),
            )
        },
        || {
            vpn::restart(client)?;
            job()["recovered"] = true.into();
            Ok(())
        },
    )
}
fn work(action: &str, client: &str, version: &str) -> Checked<()> {
    match action {
        "refresh" => refresh(),
        "install" => {
            let cache = native::read(CACHE).unwrap_or(Value::Null);
            let e = available(client, &cache)
                .into_iter()
                .find(|e| e.version == version)
                .ok_or(BAD)?;
            install(client, Some(e), false)
        }
        "rollback" => {
            let old = native::read(MANIFEST)?;
            let previous =
                previous_entry(&old[client]["previous"], client).ok_or("Нет предыдущего релиза")?;
            if previous.version != version {
                return Err("Версия для отката изменилась. Откройте раздел повторно");
            }
            install(client, Some(previous), true)
        }
        "delete" => install(client, None, false),
        "restart" => {
            let _guard = native::CHANGE
                .lock()
                .map_err(|_| "Нет доступа к конфигурации")?;
            check_exclusive()?;
            vpn::restart(client)
        }
        _ => Err(BAD),
    }
}

// Dispatch owns the ticket until the worker is successfully started.
// Early errors (including failure to spawn) still finish via dispatch.
fn handoff(
    log: &mut Option<system::Ticket>,
    start: impl FnOnce(system::Ticket) -> Checked<()>,
) -> Checked<()> {
    let ticket = log.ok_or("Журнал операций недоступен")?;
    start(ticket)?;
    *log = None;
    Ok(())
}

fn complete(current: &mut Value, result: Checked<()>) -> (&'static str, String) {
    let phase = result.err().unwrap_or(match s(&current["action"]) {
        "refresh" => "Каталог обновлён",
        "delete" => "Клиент удалён",
        "restart" => "Проверка перезапуска завершена",
        "rollback" => "Прежняя версия восстановлена",
        _ => "Клиент установлен и проверен",
    });
    current["running"] = false.into();
    current["finished"] = now().into();
    current["success"] = result.is_ok().into();
    let phase = crate::storage::message(phase);
    current["phase"] = phase.as_ref().into();
    let mut message = match s(&current["component"]) {
        "" => phase.into_owned(),
        name => format!("{name} · {phase}"),
    };
    if current["recovered"] == true {
        message.push_str(" · Автоматический откат выполнен");
    }
    (if result.is_ok() { "done" } else { "error" }, message)
}

pub fn run(action: &str, args: &Value, log: &mut Option<system::Ticket>) -> Checked<Value> {
    if matches!(action, "cleanup_scan" | "cleanup_apply") {
        return cleanup::run(action,args);
    }
    if matches!(action, "status" | "components") {
        return Ok(snapshot());
    }
    if !matches!(
        action,
        "refresh" | "install" | "rollback" | "delete" | "restart"
    ) {
        return Err("Неизвестная операция клиента");
    }
    if !args.is_object()
        || args.as_object().is_some_and(|o| {
            o.keys()
                .any(|k| !matches!(k.as_str(), "component" | "version"))
        })
    {
        return Err("Неизвестный параметр клиента");
    }
    let client = s(&args["component"]);
    let version = s(&args["version"]);
    if action != "refresh" && !CLIENTS.contains(&client) {
        return Err(BAD);
    }
    if matches!(action, "install" | "rollback") && !valid_tag(version) {
        return Err(BAD);
    }
    // Serialize job admission with the supervisor's check-and-publish step.
    // The guard is released before the worker can acquire it for activation.
    let _admission = native::CHANGE
        .try_lock()
        .map_err(|_| "Дождитесь завершения изменения конфигурации")?;
    check_exclusive()?;
    let action = action.to_owned();
    let client = if action == "refresh" {
        String::new()
    } else {
        client.to_owned()
    };
    let version = version.to_owned();
    let mut current = job();
    if current["running"] == true {
        return Err("Уже выполняется операция с релизами");
    }
    if crate::system::packages_busy() {
        return Err("Дождитесь завершения операции APK");
    }
    handoff(log, |(key, at)| {
        system::checkpoint_component(key, &client)?;
        *current = json!({"key":key,"running":true,"action":action,"component":client,"started":now(),
            "phase":if action=="refresh"{"Получение списка GitHub"}else{"Подготовка клиента"}});
        thread::Builder::new()
            .name("release-update".into())
            .spawn(move || {
                let result = work(&action, &client, &version);
                let (state, message) = complete(&mut job(), result);
                system::stage(key, state, Some(at.elapsed()), Some(&message));
            })
            .map_err(|_| {
                let error = "Не удалось запустить операцию обновления";
                complete(&mut current, Err(error));
                error
            })?;
        Ok(())
    })?;
    Ok(json!({"ok":true,"job":current.clone()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_disk_budget_excludes_archive_and_retains_reserve() {
        use crate::storage::{with_free, Target, MIB};
        assert_eq!(binary_estimate(15 * MIB), 45 * MIB);
        assert_eq!(binary_estimate(MAX), MAX);
        with_free(53 * MIB, || {
            assert!(Target::Client.check(binary_estimate(15 * MIB)).is_ok());
            assert!(Target::Client.check(binary_estimate(15 * MIB) + 1).is_err());
            let mut j = json!({"component":"xray","action":"install"});
            let (status, msg) = complete(&mut j, Target::Client.check(60*MIB).map(|_| ()));
            assert_eq!(status, "error");
            assert!(msg.contains("68 МиБ"));
            assert!(s(&j["phase"]).contains("53 МиБ"));
        });
    }
    pub(super) fn test_directory(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uvpnc-component-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }
    #[test]
    fn release_ticket_transfers_only_after_successful_spawn() {
        let ticket = (42, Instant::now());
        let mut dispatch = Some(ticket);
        assert!(handoff(&mut dispatch, |_| Err("spawn")).is_err());
        assert_eq!(dispatch, Some(ticket));
        let mut worker = None;
        handoff(&mut dispatch, |received| {
            worker = Some(received);
            Ok(())
        })
        .unwrap();
        assert_eq!(worker, Some(ticket));
        assert!(dispatch.is_none());
        assert!(handoff(&mut dispatch, |_| panic!("duplicate spawn")).is_err());
    }

    #[test]
    fn release_result_reports_actual_rollback_and_failure() {
        for (action, result, recovered, state, expected) in [
            ("install", Ok(()), false, "done", "Клиент установлен"),
            (
                "install",
                Err("Сбой загрузки"),
                false,
                "error",
                "Сбой загрузки",
            ),
            (
                "install",
                Err("Сбой запуска"),
                true,
                "error",
                "Сбой запуска · Автоматический откат выполнен",
            ),
            (
                "rollback",
                Ok(()),
                false,
                "done",
                "Прежняя версия восстановлена",
            ),
            (
                "rollback",
                Err("Ошибка отката"),
                false,
                "error",
                "Ошибка отката",
            ),
        ] {
            let mut j = json!({"key":42,"action":action,"component":"sing-box","running":true,"recovered":recovered});
            let (status, message) = complete(&mut j, result);
            assert_eq!(j["key"], 42);
            assert_eq!(j["running"], false);
            assert_eq!(j["success"], state == "done");
            assert_eq!(status, state);
            assert!(message.starts_with("sing-box · "));
            assert!(message.contains(expected));
            assert_eq!(message.contains("Автоматический откат"), recovered);
        }
    }

    #[test]
    fn stable_pages_distinguish_listing_and_installation() {
        let release = |client: &str, tag: &str| {
            let asset = files(client, tag).remove(0);
            json!({"tag_name":tag, "draft":false,"prerelease":false,
                "assets":[{"name":asset,"size":123,
                    "browser_download_url":format!("https://github.com/{}/releases/download/{tag}/{asset}",repo(client))}]})
        };
        let mut data = vec![release("mihomo", "v1.19.34"), release("mihomo", "v1.19.33")];
        data[1]["assets"][0]["digest"] = format!("sha256:{}", "a".repeat(64)).into();
        for key in ["draft", "prerelease"] {
            let mut r = release("mihomo", "v1.20.0");
            r[key] = true.into();
            data.push(r)
        }
        let mut wrong = release("mihomo", "v1.19.1");
        wrong["assets"][0]["name"] = "mihomo-linux-amd64-v1.19.1.gz".into();
        data.push(wrong);
        let page = release_page("mihomo", &serde_json::to_vec(&data).unwrap()[..]).unwrap();
        assert_eq!(page["tags"], json!(["v1.19.34", "v1.19.33"]));
        assert_eq!(page["items"], json!([]));
        assert!(run(
            "install",
            &json!({"component":"mihomo","version":"v1.19.33"}),
            &mut None
        )
        .is_err());
        let mut data = vec![release("xray", "v26.1.1"), release("xray", "v26.1.2")];
        data[1]["assets"][0]["digest"] = format!("sha256:{}", "a".repeat(64)).into();
        let page = release_page("xray", &serde_json::to_vec(&data).unwrap()[..]).unwrap();
        assert_eq!(page["tags"], json!(["v26.1.1", "v26.1.2"]));
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["version"], "v26.1.2");
        assert!(release_page("xray", &b"[{"[..]).is_err());
    }
    #[test]
    fn require_exact_origin_version_and_digest() {
        for client in CLIENTS {
            let e = pinned(client).unwrap_or_else(|| Entry {
                version: "v1.2.3".into(),
                asset: files(client, "v1.2.3").remove(0),
                size: 1024,
                sha256: "a".repeat(64),
            });
            assert!(e.valid(client));
            let make = |url: String, digest: String| Release {
                tag_name: e.version.clone(),
                draft: false,
                prerelease: false,
                assets: vec![GitAsset {
                    name: e.asset.clone(),
                    browser_download_url: url,
                    digest: Some(digest),
                    size: e.size,
                }],
            };
            assert_eq!(
                entry(client, make(e.url(client), format!("sha256:{}", e.sha256))),
                Some(e.clone())
            );
            assert!(entry(client, make(e.url(client), "sha256:abc".to_owned())).is_none());
            assert!(entry(
                client,
                make(
                    e.url(client).replace("github.com", "github.com.invalid"),
                    format!("sha256:{}", e.sha256)
                )
            )
            .is_none());
        }
        for t in [
            "v2.3-beta",
            "../version",
            "v4.3/../abc",
            "00",
            "v",
            "v0000.1.1.1",
        ] {
            assert!(!valid_tag(t));
        }
        for url in [
            "https://github.com.invalid/a",
            "https://127.0.0.1/foo",
            "http://github.com/a",
            "https://name@github.com",
        ] {
            assert!(!release_url(&url::Url::parse(url).unwrap()));
        }
        assert!(run(
            "install",
            &json!({"component":"xray","version":"v1.2","url":"other"}),
            &mut None
        )
        .is_err());
    }
    #[test]
    fn rollback_on_start_failure_and_persistence_error() {
        let dir = test_directory("rollback");
        let (dest, stage, backup) = (dir.join("dest"), dir.join("stage"), dir.join("backup"));
        fs::write(&dest, b"old").unwrap();
        fs::write(&stage, b"new").unwrap();
        let err = swap(
            &dest,
            Some(&stage),
            &backup,
            || {
                assert_eq!(fs::read(&dest).unwrap(), b"new");
                Err("startup")
            },
            || {
                assert_eq!(fs::read(&dest).unwrap(), b"old");
                Ok(())
            },
        );
        assert_eq!(err, Err("startup"));
        assert!(!backup.exists());
        let err = swap(&dest, None, &backup, || Err("storage"), || Ok(()));
        assert_eq!(err, Err("storage"));
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        fs::remove_file(dest).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn reject_bad_sizes_and_architecture() {
        assert!(transfer(&b"bad"[..], Output::Verify, 2, "test").is_err());
        assert!(transfer(&b"bad"[..], Output::Verify, 4, "test").is_err());
        assert!(transfer(&b""[..], Output::Verify, MAX + 1, "test").is_err());
        for armv7 in [true, false] {
            let mut bytes = executable(armv7);
            let validate = |data: &[u8]| elf_for(&mut std::io::Cursor::new(data), if armv7 { "arm" } else { "arm64" });
            assert!(validate(&bytes).is_ok());
            assert!(validate(&executable(!armv7)).is_err());
            bytes[18] = 62;
            assert!(validate(&bytes).is_err());
            let mut bytes = executable(armv7);
            let (start, pos, len, loader): (usize, usize, usize, &[u8]) = if armv7 {
                (52, 4, 16, b"/lib/ld-musl-armhf.so.1\0")
            } else {
                (64, 8, 32, b"/lib/ld-musl-aarch64.so.1\0")
            };
            bytes[start] = 3;
            bytes[start + pos] = 120;
            bytes[start + len] = loader.len() as u8;
            bytes[120..120 + loader.len()].copy_from_slice(loader);
            assert!(validate(&bytes).is_ok());
            bytes[125] = b'x';
            assert!(validate(&bytes).is_err());
            assert!(validate(&bytes[..80]).is_err());
        }
    }

    pub(super) fn executable(armv7: bool) -> Vec<u8> {
        let mut bytes = vec![0; 160];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16] = 2;
        if armv7 {
            bytes[4] = 1;
            bytes[18] = 40;
            bytes[28] = 52;
            bytes[42] = 32;
            bytes[44] = 1;
        } else {
            bytes[18] = 183;
            bytes[32] = 64;
            bytes[54] = 56;
            bytes[56] = 1;
        }
        bytes
    }

    #[test]
    fn catalogue_and_offline_entries_match_the_target() {
        let tag = "v1.2.3";
        assert_eq!(files_for("mihomo", tag, "armv7"), ["mihomo-linux-armv7-v1.2.3.gz"]);
        assert_eq!(files_for("xray", tag, "armv7"), ["Xray-linux-arm32-v7a.zip"]);
        assert_eq!(files_for("sing-box", tag, "armv7"),
            ["sing-box-1.2.3-linux-armv7-musl.tar.gz", "sing-box-1.2.3-linux-armv7.tar.gz"]);
        for client in CLIENTS {
            let selected = pinned(client).unwrap();
            assert!(selected.valid(client));
            let mut digests = std::collections::HashSet::new();
            for arch in ["arm64", "armv7", "amd64", "386"] {
                let e = pinned_for(client, arch).unwrap();
                assert_eq!(e.version, selected.version);
                assert_eq!(e.asset, files_for(client, &e.version, arch)[0]);
                assert!(digests.insert(e.sha256.clone()));
                assert_eq!(e.valid(client), e == selected);
            }
            assert!(pinned_for(client, "unknown").is_none());
            let foreign = json!({"version":tag,"asset":files_for(client,tag,if ARMV7 { "arm64" } else { "armv7" })[0],
                "size":12345,"sha256":"a".repeat(64)});
            let cache = json!({client: {"items":[foreign.clone()]}});
            assert!(previous_entry(&foreign, client).is_none());
            assert!(available(client, &cache).iter().all(|e| e.version != tag));
        }
    }
    #[cfg(not(target_arch = "arm"))]
    #[test]
    fn pc_architectures_have_distinct_elf_and_assets() {
        for (cpu, machine, is32, xray) in [("386", 3, true, "32"), ("amd64", 62, false, "64")] {
            let mut elf = executable(is32);
            elf[18] = machine;
            for other in ["arm", "arm64", "386", "amd64"] {
                assert_eq!(elf_for(&mut std::io::Cursor::new(&elf), other).is_ok(), cpu == other);
            }
            assert_eq!(files_for("xray", "v1", cpu), [format!("Xray-linux-{xray}.zip")]);
            assert!(files_for("sing-box", "v1.2.3", cpu)[0].contains(cpu));
            assert!(files_for("mihomo", "v1.2.3", cpu)[0].contains(cpu));
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn ram_download_keeps_disk_budget_separate_and_verifies_before_unpack() {
        let bytes = b"test archive";
        let mut entry = Entry {
            version: "v1.0".into(),
            asset: "sample".into(),
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        };
        let receive = |e: &Entry| receive_archive(ram::archive(e.size)?, &bytes[..], e);
        crate::storage::with_free(0, || {
            let mut file = receive(&entry).unwrap();
            assert_eq!(file.stream_position().unwrap(),0);
            let mut buf = Vec::new();
            file.read_to_end(&mut buf).unwrap();
            assert_eq!(buf,bytes);
            entry.sha256 = "0".repeat(64);
            assert_eq!(receive(&entry).unwrap_err(),HASH);
            entry.size += 1;
            assert_eq!(receive(&entry).unwrap_err(),"Файл загружен не полностью");
            entry.size -= 2;
            assert_eq!(receive(&entry).unwrap_err(),"Файл больше ожидаемого размера");
        });
    }

    #[test]
    fn official_archives_when_available() {
        let Some(dir) = std::env::var_os("UVPNC_TEST_RELEASES") else {
            return;
        };
        for client in CLIENTS {
            let e = pinned(client).unwrap();
            let mut file = File::open(Path::new(&dir).join(&e.asset)).unwrap();
            assert_eq!(transfer(&mut file, Output::Verify, e.size, "test").unwrap(), e.sha256);
            file.rewind().unwrap();
            #[cfg(target_os = "linux")]
            let file = crate::storage::with_free(0, || {
                receive_archive(ram::archive(e.size).unwrap(), file, &e).unwrap()
            });
            let temp = test_directory(client);
            let binary = temp.join("test.bin");
            let mut out = OpenOptions::new()
                .create_new(true)
                .write(true)
                .read(true)
                .open(&binary)
                .unwrap();
            let sha = unpack(client, file, &mut out).unwrap();
            assert_eq!(sha.len(), 64);
            elf(&mut out).unwrap();
            eprintln!(
                "{client}: {PLATFORM} · {} bytes",
                out.metadata().unwrap().len()
            );
            drop(out);
            fs::remove_file(binary).unwrap();
            fs::remove_dir(temp).unwrap();
        }
    }
}
