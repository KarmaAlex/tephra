#!/usr/bin/env bash
# Builds every plugin in plugins/ to WebAssembly and puts it where a development build looks for
# it: target/release/plugins/<id>/ (`make plugins`). The packages ship that folder.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=target/release/plugins
rm -rf "$OUT"
for manifest in plugins/*/plugin.json; do
    id=$(basename "$(dirname "$manifest")")
    cargo build --locked --profile plugin --target wasm32-unknown-unknown -p "tephra-$id"
    mkdir -p "$OUT/$id"
    cp "$manifest" "$OUT/$id/"
    notices="plugins/$id/THIRD-PARTY.txt"
    [ ! -f "$notices" ] || cp "$notices" "$OUT/$id/"
    cp "target/wasm32-unknown-unknown/plugin/tephra_${id//-/_}.wasm" "$OUT/$id/plugin.wasm"
done
