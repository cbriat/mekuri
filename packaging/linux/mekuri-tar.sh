#!/usr/bin/env bash
# Mekuri for Linux as a tarball: dist/mekuri-VERSION-linux-ARCH.tar.gz, from the release build
# (`cargo build --release --locked -p pdfcraft -p pdfcraft-cli` first) and the OCR models.
#
#   packaging/linux/mekuri-tar.sh 0.1.0
#
# Inside: bin/mekuri and bin/mekuri-cli, share/pdfcraft/models (where the app looks, beside bin/),
# the desktop entry and icon, the licences, and install.sh, which puts it in ~/.local.
set -euo pipefail
VERSION=${1:?usage: mekuri-tar.sh VERSION}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
ARCH=$(uname -m)
NAME="mekuri-$VERSION-linux-$ARCH"
OUT="$ROOT/dist/$NAME"
rm -rf "${OUT:?}"
mkdir -p "$OUT/bin" "$OUT/share/applications" "$OUT/share/icons/hicolor/256x256/apps"
cp "$ROOT/target/release/pdfcraft" "$OUT/bin/mekuri"
cp "$ROOT/target/release/pdfcraft-cli" "$OUT/bin/mekuri-cli"
(cd "$ROOT" && cargo xtask models "$OUT/share/pdfcraft/models")
cp "$ROOT/packaging/linux/ai.storyteller.pdfcraft.desktop" "$OUT/share/applications/io.github.cbriat.mekuri.desktop"
cp "$ROOT/assets/app-icon/mekuri-256.png" "$OUT/share/icons/hicolor/256x256/apps/io.github.cbriat.mekuri.png"
cp "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$ROOT/NOTICE" "$ROOT/ATTRIBUTION.md" "$ROOT/README.md" "$OUT/"
# The embedded craft-fonts fonts' licences, when the build has them (CRAFT_FONTS_DIR).
"$ROOT/packaging/font-licences.sh" "$OUT/licenses/fonts"
cat > "$OUT/install.sh" <<'INSTALL'
#!/usr/bin/env bash
# Installs Mekuri for this user: the files in ~/.local/opt/mekuri, `mekuri` in ~/.local/bin, and
# the menu entry and icon in ~/.local/share. Run it again to update; remove those to uninstall.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
DEST="$HOME/.local/opt/mekuri"
mkdir -p "$DEST" "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/256x256/apps"
cp -R "$HERE/bin" "$HERE/share" "$DEST/"
ln -sf "$DEST/bin/mekuri" "$HOME/.local/bin/mekuri"
ln -sf "$DEST/bin/mekuri-cli" "$HOME/.local/bin/mekuri-cli"
sed "s#^Exec=mekuri#Exec=$DEST/bin/mekuri#; s#^TryExec=mekuri#TryExec=$DEST/bin/mekuri#" \
  "$HERE/share/applications/io.github.cbriat.mekuri.desktop" > "$HOME/.local/share/applications/io.github.cbriat.mekuri.desktop"
cp "$HERE/share/icons/hicolor/256x256/apps/io.github.cbriat.mekuri.png" "$HOME/.local/share/icons/hicolor/256x256/apps/"
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" || true
echo "Mekuri is installed: run mekuri, or find it in your applications."
INSTALL
chmod +x "$OUT/install.sh"
tar -C "$ROOT/dist" -czf "$ROOT/dist/$NAME.tar.gz" "$NAME"
echo "$ROOT/dist/$NAME.tar.gz"
