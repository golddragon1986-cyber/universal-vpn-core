//! Transferable, authenticated archives. The browser wraps the archive key
//! with a password-derived key locally. Only ephemeral X25519 public keys,
//! ciphertext and (on restore) a single-use wrapped archive key travel over
//! HTTP. As with the rest of the panel, deliver the page over a trusted link.
use super::{make_key, now, random, s, Checked};
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use ring::{
    aead::{Aad, Nonce},
    agreement::{self, EphemeralPrivateKey, X25519},
    hkdf,
    rand::SystemRandom,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(super) const FORMAT: &str = "uvpnc.rust/2";
const EXPORT: &[u8] = b"uvpnc.rust/2/export";
const RESTORE: &[u8] = b"uvpnc.rust/2/restore";
const INVALID: &str = "Копия повреждена или имеет неизвестный формат";
const EXPIRED: &str = "Срок загрузки истёк. Загрузите копию повторно";
const FAIL: &str = "Не удалось защитить переносимую копию";
const LARGE: &str =
    "Копия превышает 8 МиБ. Сохраните без MRS и предварительно загрузите нужные наборы";
const MRS: &str = "Файл MRS недоступен или повреждён. Сначала загрузите нужные наборы";
const CACHE: &str = "/etc/mihomo/native/geo/";
const MAX: usize = 8 * 1024 * 1024;
static CHALLENGES: Mutex<Vec<(Instant, [u8; 32], EphemeralPrivateKey)>> = Mutex::new(Vec::new());
static STORE: Mutex<()> = Mutex::new(());

fn decode<const N: usize>(v: &Value) -> Checked<[u8; N]> {
    let b = s(v);
    if b.len() != N.div_ceil(3) * 4 {
        return Err(INVALID);
    }
    STANDARD
        .decode(b)
        .map_err(|_| INVALID)?
        .try_into()
        .map_err(|_| INVALID)
}
fn ephemeral() -> Checked<(EphemeralPrivateKey, [u8; 32])> {
    let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).map_err(|_| FAIL)?;
    let public = private.compute_public_key().map_err(|_| FAIL)?;
    let raw = public.as_ref().try_into().map_err(|_| FAIL)?;
    Ok((private, raw))
}
fn exchange(
    private: EphemeralPrivateKey,
    peer: &[u8; 32],
    server: &[u8; 32],
    purpose: &[u8],
) -> Checked<ring::aead::LessSafeKey> {
    let peer = agreement::UnparsedPublicKey::new(&X25519, peer);
    agreement::agree_ephemeral(private, &peer, |shared| {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, server).extract(shared);
        let mut bytes = [0; 32];
        prk.expand(&[purpose], hkdf::HKDF_SHA256)
            .and_then(|k| k.fill(&mut bytes))
            .map_err(|_| FAIL)?;
        let key = make_key(&bytes);
        bytes.fill(0);
        key
    })
    .map_err(|_| INVALID)?
}
pub(super) fn challenge() -> Checked<Value> {
    let (private, public) = ephemeral()?;
    let mut keys = CHALLENGES.lock().map_err(|_| FAIL)?;
    keys.retain(|(at, _, _)| at.elapsed() < Duration::from_secs(300));
    if keys.len() >= 16 {
        keys.remove(0);
    }
    keys.push((Instant::now(), public, private));
    Ok(json!({"challenge":STANDARD.encode(public)}))
}
fn archive_key(args: &Value, aad: &[u8]) -> Checked<ring::aead::LessSafeKey> {
    let server = decode(&args["challenge"])?;
    let peer = decode(&args["public_key"])?;
    let mut wrapped = decode::<48>(&args["box"])?;
    let nonce = Nonce::assume_unique_for_key(decode(&args["iv"])?);
    let mut keys = CHALLENGES.lock().map_err(|_| FAIL)?;
    let i = keys
        .iter()
        .position(|(_, k, _)| *k == server)
        .ok_or(EXPIRED)?;
    let (at, _, private) = keys.swap_remove(i);
    drop(keys);
    if at.elapsed() >= Duration::from_secs(300) {
        return Err(EXPIRED);
    }
    let key = exchange(private, &peer, &server, RESTORE)?;
    let raw = key
        .open_in_place(nonce, Aad::from(aad), &mut wrapped)
        .map_err(|_| INVALID)?;
    let result = make_key(raw);
    raw.fill(0);
    result
}
fn aad(created: u64) -> String {
    format!("{FORMAT}/{created}")
}
fn seal(mut data: Vec<u8>, peer: [u8; 32]) -> Checked<Value> {
    if data.len() > MAX {
        return Err(LARGE);
    }
    let (private, public) = ephemeral()?;
    let created = now();
    let nonce = random::<12>()?;
    let key = exchange(private, &peer, &public, EXPORT)?;
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad(created).as_bytes()),
        &mut data,
    )
    .map_err(|_| FAIL)?;
    Ok(
        json!({"format":FORMAT,"created":created,"nonce":STANDARD.encode(nonce),"data":STANDARD.encode(data),"public_key":STANDARD.encode(public)}),
    )
}
fn open(args: &Value) -> Checked<Vec<u8>> {
    if args["format"] != FORMAT {
        return Err(INVALID);
    }
    let aad = aad(args["created"].as_u64().ok_or(INVALID)?);
    let key = archive_key(args, aad.as_bytes())?;
    let nonce = Nonce::assume_unique_for_key(decode(&args["nonce"])?);
    let mut data = STANDARD.decode(s(&args["data"])).map_err(|_| INVALID)?;
    if data.len() > MAX + 16 {
        return Err(LARGE);
    }
    let len = key
        .open_in_place(nonce, Aad::from(aad.as_bytes()), &mut data)
        .map_err(|_| INVALID)?
        .len();
    data.truncate(len);
    Ok(data)
}

// Only these references may supply files. Never trust an arbitrary filename
// inside a backup. Neither the old volume key nor native/*.json is archived.
fn mrs_name(path: &str) -> Checked<&str> {
    let file = path.strip_prefix(CACHE).ok_or(MRS)?;
    let (kind, hash) = file
        .strip_suffix(".mrs")
        .and_then(|p| p.split_once('-'))
        .ok_or(MRS)?;
    if !matches!(kind, "domain" | "ipcidr")
        || hash.len() != 64
        || !hash
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    {
        return Err(MRS);
    }
    Ok(file)
}
fn visit_paths(db: &mut Value, mut visit: impl FnMut(&mut Value) -> Checked<()>) -> Checked<()> {
    if let Some(geo) = db.get_mut("geo").and_then(Value::as_object_mut) {
        for row in geo.values_mut() {
            if row["registered"] == true {
                if !crate::geo::registration(row) {
                    return Err(INVALID);
                }
                continue;
            }
            visit(row.get_mut("path").ok_or(MRS)?)?;
        }
    }
    if let Some(domain) = db.get_mut("network").and_then(|v| v.get_mut("domains")) {
        for field in ["source", "local", "excluded"] {
            if let Some(path) = domain.get_mut(field).filter(|v| !s(v).is_empty()) {
                visit(path)?
            }
        }
    }
    if let Some(nodes) = db
        .get_mut("vpn")
        .and_then(|v| v.get_mut("nodes"))
        .and_then(Value::as_array_mut)
    {
        for node in nodes {
            if let Some(providers) = node
                .get_mut("dynamic")
                .and_then(|v| v.get_mut("providers"))
                .and_then(Value::as_object_mut)
            {
                for provider in providers.values_mut() {
                    if let Some(path) = provider.get_mut("path") {
                        visit(path)?
                    }
                }
            }
        }
    }
    Ok(())
}
fn paths(db: &mut Value) -> Checked<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    visit_paths(db, |v| {
        files.insert(mrs_name(s(v))?.to_owned());
        if files.len() > 1024 {
            return Err(LARGE);
        }
        Ok(())
    })?;
    Ok(files)
}
fn valid_mrs(bytes: &[u8]) -> bool {
    bytes.len() > 4 && bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd])
}
fn read_mrs(path: &Path, max: usize) -> Checked<Vec<u8>> {
    let file = fs::symlink_metadata(path).map_err(|_| MRS)?;
    if !file.is_file() {
        return Err(MRS);
    }
    if file.len() > max as u64 {
        return Err(LARGE);
    }
    let mut data = vec![];
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options
        .read(true)
        .open(path)
        .map_err(|_| MRS)?
        .take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| MRS)?;
    if !valid_mrs(&data) || data.len() > max {
        return Err(MRS);
    }
    Ok(data)
}
fn install(dir: &Path, file: &str, data: &[u8]) -> Checked<String> {
    if !valid_mrs(data) {
        return Err(MRS);
    }
    // Converted MRS may be indexed by their source text hash on the old
    // volume. Reuse an identical instance or key new files by their bytes.
    let old = dir.join(file);
    if read_mrs(&old, data.len()).is_ok_and(|bytes| bytes == data) {
        return Ok(format!("{CACHE}{file}"));
    }
    let kind = file.split_once('-').ok_or(MRS)?.0;
    let new = format!("{kind}-{:x}.mrs", Sha256::digest(data));
    let dest = dir.join(&new);
    if dest.exists() {
        if read_mrs(&dest, data.len())? != data {
            return Err(MRS);
        }
    } else {
        fs::create_dir_all(dir).map_err(|_| MRS)?;
        let tmp = dir.join(format!(".restore-{:x}", u64::from_ne_bytes(random()?)));
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut out = options
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| MRS)?;
        let result = out
            .write_all(data)
            .and_then(|_| out.sync_all())
            .and_then(|_| fs::hard_link(&tmp, &dest));
        drop(out);
        let _ = fs::remove_file(tmp);
        result.map_err(|_| MRS)?;
    }
    Ok(format!("{CACHE}{new}"))
}

// Layout after AEAD authentication: gzip JSON, then one raw MRS for each
// referenced file in lexical order. Every record has a u32 big-endian size.
// Both compressed and uncompressed lengths are bounded independently.
fn push(data: &mut Vec<u8>, bytes: &[u8]) -> Checked<()> {
    if bytes.len() + 4 > MAX.saturating_sub(data.len()) {
        return Err(LARGE);
    }
    data.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    data.extend_from_slice(bytes);
    Ok(())
}
fn pop<'a>(input: &mut &'a [u8]) -> Checked<&'a [u8]> {
    let (size, rest) = input.split_at_checked(4).ok_or(INVALID)?;
    let len = u32::from_be_bytes(size.try_into().map_err(|_| INVALID)?) as usize;
    let (payload, rest) = rest.split_at_checked(len).ok_or(INVALID)?;
    *input = rest;
    Ok(payload)
}
fn pack(mut saved: Value, dir: &Path, mrs: bool) -> Checked<Vec<u8>> {
    let names = paths(&mut saved["modules"])?;
    saved["mrs"] = mrs.into();
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    let mut raw = serde_json::to_vec(&saved).map_err(|_| FAIL)?;
    if raw.len() > MAX {
        return Err(LARGE);
    }
    gz.write_all(&raw).map_err(|_| FAIL)?;
    raw.fill(0);
    drop(raw);
    let mut data = Vec::new();
    push(&mut data, &gz.finish().map_err(|_| FAIL)?)?;
    if mrs {
        for name in names {
            let bytes = read_mrs(&dir.join(name), MAX - data.len())?;
            push(&mut data, &bytes)?;
        }
    }
    Ok(data)
}
fn identifier(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|c| c.is_ascii_hexdigit())
}
fn validate(saved: &Value) -> Checked<()> {
    if !identifier(s(&saved["id"])) || saved["mrs"].as_bool().is_none() {
        return Err(INVALID);
    }
    super::validate_routeros(saved)?;
    let db = saved["modules"].as_object().ok_or(INVALID)?;
    if db.keys().any(|k| {
        !matches!(
            k.as_str(),
            "vpn" | "network" | "library" | "automation" | "main_channel" | "geo"
        )
    }) {
        return Err(INVALID);
    }
    for (name, row) in db {
        if (name == "main_channel" && !row.is_string())
            || (name != "main_channel" && !row.is_object())
        {
            return Err(INVALID);
        }
    }
    if !db
        .get("vpn")
        .is_some_and(|v| v["nodes"].is_array() && v["subscriptions"].is_object())
    {
        return Err(INVALID);
    }
    if let Some(geo) = db.get("geo") {
        let rows = geo.as_object().ok_or(INVALID)?;
        if rows.len() > 140 {
            return Err(INVALID);
        }
        for (key, row) in rows {
            if key.is_empty()
                || key.len() > 64
                || !key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                || matches!(key.as_str(), "__proto__" | "prototype" | "constructor")
            {
                return Err(INVALID);
            }
            // Registered sources have a validated URL and no materialized
            // provider file until their first download.
            if row["registered"] == true {
                if !crate::geo::registration(row) {
                    return Err(INVALID);
                }
                continue;
            }
            if !matches!(s(&row["kind"]), "domain" | "ipcidr")
                || !matches!(
                    s(&row["target"]),
                    "" | "DIRECT" | "TRANSIT" | "SELECTOR" | "REJECT"
                )
                || !mrs_name(s(&row["path"]))?.starts_with(&format!("{}-", s(&row["kind"])))
            {
                return Err(INVALID);
            }
        }
    }
    if let Some(entries) = db.get("library").and_then(|v| v.get("entries")) {
        let rows = entries.as_object().ok_or(INVALID)?;
        if rows.len() > 128 {
            return Err(INVALID);
        }
        for (id, row) in rows {
            let name = s(&row["name"]);
            if !identifier(id)
                || !identifier(s(&row["source"]))
                || name.trim().is_empty()
                || name.len() > 240
                || name.chars().any(char::is_control)
                || !matches!(
                    s(&row["kind"]),
                    "" | "all" | "custom" | "outside-ru" | "whitelist" | "blocked"
                )
                || row.get("settings").is_some_and(|v| !v.is_object())
            {
                return Err(INVALID);
            }
        }
    }
    for key in ["edits", "overrides"] {
        if !saved[key].is_null()
            && !saved[key]
                .as_object()
                .is_some_and(|o| o.iter().all(|(id, v)| identifier(id) && v.is_object()))
        {
            return Err(INVALID);
        }
    }
    Ok(())
}
fn unpack(
    mut input: &[u8],
    dir: &Path,
    validate_vpn: impl FnOnce(&mut Value) -> Checked<()>,
) -> Checked<Value> {
    let mut gz = GzDecoder::new(pop(&mut input)?);
    let mut raw = Vec::new();
    gz.by_ref()
        .take(MAX as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|_| INVALID)?;
    if raw.len() > MAX || !gz.into_inner().is_empty() {
        return Err(INVALID);
    }
    let mut saved: Value = serde_json::from_slice(&raw).map_err(|_| INVALID)?;
    raw.fill(0);
    drop(raw);
    validate(&saved)?;
    let names = paths(&mut saved["modules"])?;
    let mut records = BTreeMap::new();
    if saved["mrs"] == true {
        for name in &names {
            let data = pop(&mut input)?;
            if !valid_mrs(data) {
                return Err(MRS);
            }
            records.insert(name.as_str(), data);
        }
    }
    if !input.is_empty() {
        return Err(INVALID);
    }
    if let Some(tasks) = saved["modules"].get("automation") {
        crate::automation::validate_backup(tasks)?;
    }
    validate_vpn(&mut saved["modules"]["vpn"])?;
    if paths(&mut saved["modules"])? != names {
        return Err(INVALID);
    }
    if !names.is_empty() {
        let _lock = STORE.lock().map_err(|_| MRS)?;
        if fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) {
            return Err(MRS);
        }
        let mut map = BTreeMap::new();
        for name in &names {
            if let Some(data) = records.get(name.as_str()) {
                map.insert(name.clone(), install(dir, name, data)?);
            } else if !fs::symlink_metadata(dir.join(name))
                .is_ok_and(|m| m.is_file() && m.len() > 4)
            {
                return Err(MRS);
            }
        }
        visit_paths(&mut saved["modules"], |path| {
            if let Some(updated) = map.get(mrs_name(s(path))?) {
                *path = updated.clone().into()
            }
            Ok(())
        })?;
    }
    let mut restored = json!({"id":saved["id"],"edits":saved["edits"].take(),"overrides":saved["overrides"].take(),"modules":saved["modules"].take()});
    if let Some(section) = saved.get_mut("routeros") {
        restored["routeros"] = section.take();
    }
    Ok(restored)
}

fn archive(base: &Value, mrs: bool) -> Checked<(Vec<u8>, usize, bool)> {
    let mut modules = base["modules"].as_object().cloned().unwrap_or_default();
    let vpn = crate::vpn::backup(modules.get("vpn").unwrap_or(&Value::Null), &base["view"])?;
    let legacy = vpn["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|n| {
            !n["dynamic"].is_object()
                && (n["provider_profile"].is_object()
                    || s(&n["proxy"]["name"]).starts_with("profile-"))
        })
        .count();
    modules.insert("vpn".into(), vpn);
    let mut saved = super::backup_payload(base, Value::Object(modules))?;
    saved["mrs"] = mrs.into();
    validate(&saved)?;
    let incomplete = saved["routeros"]["incomplete"] == true;
    Ok((pack(saved, Path::new(CACHE), mrs)?, legacy, incomplete))
}

pub(super) fn export(args: &Value, base: &Value) -> Checked<Value> {
    let peer = decode(&args["public_key"])?;
    let mrs = args["mrs"].as_bool().ok_or(INVALID)?;
    let (data, legacy, incomplete) = archive(base, mrs)?;
    let mut result = seal(data, peer)?;
    result["legacy_profiles"] = legacy.into();
    if incomplete {
        result["routeros_incomplete"] = true.into();
    }
    Ok(result)
}
pub(super) fn restore(args: &Value) -> Checked<Value> {
    restore_payload(open(args)?)
}

fn restore_payload(mut data: Vec<u8>) -> Checked<Value> {
    let result = unpack(&data, Path::new(CACHE), crate::vpn::validate_backup);
    data.fill(0);
    result
}

// For the isolated CHR test only. Use both production payload paths and
// the target cache, without a browser or an intermediate plaintext file.
#[cfg(test)]
pub(crate) fn portable_roundtrip(base: &Value) -> Checked<Value> {
    let (data, _, _) = archive(base, true)?;
    restore_payload(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geo_registration_never_accepts_unchecked_paths() {
        let mut db = json!({"geo":{"source":{"registered":true,"url":"https://example.org/a.dat","kind":"domain","category":""}}});
        assert!(paths(&mut db).unwrap().is_empty());
        db["geo"]["source"]["path"] = "/etc/passwd".into();
        assert!(paths(&mut db).is_err());
    }
    #[test]
    fn registered_sources_and_routing_survive_a_clean_restore_without_a_cache() {
        let empty = std::env::temp_dir()
            .join(format!("uvpnc-uncreated-{:x}", u64::from_ne_bytes(random().unwrap())));
        let mut saved = sample();
        saved["modules"]["vpn"] = json!({"original":["vpn-test"],"nodes":[{
            "proxy":{"name":"vpn-test","type":"http","server":"example.test","port":443},
            "source_label":"Test"}],"subscriptions":{}});
        saved["modules"]["main_channel"] = "CHANNEL-vpn-test".into();
        saved["modules"]["geo"] = json!({"source":{"registered":true,
            "url":"https://example.org/source.dat","kind":"domain","category":""}});
        saved["modules"]["network"]["clients"] =
            json!([{"id":"test","address":"192.168.53.7","route":"SELECTOR","enabled":true}]);
        let legacy = pack(saved.clone(), &empty, true).unwrap();
        let old = unpack(&legacy, &empty, crate::vpn::validate_backup).unwrap();
        assert!(old.get("routeros").is_none());
        saved["routeros"] = json!({"version":1,"managed":true,
            "guard":{"mode":"individual","locks":["192.168.53.7"],"dns":"router"}});
        validate(&saved).unwrap();
        let data = pack(saved.clone(), &empty, true).unwrap();
        let restored = unpack(&data, &empty, crate::vpn::validate_backup).unwrap();
        assert_eq!(restored["routeros"], saved["routeros"]);
        for field in ["main_channel", "network", "geo", "automation"] {
            assert_eq!(restored["modules"][field], saved["modules"][field]);
        }
        assert_eq!(restored["modules"]["vpn"]["nodes"].as_array().unwrap().len(), 1);
        assert!(!empty.exists());
        saved["modules"]["geo"]["source"]["path"] = "/etc/passwd".into();
        assert!(validate(&saved).is_err());
        saved["modules"]["geo"] = json!({});
        for field in ["dhcp", "captured"] {
            saved["modules"]["network"][field] = json!([{"id":"old","action":"disable"}]);
            assert!(validate(&saved).is_err());
            saved["modules"]["network"][field] = json!([]);
            validate(&saved).unwrap();
        }
    }
    fn sample() -> Value {
        json!({"modules":{"vpn":{"nodes":[],"subscriptions":{"id":{"url":"https://example.invalid/credential"}}},"network":{},"automation":{}},
          "id":"aabbcc1122334455","overrides":{},"edits":{},"mrs":true})
    }
    fn challenge_for(data: &Value, key: &[u8; 32]) -> Value {
        let mut envelope = data.clone();
        let server = decode(&challenge().unwrap()["challenge"]).unwrap();
        let (secret, public) = ephemeral().unwrap();
        let wrapping = exchange(secret, &server, &server, RESTORE).unwrap();
        let mut boxed = key.to_vec();
        let nonce = random().unwrap();
        let created = data["created"].as_u64().unwrap();
        wrapping
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(created).as_bytes()),
                &mut boxed,
            )
            .unwrap();
        envelope["iv"] = STANDARD.encode(nonce).into();
        envelope["box"] = STANDARD.encode(boxed).into();
        envelope["public_key"] = STANDARD.encode(public).into();
        envelope["challenge"] = STANDARD.encode(server).into();
        envelope
    }
    #[test]
    fn archive_key_is_never_transmitted_and_cannot_be_replayed() {
        let (secret, client) = ephemeral().unwrap();
        let mut saved = sample();
        saved["routeros"] = json!({"version":1,"managed":true,
            "guard":{"mode":"individual","locks":["192.168.53.7"],"dns":"router"}});
        let body = pack(saved.clone(), Path::new("."), true).unwrap();
        let file = seal(body.clone(), client).unwrap();
        assert!(!file.to_string().contains("credential"));
        assert!(file.get("routeros").is_none());
        assert!(!file.to_string().contains("192.168.53.7"));
        let server = decode::<32>(&file["public_key"]).unwrap();
        let peer = agreement::UnparsedPublicKey::new(&X25519, server);
        let key = agreement::agree_ephemeral(secret, &peer, |shared| {
            let mut k = [0; 32];
            hkdf::Salt::new(hkdf::HKDF_SHA256, &server)
                .extract(shared)
                .expand(&[b"uvpnc.rust/2/export"], hkdf::HKDF_SHA256)
                .unwrap()
                .fill(&mut k)
                .unwrap();
            k
        })
        .unwrap();
        let mut request = challenge_for(&file, &key);
        request["routeros"] = json!({"script":"ignore"});
        request["routeros_incomplete"] = true.into();
        assert!(!request.to_string().contains(&STANDARD.encode(key)));
        let plaintext = open(&request).unwrap();
        assert_eq!(plaintext, body);
        let restored = unpack(&plaintext, Path::new("."), |_| Ok(())).unwrap();
        assert_eq!(restored["routeros"], saved["routeros"]);
        assert_eq!(open(&request), Err(EXPIRED));
        assert!(open(&challenge_for(&file, &[0; 32])).is_err());
        for field in [
            "nonce",
            "public_key",
            "iv",
            "data",
            "box",
            "challenge",
            "created",
            "format",
        ] {
            let mut changed = challenge_for(&file, &key);
            if field == "created" {
                changed[field] = 1.into()
            } else {
                let mut old = s(&changed[field]).to_string();
                let c = if old.starts_with('A') { "B" } else { "A" };
                old.replace_range(0..1, c);
                changed[field] = old.into()
            }
            assert!(open(&changed).is_err(), "accepted {field}");
        }
        assert!(seal(vec![], [0; 32]).is_err());
    }
    #[test]
    fn includes_only_referenced_sets_and_restores_to_an_empty_volume() {
        let src =
            std::env::temp_dir().join(format!("uvpnc-{:x}", u64::from_ne_bytes(random().unwrap())));
        let dst = src.join("clean");
        fs::create_dir(&src).unwrap();
        let filename = format!("domain-{}.mrs", "a".repeat(64));
        let path = format!("{CACHE}{filename}");
        let bytes = b"\x28\xb5\x2f\xfdexample";
        fs::write(src.join(&filename), bytes).unwrap();
        let mut original = sample();
        original["modules"]["vpn"]["nodes"] =
            json!([{"dynamic":{"providers":{"test":{"path":path}}}}]);
        original["modules"]["geo"] = json!({"test":{"path":path,"kind":"domain"}});
        original["modules"]["network"]["domains"] = json!({"source":path,"local":"","excluded":""});
        let data = pack(original.clone(), &src, true).unwrap();
        let mut bad = original.clone();
        bad["routeros"] = json!({"version":1,"managed":true,"guard":null,"script":"invalid"});
        let invalid = pack(bad, &src, true).unwrap();
        assert!(unpack(&invalid, &dst, |_| panic!("unexpected VPN import")).is_err());
        assert!(!dst.exists());
        assert_eq!(data.windows(bytes.len()).filter(|v| *v == bytes).count(), 1);
        assert!(unpack(&data[..data.len() - 1], &dst, |_| Ok(())).is_err());
        assert!(unpack(&data, &dst, |_| Err("invalid VPN")).is_err());
        assert!(!dst.exists());
        let refs = pack(original.clone(), &src, false).unwrap();
        assert!(unpack(&refs, &dst, |_| Ok(())).is_err());
        assert!(unpack(&refs, &src, |_| Ok(())).is_ok());
        let restored = unpack(&data, &dst, |_| Ok(())).unwrap();
        let db = &restored["modules"];
        assert_eq!(
            db["geo"]["test"]["path"],
            db["vpn"]["nodes"][0]["dynamic"]["providers"]["test"]["path"]
        );
        assert_eq!(
            db["geo"]["test"]["path"],
            db["network"]["domains"]["source"]
        );
        let file = dst.join(mrs_name(s(&db["geo"]["test"]["path"])).unwrap());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 1);
        assert!(unpack(&data, &dst, |_| Ok(())).is_ok());
        fs::write(&file, b"existing").unwrap();
        assert!(unpack(&data, &dst, |_| Ok(())).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"existing");
        fs::remove_file(file).unwrap();
        fs::remove_dir(dst).unwrap();
        fs::remove_file(src.join(filename)).unwrap();
        fs::remove_dir(src).unwrap();
    }
    #[test]
    fn reject_unknown_paths_schemas_and_trailing_records() {
        for file in [
            "",
            "/etc/passwd",
            "/etc/mihomo/native/geo/../.backup-key",
            "/etc/mihomo/native/geo/domain-x.mrs",
        ] {
            assert!(mrs_name(file).is_err())
        }
        let mut invalid = sample();
        invalid["modules"]["library"] = "malformed".into();
        assert_eq!(validate(&invalid), Err(INVALID));
        let mut invalid = sample();
        invalid["modules"]["geo"] = json!({"x":{"path":format!("{CACHE}domain-{}.mrs","a".repeat(64)),"kind":"domain","target":"DIRECT,other"}});
        assert_eq!(validate(&invalid), Err(INVALID));
        invalid["modules"]["geo"] = json!({});
        invalid["modules"]["library"] = json!({"entries":{"test":{"source":"../bad"}}});
        assert_eq!(validate(&invalid), Err(INVALID));
        let mut data = pack(sample(), Path::new("."), false).unwrap();
        data.push(0);
        assert_eq!(unpack(&data, Path::new("."), |_| Ok(())), Err(INVALID));
        assert!(unpack(b"bad", Path::new("."), |_| Ok(())).is_err());
    }
}
