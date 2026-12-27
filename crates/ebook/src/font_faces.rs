//! The fonts an EPUB carries: its stylesheets' `@font-face` rules (family, weight, style and the
//! file), and the files read back as they were before font obfuscation (EPUB's IDPF algorithm and
//! Adobe's both XOR the first bytes with a key made from the book's identifier).

use sha1::{Digest as _, Sha1};

/// One `@font-face` rule: the family it names, its style, and its file's references as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FontFace {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// `url(...)` references of `src`, TrueType and OpenType first.
    pub sources: Vec<String>,
}

/// The most rules read from one stylesheet.
const MAX_RULES: usize = 256;

/// The `@font-face` rules of `css`.
pub(crate) fn font_faces(css: &str) -> Vec<FontFace> {
    let css = without_comments(css);
    let mut out = Vec::new();
    let mut rest = css.as_str();
    while let Some(at) = find_ascii_ci(rest, "@font-face") {
        rest = &rest[at + "@font-face".len()..];
        let Some(open) = rest.find('{') else { break };
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
        let body = &rest[open + 1..close];
        rest = &rest[close.min(rest.len())..];
        let mut face = FontFace { family: String::new(), bold: false, italic: false, sources: Vec::new() };
        for decl in body.split(';') {
            let Some((name, value)) = decl.split_once(':') else { continue };
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "font-family" => face.family = value.trim_matches(['"', '\'']).trim().to_string(),
                "font-weight" => {
                    let v = value.to_ascii_lowercase();
                    face.bold = v == "bold" || v == "bolder" || v.parse::<u32>().is_ok_and(|w| w >= 600);
                }
                "font-style" => face.italic = matches!(value.to_ascii_lowercase().as_str(), "italic" | "oblique"),
                "src" => face.sources = sources(value),
                _ => {}
            }
        }
        if !face.family.is_empty() && !face.sources.is_empty() {
            out.push(face);
        }
        if out.len() >= MAX_RULES {
            break;
        }
    }
    out
}

/// The `url(...)` references of a `src` value, the formats a PDF can embed (TrueType, OpenType)
/// before the others.
fn sources(value: &str) -> Vec<String> {
    let mut found: Vec<(bool, String)> = Vec::new();
    for part in value.split(',') {
        let Some(at) = find_ascii_ci(part, "url(") else { continue };
        let inner = &part[at + 4..];
        let end = inner.find(')').unwrap_or(inner.len());
        let url = inner[..end].trim().trim_matches(['"', '\'']).trim().to_string();
        if url.is_empty() || url.starts_with("data:") {
            continue;
        }
        let lower = part.to_ascii_lowercase();
        let path = url.to_ascii_lowercase();
        let embeddable = lower.contains("truetype") || lower.contains("opentype") || path.ends_with(".ttf") || path.ends_with(".otf");
        found.push((!embeddable, url));
    }
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().map(|(_, u)| u).collect()
}

fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..].find("*/").map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

fn find_ascii_ci(hay: &str, needle: &str) -> Option<usize> {
    hay.as_bytes().windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// A font file read back from its obfuscated form: `algorithm` is the `EncryptionMethod` URI and
/// `identifier` the book's unique identifier. `None` when the algorithm is unknown or the key
/// can't be made.
pub(crate) fn deobfuscate(mut bytes: Vec<u8>, algorithm: &str, identifier: &str) -> Option<Vec<u8>> {
    let (key, span): (Vec<u8>, usize) = match algorithm {
        "http://www.idpf.org/2008/embedding" => {
            let id: String = identifier.chars().filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n')).collect();
            (Sha1::digest(id.as_bytes()).to_vec(), 1040)
        }
        "http://ns.adobe.com/pdf/enc#RC" => {
            let hex: String =
                identifier.trim().trim_start_matches("urn:").trim_start_matches("uuid:").chars().filter(char::is_ascii_hexdigit).collect();
            if hex.len() != 32 {
                return None;
            }
            let key = (0..16).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect::<Option<Vec<u8>>>()?;
            (key, 1024)
        }
        _ => return None,
    };
    for (i, b) in bytes.iter_mut().take(span).enumerate() {
        *b ^= key[i % key.len()];
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_face_rules_give_family_style_and_the_embeddable_file_first() {
        let css = "/* @font-face { font-family: Gone; src: url(gone.ttf) } */\n\
                   p { font-family: Body }\n\
                   @font-face { font-family: \"Body Serif\"; font-weight: 700; font-style: italic;\n\
                     src: url('fonts/body.woff') format('woff'), url(fonts/body.otf) format('opentype') }\n\
                   @FONT-FACE { font-family: NoFile; }";
        let faces = font_faces(css);
        assert_eq!(faces.len(), 1, "{faces:?}");
        let f = &faces[0];
        assert!(f.family == "Body Serif" && f.bold && f.italic);
        assert_eq!(f.sources.first().map(String::as_str), Some("fonts/body.otf"));
    }

    #[test]
    fn obfuscation_is_undone_by_doing_it_again() {
        let font: Vec<u8> = (0..2000u32).map(|i| (i % 251) as u8).collect();
        for (algorithm, id) in [
            ("http://www.idpf.org/2008/embedding", "urn:isbn: 978 0000"),
            ("http://ns.adobe.com/pdf/enc#RC", "urn:uuid:12345678-9abc-def0-1234-56789abcdef0"),
        ] {
            let hidden = deobfuscate(font.clone(), algorithm, id).unwrap_or_default();
            assert_ne!(hidden, font, "{algorithm}");
            assert_eq!(hidden[1100..], font[1100..], "only the first bytes are changed");
            assert_eq!(deobfuscate(hidden, algorithm, id), Some(font.clone()), "{algorithm}");
        }
        assert_eq!(deobfuscate(font.clone(), "http://www.w3.org/2001/04/xmlenc#aes256-cbc", "x"), None);
    }
}
