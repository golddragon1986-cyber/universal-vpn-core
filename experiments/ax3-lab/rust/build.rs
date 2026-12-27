//! Pack the UI at build time. Clients that don't advertise gzip (including
//! RouterOS fetch) still receive the original bytes with a known length.
use flate2::{write::GzEncoder, Compression};
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};
fn main() -> io::Result<()> {
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src");
    for entry in fs::read_dir("src")? {
        let path = entry?.path();
        if !matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("css" | "html" | "js")
        ) {
            continue;
        }
        let dest = output
            .join(path.file_name().unwrap())
            .with_added_extension("gz");
        let mut writer = GzEncoder::new(Vec::new(), Compression::best());
        writer.write_all(&fs::read(path)?)?;
        let data = writer.finish()?;
        if fs::read(&dest).ok().as_deref() != Some(&data) {
            fs::write(dest, data)?;
        }
    }
    Ok(())
}
