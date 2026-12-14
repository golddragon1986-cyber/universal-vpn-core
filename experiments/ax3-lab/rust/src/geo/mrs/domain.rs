//! Mihomo v1 domain sets. The trie is built from rune-reversed names,
//! but its edges are individual UTF-8 bytes in breadth-first order.
use super::{read_u64, records, write_u64, Checked, INVALID, MAX};
use std::io::{Read, Write};

const MAX_DEPTH: usize = 16_384;
// Keep the offset table bounded even for millions of very short patterns.
const MAX_KEYS: usize = MAX / 16;

fn valid(rule: &str) -> bool {
    if rule.is_empty() || rule.trim() != rule || rule.contains(['/', '\r', '\n', '\0']) {
        return false;
    }
    let base = rule
        .strip_prefix("+.")
        .or_else(|| rule.strip_prefix('.'))
        .unwrap_or(rule);
    base.split('.')
        .all(|part| !part.is_empty() && !part.contains('+') && (part == "*" || !part.contains('*')))
}

fn bit(words: &[u64], index: usize) -> bool {
    words[index / 64] & (1 << (index % 64)) != 0
}

// Sort offsets into one byte arena instead of allocating a String per key.
// An exact match paired with a wildcard shares the same backing bytes.
#[derive(Clone, Copy)]
struct Span(u32, u32);

impl Span {
    fn get(self, data: &[u8]) -> &[u8] {
        &data[self.0 as usize..self.1 as usize]
    }
}

fn sort(keys: &mut [Span], data: &[u8]) {
    keys.sort_unstable_by(|a, b| a.get(data).cmp(b.get(data)));
}

// Each sorted key adds only the bytes beyond its common prefix with the
// preceding key. Two passes count and then fill the levels without a queue.
fn paths(data: &[u8], keys: &[Span], mut visit: impl FnMut(&[u8], usize)) {
    let mut previous: &[u8] = &[];
    for span in keys {
        let key = span.get(data);
        let shared = key.iter().zip(previous).take_while(|(a, b)| a == b).count();
        visit(key, shared);
        previous = key;
    }
}

fn body_size(edges: usize) -> usize {
    25 + edges + 8 * ((edges + 1).div_ceil(64) + (2 * edges + 1).div_ceil(64))
}

pub(super) fn encode(text: &str, out: &mut impl Write) -> Checked<()> {
    if text.len() > MAX {
        return Err(INVALID);
    }
    let mut data = String::new();
    let mut keys = Vec::new();
    let mut depth = 0;
    let mut count = 0;
    for rule in records(text).filter(|rule| valid(rule)) {
        count += 1;
        let start = data.len();
        if rule.len() >= MAX_DEPTH {
            return Err(INVALID);
        }
        // Go's strings.ToLower maps each rune to a single lowercase rune.
        data.extend(
            rule.chars()
                .rev()
                .map(|c| c.to_lowercase().next().unwrap_or(c)),
        );
        if rule.starts_with('.') {
            data.push('+');
        }
        depth = depth.max(data.len() - start);
        if depth > MAX_DEPTH || data.len() > MAX {
            return Err(INVALID);
        }
        if rule.starts_with("+.") {
            keys.push(Span(start as u32, (data.len() - 2) as u32));
        }
        keys.push(Span(start as u32, data.len() as u32));
        if keys.len() > MAX_KEYS {
            return Err(INVALID);
        }
    }
    if keys.is_empty() {
        return Err(INVALID);
    }
    let data = data.into_bytes();
    sort(&mut keys, &data);
    keys.dedup_by(|a, b| a.get(&data) == b.get(&data));

    let mut next = vec![0usize; depth + 1];
    paths(&data, &keys, |key, shared| {
        for count in &mut next[shared + 1..=key.len()] {
            *count += 1;
        }
    });
    let mut nodes = 1; // root
    for count in &mut next {
        let width = *count;
        *count = nodes;
        nodes += width;
    }
    if body_size(nodes - 1) > MAX {
        return Err(INVALID);
    }
    let mut leaves = vec![0u64; nodes.div_ceil(64)];
    let bits = 2 * nodes - 1;
    let mut bitmap = vec![u64::MAX; bits.div_ceil(64)];
    if bits % 64 != 0 {
        bitmap[bits / 64] = (1 << (bits % 64)) - 1;
    }
    let mut labels = vec![0; nodes - 1];
    paths(&data, &keys, |key, shared| {
        for i in shared..key.len() {
            let parent = next[i] - 1;
            let edge = next[i + 1] - 1;
            next[i + 1] += 1;
            labels[edge] = key[i];
            // LOUDS: one zero per edge, then one set bit per parent.
            let index = parent + edge;
            bitmap[index / 64] &= !(1 << (index % 64));
        }
        let terminal = next[key.len()] - 1;
        leaves[terminal / 64] |= 1 << (terminal % 64);
    });

    drop((data, keys));
    super::write_header(out, 0, count)?;
    out.write_all(&[1]).map_err(|_| INVALID)?;
    for words in [&leaves, &bitmap] {
        write_u64(out, words.len() as u64)?;
        for &word in words {
            write_u64(out, word)?;
        }
    }
    write_u64(out, labels.len() as u64)?;
    out.write_all(&labels).map_err(|_| INVALID)
}

fn read_len(input: &mut impl Read, max: usize) -> Checked<usize> {
    let n = read_u64(input)?;
    if n == 0 || n > max as u64 {
        return Err(INVALID);
    }
    Ok(n as usize)
}

fn read_words(input: &mut impl Read, bits: usize) -> Checked<Vec<u64>> {
    let count = read_len(input, bits.div_ceil(64))?;
    (0..count).map(|_| read_u64(input)).collect()
}

fn fits(words: &[u64], bits: usize) -> bool {
    words.len() == bits.div_ceil(64) && (bits % 64 == 0 || words[bits / 64] >> (bits % 64) == 0)
}

// Siblings are ordered, so a depth-first traversal consumes the nodes of
// each level left to right. Only one cursor per depth is necessary.
struct Cursor {
    node: usize,
    edge: usize,
    paired: bool,
}

fn cursors(leaves: &[u64], bitmap: &[u64], labels: &[u8]) -> Checked<Vec<Cursor>> {
    let mut levels = Vec::new();
    let (mut start, mut end, mut edge) = (0, 1, 0);
    while start < end {
        if levels.len() > MAX_DEPTH {
            return Err(INVALID);
        }
        levels.push(Cursor {
            node: start,
            edge,
            paired: false,
        });
        for node in start..end {
            let first = edge;
            while !bit(bitmap, node + edge) {
                if edge >= labels.len() || (edge > first && labels[edge - 1] >= labels[edge]) {
                    return Err(INVALID);
                }
                edge += 1;
            }
            if edge == first && !bit(leaves, node) {
                return Err(INVALID);
            }
        }
        start = end;
        end = edge + 1;
    }
    if edge != labels.len() {
        return Err(INVALID);
    }
    Ok(levels)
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
    let leaves = read_words(input, MAX + 1)?;
    let bitmap = read_words(input, 2 * MAX + 1)?;
    let n = read_len(input, MAX)?;
    if body_size(n) > MAX || !fits(&leaves, n + 1) || !fits(&bitmap, 2 * n + 1) || bit(&leaves, 0) {
        return Err(INVALID);
    }
    let mut labels = Vec::new();
    input
        .take(n as u64)
        .read_to_end(&mut labels)
        .map_err(|_| INVALID)?;
    if labels.len() != n {
        return Err(INVALID);
    }

    let mut levels = cursors(&leaves, &bitmap, &labels)?;
    let mut path = Vec::new();
    let mut data = String::new();
    let mut keys = Vec::new();
    loop {
        let depth = path.len();
        let cursor = &mut levels[depth];
        if !bit(&bitmap, cursor.node + cursor.edge) {
            path.push(labels[cursor.edge]);
            cursor.edge += 1;
            continue;
        }
        let terminal = bit(&leaves, cursor.node);
        let paired = std::mem::take(&mut cursor.paired);
        cursor.node += 1;
        if terminal {
            // Visit children first. A ".+" child of an exact terminal
            // collapses into that terminal as "+.", just like DumpMrs.
            let suffix = path.ends_with(b".+");
            if suffix && depth > 2 && bit(&leaves, levels[depth - 2].node) {
                levels[depth - 2].paired = true;
            } else {
                let start = data.len();
                let length = depth + 2 * usize::from(paired) - usize::from(suffix);
                if keys.len() >= MAX_KEYS || start + length + keys.len() + 1 > MAX {
                    return Err(INVALID);
                }
                let key = std::str::from_utf8(&path).map_err(|_| INVALID)?;
                if paired {
                    data.push_str("+.");
                }
                let name = if suffix { &key[..key.len() - 1] } else { key };
                data.extend(name.chars().rev());
                if !valid(&data[start..]) {
                    return Err(INVALID);
                }
                keys.push(Span(start as u32, data.len() as u32));
            }
        }
        if path.pop().is_none() {
            break;
        }
    }
    drop((leaves, bitmap, labels, levels));
    sort(&mut keys, data.as_bytes());
    for Span(start, end) in keys {
        visit(&data[start as usize..end as usize])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(leaves: u64, bitmap: u64, labels: &[u8]) -> Vec<u8> {
        let mut bytes = vec![1];
        for value in [1, leaves, 1, bitmap, labels.len() as u64] {
            bytes.extend(value.to_be_bytes());
        }
        bytes.extend(labels);
        bytes
    }

    fn encoded(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        encode(text, &mut out).unwrap();
        out.split_off(super::super::HEADER_SIZE)
    }

    fn dump(bytes: &[u8]) -> Checked<Vec<String>> {
        let mut lines = Vec::new();
        decode(&mut &bytes[..], &mut |line| {
            lines.push(line.to_owned());
            Ok(())
        })?;
        Ok(lines)
    }

    #[test]
    fn mihomo_domain_layout() {
        assert_eq!(encoded("a"), body(2, 6, b"a"));
        let pair = body(10, 106, b"a.+");
        assert_eq!(encoded("+.A\na\n.a\n+.a"), pair);
        assert_eq!(dump(&pair).unwrap(), ["+.a"]);
        // root -> a, b; a -> c; b -> d. The two leaves have IDs 3, 4.
        assert_eq!(encoded("db\nca"), body(24, 0b111010100, b"abcd"));
    }

    #[test]
    fn compact_sorted_dump_and_validation() {
        let input = "foo\n.FOO\n*.foo\n+.БАР.рф\n.example\nfoo\nx.*.a\nexact\n\
                     +\n.a..b\n*.a*b\nb.+.c\nbad/\nt.\n# comment\n// ignored";
        let bytes = encoded(input);
        let lines = dump(&bytes).unwrap();
        assert_eq!(
            lines,
            ["*.foo", "+.foo", "+.бар.рф", ".example", "exact", "x.*.a"]
        );
        assert_eq!(encoded(&lines.join("\n")), bytes);
        assert_eq!(decode(&mut &bytes[..], &mut |_| Err("stop")), Err("stop"));
        assert!(encode("bad+name\n+.", &mut Vec::new()).is_err());
    }

    #[test]
    fn deep_paths_and_word_boundaries() {
        for size in [31, 32, 63, 64, 65, 4096, MAX_DEPTH - 1] {
            let rule = "a".repeat(size);
            assert_eq!(dump(&encoded(&rule)).unwrap(), [rule]);
        }
        assert!(encode(&"a".repeat(MAX_DEPTH + 1), &mut Vec::new()).is_err());
    }

    #[test]
    fn rejects_damaged_lengths_edges_and_padding() {
        let good = body(6, 28, b"ab");
        for end in 0..good.len() {
            assert!(dump(&good[..end]).is_err());
        }
        for pos in [1, 17, 33] {
            let mut bad = good.clone();
            bad[pos..pos + 8].fill(0xff);
            assert!(dump(&bad).is_err());
        }
        for bad in [
            body(2, 0, b"a"),
            body(2, 7, b"a"),
            body(3, 6, b"a"),
            body(2, 14, b"a"),
            body(6, 6, b"a"),
            body(2, 6, &[255]),
            body(6, 28, b"aa"),
            body(6, 28, b"ba"),
            body(2, 28, b"ab"),
        ] {
            assert!(dump(&bad).is_err());
        }
    }
}
