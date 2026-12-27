//! LaTeX source ↔ PDF through SyncTeX: ⌘-click (Ctrl-click elsewhere) on a page opens the source
//! line that made it in the editor chosen in Preferences ▸ LaTeX; an editor's "show in PDF" opens
//! `file.pdf#src=LINE:source.tex`, which goes to that line's place and marks it.

use std::path::{Path, PathBuf};

use crate::PdfCraftApp;

/// The editor a source line opens in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceEditor {
    /// The first of VS Code, Zed and TeXstudio that is installed.
    #[default]
    Automatic,
    VsCode,
    Zed,
    TexStudio,
    /// `source_editor_command`, with `{file}` and `{line}` in it.
    Custom,
}

impl SourceEditor {
    pub const ALL: [SourceEditor; 5] =
        [SourceEditor::Automatic, SourceEditor::VsCode, SourceEditor::Zed, SourceEditor::TexStudio, SourceEditor::Custom];

    pub fn id(self) -> &'static str {
        match self {
            SourceEditor::Automatic => "automatic",
            SourceEditor::VsCode => "vscode",
            SourceEditor::Zed => "zed",
            SourceEditor::TexStudio => "texstudio",
            SourceEditor::Custom => "custom",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceEditor::Automatic => "Automatic",
            SourceEditor::VsCode => "VS Code",
            SourceEditor::Zed => "Zed",
            SourceEditor::TexStudio => "TeXstudio",
            SourceEditor::Custom => "Other",
        }
    }
}

/// A place in the PDF to show once its document is open: an editor's forward search.
pub(crate) struct PendingSource {
    pub pdf: String,
    pub page: usize,
    /// View space, points from the page's top-left corner.
    pub rect: [f32; 4],
}

/// `path#src=LINE:SOURCE` split into the PDF, the line and the source file.
pub(crate) fn source_fragment(path: &str) -> Option<(String, u32, String)> {
    let (pdf, fragment) = path.rsplit_once("#src=").or_else(|| path.rsplit_once("#src:"))?;
    let (line, source) = fragment.split_once(':')?;
    let line = line.trim().parse().ok()?;
    let source = source.trim();
    (!pdf.is_empty() && !source.is_empty()).then(|| (pdf.to_string(), line, source.to_string()))
}

impl PdfCraftApp {
    /// ⌘-click at `(x, y)` (view space) on page `page` of tab `index`: open the source line.
    pub(crate) fn show_source(&mut self, index: usize, page: usize, x: f32, y: f32) {
        let Some(id) = self.views.get(index).map(|v| v.id) else { return };
        match self.session.synctex_source(id, page, x, y) {
            Ok((file, line)) => {
                if let Err(e) = open_in_editor(self.source_editor, &self.source_editor_command, &file, line) {
                    self.notify_fmt("Couldn't open {file}, line {line}: {e}", &[("file", &file), ("line", &line.to_string()), ("e", &e)]);
                }
            }
            Err(e) => self.notify(e),
        }
    }

    /// An open request for `path#src=LINE:SOURCE`: the PDF opens (or comes to the front) and, once
    /// it shows, goes to the line's place and marks it. `None` when `path` names no source line.
    pub(crate) fn open_source_target(&mut self, path: &str) -> Option<crate::OpenOutcome> {
        let (pdf, line, source) = source_fragment(path)?;
        let pdf = absolute(&pdf);
        let source = absolute(&source);
        match self.session.synctex_place(&pdf, &source, line) {
            Ok((page, rect)) => {
                self.pending_source = Some(PendingSource { pdf: pdf.to_string_lossy().into_owned(), page, rect });
            }
            Err(e) => self.notify(e),
        }
        Some(self.open_path(&pdf.to_string_lossy()))
    }

    /// Go to a forward search's place once its document is open (each frame).
    pub(crate) fn apply_pending_source(&mut self) {
        let Some(pending) = &self.pending_source else { return };
        let Some(index) = self
            .views
            .iter()
            .position(|v| self.session.get(v.id).and_then(|d| d.path.as_deref()).is_some_and(|p| same_path(Path::new(p), Path::new(&pending.pdf))))
        else {
            return;
        };
        let Some(pending) = self.pending_source.take() else { return };
        self.active = Some(index);
        let Some(id) = self.views.get(index).map(|v| v.id) else { return };
        let (Some(view), Some(doc)) = (self.views.get_mut(index), self.session.get(id)) else { return };
        let Some(info) = doc.info.pages.get(pending.page) else { return };
        let [x0, y0, x1, y1] = pending.rect;
        let (a, b) = (info.view_to_user(x0, y0), info.view_to_user(x1, y1));
        let user = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
        // The line at the window's centre, then marked.
        view.centre_on(pending.page, pending.rect);
        view.flash = Some((pending.page, user, 0.0));
    }
}

fn absolute(path: &str) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path))
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Open line `line` of `file` in `editor`.
pub(crate) fn open_in_editor(editor: SourceEditor, custom: &str, file: &str, line: u32) -> Result<(), String> {
    let editor = match editor {
        SourceEditor::Automatic => installed().ok_or("no editor was found: choose one in Preferences ▸ LaTeX")?,
        other => other,
    };
    let (program, args): (PathBuf, Vec<String>) = match editor {
        SourceEditor::VsCode => return open_url(&format!("vscode://file{}:{line}", url_path(file))),
        SourceEditor::Zed => (find(ZED).ok_or("Zed isn't installed")?, vec![format!("{file}:{line}")]),
        SourceEditor::TexStudio => (find(TEXSTUDIO).ok_or("TeXstudio isn't installed")?, vec!["--line".into(), line.to_string(), file.to_string()]),
        SourceEditor::Custom => {
            let words = split_command(custom);
            let (first, rest) = words.split_first().ok_or("write the editor's command in Preferences ▸ LaTeX")?;
            let fill = |w: &String| w.replace("{file}", file).replace("{line}", &line.to_string());
            (PathBuf::from(fill(first)), rest.iter().map(fill).collect())
        }
        SourceEditor::Automatic => return Err("no editor was found".into()),
    };
    std::process::Command::new(&program).args(&args).spawn().map(|_| ()).map_err(|e| format!("{}: {e}", program.display()))
}

/// The first of VS Code, Zed and TeXstudio found on this computer.
fn installed() -> Option<SourceEditor> {
    if find(VSCODE).is_some() {
        Some(SourceEditor::VsCode)
    } else if find(ZED).is_some() {
        Some(SourceEditor::Zed)
    } else if find(TEXSTUDIO).is_some() {
        Some(SourceEditor::TexStudio)
    } else {
        None
    }
}

/// Where an editor's program may be: its macOS bundle, then the command on the usual paths.
struct Places {
    bundles: &'static [&'static str],
    inside: &'static str,
    commands: &'static [&'static str],
}

const VSCODE: Places = Places { bundles: &["Visual Studio Code.app"], inside: "Contents/Resources/app/bin/code", commands: &["code", "code.cmd"] };
const ZED: Places = Places { bundles: &["Zed.app"], inside: "Contents/MacOS/cli", commands: &["zed", "zeditor"] };
const TEXSTUDIO: Places = Places { bundles: &["texstudio"], inside: "Contents/MacOS/texstudio", commands: &["texstudio", "texstudio.exe"] };

fn find(places: Places) -> Option<PathBuf> {
    // macOS: the app bundle (by name, or by the start of it: TeXstudio's carries its version).
    for root in [PathBuf::from("/Applications"), std::env::home_dir().unwrap_or_default().join("Applications")] {
        if let Ok(entries) = std::fs::read_dir(&root) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                if places
                    .bundles
                    .iter()
                    .any(|b| name.starts_with(&b.to_ascii_lowercase().trim_end_matches(".app").to_string()) && name.ends_with(".app"))
                {
                    let program = e.path().join(places.inside);
                    if program.is_file() {
                        return Some(program);
                    }
                }
            }
        }
    }
    // Elsewhere, and command-line installs: the commands on PATH and where package managers put them.
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin", "/snap/bin"].map(PathBuf::from));
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    dirs.iter().flat_map(|d| places.commands.iter().map(move |c| d.join(c))).find(|p| p.is_file())
}

/// A path written into a `vscode://file…` address: forward slashes, spaces and `%` escaped.
fn url_path(file: &str) -> String {
    let file = file.replace('\\', "/");
    let file = if file.starts_with('/') { file } else { format!("/{file}") };
    file.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F")
}

/// Open `url` with the system (an editor's own address scheme).
fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// A command line split into words: spaces separate them, double or single quotes keep them.
fn split_command(s: &str) -> Vec<String> {
    let (mut words, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            (_, c) => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_fragments_and_commands_are_read() {
        assert_eq!(source_fragment("/doc/talk.pdf#src=12:/doc/talk.tex"), Some(("/doc/talk.pdf".into(), 12, "/doc/talk.tex".into())));
        assert_eq!(source_fragment("C:\\doc\\talk.pdf#src=3:C:\\doc\\a b.tex"), Some(("C:\\doc\\talk.pdf".into(), 3, "C:\\doc\\a b.tex".into())));
        assert_eq!(source_fragment("/doc/talk.pdf#page=3"), None);
        assert_eq!(source_fragment("/doc/talk.pdf#src=x:/a.tex"), None);
        assert_eq!(split_command(r#"subl "{file}:{line}" -w"#), ["subl", "{file}:{line}", "-w"]);
        assert_eq!(split_command("emacsclient +{line} '{file}'  "), ["emacsclient", "+{line}", "{file}"]);
        assert!(split_command("   ").is_empty());
        assert_eq!(url_path("/a b/c#1.tex"), "/a%20b/c%231.tex");
        assert_eq!(url_path("C:\\x\\y.tex"), "/C:/x/y.tex");
    }
}
