<p align="center">
  <img src="assets/app-icon/mekuri.svg" width="128" height="128" alt="Mekuri icon: a cream page with its corner turned, showing a vermilion page beneath, on indigo">
</p>

<h1 align="center">Mekuri</h1>

<p align="center">
  <b>Read PDF and DjVu. Present with speaker notes.</b><br>
  A native PDF reader and editor for macOS, written in Rust. No account, no telemetry, no cloud.
</p>

<p align="center">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-1f3354?style=flat-square">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-c8402a?style=flat-square">
  <img alt="No account, no telemetry" src="https://img.shields.io/badge/no%20account-no%20telemetry-1f3354?style=flat-square">
</p>

*Mekuri* (めくり) is Japanese for turning a page. It is also the flip-card stand on a rakugo stage that
shows who is speaking: reading, and giving a talk.

## Give a talk from a PDF

**View ▸ Presenter screen** (⇧⌘L) shows the slides full screen on the projector and, on your own
screen, a console with:

- the current slide and the next one;
- your speaker notes, which you can type and edit during the talk;
- a talk timer (pause and reset) and the time on the current slide;
- a black or white screen (B, W) and a grid of every slide to jump to (G);
- **Swap displays**, for when the system puts the slides on your laptop and the console on the
  projector.

Arrow keys, Page Up/Down, the space bar, a presentation clicker and the mouse wheel turn the slides;
typing a number and Return jumps to that slide. Notes are kept beside the PDF in `<name>.notes.md`,
one `## Page N` section per slide, so you can also write them in any text editor. LaTeX Beamer slides
made with notes on the second screen (`show notes on second screen`) work as they are: the audience
sees only the slide half. No update notice or other prompt appears over a talk.

## Read DjVu as well as PDF

DjVu books and scans open as they are, with no conversion: single-file and multi-file (indirect)
documents, the outline, clickable links, and the text layer for search, selection and copying. Mekuri
reads DjVu but does not edit it, so the editing tools are off for DjVu documents. Printing works.

## Everything else a PDF app should do

- **Read:** continuous or single pages, two-page spreads, zoom and rotate, outline, thumbnails, full
  screen, search across the document, and text selection that copies the way it reads.
- **Windows and tabs:** each document in a tab; drag a tab out for a window of its own, or onto another
  Mekuri window to move it there. The tab strip sits below the macOS title bar, so windows move, zoom
  and resize like any other.
- **History:** File ▸ History (⌘Y) lists every document you have opened, kept in a JSON file you can read
  and edit. ⌘D shows where the open document is, with a link to its folder in Finder.
- **Organize:** reorder, rotate, insert, extract and delete pages; combine files and split documents.
- **Annotate and fill:** comments and highlights, forms, fill & sign, digital signatures.
- **Edit and convert:** edit text and images, redact, optimize, export to Word and other formats, scan
  and recognize text (OCR), print.
- **Protect:** open encrypted documents, respect their permissions, and secure your own.
- **Automate:** a command-line tool and an MCP server expose the same tools to scripts and AI agents.
- **Your icon:** Preferences ▸ Appearance ▸ App icon offers six designs of め (brush, seal, rakugo stand,
  day calendar, name, page); the Dock and Finder show the one you choose.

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

## Licence and credits

Mekuri is a modified version of open-source software and keeps its licence: MIT or Apache-2.0, at your
option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)). The original copyright notice
and the required third-party notices are in [NOTICE](NOTICE); every bundled font, icon and other asset
is listed with its author, source and licence in [ATTRIBUTION.md](ATTRIBUTION.md).

Mekuri is not affiliated with, made, endorsed or supported by the authors of the software it is based
on. Please report Mekuri problems here, not to them.
