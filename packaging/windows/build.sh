#!/usr/bin/env bash
# Cross-compiles tephra.exe for x86_64 Windows. Runs INSIDE the tephra-build-windows
# container (packaging/windows/Containerfile); started by `make windows`.
#   in : the repo, mounted at $PWD
#   out: dist/tephra-<version>-windows-x86_64.zip  (tephra.exe + licenses)
# Native build on a Windows machine instead: packaging/windows/build.ps1
set -euo pipefail

TARGET=x86_64-pc-windows-gnu
export CARGO_TARGET_DIR=target/cross/windows
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
# Self-contained exe: no libgcc_s_seh-1.dll / libstdc++-6.dll / libwinpthread-1.dll next to it.
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static -C link-args=-static"

# GPUI's Direct3D 11 renderer embeds precompiled HLSL shaders. Its build script runs fxc.exe on
# a Windows host only; elsewhere it takes the compiled objects from GPUI_SHADERS_DIR. Compile
# them here with vkd3d-compiler (open-source HLSL -> DXBC), with fxc's entry points and profiles.
ver=$(awk '/^name = "gpui_renderer_d3d11"$/ { getline; gsub(/version = |"/, ""); print }' Cargo.lock)
[[ -n $ver ]] || { echo "gpui_renderer_d3d11 not found in Cargo.lock" >&2; exit 1; }
cargo fetch --locked --target "$TARGET" >/dev/null
hlsl=$(echo "$CARGO_HOME"/registry/src/*/gpui_renderer_d3d11-"$ver"/src/shaders.hlsl)
export GPUI_SHADERS_DIR=$PWD/$CARGO_TARGET_DIR/shaders-$ver
mkdir -p "$GPUI_SHADERS_DIR"
for module in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
    for stage in vertex:vs fragment:ps; do
        vkd3d-compiler -x hlsl -b dxbc-tpf -p "${stage#*:}_4_1" -e "${module}_${stage%:*}" \
            -o "$GPUI_SHADERS_DIR/${module}_${stage#*:}.cso" "$hlsl"
    done
done

cargo build --locked --release --target "$TARGET" -p tephra

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
Z=$CARGO_TARGET_DIR/zip/tephra-$VERSION-windows-x86_64
rm -rf "$Z" && mkdir -p "$Z" dist
cp "$CARGO_TARGET_DIR/$TARGET/release/tephra.exe" "$Z/"
cp LICENSE "$Z/LICENSE.txt"
cp crates/app/assets/fonts/LICENSE-IBMPlexSans.txt crates/app/assets/fonts/LICENSE-DejaVu.txt "$Z/"
cp packaging/windows/README.txt "$Z/README.txt"
sed -i 's/$/\r/' "$Z"/*.txt  # CRLF for Notepad
OUT=dist/tephra-$VERSION-windows-x86_64.zip
rm -f "$OUT" && (cd "$(dirname "$Z")" && zip -qr9 - "$(basename "$Z")") > "$OUT"
ls -l "$OUT"
