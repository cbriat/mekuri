//! An EPUB read into what the layout needs: each page of its reading order as flow blocks, its
//! table of contents and its metadata.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use craft_epub::{Epub, TocEntry, dir_of, resolve};
use craft_flow::Flow;

use crate::EbookError;
use crate::font_faces::{FontFace, deobfuscate, font_faces};
use crate::fonts::Program;

/// One content document of the reading order.
pub(crate) struct Chapter {
    /// Its path in the archive, which links name.
    pub path: String,
    pub flow: Flow,
}

pub(crate) struct Book {
    pub title: String,
    pub authors: Vec<String>,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocEntry>,
    /// The `dc:language` (`en`, `ja`…), which picks hyphenation and the CJK face.
    pub language: Option<String>,
    /// The fonts the book's stylesheets name in `@font-face` rules.
    pub fonts: Vec<Program>,
}

/// The most content documents read; a spine longer than this is cut there.
const MAX_CHAPTERS: usize = 5_000;

pub(crate) fn read(bytes: &[u8]) -> Result<Book, EbookError> {
    let mut epub = Epub::open(bytes).map_err(|e| EbookError::NotEbook(e.to_string()))?;
    if epub.package.pre_paginated {
        return Err(EbookError::FixedLayout);
    }
    let spine: Vec<String> = epub.package.spine_paths().map(str::to_string).collect();
    // Fonts are only obfuscated; anything else encrypted, a page above all, is DRM.
    let encrypted = epub.encryption().unwrap_or_default();
    if encrypted.iter().any(|e| !e.is_font_obfuscation()) {
        return Err(EbookError::Drm);
    }
    let toc = epub.toc().unwrap_or_default();
    let language = epub.package.language.clone();
    let identifier = epub.package.identifier.clone().unwrap_or_default();
    let faces: RefCell<Vec<(String, FontFace)>> = RefCell::new(Vec::new());
    let title = epub.package.title.trim().to_string();
    let authors = epub.package.creators.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    let epub = RefCell::new(epub);
    let pictures = RefCell::new(HashMap::<String, Option<Arc<Vec<u8>>>>::new());
    let mut chapters = Vec::new();
    for path in spine.into_iter().take(MAX_CHAPTERS) {
        let Some(page) = epub.borrow_mut().read(&path).map_err(|e| EbookError::NotEbook(e.to_string()))? else { continue };
        let css = |href: &str| -> Option<String> {
            let css = decode(&epub.borrow_mut().read_href(&path, href).ok().flatten()?);
            let sheet = resolve(dir_of(&path), href);
            faces.borrow_mut().extend(font_faces(&css).into_iter().map(|f| (dir_of(&sheet).to_string(), f)));
            Some(css)
        };
        let load = |src: &str| -> Option<Arc<Vec<u8>>> {
            let target = resolve(dir_of(&path), src);
            if let Some(known) = pictures.borrow().get(&target) {
                return known.clone();
            }
            let bytes = epub.borrow_mut().read(&target).ok().flatten().map(Arc::new);
            pictures.borrow_mut().insert(target, bytes.clone());
            bytes
        };
        let page = decode(&page);
        // Rules in the page's own `<style>`.
        faces.borrow_mut().extend(font_faces(&page).into_iter().map(|f| (dir_of(&path).to_string(), f)));
        let chapter = chapter(path.clone(), &page, &css, &load);
        chapters.push(chapter);
    }
    if chapters.iter().all(|c| c.flow.blocks.is_empty()) {
        return Err(EbookError::Empty);
    }
    let fonts = own_fonts(&mut epub.borrow_mut(), faces.into_inner(), &encrypted, &identifier);
    Ok(Book { title, authors, chapters, toc, language, fonts })
}

/// The most bytes of the book's own fonts read.
const MAX_FONT_BYTES: usize = 96 << 20;

/// The files of `faces` (each with the directory its references are relative to), read once
/// each and de-obfuscated where `encrypted` lists them.
fn own_fonts(epub: &mut Epub, faces: Vec<(String, FontFace)>, encrypted: &[craft_epub::Encrypted], identifier: &str) -> Vec<Program> {
    let mut programs = Vec::new();
    let mut read: HashMap<String, Option<Arc<Vec<u8>>>> = HashMap::new();
    let mut total = 0usize;
    let mut seen = std::collections::HashSet::new();
    for (dir, face) in faces {
        for src in &face.sources {
            let target = resolve(&dir, src.split(['?', '#']).next().unwrap_or(src));
            if !seen.insert((face.family.to_ascii_lowercase(), face.bold, face.italic, target.clone())) {
                break;
            }
            let bytes = read
                .entry(target.clone())
                .or_insert_with(|| {
                    let bytes = epub.read(&target).ok().flatten()?;
                    if total.saturating_add(bytes.len()) > MAX_FONT_BYTES {
                        return None;
                    }
                    total += bytes.len();
                    let bytes = match encrypted.iter().find(|e| e.path == target) {
                        Some(e) => deobfuscate(bytes, &e.algorithm, identifier)?,
                        None => bytes,
                    };
                    Program::usable(&bytes).then(|| Arc::new(bytes))
                })
                .clone();
            if let Some(bytes) = bytes {
                programs.push(Program {
                    family: face.family.clone(),
                    bold: face.bold,
                    italic: face.italic,
                    bytes: std::borrow::Cow::Owned(bytes.to_vec()),
                });
                break;
            }
        }
    }
    programs
}

/// One content document read into the flow model: `css` gives the stylesheets its `<link>`s name
/// and `pictures` the bytes of the pictures it shows, by the references written in it.
pub(crate) fn chapter(path: String, html: &str, css: &dyn Fn(&str) -> Option<String>, pictures: &dyn Fn(&str) -> Option<Arc<Vec<u8>>>) -> Chapter {
    let html = crate::prepare::page(html, css);
    Chapter { path, flow: craft_html::doc::parse_with(&html, pictures) }
}

/// A content document or stylesheet as text: UTF-8 (what EPUB requires), a byte order mark
/// dropped, bytes that aren't UTF-8 replaced.
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
