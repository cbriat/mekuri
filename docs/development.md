# Developing PdfCraft

Working instructions for agents and contributors are in `AGENTS.md` and `CLAUDE.md`. This page
collects what the desktop app reads from its environment and where it writes its diagnostics.

## Low-disk Cargo profile

When local build storage is constrained, select the opt-in `low-disk` profile explicitly:

```sh
cargo build --profile low-disk -p pdfcraft-cli
cargo test --profile low-disk -p pdfcraft-cos --lib
```

The profile inherits the normal development settings, including debug assertions, overflow
checks and line-table-only debug information, and disables incremental compilation for this
profile only. Ordinary `cargo build` and `cargo test` keep incremental compilation.

The development profile itself keeps only line tables for workspace code and no debug information
for dependencies. Backtraces show file and line numbers but no local variables or parameters; for
full debug information in workspace code (for a debugger), build with
`CARGO_PROFILE_DEV_DEBUG=true`.

Cargo stores custom-profile artifacts separately under `target/low-disk`. Switching between the
normal and low-disk profiles can therefore leave both sets of artifacts on disk. To remove only
the low-disk artifacts, run `cargo clean --profile low-disk`.

Building PdfCraft requires Rust 1.95 or later: the UI crate and its `egui` and `craft-ui`
dependencies need it, and the workspace `rust-version` states the same minimum.

## Annotation tool pin

The annotation quick bar's **Keep tool selected** pin is a shared preference, stored as the
boolean `comment_tool_pinned`. It survives application restarts, including when switched off.
Startup uses Select; the remembered pin applies when an annotation tool is picked. Older settings
without the key keep the default one-shot behavior. Non-boolean values are ignored, preserving
the current choice and the other valid settings.

The existing opt-in UI control channel uses the same preference:

```sh
pdfcraft-cli ui --control /path/to/control.json set key=comment-tool-pinned value=true
pdfcraft-cli ui --control /path/to/control.json state
```

`ui.state.comment_tool_pinned` reports the boolean. `ui.set` accepts `true` or `false` and refuses
other values before changing the preference. This changes interface settings only.

## Interface appearance

Display theme saves System, Light or Dark separately from the palette currently drawn. New
installations still default to Light. System follows native appearance events on macOS and
Windows. The native window keeps its inherited appearance in every mode; both egui style branches
use the selected application palette, so desktop changes cannot override a manual choice.

On Linux the native app starts an XDG Settings portal subscription when System is first selected.
It reads `org.freedesktop.appearance` / `color-scheme`, where numeric `1` requests Dark, `2` requests
Light, and `0` means no preference. When that states no preference or is missing, it falls back to
`org.gnome.desktop.interface` / `color-scheme` (`prefer-dark`, `prefer-light`, `default`), which
XFCE's portal answers instead of the freedesktop namespace; KDE answers only the freedesktop one. The subscription is installed before the initial read. Initial
results and later `SettingChanged` signals wake an idle window. There is no periodic desktop
polling, and signals received in a manual mode update the cache without requesting frames.

System falls back to Light if no appearance is available, including an absent portal, an
unsupported appearance backend, no preference, an unknown value or a failed connection. This
does not rewrite the saved System choice. The watcher cancels when its window closes; it does not
reconnect after a session-bus disconnection. Headless UI contexts use their supplied egui input and
do not contact a desktop session bus. Page and document colours retain their existing behavior.


## Logs

The desktop app writes its `log` records to standard error and to `logs/pdfcraft.log` in its
data folder: Linux and FreeBSD `~/.local/share/pdfcraft/logs/` (or
`$XDG_DATA_HOME/pdfcraft/logs/`), macOS `~/Library/Application Support/PdfCraft/logs/`, Windows
`%APPDATA%\PdfCraft\data\logs\`. In portable mode (a `portable.txt` file next to the executable, as
the Windows portable zip ships) the settings folder is `PdfCraftData\` beside the executable, and
crash recovery and new digital IDs go there too. A start from a desktop menu, Finder or the Start
menu has no terminal, so this file is what to attach to a bug report: a failed autosave, a page that
would not render, a render worker that could not start and the report of an internal error all land
there.
Each launch moves the previous log to `pdfcraft.1.log` (and that one to `pdfcraft.2.log`), so the
log of a run that crashed survives the next start. The file stops growing at 16 MiB. `--version`
writes no file.

By default PdfCraft's own crates (`pdfcraft*`) log at `info` and everything else at `warn`.
`RUST_LOG` replaces that with env_logger-style directives, for example `RUST_LOG=debug`,
`RUST_LOG=warn,pdfcraft_render=trace` or `RUST_LOG=info,wgpu_core=warn`; a directive ending in `*`
covers every target starting with it (`pdfcraft*=debug`). The logger is
`apps/pdfcraft/src/logging.rs`. It never records the control-channel token or document passwords.

## GPU surface limits

The desktop renderer enables the selected adapter's supported 2D texture extent, while keeping
egui-wgpu's other device requirements. Restored windows on mixed-DPI monitors can exceed its
default 8192-pixel extent even when the GPU supports a larger surface (#577). The enabled extent
never exceeds the adapter's capability. A window larger than even that (restored at another
monitor's scale, or stretched across monitors) gets a surface fitted within the limit and is drawn
at a correspondingly lower scale instead of panicking in `Surface::configure` (vendored egui-wgpu,
`surface_fit`; see `vendor/README.md`). On DX12, PdfCraft's Windows default, the surface is
stretched over the window: softer, but complete and lined up with the pointer. wgpu's GL backend
copies it unscaled into a corner of the window instead.

For blurry or incorrectly scaled UI reports, attach `pdfcraft.log`. Look for the successful
startup `renderer:` line, which records the wgpu adapter, device type, backend and enabled texture
limit, or the OpenGL renderer. Also look for the `drawing it at … and scaling it up` warning: it
means PdfCraft hit the surface-size safety fallback and rendered below the physical window size, so
softness is expected.

## Renderer fallback

PdfCraft draws with wgpu, and starts again with eframe's own OpenGL renderer (glow) when wgpu fails
before the app is created: no adapter, no device, or a window surface the device can't configure.
The last of these was a panic, not an error, because wgpu's default error handler panics and
eframe configures the surface before any app code runs; a 2015 Intel GPU whose driver timed out in
`Surface::configure` on wgpu's GL backend closed PdfCraft at launch (#519). Vendored egui-wgpu
configures a new window's surface inside `winit::catch_errors` and returns a validation,
out-of-memory or internal error as `WgpuError::ConfigureSurface` (see `vendor/README.md`). Still a
panic, as upstream: an error in a later reconfigure (resizing, a lost surface); a device lost
during that first configure (wgpu reports it only to a callback, so the first frame panics, after
the app has started); and a window shown at zero size, which is first configured on resize. If
OpenGL can't start either, PdfCraft exits with both errors in the log. The fallback is logged at
`error`, with the wgpu error. Renderer resource creation now uses the same scopes and returns
`WgpuError::CreateRenderer` before the app is created, so a rejected `egui_pipeline` can also
reach this retry instead of the uncaptured-error panic handler. This does not fix the failing
driver's shader compilation, and explicit `PDFCRAFT_RENDERER=wgpu` still disables the retry.
`PDFCRAFT_RENDERER` skips it or chooses OpenGL from the start.

## Preferences

Linux and FreeBSD store `app.ron` in `$XDG_CONFIG_HOME/pdfcraft/`, or
`~/.config/pdfcraft/` when that variable is unset, empty or relative. This follows the
[XDG Base Directory Specification](https://specifications.freedesktop.org/basedir/latest/).
On first launch after upgrading, existing `app.ron` preferences are copied from the old
data folder without replacing an existing configuration file. The old copy is retained;
logs, crash recovery and digital IDs stay in their data locations. If migration fails,
the app logs the failure and continues using the original preferences folder.
The existing PrintCraft-to-PdfCraft migration runs first. macOS, Windows and portable
copies retain their current preferences locations.

File ▸ History (⌘Y) keeps every document opened in `history.json`, beside `app.ron` (on macOS
`~/Library/Application Support/PdfCraft/`). It is plain JSON meant to be edited by hand:
`{"version": 1, "entries": [{"path", "name", "opened" (RFC 3339), "page" (from 1)}]}`, newest
first, at most 10,000 entries. Every change reads the file again first, so hand edits and other
windows' entries are kept; a file that can't be read is never written over, and the History
window says what is wrong with it.

## Windows and tabs

Each window is a process of its own. A tab dragged out of a window and let go over another
PdfCraft window moves there; let go anywhere else, it opens in a new window (`--new-window
--no-reopen --window-at X,Y --page N <file>`). The tab menu's Move to New Window does the
latter. Only a tab whose file holds all its changes moves. Windows find each other through
`<pid>.sock` and `<pid>.json` in a folder only the user can reach: `$TMPDIR/pdfcraft-windows`
on macOS, `$XDG_RUNTIME_DIR/pdfcraft/windows` on Linux and the BSDs. On Windows, tabs always
move to a new window.

## Presenter screen

View ▸ Presenter screen (⇧⌘L / Ctrl+Shift+L) shows the slides full screen in a window of their own and, in the app's window, a console with the current and next slides, speaker notes, the elapsed time, the time on the slide, the time left (when a talk length is set) and the clock. On macOS the slides go to the display the app's window isn't on (Core Graphics lists the displays); with one display, or on Windows and Linux, the slides open as a window to move to the projector and fill with Fill the screen. Swap displays puts the slides on the display the console is on and moves the console's window to the other one, for when the system chose the other way round. The mouse wheel turns the slides over the console's slides and in the slides window (a notch a slide, a trackpad swipe one), and scrolls the notes over them. Keys, in either window: → ↓ Space Page Down N forward, ← ↑ Page Up P Backspace back, Home and End, digits and Enter to go to a slide, B and W for a black or white screen, G for every slide, Esc to close one thing at a time and then end.

Speaker notes are kept beside the PDF in plain text, `talk.pdf` → `talk.notes.md`: a `## Page N` heading (N from 1) starts a page's notes. A page without notes shows those of the page before it with the same label, so a LaTeX Beamer slide's steps share its notes. The file is written a second after typing stops and read again when an editor changes it. Pages twice as wide as a slide (Beamer's `show notes on second screen=right`) show their left half to the audience and their right half in the console; the console's Notes on the page menu picks the half, or none.

## MOBI and AZW3 books

`crates/ebook/src/mobi/` reads Mobipocket and KF8 books into the same chapters of HTML an EPUB gives,
then the EPUB layout sets them. `pdb.rs` reads the Palm database, strips each text record's trailing
entries and undoes PalmDOC compression (HUFF/CDIC is refused); `index.rs` reads `INDX` indexes. MOBI 6
`filepos` links and the NCX offsets become `<a id="fpN">` anchors in the one text. KF8 files are
rebuilt from the SKEL and FRAG indexes (each fragment inserted at its label's position, counted from
its skeleton's start), stylesheets come from the FDST flows, and `kindle:pos:fid:…:off:…` links become
anchors in the right file. Record-0 fields used for KF8 (not on the MobileRead wiki, read from books):
0xC0 FDST, 0xF4 NCX, 0xF8 FRAG, 0xFC SKEL index; an index's CNCX record count is at INDX offset 52.
Free test books: Project Gutenberg offers most titles as `.kindle.images` (MOBI) and `.kf8.images`
(AZW3). The tests build their own books byte by byte (`crates/ebook/src/mobi/tests.rs`).

## EPUB books

`crates/ebook` lays an EPUB out into 5.5 × 8.5 in pages in memory (a PDF that is never saved): the
package through `craft-epub`, each page's XHTML through `craft-html`'s importer into the flow model
after `prepare.rs` inlines linked stylesheets, makes `id`s into link targets, turns SVG covers into
pictures and drops what reading systems hide (page lists, landmarks, `hidden`). `layout.rs` sets it in
the standard Times and Courier faces (Inter for letters WinAnsiEncoding lacks), `pdf.rs` writes links
and the outline. The engine lays EPUB bytes out wherever a document opens (`prepare_open`) and keeps
the book in `Document::book`; the document is read-only like DjVu. View ▸ Books ▸ text size
(`view.book_text_*`, `set_option book_text_size`) lays open books out again; the size is saved with
the preferences, as is View ▸ Books ▸ Show books as two-page spreads (`view.book_spreads`,
`set_option book_spreads true|false`).

Typesetting: English words are hyphenated at line ends with craft-text's bundled dictionary and
patterns (public domain and CC0); no other language's patterns are compiled in, because hypher's
pattern licences (LPPL, MPL and others) are not all on the allowlist, so a book in another language
is not hyphenated. `font_faces.rs` reads the stylesheets' `@font-face` rules and the font files
they name (EPUB font obfuscation, IDPF and Adobe, undone); `fonts::Faces` holds those that
`pdfcraft_fonts::embedding` can embed (TrueType or OpenType that allow it; WOFF is not read), and
styles a font lacks are drawn over it (bold stroked, italic slanted). Chinese, Japanese and Korean
text breaks between letters, not before closing marks and small kana; its letters are drawn with a
craft-fonts face, so only a build with `CRAFT_FONTS_DIR` (or a book carrying its own CJK font)
shows them: otherwise they are measured as full-width letters and drawn as `?`. Release builds have
them: `.github/workflows/build.yml` checks craft-fonts out at a pinned commit and builds with
`CRAFT_FONTS_DIR` and `CRAFT_FONTS_REQUIRED=1`; for the macOS DMG, clone it beside the repository
(`git clone https://github.com/storytold/craft-fonts ../craft-fonts`, the same commit) and build
with `CRAFT_FONTS_DIR=$PWD/../craft-fonts CRAFT_FONTS_REQUIRED=1`. The packagers copy each
embedded font's licence into the package (`packaging/font-licences.sh`).

## Highlights in books and DjVu

Edit ▸ Highlight selection (`read.highlight`) and Edit ▸ Highlights… (`read.highlights`) work on
documents read as they are (ebooks, DjVu) that have a file. `persist/highlights.rs` keeps each
highlight as its quote with some text before and after, its page and the page count then, in
`<file>.highlights.json`; `app/highlights.rs` finds them again on the pages shown (the best context
match near the page expected), so they survive a new layout at another text size. Export writes
`<file>.highlights.md`.

## SyncTeX

`crates/engine/src/synctex.rs` reads `<pdf>.synctex.gz` (or `.synctex`) beside the PDF: records of
boxes per page, in sp from the page's top-left. ⌘-click on a page (Select or Hand tool) looks up the
closest record and opens its source line in the editor chosen in Preferences ▸ LaTeX
(`set_option source_editor automatic|vscode|zed|texstudio|custom`, `set_option
source_editor_command '<cmd> {file} {line}'`). Forward search: opening `file.pdf#src=LINE:SOURCE`
(the app's argument, or a peer hand-off to the window already open on macOS) shows the place that
line made and flashes it.

## Library

`crates/engine/src/library.rs` scans the library folders (hidden folders skipped, at most 50,000
files) and keeps an index in the per-user data folder (`…/Mekuri/Library`): `index.tsv` (path,
size, time changed, title, pages), `covers/<key>.png` and `text/<key>.txt` (the pages' text,
separated by form feeds), `<key>` a hash of the path. A file whose size or time changed is indexed
again; one gone from the folders leaves the index. Search folds case and white space and reads the
text files. File ▸ Library… (`file.library`) brings the index up to date on a thread of its own;
`set_option library_folders <paths as in PATH>` and `set_option library_index <folder>` set the
folders and the index folder from automation. The folders are saved with the preferences.

## Presenter aids and rehearsal

`presenter/aids.rs`: the laser, pen strokes and zoom region are kept as fractions of the slide, so
the console's slide and the audience's agree, and drawn over the slides window after the page (the
zoom from the page's raster). `presenter/rehearsal.rs`: Rehearse counts the time on each slide while
the timer runs and writes `<pdf>.rehearsal.json` (pages from 1) when it stops or the talk ends; the
console shows each slide's time against it, and ahead or behind. To look at a layout: `cargo run --release -p pdfcraft-ebook --example epub_pages --
book.epub out-dir 11 1 2 3` writes the PDF and those pages as PNG.

## Page tools

`pdfcraft_engine::page_scan` draws each page once at half a pixel per point and takes from that one
raster where the content is (Remove white margins), how much ink there is (blank pages, split at blank
pages) and a 48 × 64 grid of greys (duplicate pages). The interface scans on a thread and keeps the
result for the document's current edit generation. Resize Pages and Merge Front and Back Scans are
`pdfcraft_organize::resize`: resizing wraps the page content in one `cm` and moves annotations and
every explicit destination to the page with it.

## Spelling, read aloud and Ask

- Spelling is `craft-proof` (`pdfcraft_engine::spelling`, `ui-egui/src/spell.rs`). Without
  `CRAFT_I18N_DIR` English uses the built-in public-domain Moby list; with it, SCOWL. Words added from
  the right-click menu go to `dictionary.txt` beside the app's data.
- Read aloud pipes each page's text to `say` (macOS), `spd-say` or `espeak-ng` (Linux), or Windows'
  speech synthesizer through PowerShell. Tests set `speech_override`.
- Ask about this document (`pdfcraft_engine::ask`, `ui-egui/src/workflows/ask_ui.rs`) has four
  providers, each through its own API (`ask/providers.rs`): Ollama's `/api/chat` on this computer
  (`num_ctx` raised to what is sent, the model's context read from `/api/show`), Anthropic's Messages
  API (`2026-10-21`, custom-content document with citations, cached; server-side fallback on),
  OpenAI's Chat Completions and Google's `generateContent`. All but Anthropic get the pages marked
  `<page n="N">` and cite `[p. N: "quote"]`; `ask/cite.rs` looks for each quote in the page text.
  `ask/pick.rs` sends the pages most about the question when the document is too long. Keys:
  typed (memory), macOS Keychain (`ask/keys.rs`), then `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`,
  `GEMINI_API_KEY`/`GOOGLE_API_KEY` (and `ant auth login` for Anthropic). Model lists come from each
  provider. Tests point `ask_endpoint` at a local server.

## DjVu documents

DjVu files (`.djvu`, `.djv`) open for reading as they are, never converted: `crates/render/src/djvu.rs` reads them with djvu-rs (safe Rust, written from the public DjVu v3 specification). `inspect` gives their pages (a page's size in points is its scan's size at its resolution), bookmarks and title; the render workers draw pages and tiles at any scale and read the text layer, and the pages' links (map areas with an address) are followed like a PDF's, so zoom, thumbnails, search, text selection and the presenter screen work as for a PDF. It prints as pictures of its pages (300 dpi, or the Print as image resolution). The document has no editing structure, so it is read-only, has nothing to save (Save As says so) and closes without a question. With one in front, the tools that would change it are off: the All tools entries but Create a PDF and Combine files, the Edit and E-Sign tabs, the toolbar's comment, Fill & Sign and Edit text buttons; a tool in hand is put down for Select. An indirect DjVu (an index file and a file per page) is bundled with its pages from beside the index as it opens. Not yet: exporting, and the other tools that rebuild a PDF (they refuse a DjVu document or find no PDF in it).

## Environment variables

| Variable | Effect |
|---|---|
| `RUST_LOG` | Log levels for standard error and the log file (see [Logs](#logs)) |
| `RUST_BACKTRACE` | `1` adds a backtrace to the report of an internal error |
| `XDG_CONFIG_HOME` | Linux/FreeBSD: absolute configuration base for `pdfcraft/app.ron`; defaults to `~/.config` |
| `XDG_DATA_HOME` | Linux/FreeBSD: base of the log folder and crash recovery; previous preferences are migrated from here |
| `WGPU_POWER_PREF` | GPU choice; by default PdfCraft draws on the GPU the Wayland compositor draws with (it says so through linux-dmabuf feedback), else the GPU that drives the primary display (Windows) or the built-in panel (Linux), else the low-power (integrated) GPU. The log says which one was chosen |
| `WGPU_BACKEND` | Graphics backend; by default Windows uses Direct3D 12, falling back to OpenGL |
| `WGPU_DX12_PRESENTATION_SYSTEM` | Windows, Direct3D 12: `hwnd` presents through a swap chain on the window itself, which Windows stretches while the window is resized (#2738); unset or `visual`, PdfCraft presents through a DirectComposition visual |
| `WGPU_VALIDATION_INDIRECT_CALL` | `1` turns wgpu's check of indirect draw arguments back on. PdfCraft draws nothing indirectly and turns it off, since the compute shader the check needs fails to compile on some drivers (Metal on an Intel Iris Pro), which lost the device at start-up |
| `PDFCRAFT_RENDERER` | `gl` starts with OpenGL (glow) and never loads wgpu; `wgpu` reports a wgpu failure instead of retrying with OpenGL; unset, wgpu is retried with OpenGL when it can't start (see [Renderer fallback](#renderer-fallback)) |
| `PDFCRAFT_TITLEBAR` | Linux: `app` draws PdfCraft's own title bar (window buttons in the tab strip, in the order of GNOME's `button-layout`, and resize edges); `system` keeps the frame winit or the desktop draws; unset, PdfCraft draws its own when the Wayland compositor draws no frames (GNOME), and leaves it to the desktop otherwise (KDE, Sway, Hyprland, X11). Where PdfCraft draws it, Preferences ▸ Use system title bar switches back to winit's frame without a restart; `system` also hides that option. macOS: unset or `system`, the window keeps its standard title bar and the tab strip sits below it; `app` puts the tab strip in the title bar, beside the traffic lights |
| `PDFCRAFT_BUILD_LABEL` | Build time: a label for a local or patched build (letters, digits, inner dots), shown after the version in `--version`, About and the log (`0.7.1 (titlebar)`). `packaging/linux/package.sh` also puts it in the file names and the .rpm/.deb release (`1.titlebar`), which upgrades over the release of the same version |
| `CRAFT_FONTS_DIR` | Build time: a [craft-fonts](https://github.com/storytold/craft-fonts) checkout to embed (Japanese fonts) |
| `PDFCRAFT_SYSTEM_FONTS` | `0` disables installed-font fallback for both interface text and non-embedded CJK page text in the desktop viewer, Combine thumbnails and accessibility figure previews (`cargo xtask screenshots` sets it). Document fallback is display-only: exports, printing, OCR and automation retain the bundled-font path. |
| `FONTCONFIG_FILE` | On Linux/Unix, the Fontconfig configuration file used to discover installed UI fallback fonts (default: `/etc/fonts/fonts.conf`); relative filenames are resolved under `FONTCONFIG_PATH` |
| `FONTCONFIG_PATH` | Directory for a relative `FONTCONFIG_FILE` (default: `/etc/fonts`; the first entry of a search path is used) |

On Linux/Unix, the UI's existing fallback filenames are also searched in Fontconfig's configured
directories and their subdirectories. This finds fonts in Nix store paths and user font directories
without invoking `fc-match` or linking libfontconfig. The scan is cached and bounded; missing or
malformed configuration leaves the ordinary `/usr/share/fonts` and `/usr/local/share/fonts`
candidates available. Font size and glyph-coverage checks still apply. This only reads installed
fonts for the interface; it does not embed them into PDFs or packages.

Relative includes resolve beside the config that contains them. Included directories load only
digit-prefixed `*.conf` files, in lexical order; backups and disabled files are ignored. The scan
limits each config to 1 MiB, visits at most 256 config files/directories, and bounds include depth
to 16 and directory entries to 32,768. Cyclic includes are skipped.

## Fonts and attribution

- `CRAFT_FONTS_DIR=<craft-fonts checkout> cargo build` makes `crates/fonts/build.rs` embed the
  craft-fonts faces as `pdfcraft_fonts::CRAFT_FONTS`. Without it PdfCraft builds, tests and runs, but
  has no Japanese face: Japanese UI text shows replacement boxes and writing Japanese into a PDF
  returns an error. Release builds set it (`.github/workflows/release.yml`), and `ATTRIBUTION.toml`
  lists it as a `[[build_input]]`. Code that uses `CRAFT_FONTS` works when it is empty.
- The desktop app reads one font already installed on the machine at run time, as the last interface
  fallback (`crates/ui-egui/src/system_fonts.rs`). The page viewer can draw a CID font of an Adobe CJK
  collection that a PDF does not embed with an installed face, on screen only
  (`crates/render/src/system_font.rs`; `RenderConfig::system_fonts` is off by default and set by
  `RenderConfig::on_screen`). Neither font is embedded, shipped, committed or copied, and nothing drawn
  with them is saved or printed. `PDFCRAFT_SYSTEM_FONTS=0` turns both off; `cargo xtask screenshots`
  sets it.
- `cargo xtask assets` fails when an asset file has no `ATTRIBUTION.toml` entry, an entry's hash is
  missing or wrong, a licence is not on the allowlist or its file is missing, or an image, icon or font
  names Adobe as author, except a font under OFL-1.1 alone. The Adobe non-visual data allowed is the
  closed list in `xtask/src/assets.rs` (`adobe_data = true`). `cargo xtask demo-pdf` fails if the PDF
  embeds a font that is not an `ATTRIBUTION.toml` entry.
- Mekuri carries no ArtCraft logo: PdfCraft's `docs/brand/` was removed, as its terms ask of modified
  versions. Don't add ArtCraft marks back; the README and About may say, in plain text, that Mekuri is
  based on PdfCraft by the ArtCraft team.
