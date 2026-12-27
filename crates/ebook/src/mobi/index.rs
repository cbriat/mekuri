//! A Kindle index (`INDX` records): the table of contents, and in KF8 the skeletons and
//! fragments the pages are made of, with the strings they name (`CNCX`). The header and the
//! `TAGX` table are as the MobileRead wiki describes them; how entries hold their values was read
//! from books themselves: each entry is a label, control bytes, then forward-encoded numbers, a
//! tag's control bits giving how many groups of its values follow, or (all bits set) how many
//! bytes of them.

use super::pdb::{Pdb, be16, be32};

/// The most entries one index is read with.
const MAX_ENTRIES: usize = 100_000;

pub(crate) struct Entry {
    pub label: Vec<u8>,
    tags: Vec<(u8, Vec<u64>)>,
}

impl Entry {
    /// Tag `tag`'s values, if the entry has it.
    pub(crate) fn tag(&self, tag: u8) -> Option<&[u64]> {
        self.tags.iter().find(|(t, _)| *t == tag).map(|(_, v)| v.as_slice())
    }

    pub(crate) fn value(&self, tag: u8, i: usize) -> Option<u64> {
        self.tag(tag)?.get(i).copied()
    }
}

pub(crate) struct Index<'a> {
    pub entries: Vec<Entry>,
    cncx: Vec<&'a [u8]>,
}

impl Index<'_> {
    /// The string at `offset` in the index's strings: its record (offset / 65536) and place.
    pub(crate) fn string(&self, offset: u64) -> Option<String> {
        let record = self.cncx.get(usize::try_from(offset >> 16).ok()?)?;
        let at = usize::try_from(offset & 0xFFFF).ok()?;
        let (len, at) = forward(record, at)?;
        let bytes = record.get(at..at.checked_add(usize::try_from(len).ok()?)?)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// A forward-encoded number at `at` (7 bits a byte, the last byte has bit 8 set), and where the
/// next one starts.
fn forward(b: &[u8], mut at: usize) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    for _ in 0..10 {
        let c = *b.get(at)?;
        at += 1;
        v = (v << 7) | u64::from(c & 0x7F);
        if c & 0x80 != 0 {
            return Some((v, at));
        }
    }
    None
}

/// The index whose header is record `first`, or `None` when there is none there.
pub(crate) fn read<'a>(pdb: &Pdb<'a>, first: usize) -> Option<Index<'a>> {
    let head = pdb.record(first)?;
    if head.get(..4) != Some(b"INDX") {
        return None;
    }
    let header_len = be32(head, 4)? as usize;
    let records = be32(head, 24)? as usize;
    let cncx_count = be32(head, 52).unwrap_or(0) as usize;
    let tagx = head.get(header_len..)?;
    if tagx.get(..4) != Some(b"TAGX") {
        return None;
    }
    let tagx_len = be32(tagx, 4)? as usize;
    let control_bytes = be32(tagx, 8)? as usize;
    let tags: Vec<[u8; 4]> = tagx.get(12..tagx_len)?.chunks_exact(4).filter_map(|c| c.try_into().ok()).collect();
    let mut entries = Vec::new();
    for r in 1..=records.min(1_000) {
        let Some(record) = pdb.record(first + r) else { break };
        entries_of(record, &tags, control_bytes, &mut entries);
        if entries.len() >= MAX_ENTRIES {
            break;
        }
    }
    let cncx = (0..cncx_count.min(1_000)).filter_map(|k| pdb.record(first + records + 1 + k)).collect();
    Some(Index { entries, cncx })
}

fn entries_of(record: &[u8], tags: &[[u8; 4]], control_bytes: usize, out: &mut Vec<Entry>) {
    let (Some(idxt), Some(count)) = (be32(record, 20), be32(record, 24)) else { return };
    let idxt = idxt as usize;
    if record.get(idxt..idxt + 4) != Some(b"IDXT") {
        return;
    }
    let starts: Vec<usize> = (0..count as usize).map_while(|k| be16(record, idxt + 4 + 2 * k).map(usize::from)).collect();
    for (k, &start) in starts.iter().enumerate() {
        let end = starts.get(k + 1).copied().unwrap_or(idxt).min(record.len());
        if let Some(entry) = entry(record.get(start..end).unwrap_or_default(), tags, control_bytes) {
            out.push(entry);
        }
    }
}

fn entry(b: &[u8], tags: &[[u8; 4]], control_bytes: usize) -> Option<Entry> {
    let label_len = usize::from(*b.first()?);
    let label = b.get(1..1 + label_len)?.to_vec();
    let mut at = 1 + label_len;
    let control = b.get(at..at + control_bytes)?;
    at += control_bytes;
    // Which tags the entry has, and how many groups (or bytes) of values each.
    let mut wanted: Vec<(u8, u8, Option<u64>, Option<u64>)> = Vec::new();
    let mut c = 0;
    for &[tag, per_group, mask, end] in tags {
        if end & 1 != 0 {
            c += 1;
            continue;
        }
        let Some(&byte) = control.get(c) else { break };
        let mut v = byte & mask;
        if v == 0 || mask == 0 {
            continue;
        }
        if v == mask && mask.count_ones() > 1 {
            let (bytes, next) = forward(b, at)?;
            at = next;
            wanted.push((tag, per_group, None, Some(bytes)));
        } else {
            let mut m = mask;
            while m & 1 == 0 {
                m >>= 1;
                v >>= 1;
            }
            wanted.push((tag, per_group, Some(u64::from(v)), None));
        }
    }
    let mut out = Vec::new();
    for (tag, per_group, groups, bytes) in wanted {
        let mut values = Vec::new();
        match (groups, bytes) {
            (Some(g), _) => {
                for _ in 0..(g * u64::from(per_group)).min(4096) {
                    let (v, next) = forward(b, at)?;
                    values.push(v);
                    at = next;
                }
            }
            (None, Some(n)) => {
                let stop = at.saturating_add(usize::try_from(n).ok()?).min(b.len());
                while at < stop {
                    let (v, next) = forward(b, at)?;
                    values.push(v);
                    at = next;
                }
            }
            _ => {}
        }
        out.push((tag, values));
    }
    Some(Entry { label, tags: out })
}
