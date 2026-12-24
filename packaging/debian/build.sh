#!/usr/bin/env bash
# Builds tephra and packs dist/tephra_<version>-<rev>_amd64.deb on Debian or Ubuntu (`make deb`).
# The package needs at least the glibc of the system it was built on, so releases are built on
# Debian 12. Build dependencies: packaging/README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

REV=${DEB_REVISION:-1}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

cargo build --locked --release -p tephra
BIN=target/release/tephra
WORK=target/pkg/debian

# --- file tree -------------------------------------------------------------------------------
ROOT=$WORK/root
rm -rf "$ROOT" && mkdir -p "$ROOT/DEBIAN"
install -Dm755 "$BIN" "$ROOT/usr/bin/tephra"
install -d "$ROOT/usr/share/tephra"
cp -r target/release/plugins target/release/themes "$ROOT/usr/share/tephra/"
install -Dm644 packaging/common/tephra.desktop "$ROOT/usr/share/applications/tephra.desktop"
install -Dm644 packaging/common/tephra.png "$ROOT/usr/share/icons/hicolor/64x64/apps/tephra.png"
DOC=$ROOT/usr/share/doc/tephra
install -d "$DOC"
{
    echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
    echo "Upstream-Name: tephra"
    echo "Comment: The libraries in the Mermaid plugin and their licenses are in"
    echo " /usr/share/tephra/plugins/mermaid/THIRD-PARTY.txt."
    echo
    echo "Files: *"
    echo "License: MIT"
    sed 's/^$/./; s/^/ /' LICENSE
    echo
    echo "Files: crates/app/assets/fonts/IBMPlexSans-*"
    echo "License: OFL-1.1"
    sed 's/^$/./; s/^/ /' crates/app/assets/fonts/LICENSE-IBMPlexSans.txt
    echo
    echo "Files: crates/app/assets/fonts/DejaVu*"
    echo "License: Bitstream-Vera"
    sed 's/^$/./; s/^/ /' crates/app/assets/fonts/LICENSE-DejaVu.txt
} > "$DOC/copyright"
printf 'tephra (%s-%s) unstable; urgency=medium\n\n  * Package build.\n\n -- tephra packaging <noreply@localhost>  %s\n' \
    "$VERSION" "$REV" "$(date -R)" | gzip -9n > "$DOC/changelog.Debian.gz"

# --- dependencies ----------------------------------------------------------------------------
# Linked libraries: computed by dpkg-shlibdeps from the binary (needs a stub debian/control).
# dlopen'd at runtime (invisible to shlibdeps): EGL, Vulkan loader, Wayland client/EGL.
shlibs=$WORK/shlibdeps && rm -rf "$shlibs" && mkdir -p "$shlibs/debian"
printf 'Source: tephra\n\nPackage: tephra\nArchitecture: amd64\n' > "$shlibs/debian/control"
linked=$(cd "$shlibs" && dpkg-shlibdeps -O "$OLDPWD/$ROOT/usr/bin/tephra" | sed -n 's/^shlibs:Depends=//p')
DEPENDS="$linked, libegl1, libvulkan1, libwayland-client0, libwayland-egl1"

cat > "$ROOT/DEBIAN/control" <<EOF
Package: tephra
Version: $VERSION-$REV
Architecture: amd64
Maintainer: tephra packaging <noreply@localhost>
Installed-Size: $(du -sk --exclude=DEBIAN "$ROOT" | cut -f1)
Depends: $DEPENDS
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal, fonts-ibm-plex, fonts-dejavu-core
Suggests: hunspell-en-us | hunspell-dictionary
Section: editors
Priority: optional
Description: Lightweight Obsidian-compatible notes app
 A native (GPUI) Markdown notes editor that opens Obsidian vaults: wiki links,
 embeds, LaTeX math, tasks, daily notes and PDF export, without Electron.
 The UI fonts are embedded in the binary; the font packages are only used as
 system-side glyph fallback. xdg-desktop-portal provides the vault folder picker.
EOF

mkdir -p dist
OUT=dist/tephra_${VERSION}-${REV}_amd64.deb
dpkg-deb --root-owner-group -Zxz --build "$ROOT" "$OUT"
dpkg-deb --info "$OUT" | sed -n '/Package:/,$p'
echo "glibc required: $(objdump -T "$BIN" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)"
ls -l "$OUT"
