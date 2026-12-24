#!/usr/bin/env bash
# Fails if release-plz.toml marks a crate as unreleased that the last release already has. release-plz
# would put all of that crate's commits in the next changelog again.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=$(git describe --tags --abbrev=0 --match 'v[0-9]*')
stale=0
for crate in $(sed -n 's/^git_tag_name = "\(.*\)-v{{ version }}"$/\1/p' release-plz.toml); do
    if git grep -q "^name = \"$crate\"$" "$tag" -- '*Cargo.toml'; then
        echo "$crate is already in $tag. Remove its [[package]] entry from release-plz.toml." >&2
        stale=1
    fi
done
exit $stale
