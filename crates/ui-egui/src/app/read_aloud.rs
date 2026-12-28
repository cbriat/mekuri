//! View ▸ Read aloud: the system's own voice reads the text of the pages, from the current one
//! on, one page at a time, turning to each as it starts it; Stop reading ends it.
//!
//! The text goes to the platform's speech program on its standard input: `say` on macOS,
//! `spd-say` (or `espeak-ng`) on Linux, and Windows' speech synthesizer through PowerShell.
//! Nothing leaves the computer.

#[cfg(not(target_arch = "wasm32"))]
use std::io::Write as _;
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, Command, Stdio};

use pdfcraft_engine::DocId;

use crate::PdfCraftApp;

/// Reading in progress: the document, the page being read, and the speech program reading it.
pub(crate) struct Reading {
    doc: DocId,
    page: usize,
    #[cfg(not(target_arch = "wasm32"))]
    child: Child,
}

impl Drop for Reading {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The speech program and its arguments for this platform; it reads the text from its input.
#[cfg(not(target_arch = "wasm32"))]
fn speech_command() -> Option<Vec<String>> {
    let found = |name: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(name).is_file() || d.join(format!("{name}.exe")).is_file()))
    };
    if cfg!(target_os = "macos") {
        return Some(vec!["say".into()]);
    }
    if cfg!(target_os = "windows") {
        return Some(vec![
            "powershell".into(),
            "-NoProfile".into(),
            "-Command".into(),
            "Add-Type -AssemblyName System.Speech; (New-Object System.Speech.Synthesis.SpeechSynthesizer).Speak([Console]::In.ReadToEnd())".into(),
        ]);
    }
    if found("spd-say") {
        // -e reads the text from standard input; -w waits until it is spoken.
        return Some(vec!["spd-say".into(), "-e".into(), "-w".into()]);
    }
    if found("espeak-ng") {
        return Some(vec!["espeak-ng".into(), "--stdin".into()]);
    }
    None
}

impl PdfCraftApp {
    /// Whether the pages are being read aloud now.
    pub fn reading_aloud(&self) -> bool {
        self.reading.is_some()
    }

    /// View ▸ Read aloud: start at the current page of the active document.
    pub(crate) fn read_aloud(&mut self) {
        let Some((i, id)) = self.active_ids() else { return };
        let page = self.views[i].current;
        self.reading = None;
        self.read_page(id, page);
    }

    pub(crate) fn stop_reading(&mut self) {
        self.reading = None;
    }

    /// The text of `page`, as it reads (lines joined, words divided at line ends kept whole).
    fn page_words(&self, id: DocId, page: usize) -> Option<String> {
        let doc = self.session.get(id)?;
        let config = self.session.render_config(id).unwrap_or_default();
        let mut r = pdfcraft_render::PageRenderer::new(doc.bytes.clone(), config);
        let out = r.render(pdfcraft_render::RenderRequest { page, kind: pdfcraft_render::RequestKind::Text, scale: 1.0, ..Default::default() });
        let text = out.text?.plain_text();
        Some(text.replace("-\n", "").replace('\n', " "))
    }

    /// Read `page` of `id`, or the next page that has text; past the last page, stop.
    fn read_page(&mut self, id: DocId, mut page: usize) {
        let count = self.session.get(id).map_or(0, |d| d.info.pages.len());
        while page < count {
            let Some(text) = self.page_words(id, page).filter(|t| !t.trim().is_empty()) else {
                page += 1;
                continue;
            };
            if let Some(v) = self.views.iter_mut().find(|v| v.id == id) {
                v.go_to_page(page);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let Some(command) = self.speech_override.clone().or_else(speech_command) else {
                    self.notify_tr("No speech program was found: install speech-dispatcher or espeak-ng");
                    return;
                };
                let started = Command::new(&command[0]).args(&command[1..]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                let mut child = match started {
                    Ok(c) => c,
                    Err(e) => {
                        self.notify_fmt("Couldn't start reading aloud: {e}", &[("e", &e.to_string())]);
                        return;
                    }
                };
                // The program reads until the input closes: write it all and close it.
                if let Some(mut input) = child.stdin.take() {
                    let _ = input.write_all(text.as_bytes());
                }
                self.reading = Some(Reading { doc: id, page, child });
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = text;
                self.notify_tr("Reading aloud isn't available in the browser");
            }
            return;
        }
        self.reading = None;
    }

    /// Once a page has been read, go on with the next one.
    pub(crate) fn poll_reading(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(r) = self.reading.as_mut() else { return };
            match r.child.try_wait() {
                Ok(None) => {
                    if let Some(ctx) = &self.ctx {
                        ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    }
                }
                Ok(Some(status)) => {
                    let (doc, page) = (r.doc, r.page);
                    self.reading = None;
                    if status.success() && self.session.get(doc).is_some() {
                        self.read_page(doc, page + 1);
                    }
                }
                Err(_) => self.reading = None,
            }
        }
    }
}
