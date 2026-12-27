//! Keep one offline rollback binary per managed component. Hard links use
//! the installer's filesystem, independent of the settings volume. The old
//! manifest and its rollback copy remain valid until the new manifest commits.
use super::*;

pub(super) fn regular(path: &Path) -> Checked<File> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(IO);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|_| IO)?;
    let meta = file.metadata().map_err(|_| IO)?;
    if !meta.is_file() || !(1..=MAX).contains(&meta.len()) {
        return Err(FORMAT);
    }
    Ok(file)
}

pub(super) fn verify(path: &Path, digest: &str, phase: &'static str) -> Checked<()> {
    let file = regular(path)?;
    let size = file.metadata().map_err(|_| IO)?.len();
    if transfer(file, Output::Verify, size, phase)? != digest {
        return Err("SHA-256 клиента не совпадает с сохранённой суммой");
    }
    Ok(())
}

pub(super) fn path(dir: &Path, client: &str, digest: &str) -> Option<PathBuf> {
    (CLIENTS.contains(&client)
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
    .then(|| dir.join(format!(".uvpnc-{client}-{digest}.previous")))
}

// Only use files explicitly linked to a validated manifest entry. Old
// installations without a saved binary can still fetch the verified archive.
pub(super) fn candidate(dir: &Path, client: &str, digest: &str, staged: &Path) -> Checked<bool> {
    if digest.is_empty() {
        return Ok(false);
    }
    let backup = path(dir, client, digest).ok_or(BAD)?;
    match fs::symlink_metadata(&backup) {
        Ok(info) if info.is_file() => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        _ => return Err(IO),
    }
    fs::hard_link(&backup, staged).map_err(|_| IO)?;
    verify(staged, digest, "Проверка локальной копии для отката")?;
    check_elf(staged)?;
    Ok(true)
}

// Called inside swap's commit closure. A storage error rolls both the
// executable and the running process back before the caller returns.
pub(super) fn publish(
    dir: &Path,
    client: &str,
    prior: &Path,
    old_digest: &str,
    keep_digest: &str,
    save: impl FnOnce() -> Checked<()>,
) -> Checked<()> {
    if old_digest == keep_digest {
        return save();
    }
    let mut created = None;
    if !keep_digest.is_empty() {
        let keep = path(dir, client, keep_digest).ok_or(BAD)?;
        match fs::hard_link(prior, &keep) {
            Ok(()) => created = Some(keep),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                verify(&keep, keep_digest, "Проверка резервной копии")?;
            }
            Err(_) => return Err("Не удалось сохранить файл для локального отката"),
        }
    }
    #[cfg(unix)]
    if File::open(dir).and_then(|f| f.sync_all()).is_err() {
        if let Some(p) = created {
            let _ = fs::remove_file(p);
        }
        return Err(IO);
    }
    if let Err(err) = save() {
        if let Some(p) = created {
            let _ = fs::remove_file(p);
        }
        return Err(err);
    }
    if let Some(p) = path(dir, client, old_digest) {
        let _ = fs::remove_file(p);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binary(marker: u8) -> Vec<u8> {
        let mut bytes = super::super::tests::executable(ARMV7 || I386);
        if PC { bytes[18] = if I386 { 3 } else { 62 }; }
        bytes[149] = marker;
        bytes
    }
    fn digest(marker: u8) -> String {
        format!("{:x}", Sha256::digest(binary(marker)))
    }

    #[test]
    fn offline_rollback_and_failure_keep_exact_last_good_release() {
        for client in CLIENTS {
            let dir = super::super::tests::test_directory(client);
            let dest = dir.join(client);
            let staged = dir.join("binary");
            let prior = dir.join("old");
            let a = digest(1);
            let b = digest(2);
            let keep_a = path(&dir, client, &a).unwrap();
            let keep_b = path(&dir, client, &b).unwrap();
            fs::write(&dest, binary(1)).unwrap();
            fs::write(&staged, binary(2)).unwrap();
            let update = |old: &str, keep: &str, result: Checked<()>| {
                swap(
                    &dest,
                    Some(&staged),
                    &prior,
                    || publish(&dir, client, &prior, old, keep, || result),
                    || Ok(()),
                )
            };
            assert!(!candidate(&dir, client, "", &dir.join("unused")).unwrap());
            update("", &a, Ok(())).unwrap();
            assert_eq!(fs::read(&dest).unwrap(), binary(2));
            assert_eq!(fs::read(&keep_a).unwrap(), binary(1));
            // A disk-full error while storing metadata must not rotate history.
            assert!(candidate(&dir, client, &a, &staged).unwrap());
            assert_eq!(update(&a, &b, Err(IO)), Err(IO));
            assert_eq!(fs::read(&dest).unwrap(), binary(2));
            assert_eq!(fs::read(&keep_a).unwrap(), binary(1));
            assert!(!keep_b.exists());
            assert!(candidate(&dir, client, &a, &staged).unwrap());
            update(&a, &b, Ok(())).unwrap();
            assert_eq!(fs::read(&dest).unwrap(), binary(1));
            assert_eq!(fs::read(&keep_b).unwrap(), binary(2));
            assert!(!keep_a.exists());
            // Do not execute or silently download a replacement for a corrupt copy.
            fs::write(&keep_b, binary(3)).unwrap();
            assert!(candidate(&dir, client, &b, &staged).is_err());
            assert_eq!(fs::read(&dest).unwrap(), binary(1));
            fs::remove_file(staged).unwrap();
            publish(&dir, client, &prior, &b, "", || Ok(())).unwrap();
            assert!(!keep_b.exists());
            fs::remove_file(dest).unwrap();
            fs::remove_dir(dir).unwrap();
        }
    }

    // Exercise the real Xray binary in a throwaway directory without opening
    // ports, contacting GitHub or altering the running client or its metadata.
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires an ax3 lab with verified ARM64 Xray installed"]
    fn ax3_components_offline_rollback() {
        assert_eq!(
            std::env::var("UVPNC_LAB_CHECK").as_deref(),
            Ok("components")
        );
        let client = "xray";
        let live = Path::new(BIN).join(client);
        let installed = native::read(MANIFEST).unwrap_or(Value::Null);
        let entry =
            previous_entry(&installed[client]["entry"], client).unwrap_or_else(|| pinned(client).unwrap());
        let hash = if entry == pinned(client).unwrap() {
            // SHA-256 of xray after extracting pinned Xray-linux-arm64-v8a.zip.
            "c2d1e66a130556d32089adcf38202fcb6f9027e41fb456cc2cda9a5fabdc093a"
        } else {
            s(&installed[client]["digest"])
        };
        verify(&live, hash, "Xray").unwrap();
        let temp = Stage::new().unwrap();
        let binary = temp.0.join("binary");
        let staged = temp.0.join("release");
        let old = temp.0.join("old");
        let backup = path(&temp.0, client, hash).unwrap();
        let test = || -> Checked<()> {
            fs::hard_link(&live, &binary).map_err(|_| IO)?;
            check_elf(&binary)?;
            check_version(&binary, client, &entry.version)?;
            // Reject a failed version check and require a verified restart.
            fs::write(&staged, b"not an executable").map_err(|_| IO)?;
            let result = swap(
                &binary,
                Some(&staged),
                &old,
                || check_elf(&binary),
                || check_version(&binary, client, &entry.version),
            );
            assert_eq!(result, Err(ARCH));
            verify(&binary, hash, "Xray")?;
            println!("Xray {} invalid replacement rolled back", entry.version);
            // Restore the saved release to an empty staging slot with no
            // archive present. The production digest and version checks run.
            publish(&temp.0, client, &binary, "", hash, || Ok(()))?;
            fs::remove_file(&binary).map_err(|_| IO)?;
            assert!(candidate(&temp.0, client, hash, &staged)?);
            swap(
                &binary,
                Some(&staged),
                &old,
                || check_version(&binary, client, &entry.version),
                || Ok(()),
            )?;
            verify(&binary, hash, "Xray")?;
            verify(&live, hash, "Xray")?;
            assert!(native::read(MANIFEST).unwrap_or(Value::Null) == installed);
            println!("Offline SHA-256 and version checks passed, installation unchanged");
            Ok(())
        };
        let result = test();
        let _ = fs::remove_file(&backup);
        let _ = fs::remove_file(&old);
        result.unwrap();
    }
    #[test]
    fn rollback_paths_are_fixed_and_bounded() {
        let dir = super::super::tests::test_directory("paths");
        assert!(path(&dir, "xray", "../config.json").is_none());
        assert!(path(&dir, "mihomo", &digest(1)).is_none());
        assert!(path(&dir, "../xray", &digest(1)).is_none());
        assert!(matches!(
            candidate(&dir, "xray", &digest(2), &dir.join("stage")),
            Ok(false)
        ));
        assert!(check_elf(&dir).is_err());
        assert!(run(
            "rollback",
            &json!({"component":"xray","version":"../x"}),
            &mut None
        )
        .is_err());
        assert!(run(
            "rollback",
            &json!({"component":"mihomo","version":"v1.19.34"}),
            &mut None
        )
        .is_err());
        fs::remove_dir(dir).unwrap();
    }
}
