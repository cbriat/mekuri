//! SyncTeX: from a place on a PDF page to the line of the LaTeX source that made it, and back.
//!
//! TeX engines run with `-synctex=1` write `name.synctex.gz` (or `name.synctex`) beside
//! `name.pdf`: a header naming each input file by a number (`Input:3:/path/chapter.tex`), then
//! per page (`{3` … `}3`) the boxes and points TeX placed, each with its input, line and place:
//! `(3,12:x,y:W,H,D` an hbox, `[` a vbox, `h`/`v` empty boxes, `x`, `k`, `g`, `$` points (a
//! kern, glue, math…). Places are TeX scaled points from the page's top-left corner, times `Unit`
//! and `Magnification`/1000. Read from files TeX wrote; every read is bounded and damaged input is
//! skipped, never a panic.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest SyncTeX file read, decompressed.
const MAX_BYTES: u64 = 512 << 20;

/// One box or point, in points (1/72 in) from the page's top-left corner.
#[derive(Clone, Copy, Debug)]
struct Record {
    /// `(` `h` boxes are lines of text; `[` `v` boxes hold them; the rest are points.
    kind: u8,
    tag: u32,
    line: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    depth: f32,
}

impl Record {
    fn is_line_box(&self) -> bool {
        matches!(self.kind, b'(' | b'h')
    }
}

/// A PDF's SyncTeX data.
#[derive(Debug, Default)]
pub struct SyncTex {
    inputs: HashMap<u32, String>,
    /// Page `n` (from 0)'s records.
    pages: Vec<Vec<Record>>,
}

/// The SyncTeX file beside `pdf`, if there is one.
pub fn file_for(pdf: &Path) -> Option<PathBuf> {
    let stem = pdf.file_stem()?.to_str()?;
    let dir = pdf.parent()?;
    [format!("{stem}.synctex.gz"), format!("{stem}.synctex")].into_iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

impl SyncTex {
    /// Read `path` (gzip-compressed or not).
    pub fn read(path: &Path) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let mut text = Vec::new();
        if path.extension().is_some_and(|e| e == "gz") {
            flate2::read::GzDecoder::new(file).take(MAX_BYTES).read_to_end(&mut text)?;
        } else {
            file.take(MAX_BYTES).read_to_end(&mut text)?;
        }
        Ok(Self::parse(&String::from_utf8_lossy(&text)))
    }

    pub fn parse(text: &str) -> Self {
        let mut out = SyncTex::default();
        let (mut unit, mut magnification, mut x_offset, mut y_offset) = (1.0_f64, 1000.0_f64, 0.0_f64, 0.0_f64);
        let mut page: Option<usize> = None;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("Input:") {
                if let Some((tag, path)) = rest.split_once(':')
                    && let Ok(tag) = tag.parse()
                {
                    out.inputs.insert(tag, path.to_string());
                }
                continue;
            }
            let number = |s: &str| s.trim().parse::<f64>().ok();
            if let Some(v) = line.strip_prefix("Unit:").and_then(number) {
                unit = v;
            } else if let Some(v) = line.strip_prefix("Magnification:").and_then(number) {
                magnification = v;
            } else if let Some(v) = line.strip_prefix("X Offset:").and_then(number) {
                x_offset = v;
            } else if let Some(v) = line.strip_prefix("Y Offset:").and_then(number) {
                y_offset = v;
            }
            let Some(&kind) = line.as_bytes().first() else { continue };
            match kind {
                b'{' => {
                    page = line[1..].trim().parse::<usize>().ok().and_then(|p| p.checked_sub(1)).filter(|p| *p < 100_000);
                    if let Some(p) = page
                        && out.pages.len() <= p
                    {
                        out.pages.resize_with(p + 1, Vec::new);
                    }
                }
                b'}' => page = None,
                b'(' | b'[' | b'h' | b'v' | b'x' | b'k' | b'g' | b'$' => {
                    let (Some(p), Some(r)) = (page, record(kind, &line[1..])) else { continue };
                    // Scaled points to PDF points: 65536 sp a TeX point, 72.27 TeX points an inch.
                    let k = (unit * magnification / 1000.0 / 65536.0 * 72.0 / 72.27) as f32;
                    let scaled = Record {
                        x: (r.x + x_offset as f32) * k,
                        y: (r.y + y_offset as f32) * k,
                        width: r.width * k,
                        height: r.height * k,
                        depth: r.depth * k,
                        ..r
                    };
                    if let Some(records) = out.pages.get_mut(p) {
                        records.push(scaled);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The source file and line that made the point `(x, y)` (points from the top-left corner) of
    /// page `page` (from 0): the line of text there, else the nearest one.
    pub fn source_at(&self, page: usize, x: f32, y: f32) -> Option<(String, u32)> {
        let records = self.pages.get(page)?;
        // The smallest line of text around the point, a little slack around its box.
        let slack = 1.5;
        let around = records
            .iter()
            .filter(|r| {
                r.is_line_box() && x >= r.x - slack && x <= r.x + r.width + slack && y >= r.y - r.height - slack && y <= r.y + r.depth + slack
            })
            .min_by(|a, b| (a.width * (a.height + a.depth)).total_cmp(&(b.width * (b.height + b.depth))));
        // The nearest box otherwise, rows before columns.
        let row = around.or_else(|| records.iter().filter(|r| r.is_line_box()).min_by(|a, b| distance(a, x, y).total_cmp(&distance(b, x, y))));
        // On that row, the last point at or before the pointer names the line best (a paragraph's
        // line boxes all name its first source line).
        let best = match row {
            Some(row) => records
                .iter()
                .filter(|r| {
                    !matches!(r.kind, b'(' | b'[' | b'h' | b'v') && (r.y - row.y).abs() < 0.5 && r.x >= row.x - 0.5 && r.x <= row.x + row.width + 0.5
                })
                .filter(|r| r.x <= x + 0.5)
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .unwrap_or(row),
            None => records.iter().min_by(|a, b| distance(a, x, y).total_cmp(&distance(b, x, y)))?,
        };
        Some((self.inputs.get(&best.tag)?.clone(), best.line))
    }

    /// Where line `line` of `file` is: the first page that shows it (from 0) and the area of its
    /// text there, `[x0, y0, x1, y1]` in points from the top-left corner. A line that made nothing
    /// (a blank one, a comment) goes to the next line that did.
    pub fn place_of(&self, file: &Path, line: u32) -> Option<(usize, [f32; 4])> {
        let tags: Vec<u32> = self.inputs.iter().filter(|(_, p)| same_file(Path::new(p), file)).map(|(t, _)| *t).collect();
        if tags.is_empty() {
            return None;
        }
        let lines = self.pages.iter().flatten().filter(|r| tags.contains(&r.tag)).map(|r| r.line);
        let target = lines.clone().filter(|&l| l >= line).min().or_else(|| lines.max())?;
        for (p, records) in self.pages.iter().enumerate() {
            let hits: Vec<&Record> = records.iter().filter(|r| tags.contains(&r.tag) && r.line == target).collect();
            if hits.is_empty() {
                continue;
            }
            let boxes: Vec<&&Record> = hits.iter().filter(|r| r.is_line_box() && r.width > 0.0).collect();
            let rect = if boxes.is_empty() {
                let (x0, x1) = hits.iter().fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r.x), b.max(r.x)));
                let y = hits[0].y;
                [x0, y - 9.0, x1.max(x0 + 20.0), y + 3.0]
            } else {
                boxes.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, r| {
                    [a[0].min(r.x), a[1].min(r.y - r.height), a[2].max(r.x + r.width), a[3].max(r.y + r.depth)]
                })
            };
            return Some((p, rect));
        }
        None
    }
}

/// Distance from `(x, y)` to `r`'s box, rows counting four times columns.
fn distance(r: &Record, x: f32, y: f32) -> f32 {
    let dx = if x < r.x {
        r.x - x
    } else if x > r.x + r.width {
        x - r.x - r.width
    } else {
        0.0
    };
    let dy = if y < r.y - r.height {
        r.y - r.height - y
    } else if y > r.y + r.depth {
        y - r.y - r.depth
    } else {
        0.0
    };
    dy * 4.0 + dx
}

/// `tag,line[,column]:x,y[:W,H,D]` read; numbers in scaled points.
fn record(kind: u8, body: &str) -> Option<Record> {
    let mut parts = body.split(':');
    let mut source = parts.next()?.split(',');
    let tag = source.next()?.parse().ok()?;
    let line = source.next()?.parse().ok()?;
    let mut at = parts.next()?.split(',');
    let x = at.next()?.parse().ok()?;
    let y = at.next()?.parse().ok()?;
    let mut size = parts.next().map(|s| s.split(',').map(|v| v.parse::<f32>().unwrap_or(0.0)).collect::<Vec<_>>()).unwrap_or_default();
    // A kern's one number is its width.
    size.resize(3, 0.0);
    Some(Record { kind, tag, line, x, y, width: size[0], height: size[1], depth: size[2] })
}

impl SyncTex {
    /// The sources where the project is now: TeX records where they were when it ran, and the
    /// project may have been moved or copied since (or TeX recorded a relative path). An input is
    /// looked for below `dir`, the PDF's folder, by the longest end of its path that is there
    /// (`/old/book/chapters/one.tex` → `<dir>/chapters/one.tex`, else `<dir>/one.tex`), and kept
    /// as recorded when there is none there (a PDF built into a folder of its own, a class file).
    pub fn relocate(&mut self, dir: &Path) {
        for path in self.inputs.values_mut() {
            let recorded = PathBuf::from(path.as_str());
            if recorded.starts_with(dir) && recorded.exists() {
                continue;
            }
            let parts: Vec<_> =
                normal(&recorded).components().filter(|c| matches!(c, std::path::Component::Normal(_))).map(|c| c.as_os_str().to_owned()).collect();
            let found = (0..parts.len()).map(|k| parts[k..].iter().fold(dir.to_path_buf(), |p, c| p.join(c))).find(|p| p.is_file());
            if let Some(found) = found {
                *path = found.to_string_lossy().into_owned();
            }
        }
    }
}

/// Whether `a` and `b` name the same file: the same path once `.` and links are resolved, or (when
/// either can't be) the same path written out.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => normal(a) == normal(b),
    }
}

fn normal(p: &Path) -> PathBuf {
    p.components().filter(|c| !matches!(c, std::path::Component::CurDir)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page as TeX writes it: a vbox holding two lines of `main.tex` (lines 5 and 7) and one of
    /// `part.tex` (line 2), at 1 inch = 4736286 sp from the left.
    const SAMPLE: &str = "SyncTeX Version:1\nInput:1:/doc/./main.tex\nInput:2:/doc/./part.tex\nOutput:pdf\nMagnification:1000\nUnit:1\nX Offset:0\nY Offset:0\nContent:\n{1\n[1,3:4736286,4736286:30000000,40000000,0\n(1,5:4736286,9000000:30000000,655360,131072\nx1,5:4736286,9000000\ng1,5:8000000,9000000\n)\n(1,7:4736286,11000000:30000000,655360,131072\nx1,7:4736286,11000000\n)\n(2,2:4736286,13000000:30000000,655360,131072\nx2,2:4736286,13000000\n)\n]\n}1\n{2\n(1,9:4736286,9000000:30000000,655360,131072\nx1,9:4736286,9000000\n)\n}2\n";

    #[test]
    fn a_moved_project_finds_its_sources_beside_the_pdf() {
        let dir = std::env::temp_dir().join(format!("mekuri-synctex-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        std::fs::write(dir.join("part.tex"), "x").unwrap();
        let mut tex = SyncTex::parse(SAMPLE);
        assert!(tex.place_of(&dir.join("main.tex"), 5).is_none(), "recorded where it was built");
        tex.relocate(&dir);
        assert_eq!(tex.place_of(&dir.join("main.tex"), 5).map(|(p, _)| p), Some(0));
        let (file, line) = tex.source_at(0, pt(4736286.0) + 5.0, pt(13000000.0) - 2.0).unwrap();
        assert!(Path::new(&file).starts_with(&dir) && file.ends_with("part.tex") && line == 2, "{file}:{line}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn pt(sp: f32) -> f32 {
        sp / 65536.0 * 72.0 / 72.27
    }

    #[test]
    fn a_click_finds_the_line_that_made_it() {
        let s = SyncTex::parse(SAMPLE);
        assert_eq!(s.source_at(0, pt(6_000_000.0), pt(8_900_000.0)), Some(("/doc/./main.tex".to_string(), 5)));
        assert_eq!(s.source_at(0, pt(6_000_000.0), pt(10_900_000.0)), Some(("/doc/./main.tex".to_string(), 7)));
        assert_eq!(s.source_at(0, pt(6_000_000.0), pt(12_900_000.0)), Some(("/doc/./part.tex".to_string(), 2)));
        // Between lines and beside the text: the nearest line.
        assert_eq!(s.source_at(0, 5.0, pt(13_100_000.0)).map(|(_, l)| l), Some(2));
        assert_eq!(s.source_at(1, pt(6_000_000.0), pt(9_000_000.0)).map(|(_, l)| l), Some(9));
        assert_eq!(s.source_at(7, 10.0, 10.0), None);
    }

    #[test]
    fn a_source_line_finds_its_page_and_text() {
        let s = SyncTex::parse(SAMPLE);
        let (page, rect) = s.place_of(Path::new("/doc/main.tex"), 7).unwrap();
        assert_eq!(page, 0);
        assert!(rect[1] < pt(11_000_000.0) && rect[3] > pt(11_000_000.0), "the area holds line 7's baseline: {rect:?}");
        assert_eq!(s.place_of(Path::new("/doc/main.tex"), 8).map(|(p, _)| p), Some(1), "a line that made nothing: the next one");
        assert_eq!(s.place_of(Path::new("/doc/part.tex"), 1).map(|(p, _)| p), Some(0));
        assert_eq!(s.place_of(Path::new("/elsewhere/main.tex"), 5), None);
    }

    #[test]
    fn damaged_files_read_without_panicking() {
        for text in ["", "{", "{999999999999\n(1,2:3", "(1,2:3,4:5\n{1\n(x,y:z\n(1,2:3,4:5,6,7,8,9\n}1", "Input:1\nInput:x:y\n{0\n(1,1:0,0:0,0,0\n"] {
            let s = SyncTex::parse(text);
            let _ = s.source_at(0, 1.0, 1.0);
            let _ = s.place_of(Path::new("/a.tex"), 1);
        }
    }
}
