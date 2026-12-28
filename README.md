<p align="center">
  <img src="assets/app-icon/mekuri-256.png" width="160" height="160" alt="Mekuri icon: a cream brush-written め, the hiragana me, on indigo, with a small vermilion seal reading めくり">
</p>

<h1 align="center">Mekuri</h1>

<p align="center">
  <b>Read PDF, EPUB, MOBI and DjVu. Review, organize and present.</b><br>
  A native PDF reader and editor for macOS, Linux and Windows, written in Rust. No account, no telemetry:<br>
  nothing leaves your computer unless you ask a cloud model a question.
</p>

<p align="center">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-1f3354?style=flat-square">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-c8402a?style=flat-square">
  <img alt="No account, no telemetry" src="https://img.shields.io/badge/no%20account-no%20telemetry-1f3354?style=flat-square">
</p>

*Mekuri* (めくり) is Japanese for turning a page. It is also the flip-card stand on a rakugo stage that
shows who is speaking: reading, and giving a talk.

## Download

The [latest release](https://github.com/cbriat/mekuri/releases/latest) has Mekuri for macOS (Apple
silicon), Linux (x86-64) and Windows (x86-64). The builds aren't signed by a certificate authority, so
each system asks once before the first start: the release notes say how to allow it.

## Give a talk from a PDF

**View ▸ Presenter screen** (⇧⌘L) shows the slides full screen on the projector and, on your own
screen, a console with:

- the current slide and the next one;
- your speaker notes, which you can type and edit during the talk;
- a talk timer (pause and reset), the time on the current slide, and the time left, which turns
  to a warning a few minutes before the end;
- a black or white screen (B, W) and a grid of every slide to jump to (G);
- a **laser pointer** (L), a **pen** to draw on the slide (D; E erases) and a **zoom** into a
  region you drag out (Z; Esc goes back), all worked from the console's slide and seen by the
  audience;
- **Rehearse** (R): time each slide in a practice run. The timings are kept beside the PDF in
  `<name>.rehearsal.json` and shown next time beside each slide's notes and in the slide grid,
  with how far ahead of or behind the rehearsal you are;
- **Swap displays**, for when the system puts the slides on your laptop and the console on the
  projector.

Arrow keys, Page Up/Down, the space bar, a presentation clicker and the mouse wheel turn the slides;
typing a number and Return jumps to that slide. Notes are kept beside the PDF in `<name>.notes.md`,
one `## Page N` section per slide, so you can also write them in any text editor. LaTeX Beamer slides
made with notes on the second screen (`show notes on second screen`) work as they are: the audience
sees only the slide half. No update notice or other prompt appears over a talk.

## Write in LaTeX

With SyncTeX (`pdflatex -synctex=1`, latexmk's default), **⌘-click** a place in the PDF to open
its source line in your editor, and your editor's forward search shows the PDF at the line you are
on, with a brief marker. Pick the editor in **Preferences ▸ LaTeX**: VS Code, Zed, TeXstudio or a
command of your own (`{file}` and `{line}` are filled in). For forward search, set your editor's
external viewer to `Mekuri "<pdf>#src=<line>:<tex file>"`; for VS Code's LaTeX Workshop that is
`"latex-workshop.view.pdf.external.synctex.command": "/Applications/Mekuri.app/Contents/MacOS/Mekuri"`
with the arguments `["%PDF%#src=%LINE%:%TEX%"]`.

Resting the pointer on a link to another place in the document (a citation, an equation, a
section) shows that place beside it.

## Read EPUB, MOBI and DjVu as well as PDF

**EPUB books, and MOBI and AZW3 books,** open with File ▸ Open, from Finder, or by dropping them on the
window. An ebook has no
pages of its own, so Mekuri lays the book out into paperback-sized pages in memory as it opens: its
text with the book's own styles (italics, headings, indents, small type), pictures, lists and tables;
each chapter on a new page; notes and the table of contents as links; the book's contents in the
Bookmarks panel. Search, selection and copying, the presenter screen and printing work as for a PDF.
English words are divided at line ends, as in a printed book. The book's own fonts are used where
its stylesheets name them, and Chinese, Japanese and Korean text breaks between its letters as it
should. **View ▸ Books** sets the text size (the book is laid out again, keeping your place) and can
show books as two-page spreads, the cover on its own. Nothing is
written to disk: the file stays the book, read-only. Books protected by DRM can only be opened by their
shop's app, and Mekuri says so. MOBI files compressed the older HUFF/CDIC way aren't read yet.

**DjVu books and scans** open as they are, with no conversion: single-file and multi-file (indirect)
documents, the outline, clickable links, and the text layer for search, selection and copying.

Mekuri reads ebooks and DjVu but does not edit them, so the editing tools are off for them. You can
still **highlight** a passage and add a note to it (Edit ▸ Highlight selection, Edit ▸ Highlights…).
Highlights are kept beside the file in `<name>.highlights.json`, found again after the book is laid
out at another text size, and exported as Markdown in `<name>.highlights.md`.

## Your library

**File ▸ Library…** shows the PDFs, ebooks and DjVu files in the folders you choose, Zotero's
storage folder among them, as a grid of covers, and searches the text of all of them at once. A
search hit opens the document at its page. The covers and text are kept in an index on your Mac
(in Mekuri's folder under Application Support); nothing leaves it.

## Pages

The **Pages** menu reorders, rotates, inserts, extracts and deletes pages, combines files and splits
documents. It also:

- **removes white margins**, cropping each page to what it shows (Set page boxes brings them back);
- **resizes pages** to A4, US Letter or any size, scaling what they show or centring it, with comments,
  links and bookmarks kept on what they marked;
- **merges front and back scans** from a one-sided scanner, from a second file or from the second half
  of the document, backs scanned last page first by default;
- **deletes blank pages** (a scanner's specks don't count as content) and **splits at blank pages**;
- **finds duplicate pages**, keeping the first of each;
- **splits several files** in one go, never over a file already in the folder;
- saves **several pages per sheet or a booklet** as a PDF;
- inserts pages **from the clipboard**, and copies pages **between documents** by dragging thumbnails
  from one Organize grid to the other in split view.

## Reading and reviewing

- **Review notes:** the Comments panel's … menu ▸ Export review notes… writes your comments as Markdown,
  page by page, with the passage each highlight marks quoted, ready for a referee report.
- **Spelling** is checked as you type in comments, form fields and edited text (right-click a word for
  corrections). English is built in; other languages use the Hunspell dictionaries installed on your
  computer. Edit ▸ Check spelling as you type turns it off.
- **Compare page ranges:** Compare Files can compare just some pages of each version, so a chapter can be
  compared where it moved to.
- **Rulers, guides and a loupe** (View menu) for checking figures and alignment.
- **Read aloud** with your computer's voices (View ▸ Tools ▸ Prepare for accessibility).
- **Ask about this document** (a side panel, off until you turn it on): questions about the open
  document, answered with buttons for the pages the answer comes from. The model can run on your Mac
  with [Ollama](https://ollama.com) (nothing leaves the computer), or be Anthropic's, OpenAI's or
  Google's through their APIs with your own key, kept in the Keychain if you save it. Quotes the model
  gives are checked against the page, and ones it made up are marked.

## Everything else a PDF app should do

- **Read:** continuous or single pages, two-page spreads, zoom and rotate, outline, thumbnails, full
  screen, search across the document, and text selection that copies the way it reads.
- **Windows and tabs:** each document in a tab; drag a tab out for a window of its own, or onto another
  Mekuri window to move it there. The tab strip sits below the macOS title bar, so windows move, zoom
  and resize like any other.
- **History:** File ▸ History (⌘Y) lists every document you have opened, kept in a JSON file you can read
  and edit. ⌘D shows where the open document is, with a link to its folder in Finder.
- **Annotate and fill:** comments and highlights, forms, fill & sign, digital signatures.
- **Edit and convert:** edit text and images, redact, optimize, export to Word and other formats, scan
  and recognize text (OCR), print.
- **Protect:** open encrypted documents, respect their permissions, and secure your own.
- **Automate:** a command-line tool and an MCP server expose the same tools to scripts and AI agents.
- **Your icon:** Preferences ▸ Appearance ▸ App icon offers six designs of め (brush, seal, rakugo stand,
  day calendar, name, page); the Dock and Finder show the one you choose.

<p align="center">
  <img src="assets/app-icon/mekuri/brush-128.png" width="72" alt="Brush">
  <img src="assets/app-icon/mekuri/seal-128.png" width="72" alt="Seal">
  <img src="assets/app-icon/mekuri/stand-128.png" width="72" alt="Rakugo stand">
  <img src="assets/app-icon/mekuri/calendar-128.png" width="72" alt="Day calendar">
  <img src="assets/app-icon/mekuri/wordmark-128.png" width="72" alt="Name">
  <img src="assets/app-icon/mekuri/page-128.png" width="72" alt="Page">
</p>

## Linux and Windows

The same app builds for Linux (x86-64) and Windows (x86-64) on GitHub Actions: **Actions ▸ Build Linux
and Windows ▸ Run workflow**, or push a `v*` tag, which also attaches the files to that release.

- **Linux:** `mekuri-VERSION-linux-x86_64.tar.gz`. Unpack it and run `bin/mekuri`, or run `install.sh`
  to put it in `~/.local` with a menu entry.
- **Windows:** `Mekuri-VERSION-windows-x86_64.zip`. Unzip it anywhere and run `Mekuri.exe`. It isn't
  signed, so Windows asks before the first start (More info ▸ Run anyway).

What differs from macOS: the icon you choose is the window's icon (there is no Dock or Finder), and on
Windows a tab dragged out of a window always opens a window of its own.

## Build and run

Building needs Rust 1.95 or later.

```sh
git clone https://github.com/cbriat/mekuri
cd mekuri
cargo xtask models        # the text-recognition models (optional; needed for OCR)
cargo mekuri some.pdf     # build and run the desktop app
```

On first start Mekuri copies the preferences, history and spelling dictionary of the PDF app it is based
on, if they are there, and leaves that app's own folder unchanged. Mekuri has no update check.

To make a macOS app bundle, see `packaging/macos/package.sh`. To set Mekuri as the app for PDF and
DjVu files: Finder ▸ Get Info on a file ▸ Open with ▸ Mekuri ▸ Change All.

## Support

Mekuri is free and open source. If it is useful to you, you can support its development on
[Ko-fi](https://ko-fi.com/cbriat), also from **Help ▸ Support Mekuri on Ko-fi**.

## Licence and credits

<a href="https://github.com/cbriat"><img src="https://raw.githubusercontent.com/cbriat/cbriat/HEAD/logos/svg/t1e-seal-indigo.svg" width="64" height="64" align="right" alt="CB seal"></a>

Mekuri is a modified version of open-source software and keeps its licence: MIT or Apache-2.0, at your
option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)). The original copyright notice
and the required third-party notices are in [NOTICE](NOTICE); every bundled font, icon and other asset
is listed with its author, source and licence in [ATTRIBUTION.md](ATTRIBUTION.md).

Mekuri is not affiliated with, made, endorsed or supported by the authors of the software it is based
on. Please report Mekuri problems here, not to them.
