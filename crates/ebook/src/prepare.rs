//! An EPUB content document made ready for the HTML importer, which reads `style` elements but
//! not linked stylesheets, makes link targets only of `a` elements, and draws no SVG:
//!
//! - each `<link rel="stylesheet">`'s CSS is put in a `<style>` element;
//! - an element with an `id` gets an `<a id>` of the same name, which links and the table of
//!   contents can land on (notes are `<aside id>`, `<p id>`, `<li id>`; chapters `<h2 id>`);
//! - an `<svg>` showing a picture (a cover, as EPUB tools write it) becomes an `<img>`.
//!
//! Everything else is copied as it stands. The scan is linear and never panics: text that isn't
//! a tag is copied, and a tag that never closes runs to the end.

/// Tags whose `id` anchor goes before them: an `a` inside them would not be where the importer
/// reads text (tables, lists), or they have no content (pictures, rules).
const ANCHOR_BEFORE: &[&str] = &["table", "thead", "tbody", "tfoot", "tr", "ul", "ol", "dl", "img", "hr", "br", "col", "colgroup", "svg"];

/// Tags whose `id` nothing links to in a book.
const NO_ANCHOR: &[&str] = &["a", "html", "head", "title", "meta", "link", "style", "script", "base"];

/// `html` ready for the importer; `stylesheet` gives the CSS a `<link href>` names.
pub(crate) fn page(html: &str, stylesheet: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(html.len() + html.len() / 8);
    let mut css = String::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        rest = &rest[lt..];
        // Comments, CDATA, doctype and processing instructions: copied whole.
        if let Some(special) = special_end(rest) {
            out.push_str(&rest[..special]);
            rest = &rest[special..];
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[..end];
        rest = &rest[end..];
        let Some(name) = tag_name(tag) else {
            out.push_str(tag);
            continue;
        };
        // What reading systems never show: `hidden` elements, and the navigation that lists the
        // printed edition's pages or the book's landmarks.
        if !tag.starts_with("</") && !tag.ends_with("/>") && unseen(&name, tag) {
            rest = &rest[element_end(rest, &name)..];
            continue;
        }
        match name.as_str() {
            "link" => {
                let sheet = attr(tag, "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")));
                if sheet && let Some(text) = attr(tag, "href").and_then(|h| stylesheet(&h)) {
                    css.push_str(&text);
                    css.push('\n');
                }
            }
            "svg" if !tag.starts_with("</") => {
                let close = rest.find("</svg").map_or(rest.len(), |i| i + tag_end(&rest[i..]));
                let inner = &rest[..close];
                rest = &rest[close..];
                anchor(&mut out, tag);
                if let Some(src) = svg_picture(inner) {
                    out.push_str("<img src=\"");
                    out.push_str(&craft_html::escape_dq(&src));
                    out.push_str("\"/>");
                }
            }
            _ if tag.starts_with("</") => out.push_str(tag),
            n if ANCHOR_BEFORE.contains(&n) => {
                anchor(&mut out, tag);
                out.push_str(tag);
            }
            n => {
                out.push_str(tag);
                if !NO_ANCHOR.contains(&n) {
                    anchor(&mut out, tag);
                }
            }
        }
    }
    out.push_str(rest);
    if css.is_empty() {
        return out;
    }
    let style = format!("<style>\n{}\n</style>", css.replace("</", "<\\/"));
    match out.find("</head>").or_else(|| out.find("</HEAD>")) {
        Some(i) => out.insert_str(i, &style),
        None => out.insert_str(0, &style),
    }
    out
}

/// Whether the element `tag` starts is one reading systems don't show.
fn unseen(name: &str, tag: &str) -> bool {
    if attr(tag, "hidden").is_some() {
        return true;
    }
    name == "nav"
        && attr(tag, "epub:type")
            .or_else(|| attr(tag, "role"))
            .is_some_and(|t| t.split_whitespace().any(|w| matches!(w, "page-list" | "landmarks" | "doc-pagelist")))
}

/// The length of `rest` up to the end of the element named `name` whose start tag came just
/// before it: past its matching end tag, counting same-named elements opened inside.
fn element_end(rest: &str, name: &str) -> usize {
    let mut depth = 1usize;
    let mut at = 0;
    while let Some(lt) = rest[at..].find('<') {
        let start = at + lt;
        let len = tag_end(&rest[start..]);
        let tag = &rest[start..start + len];
        if tag_name(tag).as_deref() == Some(name) {
            if tag.starts_with("</") {
                depth -= 1;
                if depth == 0 {
                    return start + len;
                }
            } else if !tag.ends_with("/>") {
                depth += 1;
            }
        }
        at = start + len.max(1);
    }
    rest.len()
}

/// An empty `<a id>` named as `tag`'s `id`, if it has one.
fn anchor(out: &mut String, tag: &str) {
    if let Some(id) = attr(tag, "id").filter(|id| !id.is_empty()) {
        out.push_str("<a id=\"");
        out.push_str(&craft_html::escape_dq(&id));
        out.push_str("\"></a>");
    }
}

/// The picture an `<svg>` element shows: its `<image>`'s `xlink:href` or `href`.
fn svg_picture(inner: &str) -> Option<String> {
    let at = inner.find("<image")?;
    let tag = &inner[at..at + tag_end(&inner[at..])];
    attr(tag, "xlink:href").or_else(|| attr(tag, "href")).filter(|s| !s.is_empty())
}

/// For `s` starting `<!--`, `<![CDATA[`, `<!` or `<?`: the length of that construct.
fn special_end(s: &str) -> Option<usize> {
    let close = |open: &str, close: &str| s.starts_with(open).then(|| s[open.len()..].find(close).map_or(s.len(), |i| open.len() + i + close.len()));
    close("<!--", "-->").or_else(|| close("<![CDATA[", "]]>")).or_else(|| close("<!", ">")).or_else(|| close("<?", ">"))
}

/// The length of the tag `s` starts with, up to its `>` outside quotes (the whole of `s` when
/// it never closes).
fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

/// The lower-case element name of a start or end tag; `None` when `tag` isn't one.
fn tag_name(tag: &str) -> Option<String> {
    let body = tag.strip_prefix("</").or_else(|| tag.strip_prefix('<'))?;
    let name: String = body.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_')).collect();
    // `epub:switch` and the like keep their prefix; `svg:svg` is read as `svg`.
    let name = name.strip_prefix("svg:").unwrap_or(&name).to_ascii_lowercase();
    (!name.is_empty() && name.starts_with(|c: char| c.is_ascii_alphabetic())).then_some(name)
}

/// The value of attribute `name` in `tag`, character references decoded.
fn attr(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.strip_prefix('<')?.trim_start_matches(|c: char| !c.is_whitespace() && c != '>' && c != '/');
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() || rest.starts_with('>') {
            return None;
        }
        let key_len = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len());
        let key = &rest[..key_len];
        rest = rest[key_len..].trim_start();
        let value = if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (value, len) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let inner = &after[1..];
                    let end = inner.find(q).unwrap_or(inner.len());
                    (&inner[..end], (end + 2).min(after.len()))
                }
                _ => {
                    let end = after.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(after.len());
                    (&after[..end], end)
                }
            };
            rest = &after[len..];
            Some(value)
        } else {
            None
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(craft_html::unescape_attr(value.unwrap_or("")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::page;

    #[test]
    fn stylesheets_ids_and_svg_covers_are_made_ready() {
        let html = r#"<?xml version="1.0"?><!DOCTYPE html><html><head><link rel="stylesheet" href="s.css"/></head>
<body id="b"><h2 id="ch1">One</h2><p id="n1">Note &amp; more</p><table id="t"><tr><td>x</td></tr></table>
<svg xmlns:xlink="http://www.w3.org/1999/xlink"><image xlink:href="cover.jpg"/></svg><!-- <p id="no"> --></body></html>"#;
        let out = page(html, &|href| (href == "s.css").then(|| ".i { font-style: italic }".to_string()));
        assert!(out.contains("<style>") && out.contains("font-style: italic"), "{out}");
        assert!(out.find("<style>") < out.find("</head>"), "the CSS is in the head");
        assert!(out.contains(r#"<h2 id="ch1"><a id="ch1"></a>"#));
        assert!(out.contains(r#"<p id="n1"><a id="n1"></a>Note &amp; more"#));
        assert!(out.contains(r#"<a id="t"></a><table id="t">"#), "a table's anchor goes before it");
        assert!(out.contains(r#"<img src="cover.jpg"/>"#) && !out.contains("<svg"), "{out}");
        assert!(out.contains(r#"<!-- <p id="no"> -->"#) && !out.contains(r#"<a id="no">"#), "comments are copied as they are");
    }

    #[test]
    fn what_reading_systems_hide_is_left_out() {
        let html = r#"<body><nav epub:type="toc"><ol><li>One</li></ol></nav><nav epub:type="page-list" hidden=""><ol><li><a href="p.xhtml#p4">4</a></li></ol></nav><nav epub:type="landmarks"><ol><li>Cover</li></ol></nav><div hidden="hidden"><div>x</div>y</div><p>Shown</p></body>"#;
        let out = page(html, &|_| None);
        assert!(out.contains("One") && out.contains("Shown"), "{out}");
        assert!(!out.contains("p4") && !out.contains("Cover") && !out.contains(">y<") && !out.contains(">x<"), "{out}");
    }

    #[test]
    fn broken_markup_is_copied_without_panicking() {
        for html in [
            "<p id=\"x",
            "<",
            "<svg><image href='a.png'",
            "<!-- never closed",
            "<a href=x>é</a><p id=é>é",
            "\u{1F600}<p id='q'>",
            "<div hidden><p>never closed",
            "<nav epub:type='landmarks'>",
        ] {
            let _ = page(html, &|_| None);
        }
        assert!(page("<p id='é'>é</p>", &|_| None).contains(r#"<a id="é"></a>"#));
    }
}
