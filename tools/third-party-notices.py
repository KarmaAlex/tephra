#!/usr/bin/env python3
"""Writes plugins/<id>/THIRD-PARTY.txt: the crates compiled into a plugin, with their licenses.

Usage: tools/third-party-notices.py <id>        (`make notices`)
Where a crate offers a choice of licenses that has MIT in it, the file has the MIT one.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "wasm32-unknown-unknown"
RULE = "=" * 80
# notices that apply whichever license is chosen
ALWAYS = re.compile(r"notice|^copyright|^license-unicode|json-license$|^third_party|^\.?licenses$", re.I)
LICENSE = re.compile(r"licen[sc]e|copying", re.I)


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def notices(folder, expression):
    """The files to reproduce for a crate, as (path in the crate, text)."""
    entries = sorted(folder.iterdir())
    picked = [e for e in entries if ALWAYS.search(e.name)]
    licenses = [e for e in entries if LICENSE.search(e.name) and e not in picked]
    if "MIT" in expression:
        # a crate with one license file for the whole choice has that file only
        licenses = [e for e in licenses if "mit" in e.name.lower()] or licenses
    files = []
    for entry in licenses + picked:
        files += sorted(f for f in entry.rglob("*") if f.is_file()) if entry.is_dir() else [entry]
    return [(f.relative_to(folder).as_posix(), f.read_text(encoding="utf-8").replace("\r\n", "\n").strip("\n")) for f in files]


def main(plugin):
    tree = cargo("tree", "--locked", "-p", f"tephra-{plugin}", "--target", TARGET, "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}")
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    packages = json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
    crates = sorted((p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in linked), key=lambda p: (p["name"], p["version"]))

    index, texts = [], {}
    for p in crates:
        crate = f"{p['name']} {p['version']}"
        index.append(f"{crate}\n    {p['license']}\n    https://crates.io/crates/{p['name']}/{p['version']}")
        found = notices(Path(p["manifest_path"]).parent, p["license"])
        if not found:
            sys.exit(f"{crate}: no license file")
        for name, text in found:
            texts.setdefault(text, []).append(f"{crate}: {name}")

    out = [
        "This plugin contains the following libraries. Their source code is at the address given for each.",
        "\n".join(index),
        *(f"{RULE}\n" + "\n".join(users) + f"\n{RULE}\n\n{text}" for text, users in texts.items()),
    ]
    path = ROOT / "plugins" / plugin / "THIRD-PARTY.txt"
    path.write_text("\n\n".join(out) + "\n", encoding="utf-8", newline="\n")
    print(f"{path.relative_to(ROOT)}: {len(crates)} crates, {len(texts)} texts")


if __name__ == "__main__":
    main(*sys.argv[1:])
