//! Only direct children of the running UvpnC installation. Never walk
//! RouterOS layers, rollback catalogues, arbitrary file paths or other disks.
use super::{execute, hex, Checked, Session};
const SCAN: &str = include_str!("cleanup_tar.rsc");
const BAD: &str = "Не удалось проверить установочные TAR в RouterOS";
const STALE: &str = "Файл RouterOS изменился. Повторите поиск";
#[derive(Clone, Debug)]
pub(crate) struct Tar {
    pub path: String,
    pub bytes: u64,
    image: String,
    date: String,
    key: String,
}
pub(crate) struct Inventory {
    pub files: Vec<Tar>,
    pub free: u64,
    pub size: u64,
}
fn directory(dir: &str) -> bool {
    if dir == "universal-vpn/" {
        return true;
    }
    let Some(first) = dir.strip_suffix("/universal-vpn/") else {
        return false;
    };
    super::name(first) && !matches!(first, "." | "..")
}
fn allowed(file: &str) -> bool {
    let Some(stem) = file.strip_suffix(".tar") else {
        return false;
    };
    if let Some(name) = stem.strip_prefix("universal-vpn-core-") {
        return matches!(
            name.strip_suffix("-upx").unwrap_or(name),
            "arm64" | "armv7" | "amd64" | "386" | "x86" | "x86-64"
        );
    }
    let Some(tag) = stem.strip_prefix("uvpnc-") else {
        return false;
    };
    let Some(ver) = tag.strip_suffix("-ax3-redirect-arm64") else {
        return false;
    };
    let Some(digits) = ver.strip_prefix("0.").and_then(|v| v.strip_suffix('b')) else {
        return false;
    };
    (1..=4).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit())
}
fn parse(s: &str) -> Checked<Inventory> {
    let mut parts = s.split(';');
    let head = parts.next().ok_or(BAD)?.split('|').collect::<Vec<_>>();
    let [base, image, free, size] = head.as_slice() else {
        return Err(BAD);
    };
    if !directory(base) || !hex(image, 64) {
        return Err(BAD);
    }
    let mut inv = Inventory {
        files: vec![],
        free: free.parse().map_err(|_| BAD)?,
        size: size.parse().map_err(|_| BAD)?,
    };
    for line in parts {
        let fields = line.split('|').collect::<Vec<_>>();
        let [name, bytes, date, key] = fields.as_slice() else {
            return Err(BAD);
        };
        if !allowed(name) {
            continue;
        }
        let bytes = bytes.parse::<u64>().map_err(|_| BAD)?;
        if bytes == 0
            || bytes > 512 * 1024 * 1024
            || !(1..=48).contains(&date.len())
            || !date
                .bytes()
                .all(|v| v.is_ascii_digit() || b" -:.".contains(&v))
            || !(2..=256).contains(&key.len())
            || !key.starts_with('*')
            || !key
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b"*-_".contains(&v))
        {
            return Err(BAD);
        }
        inv.files.push(Tar {
            path: format!("{base}{name}"),
            bytes,
            image: image.to_string(),
            date: date.to_string(),
            key: key.to_string(),
        });
    }
    Ok(inv)
}

pub(crate) fn scan() -> Checked<Inventory> {
    let api = Session::new()?;
    parse(&execute(&api, &SCAN.replace("@OPERATE@", ""), true)?)
}
impl Tar {
    fn deletion(&self) -> Checked<String> {
        // All interpolated values were parsed from the router, never from
        // the HTTP body. Accept no characters with script semantics.
        let (dir, name) = self.path.rsplit_once('/').ok_or(BAD)?;
        let check = parse(&format!(
            "{dir}/|{}|0|0;{name}|{}|{}|{}",
            self.image, self.bytes, self.date, self.key
        ))?;
        if check.files.len() != 1 || check.files[0].path != self.path {
            return Err(BAD);
        }
        let action = format!(
            r#":if ($uxPath="{}" && $uxSize={} && $uxDate="{}" && $uxKey="{}" && [/container get $uxCore image-id]="{}") do={{
                :if ([/file get $uxFile name]!=$uxPath || [/file get $uxFile size]!=$uxSize || [:tostr [/file get $uxFile last-modified]]!=$uxDate) do={{:error "changed"}}
                /file remove $uxFile
                :if ([:len [/file find where name=$uxPath]]!=0) do={{:error "still present"}}
                :set uxDeleted true
            }}"#,
            self.path, self.bytes, self.date, self.key, self.image
        );
        Ok(SCAN.replace("@OPERATE@", &action))
    }
    pub(crate) fn remove(&self) -> Checked<()> {
        if execute(&Session::new()?, &self.deletion()?, true)? != "removed" {
            return Err(STALE);
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_installed_kit_names_and_safe_constants() {
        let sample=format!("usb1-part1/universal-vpn/|{}|100|32;universal-vpn-core-arm64.tar|29900000|2026-12-29 12:05:01|**Test;uvpnc-backup.tar|100|2026-12-29|*1","f".repeat(64));
        let v = parse(&sample).unwrap();
        assert_eq!(v.files.len(), 1);
        assert!(allowed("uvpnc-0.83b-ax3-redirect-arm64.tar"));
        assert!(!allowed("universal-vpn-core-old.tar"));
        assert!(!allowed("images/universal-vpn-core-arm64.tar"));
        assert!(parse(&sample.replace("usb1-part1", "..")).is_err());
        assert!(parse(&sample.replace("**Test", "**$key")).is_err());
        let code = v.files[0].deletion().unwrap();
        assert!(
            code.contains("last-modified")
                && code.contains("image-id")
                && code.contains("mounts find")
        );
        assert!(!SCAN.contains("/file remove"));
    }
}
