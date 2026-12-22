# AGENTS.md — Tephra

Contributor guide for this repository. Keep it current when the architecture or the
performance approach changes.

## Mission

Tephra is a lightweight, Obsidian-compatible desktop notes app. It is native
(Rust + GPUI) — no Electron and no bundled Chromium/CEF — and it opens existing
Obsidian vaults in place: `.obsidian/` is read-only, the app keeps its own settings in
`.tephra/` inside the vault. It provides a live-preview Markdown editor (like Obsidian's),
properly typeset math, and the features Obsidian gets from community plugins — search,
graph, backlinks, outline, tags, daily notes, templates, spellcheck, PDF export, … — built
in as toggleable first-party plugins. The goal is Obsidian-level functionality at a
fraction of Obsidian's memory and start-up time.

## Hard constraints (invariants)

- **No Electron / bundled Chromium.** The stack is Rust + GPUI (via `gpui-kit`, pinned in
  `Cargo.toml`). Deviations need a measured reason.
- **Vault safety.** `.obsidian/` is never written. Opening a note and saving it without
  edits must be byte-identical (CRLF/BOM/trailing whitespace preserved). Saves are atomic
  (temp + rename) and guarded by "disk bytes == the bytes we loaded/last saved"; on
  mismatch the app never clobbers a newer file — it reloads or reports a conflict.
- **External changes.** A vault-wide file watcher picks up changes made by other apps
  (sync tools, other editors); `*.sync-conflict-*` files are shown clearly.
- **Core stays platform-agnostic.** `crates/core` has no GUI dependencies so other
  front-ends remain possible.
- **Never commit vault data.** Fixtures and reports are gitignored; tests that use a local
  fixture (`$VAULT` or `~/dev/vault-fixture`) skip gracefully when it is absent.

## Architecture

```
crates/core    tephra-core — platform-agnostic core
               buffer.rs    Document: rope holding the file's exact bytes, byte-offset
                            selections, undo/redo with time-based grouping
               file.rs      load (UTF-8; else read-only), atomic save with conflict check
               markdown/    Obsidian-flavoured parser: block splitter + inline tokenizer
                            (wikilinks, embeds, ==highlight==, $math$, callouts, tables,
                            ^block-id, %%…%%); every node carries its source byte range
               index.rs     vault index: links, headings, tags, block ids, callouts,
                            backlinks, rename/merge plans; unique generation counter
               search.rs    full-text search, subset of Obsidian's query syntax; match-case,
                            whole-word and regex options (also used by find in note)
               sort.rs      file-list sort orders (alphanumeric, case/accent-insensitive)
crates/app     tephra — the GPUI app
               editor/      live-preview editor on gpui-kit's editor-host API: a projection
                            maps document+selection to a BlockNode tree whose text leaves
                            hold Text / Hidden / Atom segments; constructs intersecting the
                            caret reveal their source; blocks are cached by (text, reveal),
                            so a keystroke rebuilds one block; find.rs is the Ctrl+F bar,
                            bars.rs places the popup at the selection and the + on empty lines
               workspace.rs the window: panes and tabs, file operations, the watcher
               workspace/   chrome.rs: sidebars, tab row, note header, status line;
                            history.rs: Back and Forward per tab; widths.rs: resizing the sidebars;
                            file_tree.rs: the file list
               settings_ui.rs  the settings window: its pages and search; settings_row.rs: the
                            rows every page and plugin is built from
               math.rs      RaTeX (native KaTeX port) rasterised at device scale, cached
                            (capped at 1024); lazy MathJax-in-QuickJS fallback for the few
                            formulas RaTeX rejects, bounded to ~3 ms per frame
               plugins/     the plugin system + all bundled features (see below)
               plugins/plots/  `desmos-graph` blocks without Desmos: LaTeX expression parser and
                            evaluator, adaptive sampling and marching squares to vector
                            primitives (plugins/draw.rs, shared with charts) for canvas and Typst
                            (+ optional obsidian-desmos SVG cache, same file names, kept tidy)
               export/      PDF export: note → Typst markup → PDF in a separate worker
                            process (`--export-worker`), MathJax SVG for math, preview
                            pages rasterised to PNG
               logging.rs   levelled log, one file per session in `logs/` of the per-user config
                            folder, past ones rotated; level and count in Settings → Advanced
               touch.rs     touchscreens: feeds GPUI's gesture recogniser from `wl_touch` (its
                            Linux backend has none) and adds two-finger pinch; helpers for
                            elements that handle drags or long presses themselves
               theme.rs     themes/snippets: GPUI has no CSS engine, so only Obsidian's CSS
                            *variables* apply (global, class-scoped, --callout-color) —
                            see docs/themes.md
tools/js-bundles   builds the embedded MathJax-SVG and headless-CM6 bundles (Node, esbuild)
tools/perf         `make perf` harness: proctree.py (process-tree memory), run_perf.sh,
                   obsidian_run.mjs (Obsidian baseline, isolated profile)
tools/winshot      KWin screenshot tool used by the scripted UI tests
tests/ui/          scripted UI tests: they drive the real binary with TEPHRA_SCRIPT=<file>
packaging/         Arch / Debian / Windows packages (see packaging/README.md)
themes/            the default look's adjustments and the bundled themes (dark/light variants follow
                   the base scheme)
```

**Plugin system.** Every feature — including the "core" ones like search, backlinks and the
outline — is a bundled plugin on one API (`crates/app/src/plugins/api.rs`; see
[docs/plugins.md](docs/plugins.md) for the full guide): a `Plugin` trait
with `on_load`/`on_unload`, a `Registrar` that records every registration so unloading is
total, and registration points for markdown post-processors, code-block renderers (with
nested Markdown rendering and a Typst export hook), callout renderers, editor hooks,
commands/hotkeys, sidebar and tab views, caret popups, context menus, settings tabs and
status-line items, places in the left sidebar. Toggling a plugin applies without a restart. Plugins get read-only access
to the index and vault APIs; all writes go through the core. Settings live in
`.tephra/plugins/<id>.json`. Design for third-party plugins later; sandboxing is out of
scope.

**Layout/state.** One vault per process; opening another vault starts a new window.
Open tabs, pane splits and view modes are saved to `.tephra/workspace.json` (Obsidian's
shape) and restored on start. UI fonts are embedded in the binary so rendering is identical
on every machine.

## Working on the repo

- **Build:** Rust is pinned by `rust-toolchain.toml` (via rustup). Node.js + npm are needed
  once for `make bundles` (the embedded JS bundles are gitignored). Then `make build`
  (release build of the app plus `winshot`). Plain `cargo build --release -p tephra` works
  once the bundles exist. `make help` lists all targets.
- **Test:** `make test` — `cargo test --release --workspace` (fixture tests skip when no
  fixture is present). `make test-all` additionally runs `export-check` (every fixture note
  converts to Typst and compiles to PDF) and `ui-smoke`, the scripted UI tests, which need a
  display. The UI test list is the `for t in …` loop in the `ui-smoke` Makefile target.
- **Measure:** `make perf` — idle memory (RSS/PSS/USS summed over the whole process tree),
  cold start, typing, search and indexing; raw JSONL in `reports/` (gitignored). Set
  `VAULT=<vault>` to measure on a real vault; without it a synthetic math-heavy benchmark
  vault is generated. `make perf-obsidian` (or `OBSIDIAN=1 make perf`) adds the Obsidian
  baseline on the same vault via an isolated profile. `TEPHRA_BENCH=1` runs the in-app
  typing benchmark.
- **Package:** `make arch` / `make deb` / `make windows` / `make dist` — outputs in `dist/`,
  see `packaging/README.md` (Debian and Windows build in containers via podman).
- **Plugins and themes:** when the user wants to create or modify a plugin, work from
  [docs/plugins.md](docs/plugins.md) (the API, the registration points, how to add a bundled
  plugin — reference `crates/app/src/plugins/api.rs` and `mod.rs`). When the user wants to
  create or modify a theme or snippet, work from [docs/themes.md](docs/themes.md) (what CSS
  applies, where themes are loaded from, how to write one — reference
  `crates/app/src/theme.rs`). Keep both docs current when the plugin API or the theming
  rules change.
- **Interface:** anything a user can see follows [docs/ui-conventions.md](docs/ui-conventions.md):
  layout, controls, sizes, colour roles and contrast, wording, narrow windows. It ends with a list
  of where the code differs; remove a line when you close that gap.
- **GPUI workarounds:** code that works around a bug or gap in GPUI or gpui-kit is listed in
  [docs/gpui-workarounds.md](docs/gpui-workarounds.md) with the condition for removing it. Add an
  entry with each new one, and go through the list when upgrading either crate.
- **Commits:** [Conventional Commits](https://www.conventionalcommits.org) — `feat:`, `fix:`,
  `perf:`, `docs:`, `refactor:`, `test:`, `build:`, `chore:`, with a `!` or a `BREAKING CHANGE:`
  footer for breaking changes. The prefixes drive the next version number and the changelog
  (see Releases).
- **Releases:** never bump `version` in `Cargo.toml` by hand. [release-plz](https://release-plz.dev)
  (`release-plz.toml`, `.github/workflows/release.yml`) keeps a release PR open on `main` with
  the version bump and the `CHANGELOG.md` entries derived from the commits. Merging it tags
  `vX.Y.Z`, creates the GitHub Release (its notes come from the changelog), and CI attaches the
  Arch, Debian and Windows packages. Nothing is published to crates.io. Edit the release PR's
  changelog text before merging if an entry needs rewording.
- **Logging:** use `log::{error, warn, info, debug}!` (levels are defined at the top of
  `logging.rs`; info is the default). Log file names, paths, ids, counts and I/O errors, never
  note text, queries, URLs or setting values, nor messages that quote them.
- **Style:** small commits with clear messages; run the tests before every commit. Comments
  explain why, not what. When a vault's real content and an assumption in the code
  disagree, the vault (Obsidian compatibility) wins. Keep this file current.

## Performance targets and current numbers

Reference hardware: **Ryzen 7 7735HS + RTX 4050 Laptop GPU (6 GB), 16 GB RAM, Arch Linux,
KDE Wayland**. Baseline: **Obsidian 1.15.1 (Electron 43)** on the same machine, isolated
profile, vault open with the heaviest math note displayed. Memory is summed over the whole
process tree (RSS double-counts shared libraries; PSS splits them; USS is private only).
Cold start is exec → note visible and interactive, warm page cache, with only that note open
(`make perf` sets `TEPHRA_NO_WORKSPACE=1`, so no saved tabs are restored — as in the Obsidian
baseline run).

Targets (measured with `make perf`):

| Metric | Target |
|---|---:|
| Idle memory, vault open, heaviest math note | ≤ 50% of Obsidian's RSS (≤ ~475 MiB RSS, ≤ ~300 MiB PSS) |
| Cold start to interactive | < 1.5 s |
| Typing frame work per keystroke in a ~20 KB math-heavy note (~200 formulas, 13 images) | < 16 ms |
| Full-text search across the vault | < 100 ms |
| Full vault index (then incremental) | < 2 s |

Current numbers (latest `make perf` run on the reference machine, math-heavy note open):

| Metric | Obsidian baseline | Tephra | Target |
|---|---:|---:|---:|
| Idle RSS / PSS | 938–979 / 590–631 MiB | **242 / 227 MiB** (~25% / ~37% of Obsidian RSS/PSS) | ≤ ~475 / ~300 MiB ✓ |
| Cold start | ~2–4 s | **0.49 s** | < 1.5 s ✓ |
| Typing, plain text p50 / p95 / max | — | **7.2 / 9.3 / 10.0 ms** | < 16 ms ✓ |
| Typing inside a formula p50 / max | — | **6.6 / 8.4 ms** | < 16 ms ✓ |
| Search p50 / max | — | **0.25 / 6.2 ms** | < 100 ms ✓ |
| Full index | — | **32 ms** | < 2 s ✓ |

Related measurements on the same machine: graph view with attachments (1,630 nodes /
1,285 edges) builds in 1.3 ms and settles in ~2.5 s (Barnes–Hut, 2–3 ticks per frame only
while settling); PDF export of the math-heavy note (12 pages, ~200 formulas) takes ~1.5 s
and runs in the worker process, so the app's memory does not move.

Logging costs nothing measurable. Medians of alternating runs (12 idle, 6 typing) on a
math-heavy note, without a log file and with one at the default and debug levels:

| Metric | No log file | Info (default) | Debug |
|---|---:|---:|---:|
| Cold start | 426 ms | 431 ms | 428 ms |
| Idle RSS / PSS | 250.4 / 193.4 MiB | 250.8 / 193.8 MiB | 250.5 / 193.5 MiB |
| Typing, plain text p50 / p95 | 5.4 / 6.6 ms | 5.2 / 6.4 ms | 5.1 / 6.6 ms |
| Typing inside a formula p50 / max | 5.9 / 9.4 ms | 5.9 / 9.3 ms | 5.8 / 9.4 ms |
| Search p50 / max | 0.30 / 8.3 ms | 0.31 / 8.3 ms | 0.31 / 7.8 ms |
| Full index | 44 ms | 45 ms | 45 ms |
