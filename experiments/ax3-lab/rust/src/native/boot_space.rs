//! Small, expendable allocation on the configuration volume. Only native-prepare
//! may spend it, never an apply, update or background task.
use super::{sync_config, ROOT};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const FILE: &str = "/etc/mihomo/native/.uvpnc-boot-space-v1";
const SIZE: u64 = 512 * 1024;
const HEADER: &[u8] = b"UVPNC boot space v1\n";

pub(super) fn provision() {
    if Path::new(FILE).try_exists().unwrap_or(true)
        || crate::dashboard::available_on(c"/etc/mihomo/native").unwrap_or(0)
            < crate::storage::RESERVE + SIZE
    {
        return;
    }
    let Ok(mut file) = OpenOptions::new().create_new(true).write(true)
        .mode(0o600).custom_flags(libc::O_NOFOLLOW).open(FILE) else { return };
    // A sparse file would not reserve any space.
    let result = (|| -> io::Result<()> {
        file.write_all(HEADER)?;
        io::copy(&mut io::repeat(0).take(SIZE - HEADER.len() as u64), &mut file)?;
        sync_config(&file, Path::new(FILE))?;
        File::open(ROOT)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(FILE);
    }
}

fn discard(path: &Path) -> io::Result<bool> {
    let parent = path.parent().unwrap();
    let dir = fs::symlink_metadata(parent)?;
    let meta = fs::symlink_metadata(path)?;
    if !dir.is_dir() || !meta.is_file() || meta.nlink() != 1 || meta.len() != SIZE
        || meta.uid() != dir.uid() || meta.mode() & 0o777 != 0o600
    {
        return Ok(false);
    }
    let mut file = OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let mut header = [0; HEADER.len()];
    file.read_exact(&mut header)?;
    if header != HEADER { return Ok(false); }
    let mut block = [0u8; 8192];
    let mut left = SIZE as usize - header.len();
    while left != 0 {
        let n = left.min(block.len());
        file.read_exact(&mut block[..n])?;
        if block[..n].iter().any(|b| *b != 0) { return Ok(false); }
        left -= n;
    }
    let now = fs::symlink_metadata(path)?;
    if (now.dev(), now.ino()) != (meta.dev(), meta.ino()) || now.nlink() != 1 {
        return Ok(false);
    }
    fs::remove_file(path)?;
    Ok(true)
}

pub(super) fn release() -> bool {
    discard(Path::new(FILE)).unwrap_or(false)
}
