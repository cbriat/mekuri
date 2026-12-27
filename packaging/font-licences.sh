#!/usr/bin/env bash
# The licence of every craft-fonts font a build embeds, as DEST/OFL-<Family>.txt: the SIL Open
# Font License asks that its text go with the fonts. Reads the manifests of the checkout in
# CRAFT_FONTS_DIR; does nothing when it is unset (a build without craft-fonts embeds none).
#
#   packaging/font-licences.sh dist/mekuri-0.1.0-linux-x86_64/licenses/fonts
set -euo pipefail
DEST=${1:?usage: font-licences.sh DEST}
[[ -n "${CRAFT_FONTS_DIR:-}" ]] || exit 0
mkdir -p "$DEST"
n=0
for manifest in fonts/manifest.txt fonts/simplified-chinese-manifest.txt; do
  [[ -f "$CRAFT_FONTS_DIR/$manifest" ]] || continue
  # family | style | file | scripts | licence | licence file | sha256 | source [| role]
  while IFS=$'\t' read -r family licence; do
    cp "$CRAFT_FONTS_DIR/$licence" "$DEST/OFL-${family// /}.txt"
    n=$((n + 1))
  done < <(awk -F' [|] ' '!/^#/ && NF >= 6 { print $1 "\t" $6 }' "$CRAFT_FONTS_DIR/$manifest")
done
echo "font licences: $n fonts, $(ls "$DEST" | wc -l | tr -d ' ') files in $DEST"
