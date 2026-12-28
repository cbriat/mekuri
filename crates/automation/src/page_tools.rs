//! Page tools that look at what pages show (Remove White Margins, blank and duplicate pages) and
//! that change page sizes and order (Resize Pages, Merge Front and Back Scans).

use pdfcraft_engine::page_scan::{self, PageLook, Scanner};

use super::error::{Result, ToolError, failed};
use super::json::Args;
use super::paths::read_input;
use super::{Arc, Automation, Edit, Value, json};

/// A paper size by name, as Print lists them ("A4", "US Letter"; "letter" and "legal" also do).
pub(crate) fn paper(name: &str) -> Option<(f64, f64)> {
    let want = name.trim().to_ascii_lowercase();
    let want = match want.as_str() {
        "letter" => "us letter".to_string(),
        "legal" => "us legal".to_string(),
        _ => want,
    };
    pdfcraft_engine::print::PAPERS.iter().find(|(n, _)| n.to_ascii_lowercase() == want).map(|(_, s)| *s)
}

impl Automation {
    /// The chosen pages (all when `pages` is omitted), 0-based.
    fn pages_or_all(&self, a: &Args) -> Result<Vec<usize>> {
        match a.opt_ints("pages")? {
            Some(_) => self.pages(a, "pages"),
            None => Ok((0..self.doc(a)?.info.pages.len()).collect()),
        }
    }

    fn scan(&self, a: &Args, pages: &[usize]) -> Result<Vec<PageLook>> {
        let mut scanner = Scanner::new(self.doc(a)?);
        pages.iter().map(|&p| scanner.look(p).map_err(|e| failed(format!("page {}: {e}", p + 1)))).collect()
    }

    fn tolerance(a: &Args) -> Result<f64> {
        match a.opt_num("tolerance")? {
            None => Ok(page_scan::BLANK_TOLERANCE),
            Some(t) if t.is_finite() && (0.0..=5.0).contains(&t) => Ok(t / 100.0),
            Some(t) => Err(ToolError::InvalidArgs(format!("tolerance is a percentage of the page between 0 and 5, not {t}"))),
        }
    }

    pub(crate) fn page_trim_margins(&mut self, a: &Args) -> Result<Value> {
        let pages = self.pages_or_all(a)?;
        let margin = a.opt_num("margin")?.unwrap_or(6.0);
        if !margin.is_finite() || !(0.0..=500.0).contains(&margin) {
            return Err(ToolError::InvalidArgs("margin must be between 0 and 500 points".into()));
        }
        let looks = self.scan(a, &pages)?;
        let crops = page_scan::margin_crops(&looks, margin);
        let empty: Vec<usize> = looks.iter().filter(|l| l.content.is_none()).map(|l| l.page + 1).collect();
        if crops.is_empty() {
            return Err(failed("the chosen pages show nothing to crop to"));
        }
        let n = crops.len();
        let mut out = self.apply(a, Edit::CropPagesTo { crops })?;
        out["cropped"] = json!(n);
        out["empty_pages"] = json!(empty);
        Ok(out)
    }

    pub(crate) fn page_resize(&mut self, a: &Args) -> Result<Value> {
        let pages = self.pages_or_all(a)?;
        let (width, height) = match (a.opt_str("size")?, a.opt_num("width")?, a.opt_num("height")?) {
            (Some(name), None, None) => paper(name).ok_or_else(|| ToolError::InvalidArgs(format!("unknown paper size {name:?}")))?,
            (None, Some(w), Some(h)) => (w, h),
            (None, None, None) => match a.opt_int("like_page")? {
                Some(p) => {
                    let page = self.doc(a)?.info.pages.get((p.max(1) - 1) as usize).ok_or_else(|| failed("like_page does not exist"))?;
                    (f64::from(page.width), f64::from(page.height))
                }
                None => return Err(ToolError::InvalidArgs("pass size, width and height, or like_page".into())),
            },
            _ => return Err(ToolError::InvalidArgs("pass either size or width and height, not both".into())),
        };
        let fit = match a.opt_str("fit")?.unwrap_or("scale") {
            "scale" => pdfcraft_engine::ResizeFit::Scale,
            "center" | "centre" => pdfcraft_engine::ResizeFit::Center,
            other => return Err(ToolError::InvalidArgs(format!("fit is scale or center, not {other:?}"))),
        };
        let match_orientation = a.opt_bool("match_orientation")?.unwrap_or(true);
        self.apply(a, Edit::ResizePages { pages, width, height, fit, match_orientation })
    }

    pub(crate) fn page_interleave(&mut self, a: &Args) -> Result<Value> {
        let reverse_backs = a.opt_bool("reverse_backs")?.unwrap_or(true);
        let n = self.doc(a)?.info.pages.len();
        let (backs, backs_at) = match (a.opt_str("backs_path")?, a.opt_int("backs_from")?) {
            (Some(p), None) => {
                let path = self.resolve(p, false)?;
                let bytes = read_input(&path)?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (Some((name, Arc::new(bytes))), n)
            }
            (None, Some(first)) if first >= 2 && (first as usize) <= n => (None, first as usize - 1),
            (None, Some(_)) => return Err(ToolError::InvalidArgs(format!("backs_from must be a page between 2 and {n}"))),
            // The second half of the document, the fronts' half rounded up.
            (None, None) if n >= 2 => (None, n.div_ceil(2)),
            (None, None) => return Err(failed("merging needs at least two pages")),
            (Some(_), Some(_)) => return Err(ToolError::InvalidArgs("pass backs_path or backs_from, not both".into())),
        };
        self.apply(a, Edit::InterleavePages { backs, backs_at, reverse_backs })
    }

    pub(crate) fn page_find_blank(&mut self, a: &Args) -> Result<Value> {
        let pages = self.pages_or_all(a)?;
        let tolerance = Self::tolerance(a)?;
        let looks = self.scan(a, &pages)?;
        let blank: Vec<usize> = looks.iter().filter(|l| page_scan::is_blank(l, tolerance)).map(|l| l.page).collect();
        let listed: Vec<usize> = blank.iter().map(|p| p + 1).collect();
        if !a.opt_bool("delete")?.unwrap_or(false) || blank.is_empty() {
            return Ok(json!({ "blank_pages": listed }));
        }
        if blank.len() == self.doc(a)?.info.pages.len() {
            return Err(failed("every page is blank: a document must keep at least one page"));
        }
        let mut out = self.apply(a, Edit::DeletePages { pages: blank })?;
        out["blank_pages"] = json!(listed);
        out["deleted"] = json!(listed.len());
        Ok(out)
    }

    pub(crate) fn page_find_duplicates(&mut self, a: &Args) -> Result<Value> {
        let pages = self.pages_or_all(a)?;
        let looks = self.scan(a, &pages)?;
        let groups = page_scan::duplicate_groups(&looks, page_scan::BLANK_TOLERANCE);
        let listed: Vec<Vec<usize>> = groups.iter().map(|g| g.iter().map(|p| p + 1).collect()).collect();
        if !a.opt_bool("delete")?.unwrap_or(false) || groups.is_empty() {
            return Ok(json!({ "groups": listed }));
        }
        // The first page of each group stays.
        let extra: Vec<usize> = groups.iter().flat_map(|g| g.iter().skip(1).copied()).collect();
        let n = extra.len();
        let mut out = self.apply(a, Edit::DeletePages { pages: extra })?;
        out["groups"] = json!(listed);
        out["deleted"] = json!(n);
        Ok(out)
    }

    /// For `doc_split` with `blank_pages: true`: where the parts start and the blank pages left out.
    pub(crate) fn blank_split(&self, id: pdfcraft_engine::DocId, a: &Args) -> Result<(Vec<usize>, Vec<usize>)> {
        let doc = self.session.get(id).ok_or_else(|| failed("the document is not open"))?;
        let mut scanner = Scanner::new(doc);
        let looks: Vec<PageLook> =
            (0..doc.info.pages.len()).map(|p| scanner.look(p).map_err(|e| failed(format!("page {}: {e}", p + 1)))).collect::<Result<_>>()?;
        Ok(page_scan::blank_page_splits(&looks, Self::tolerance(a)?))
    }
}
