//! Mihomo MRSv1 IP sets contain sorted, inclusive ranges in network order.
//! IPv4 is stored as IPv4-mapped IPv6, but sorts before every IPv6 range.
use super::{read_u64, records, write_u64, Checked, INVALID, MAX};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const V4_BASE: u128 = 0xffff << 32;
const MAX_RANGES: usize = (MAX - 9) / 32;

fn mapped(ip: u128) -> bool {
    ip >> 32 == 0xffff
}

fn host_mask(prefix: u32) -> u128 {
    u128::MAX.checked_shr(prefix).unwrap_or(0)
}

fn parse(line: &str) -> Checked<(u128, u128)> {
    let (ip, bits) = line.split_once('/').ok_or(INVALID)?;
    if (bits.len() > 1 && bits.starts_with('0')) || !bits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(INVALID);
    }
    let bits = bits.parse::<u32>().map_err(|_| INVALID)?;
    let (ip, prefix) = match ip.parse::<IpAddr>().map_err(|_| INVALID)? {
        IpAddr::V4(a) if bits <= 32 => (u128::from(a.to_ipv6_mapped()), bits + 96),
        IpAddr::V6(a) if bits <= 128 => (u128::from(a), bits),
        _ => return Err(INVALID),
    };
    let mask = host_mask(prefix);
    let range = (ip & !mask, ip | mask);
    // Mihomo unmaps both endpoints independently. A mixed pair would vanish.
    if mapped(range.0) != mapped(range.1) {
        return Err(INVALID);
    }
    Ok(range)
}

fn merge<T: Copy + Ord + Into<u128>>(ranges: &mut Vec<(T, T)>) {
    ranges.sort_unstable();
    let mut used = 0usize;
    for i in 0..ranges.len() {
        let (start, end) = ranges[i];
        if used > 0 {
            let last = &mut ranges[used - 1].1;
            if start.into() <= (*last).into().saturating_add(1) {
                *last = (*last).max(end);
                continue;
            }
        }
        ranges[used] = (start, end);
        used += 1;
    }
    ranges.truncate(used);
}

pub(super) fn encode(text: &str, out: &mut impl Write) -> Checked<()> {
    // Separate arrays keep IPv4 at eight bytes per entry, with in-place merging.
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for line in records(text) {
        if v4.len() + v6.len() >= MAX_RANGES {
            return Err(INVALID);
        }
        // Match Mihomo's text provider which skips malformed lines.
        let Ok((start, end)) = parse(line) else {
            continue;
        };
        if mapped(start) {
            v4.try_reserve(1).map_err(|_| INVALID)?;
            v4.push((start as u32, end as u32));
        } else {
            v6.try_reserve(1).map_err(|_| INVALID)?;
            v6.push((start, end));
        }
    }
    let inserted = v4.len() + v6.len();
    merge(&mut v4);
    merge(&mut v6);
    let count = v4.len() + v6.len();
    if count == 0 {
        return Err(INVALID);
    }
    super::write_header(out, 1, inserted)?;
    out.write_all(&[1]).map_err(|_| INVALID)?;
    write_u64(out, count as u64)?;
    let ipv4 = v4
        .into_iter()
        .map(|(a, b)| (V4_BASE | u128::from(a), V4_BASE | u128::from(b)));
    for (start, end) in ipv4.chain(v6) {
        out.write_all(&start.to_be_bytes()).map_err(|_| INVALID)?;
        out.write_all(&end.to_be_bytes()).map_err(|_| INVALID)?;
    }
    Ok(())
}

fn read_addr(input: &mut impl Read) -> Checked<u128> {
    let mut buf = [0; 16];
    input.read_exact(&mut buf).map_err(|_| INVALID)?;
    Ok(u128::from_be_bytes(buf))
}

pub(super) fn decode(
    input: &mut impl Read,
    visit: &mut impl FnMut(&str) -> Checked<()>,
) -> Checked<()> {
    let mut version = [0];
    input.read_exact(&mut version).map_err(|_| INVALID)?;
    if version != [1] {
        return Err(INVALID);
    }
    let count = read_u64(input)?;
    if count == 0 || count > MAX_RANGES as u64 {
        return Err(INVALID);
    }
    // Never allocate from the wire count or materialize the expanded prefixes.
    let mut line = String::with_capacity(48);
    let mut previous: Option<(bool, u128)> = None;
    for _ in 0..count {
        let mut start = read_addr(input)?;
        let end = read_addr(input)?;
        let v4 = mapped(start);
        if start > end || v4 != mapped(end) || previous.is_some_and(|last| last >= (!v4, start)) {
            return Err(INVALID);
        }
        previous = Some((!v4, end));
        loop {
            // Take the largest aligned subnet that fits. Only ::/0 spans 2^128.
            let fits = (end - start).checked_add(1).map_or(128, u128::ilog2);
            let prefix = 128 - start.trailing_zeros().min(fits);
            line.clear();
            if v4 {
                write!(line, "{}/{}", Ipv4Addr::from(start as u32), prefix - 96)
            } else {
                write!(line, "{}/{prefix}", Ipv6Addr::from(start))
            }
            .map_err(|_| INVALID)?;
            visit(&line)?;
            let last = start | host_mask(prefix);
            if last == end {
                break;
            }
            start = last + 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(bytes: &[u8]) -> Checked<Vec<String>> {
        let mut lines = Vec::new();
        decode(&mut &bytes[..], &mut |line| {
            lines.push(line.to_owned());
            Ok(())
        })?;
        Ok(lines)
    }

    fn body(ranges: &[(u128, u128)]) -> Vec<u8> {
        let mut out = vec![1];
        out.extend_from_slice(&(ranges.len() as u64).to_be_bytes());
        for (start, end) in ranges {
            out.extend_from_slice(&start.to_be_bytes());
            out.extend_from_slice(&end.to_be_bytes());
        }
        out
    }

    #[test]
    fn mihomo_order_merge_and_split() {
        let mut out = Vec::new();
        encode(
            "# ignored\n::3/128\n192.0.2.3/31\n192.0.2.1/32\n192.0.2.2/32\n\
             ::1/127\n::2/128\n// ignored\n192.0.2.1/32\n",
            &mut out,
        )
        .unwrap();
        let out = out.split_off(super::super::HEADER_SIZE);
        let base = 0xffff_c000_0200;
        assert_eq!(out, body(&[(base + 1, base + 3), (0, 3)]));
        assert_eq!(
            dump(&out).unwrap(),
            ["192.0.2.1/32", "192.0.2.2/31", "::/126"]
        );
    }

    #[test]
    fn family_boundaries_and_last_address() {
        let mut out = Vec::new();
        encode("::/0\n0.0.0.0/0\n255.255.255.255/32\n::1/128", &mut out).unwrap();
        assert_eq!(
            dump(&out[super::super::HEADER_SIZE..]).unwrap(),
            ["0.0.0.0/0", "::/0"]
        );
        let max = u128::MAX;
        assert_eq!(
            dump(&body(&[(max - 2, max)])).unwrap(),
            [
                "ffff:ffff:ffff:ffff:ffff:ffff:ffff:fffd/128",
                "ffff:ffff:ffff:ffff:ffff:ffff:ffff:fffe/127"
            ]
        );
        let mut mapped_addr = Vec::new();
        encode("::ffff:255.255.255.255/128", &mut mapped_addr).unwrap();
        assert_eq!(
            dump(&mapped_addr[super::super::HEADER_SIZE..]).unwrap(),
            ["255.255.255.255/32"]
        );
    }

    #[test]
    fn reject_invalid_input_and_stop_on_visitor_error() {
        for text in [
            "",
            "# comment",
            "1.1.1.1",
            "1.1.1.1/33",
            "::/129",
            "::/+1",
            "::/01",
        ] {
            assert!(encode(text, &mut Vec::new()).is_err());
        }
        for bytes in [
            vec![1, 255, 255, 255, 255, 255, 255, 255, 255],
            body(&[]),
            body(&[(2, 1)]),
            body(&[(0, V4_BASE)]),
            body(&[(1, 3), (3, 5)]),
        ] {
            assert!(dump(&bytes).is_err());
        }
        let mut bytes = body(&[(1, u128::MAX)]);
        assert_eq!(decode(&mut &bytes[..], &mut |_| Err("stop")), Err("stop"));
        assert!(dump(&bytes[..bytes.len() - 1]).is_err());
        bytes[0] = 2;
        assert!(dump(&bytes).is_err());
    }
}
