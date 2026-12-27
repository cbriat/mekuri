# Mekuri app icons

Six designs of め (the first letter of *mekuri*, めくり: turning a page; also the rakugo stand that shows
who is speaking). Preferences ▸ Appearance ▸ App icon chooses one; **brush** is the default and the
bundle's own icon (`mekuri.svg`, `mekuri-1024.png`, `mekuri-256.png`, `mekuri.icns` are copies of it).

| Design | Files in `mekuri/` | Lettering (SIL OFL 1.1 fonts, as outlines) |
|---|---|---|
| Brush: a cream brush-written め on indigo, with a small seal reading めくり | `brush.*` | Yuji Syuku, Shippori Mincho ExtraBold |
| Seal: a white め on a vermilion seal stamped on paper | `seal.*` | Yuji Syuku |
| Rakugo stand: the flip card reading めくり, the last card turning over | `stand.*` | Dela Gothic One |
| Day calendar (日めくり): a tear-off calendar whose day is め | `calendar.*` | Shippori Mincho ExtraBold |
| Name: め with MEKURI beneath | `wordmark.*` | Shippori Mincho ExtraBold |
| Page: め on a page whose corner turns | `page.*` | Zen Antique |

Colours: indigo `#1f3354`, vermilion `#c8402a`, paper `#f3ecdd`, ink `#1b1b1f`, wood `#6b3f22`/`#4a2a15`.
Each design is an SVG master (`viewBox="0 0 512 512"`, a rounded square with `rx=112` that clips
everything) whose letters are glyph outlines, so no font is needed to draw it. `*-128.png` is the
preview in Preferences; `*.icns` puts an 824 px body on a transparent 1024 px canvas (Apple's grid)
and is made with `rsvg-convert`, `sips` and `iconutil`.

**Provenance:** drawn as SVG for Mekuri. The fonts (from github.com/google/fonts) are used for artwork
only and are not shipped. Licence: [LICENSE.txt](LICENSE.txt) (`MIT OR Apache-2.0`).

The PdfCraft icon, kept for the parts of the code that still name it (the dormant update check):

# PdfCraft app icon

<img src="pdfcraft-small.svg" alt="PdfCraft app icon: an engraved lion's head on red" width="128">

**Creature:** a lion, in a frontal head-and-shoulders portrait, mane running off the bottom of the tile.

**Style:** an engraving (woodcut-weight line work) portrait in the Crafting Apps "owl template" framing:
a full-bleed colour field, no frame or roundel, the animal looking at the viewer and filling the tile.

**Palette:** exactly three colours.

| Colour | Hex | Used for |
|---|---|---|
| Ink | `#0b0b0c` | line work and the figure's contour |
| Paper | `#efe9dc` | the figure (the lion's silhouette) |
| PdfCraft red (app colour) | `#b70228` | the full-bleed field |

**Tile:** `viewBox="0 0 512 512"`, a rounded square with `rx=112` that clips everything. Windows and Linux
icons use the full-bleed tile. macOS icons put it on Apple's grid (an 824 px body centred on a transparent
1024 px canvas).

**Provenance:** the project owner's original drawing, made in ArtCraft (2880 px, keyed to the palette), then
vectorised (potrace; no filtering or warping).
Licence: [LICENSE.txt](LICENSE.txt) (`MIT OR Apache-2.0`, like the repo).

## Files

| File | What it is |
|---|---|
| `pdfcraft.svg` | the master vector (traced at 2048 px); every PNG, `.ico` and `.icns` is rendered from it |
| `pdfcraft-small.svg` | a lighter vector (traced at 1024 px) for places where size matters, such as this README |
| `pdfcraft-1024.png` | 1024 px on Apple's grid; also the runtime Dock icon on macOS |
| `pdfcraft.icns` | macOS icon (16–1024 px) |
| `pdfcraft.ico` | Windows icon (16–256 px), embedded in `pdfcraft.exe` by `apps/pdfcraft/build.rs` |
| `pdfcraft-document.svg` | Windows PDF file icon master: a Lucide document outline, red badge and outlined PDF lettering; no font dependency |
| `pdfcraft-document.ico` | Windows PDF file icon (16–256 px), embedded as resource 2 in `pdfcraft.exe` |
| `hicolor/<n>x<n>/apps/ai.storyteller.pdfcraft.png` | Linux hicolor theme, 16–512 px; the 256 px one is the runtime icon on Windows and Linux |
| `hicolor/scalable/apps/ai.storyteller.pdfcraft.svg` | Linux scalable icon (copy of the master) |

Where it shows: `apps/pdfcraft/src/main.rs` sets the window icon (Dock, taskbar, Alt-Tab, launcher) and the
Wayland app id `ai.storyteller.pdfcraft`; `packaging/linux/ai.storyteller.pdfcraft.desktop` names the
hicolor icon.

Windows PDF files use resource 2 (`"pdfcraft.exe",-2`) when PdfCraft is chosen as the default
reader; the app keeps resource 1. The document outline is adapted from Lucide `file-text`
1.49.0 (ISC); its badge and outlined lettering are original (`MIT OR Apache-2.0`), covered by
[LICENSE-document.txt](LICENSE-document.txt). Both icons are embedded, requiring no runtime
sidecar. This provides a file type icon; first-page thumbnails still need a thumbnail provider.

## Regenerate

```sh
packaging/icons.sh        # needs resvg and python3; iconutil (macOS) for the .icns
cargo xtask assets        # then update the sha256 values in ATTRIBUTION.toml and run with --write
```
