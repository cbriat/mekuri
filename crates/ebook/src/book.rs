//! An EPUB read into what the layout needs: each page of its reading order as flow blocks, its
//! table of contents and its metadata.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use craft_epub::{Epub, TocEntry, dir_of, resolve};
use craft_flow::Flow;

use crate::EbookError;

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
}

/// The most content documents read; a spine longer than this is cut there.
const MAX_CHAPTERS: usize = 5_000;

pub(crate) fn read(bytes: &[u8]) -> Result<Book, EbookError> {
    let mut epub = Epub::open(bytes).map_err(|e| EbookError::NotEpub(e.to_string()))?;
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
    let title = epub.package.title.trim().to_string();
    let authors = epub.package.creators.iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    let epub = RefCell::new(epub);
    let pictures = RefCell::new(HashMap::<String, Option<Arc<Vec<u8>>>>::new());
    let mut chapters = Vec::new();
    for path in spine.into_iter().take(MAX_CHAPTERS) {
        let Some(page) = epub.borrow_mut().read(&path).map_err(|e| EbookError::NotEpub(e.to_string()))? else { continue };
        let html = crate::prepare::page(&decode(&page), &|href| {
            let css = epub.borrow_mut().read_href(&path, href).ok().flatten()?;
            Some(decode(&css))
        });
        let load = |src: &str| -> Option<Arc<Vec<u8>>> {
            let target = resolve(dir_of(&path), src);
            if let Some(known) = pictures.borrow().get(&target) {
                return known.clone();
            }
            let bytes = epub.borrow_mut().read(&target).ok().flatten().map(Arc::new);
            pictures.borrow_mut().insert(target, bytes.clone());
            bytes
        };
        let flow = craft_html::doc::parse_with(&html, &load);
        chapters.push(Chapter { path, flow });
    }
    if chapters.iter().all(|c| c.flow.blocks.is_empty()) {
        return Err(EbookError::Empty);
    }
    Ok(Book { title, authors, chapters, toc })
}

/// A content document or stylesheet as text: UTF-8 (what EPUB requires), a byte order mark
/// dropped, bytes that aren't UTF-8 replaced.
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
