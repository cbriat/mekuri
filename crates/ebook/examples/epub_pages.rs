//! Lays an EPUB out and writes the PDF and some pages as PNG, to look at the layout:
//! `cargo run --release -p pdfcraft-ebook --example epub_pages -- book.epub out-dir [text size] [page…]`

use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(book), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: epub_pages book.epub out-dir [text size] [page…]");
        std::process::exit(2);
    };
    let size = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(pdfcraft_ebook::DEFAULT_TEXT_SIZE);
    let pages: Vec<usize> = args.iter().skip(3).filter_map(|s| s.parse().ok()).collect();
    let bytes = std::fs::read(book).expect("read the book");
    let started = std::time::Instant::now();
    let pdf = match pdfcraft_ebook::ebook_to_pdf(&bytes, &pdfcraft_ebook::Settings { text_size: size }) {
        Ok(pdf) => pdf,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let out = std::path::Path::new(out);
    std::fs::create_dir_all(out).expect("make the output folder");
    std::fs::write(out.join("book.pdf"), &pdf).expect("write the PDF");
    let pdf = Arc::new(pdf);
    let info = pdfcraft_render::inspect(pdf.clone(), None).expect("inspect");
    println!("{} pages, {} KB, laid out in {} ms", info.pages.len(), pdf.len() / 1024, started.elapsed().as_millis());
    let inside = info.links.iter().filter(|l| matches!(l.target, pdfcraft_render::LinkTarget::Page(..))).count();
    println!("title {:?}, author {:?}; {} links ({inside} inside the book); outline:", info.title, info.author, info.links.len());
    for o in info.outline.iter().take(6) {
        println!("  {} -> page {:?}", o.title, o.page.map(|p| p + 1));
    }
    let mut r = pdfcraft_render::PageRenderer::new(pdf, Default::default());
    for page in pages {
        let p = r.render(pdfcraft_render::RenderRequest { page: page.saturating_sub(1), scale: 2.0, ..Default::default() });
        if let Some(e) = p.error {
            eprintln!("page {page}: {e}");
            continue;
        }
        image::RgbaImage::from_raw(p.width, p.height, p.rgba.to_vec())
            .expect("pixels")
            .save(out.join(format!("page-{page:04}.png")))
            .expect("write the PNG");
    }
}
