//! MRSv1 is a Zstandard frame containing a big-endian header and a typed set.
//! Run inside the panel so each import can reuse one core, even before activation.
mod domain;
mod ipcidr;

use super::{Checked, CONVERT, MAX};
use std::io::{BufReader, BufWriter, Read, Write};

const INVALID: &str = "Повреждён MRS или выбран неверный тип набора";
const LIMIT: &str = "Превышен лимит распакованного MRS";
const MAGIC: &[u8; 4] = b"MRS\x01";

fn behavior(kind: &str) -> Checked<u8> {
    match kind {
        "domain" => Ok(0),
        "ipcidr" => Ok(1),
        _ => Err(INVALID),
    }
}
fn records(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#') && !s.starts_with("//"))
}
fn read_u64(input: &mut impl Read) -> Checked<u64> {
    let mut bytes = [0; 8];
    input.read_exact(&mut bytes).map_err(|_| INVALID)?;
    Ok(u64::from_be_bytes(bytes))
}
fn write_u64(out: &mut impl Write, value: u64) -> Checked<()> {
    out.write_all(&value.to_be_bytes()).map_err(|_| INVALID)
}

// Count insertions during construction, before merging prefixes or deduplicating
// keys. This keeps the on-wire count without scanning the input a second time.
const HEADER_SIZE: usize = 21;
fn write_header(out: &mut impl Write, behavior: u8, count: usize) -> Checked<()> {
    out.write_all(MAGIC).map_err(|_| INVALID)?;
    out.write_all(&[behavior]).map_err(|_| INVALID)?;
    write_u64(out, count as u64)?;
    write_u64(out, 0)
}
pub(super) fn write_mrs(data: &[u8], kind: &str, file: impl Write) -> Checked<()> {
    let behavior = behavior(kind)?;
    if data.len() > MAX {
        return Err(LIMIT);
    }
    let text = std::str::from_utf8(data).map_err(|_| INVALID)?;
    let mut zstd = zstd::stream::write::Encoder::new(file, 3).map_err(|_| INVALID)?;
    zstd.include_checksum(true).map_err(|_| INVALID)?;
    let mut out = BufWriter::new(zstd);
    match behavior {
        0 => domain::encode(text, &mut out)?,
        _ => ipcidr::encode(text, &mut out)?,
    }
    out.into_inner()
        .map_err(|_| INVALID)?
        .finish()
        .map_err(|_| INVALID)?;
    Ok(())
}

pub(crate) fn visit_mrs(data: &[u8], kind: &str, visitor: impl FnMut(&str)) -> Checked<()> {
    let _guard = CONVERT.lock().map_err(|_| "Идёт преобразование")?;
    visit_unlocked(data, kind, visitor)
}

pub(super) fn visit_unlocked(
    data: &[u8],
    kind: &str,
    mut visitor: impl FnMut(&str),
) -> Checked<()> {
    let behavior = behavior(kind)?;
    if data.len() > MAX || !data.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Err(INVALID);
    }
    let mut decoder = zstd::stream::read::Decoder::with_buffer(data).map_err(|_| INVALID)?;
    decoder.window_log_max(26).map_err(|_| INVALID)?;
    let mut input = BufReader::new(decoder).take((MAX + HEADER_SIZE + 1) as u64);
    let mut header = [0; 5];
    input.read_exact(&mut header).map_err(|_| INVALID)?;
    if &header[..4] != MAGIC
        || header[4] != behavior
        || !(1..=i64::MAX as u64).contains(&read_u64(&mut input)?)
    {
        return Err(INVALID);
    }
    // Skip optional metadata without allocating a buffer of the advertised size.
    let extra = read_u64(&mut input)?;
    if extra > MAX as u64
        || std::io::copy(&mut (&mut input).take(extra), &mut std::io::sink())
            .map_err(|_| INVALID)?
            != extra
    {
        return Err(INVALID);
    }
    let mut total = 0usize;
    let mut visit = |line: &str| {
        total += line.len() + 1;
        if line.len() >= 16_384 || total > MAX {
            return Err(LIMIT);
        }
        visitor(line);
        Ok(())
    };
    match behavior {
        0 => domain::decode(&mut input, &mut visit)?,
        _ => ipcidr::decode(&mut input, &mut visit)?,
    }
    // A final read checks the frame checksum, truncation and trailing payload.
    if total == 0 || input.read(&mut [0]).map_err(|_| INVALID)? != 0 || input.limit() == 0 {
        return Err(INVALID);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    // Produced independently by Mihomo v1.19.35 rules/provider.ConvertToMrs.
    const SAMPLES: [(&str, &str, &str, &str); 2] = [
        ("domain", "example.org\n+.example.com\n.eu-test.net\n*.example.co.uk\nUPPER.EXAMPLE\n",
        "KLUv/QQAjQMAhAVNUlMBAAUC0FAAAgADqqDtVVqqAAYAQWVna210bHJ1b2Vwby5jbm0uby4uYWVjZXR4bC5sc2VwZXBlLm1sbXRyYXBhLWV4bXh1cGVhZWVweC4udWUrKy4qCgBgIBgGwsMNpzIC7gV5ahJgIZfMaQH0iaHD",
        "*.example.co.uk\n+.example.com\n.eu-test.net\nexample.org\nupper.example\n"),
        ("ipcidr", "10.0.0.0/25\n10.0.0.128/25\n2001:db8::/32\n192.0.2.1/32\n",
        "KLUv/QQA5QEA5AFNUlMBAQAEAAADAAD//wr/wAACASABDbgAIAENuP8MADgrrC4AAwEIAb6ZLYAAQREFhNEkTWUIBlcEUeUnHQ==",
        "10.0.0.0/24\n192.0.2.1/32\n2001:db8::/32\n"),
    ];

    #[test]
    fn mihomo_wire_compatibility() {
        for (kind, text, sample, expected) in SAMPLES {
            let from_core = STANDARD.decode(sample).unwrap();
            let mut native = Vec::new();
            write_mrs(text.as_bytes(), kind, &mut native).unwrap();
            let unpack = |bytes: &[u8]| zstd::decode_all(bytes).unwrap();
            assert_eq!(unpack(&native), unpack(&from_core), "{kind}");
            for data in [from_core, native] {
                let mut out = String::new();
                visit_mrs(&data, kind, |s| {
                    out.push_str(s);
                    out.push('\n')
                })
                .unwrap();
                assert_eq!(out, expected);
            }
        }
    }

    #[test]
    fn header_counts_only_accepted_records_before_merging() {
        for (kind, input) in [
            ("domain", "# note\ninvalid+\nexample.org\n+.example.org\n"),
            ("ipcidr", "// note\nbad\n10.0.0.0/25\n10.0.0.128/25\n"),
        ] {
            let mut out = Vec::new();
            write_mrs(input.as_bytes(), kind, &mut out).unwrap();
            let raw = zstd::decode_all(out.as_slice()).unwrap();
            assert_eq!(read_u64(&mut &raw[5..]).unwrap(), 2);
            let mut count = 0;
            visit_mrs(&out, kind, |_| count += 1).unwrap();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn rejects_damaged_or_oversized_data() {
        assert!(write_mrs(b"# no entries\n // empty\n", "domain", Vec::new()).is_err());
        for (kind, _, sample, _) in SAMPLES {
            let mut data = STANDARD.decode(sample).unwrap();
            assert!(visit_mrs(
                &data,
                if kind == "domain" { "ipcidr" } else { "domain" },
                |_| {}
            )
            .is_err());
            assert!(visit_mrs(&data[..data.len() - 1], kind, |_| {}).is_err());
            let mut raw = zstd::decode_all(data.as_slice()).unwrap();
            *data.last_mut().unwrap() ^= 1;
            assert!(visit_mrs(&data, kind, |_| {}).is_err());
            raw.push(0);
            let broken =
                |buf: &[u8]| visit_mrs(&zstd::encode_all(buf, 1).unwrap(), kind, |_| {}).is_err();
            assert!(broken(&raw));
            for offset in [13, 22] {
                let mut corrupt = raw[..raw.len() - 1].to_owned();
                corrupt[offset..offset + 8].fill(0xff);
                assert!(broken(&corrupt));
            }
        }
    }
}
