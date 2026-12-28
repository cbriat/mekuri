//! Page citations for models that have no citation feature of their own: the pages go out marked
//! (`<page n="3">…</page>`), the model is asked to cite as `[p. 3: "a short exact quote"]`, and
//! every quote is looked for in the page's text. A quote found on another page moves the citation
//! there; one found nowhere is kept but marked unchecked, so a made-up source shows as such.

use super::{AnswerPart, Citation};

/// How the model is asked to cite (part of the system prompt).
pub(crate) const HOW_TO_CITE: &str = "The document's pages are marked <page n=\"N\">…</page>. After each statement that relies on the document, \
cite its source as [p. N: \"a short quote copied exactly from page N\"], with the page number from the marker. \
Quote at most about fifteen words, exactly as the page has them.";

/// Text compared loosely: case, quote marks, dashes, spacing and words divided at line ends
/// don't matter.
pub(crate) fn loose(s: &str) -> String {
    let joined = s.replace("-\n", "").replace('\u{ad}', "");
    let mut out = String::with_capacity(joined.len());
    let mut space = false;
    for c in joined.chars() {
        let c = match c {
            '“' | '”' | '„' | '«' | '»' => '"',
            '‘' | '’' => '\'',
            '–' | '—' => '-',
            c => c,
        };
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// One citation as the model wrote it: the page (1-based) and the quote, if any.
#[derive(Debug, PartialEq)]
struct Written {
    page: usize,
    quote: Option<String>,
}

/// Parses a citation starting at `s[0] == '['`: `[p. 3]`, `[p. 3: "…"]`, `[pp. 3-4, "…"]`,
/// `[page 3: “…”]`. Returns it and its length in bytes.
fn citation_at(s: &str) -> Option<(Written, usize)> {
    let inner_end = s.find(']')?;
    let inner = &s[1..inner_end];
    let rest = inner.trim_start();
    let lower = rest.to_lowercase();
    let after = ["pages", "page", "pp.", "pp", "p."].iter().find_map(|w| lower.starts_with(w).then(|| &rest[w.len()..]))?;
    let after = after.trim_start();
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    let page: usize = digits.parse().ok()?;
    let mut tail = after[digits.len()..].trim_start();
    // A range ("3-4", "3–4"): cited by its first page.
    if let Some(t) = tail.strip_prefix('-').or_else(|| tail.strip_prefix('–')) {
        tail = t.trim_start().trim_start_matches(|c: char| c.is_ascii_digit()).trim_start();
    }
    let quote = match tail.strip_prefix(':').or_else(|| tail.strip_prefix(',')).map(str::trim) {
        None if tail.is_empty() => None,
        None => return None,
        Some(q) => {
            let q = q.trim_matches(|c| matches!(c, '"' | '“' | '”' | '\'' | '‘' | '’')).trim();
            (!q.is_empty()).then(|| q.to_string())
        }
    };
    Some((Written { page, quote }, inner_end + 1))
}

/// The answer cut into pieces, each with the citations written right after it, in order.
fn split(text: &str) -> Vec<(String, Vec<Written>)> {
    let mut parts: Vec<(String, Vec<Written>)> = Vec::new();
    let mut current = String::new();
    let mut cites: Vec<Written> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('[')
            && let Some((c, len)) = citation_at(rest)
        {
            cites.push(c);
            i += len;
            continue;
        }
        let Some(ch) = rest.chars().next() else { break };
        if !cites.is_empty() {
            parts.push((std::mem::take(&mut current), std::mem::take(&mut cites)));
        }
        current.push(ch);
        i += ch.len_utf8();
    }
    if !current.is_empty() || !cites.is_empty() {
        parts.push((current, cites));
    }
    parts
}

/// The answer's pieces with checked citations. `pages` are the document's pages, all of them,
/// by page index; a citation names a page by its 1-based number.
pub(crate) fn checked_parts(text: &str, pages: &[String]) -> Vec<AnswerPart> {
    let loose_pages: Vec<String> = pages.iter().map(|p| loose(p)).collect();
    split(text)
        .into_iter()
        .map(|(piece, written)| {
            let citations = written
                .into_iter()
                .filter_map(|w| {
                    let claimed = w.page.checked_sub(1)?;
                    let Some(quote) = w.quote else {
                        return (claimed < pages.len()).then_some(Citation { page: claimed, quote: String::new(), verified: false });
                    };
                    let q = loose(&quote);
                    let found = (!q.is_empty())
                        .then(|| {
                            if loose_pages.get(claimed).is_some_and(|p| p.contains(&q)) {
                                Some(claimed)
                            } else {
                                loose_pages.iter().position(|p| p.contains(&q))
                            }
                        })
                        .flatten();
                    match found {
                        Some(page) => Some(Citation { page, quote, verified: true }),
                        None => (claimed < pages.len()).then_some(Citation { page: claimed, quote, verified: false }),
                    }
                })
                .collect();
            AnswerPart { text: piece, citations }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<String> {
        vec!["Introduction to the topic.".into(), "The method con-\nverges in ten steps.".into(), "Results: errors fell by half.".into()]
    }

    #[test]
    fn a_quote_found_on_its_page_is_checked_and_one_found_elsewhere_moves_there() {
        let text = "It converges quickly [p. 2: \"method converges in ten steps\"]. Errors fell [p. 2: “errors fell by half”] and so on.";
        let parts = checked_parts(text, &pages());
        assert_eq!(parts[0].text, "It converges quickly ");
        assert_eq!(parts[0].citations, vec![Citation { page: 1, quote: "method converges in ten steps".into(), verified: true }]);
        assert_eq!(parts[1].citations[0].page, 2, "found on page 3, not 2");
        assert!(parts[1].citations[0].verified);
        assert_eq!(parts.iter().map(|p| p.text.as_str()).collect::<String>(), "It converges quickly . Errors fell  and so on.");
    }

    #[test]
    fn a_quote_the_document_does_not_have_stays_unchecked_and_brackets_that_are_not_citations_stay_text() {
        let parts = checked_parts("Claimed [p. 1: \"a sentence nobody wrote\"] here [see note] and [p. 9].", &pages());
        assert!(!parts[0].citations[0].verified);
        assert_eq!(parts[0].citations[0].page, 0);
        let all: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert!(all.contains("[see note]"), "{all}");
        assert!(parts.iter().all(|p| p.citations.iter().all(|c| c.page < 3)), "no page 9 in a three-page document");
    }
}
