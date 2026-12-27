//! The Palm database a Kindle book is stored in, and its text: records, the trailing entries
//! each text record may end with, and PalmDOC compression. Read from the MobileRead wiki's
//! descriptions of the PDB, PalmDOC and MOBI formats. Every read is bounded; damaged data is an
//! error or is cut short, never a panic.

use crate::EbookError;

pub(crate) fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The records of a Palm database.
pub(crate) struct Pdb<'a> {
    data: &'a [u8],
    starts: Vec<usize>,
}

impl<'a> Pdb<'a> {
    pub(crate) fn parse(data: &'a [u8]) -> Result<Self, EbookError> {
        let bad = || EbookError::NotEbook("its record list is damaged".into());
        let count = usize::from(be16(data, 76).ok_or_else(bad)?);
        let mut starts = Vec::with_capacity(count);
        for i in 0..count {
            let at = be32(data, 78 + 8 * i).ok_or_else(bad)? as usize;
            if at > data.len() || starts.last().is_some_and(|&s| at < s) {
                return Err(bad());
            }
            starts.push(at);
        }
        Ok(Self { data, starts })
    }

    /// Record `i`, from its offset to the next record's (or the end of the file).
    pub(crate) fn record(&self, i: usize) -> Option<&'a [u8]> {
        let start = *self.starts.get(i)?;
        let end = self.starts.get(i + 1).copied().unwrap_or(self.data.len());
        self.data.get(start..end)
    }
}

/// Whether `bytes` is a Mobipocket or Kindle book (`BOOKMOBI` in the database header).
pub(crate) fn is_mobi(bytes: &[u8]) -> bool {
    bytes.get(60..68) == Some(b"BOOKMOBI".as_slice())
}

/// A text record without the trailing entries `flags` (the MOBI header's extra record data flags)
/// say it ends with: the highest flag's entry is last, each sized by a backward-encoded number at
/// the end; the multibyte overlap (flag 1) comes first, just after the text.
pub(crate) fn strip_trailing(record: &[u8], flags: u16) -> &[u8] {
    let mut end = record.len();
    for bit in (1..16).rev() {
        if flags & (1 << bit) == 0 {
            continue;
        }
        let mut size = 0usize;
        for k in 0..4 {
            let Some(&c) = end.checked_sub(1 + k).and_then(|i| record.get(i)) else { break };
            size |= usize::from(c & 0x7F) << (7 * k);
            if c & 0x80 != 0 {
                break;
            }
        }
        end = end.saturating_sub(size);
    }
    if flags & 1 != 0
        && let Some(&c) = end.checked_sub(1).and_then(|i| record.get(i))
    {
        end = end.saturating_sub(usize::from(c & 3) + 1);
    }
    &record[..end]
}

/// PalmDOC (LZ77) `input` decoded onto `out`, which holds the record's text so far (copies reach
/// back into it). Never more than `limit` bytes are added.
pub(crate) fn palmdoc(input: &[u8], out: &mut Vec<u8>, limit: usize) {
    let start = out.len();
    let mut i = 0;
    while let Some(&c) = input.get(i) {
        if out.len() - start >= limit {
            return;
        }
        i += 1;
        match c {
            0x01..=0x08 => {
                let n = usize::from(c);
                let end = (i + n).min(input.len());
                out.extend_from_slice(&input[i..end]);
                i = end;
            }
            0x00 | 0x09..=0x7F => out.push(c),
            0x80..=0xBF => {
                let Some(&d) = input.get(i) else { return };
                i += 1;
                let v = (usize::from(c & 0x3F) << 8) | usize::from(d);
                let (distance, length) = (v >> 3, (v & 7) + 3);
                // A copy reaches back within this record's text only.
                if distance == 0 || distance > out.len() - start {
                    return;
                }
                for _ in 0..length {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
            }
            _ => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palmdoc_literals_runs_pairs_and_spaces() {
        // "ab", run "cd", a space pair for " x", then a copy of 3 bytes (length code 0) from 4 back.
        let mut out = Vec::new();
        let pair = 0x8000u16 | (4 << 3);
        palmdoc(&[b'a', b'b', 0x02, b'c', b'd', 0xF8, (pair >> 8) as u8, pair as u8], &mut out, 4096);
        assert_eq!(out, b"abcd xcd ");
        // Damaged: a copy from before the start, a run past the end.
        let mut out = Vec::new();
        palmdoc(&[0x80, 0x18], &mut out, 4096);
        palmdoc(&[0x08, b'z'], &mut out, 4096);
        assert_eq!(out, b"z");
    }

    #[test]
    fn trailing_entries_come_off_the_end() {
        // Text, a multibyte overlap of one byte (flag 1), and an entry of 3 bytes (flag 2).
        let record = [b'h', b'i', 0xC3, 0x01, 0xAA, 0xBB, 0x83];
        assert_eq!(strip_trailing(&record, 0b11), b"hi");
        assert_eq!(strip_trailing(&record[..4], 0b01), b"hi");
        assert!(strip_trailing(&[0xFF], 0xFFFF).is_empty());
    }
}
