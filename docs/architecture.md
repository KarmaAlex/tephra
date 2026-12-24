# Architecture

Tephra is a Rust workspace: a core library without any interface code, and a
[GPUI](https://gpui.rs) app on top of it (through `gpui-kit`, pinned in `Cargo.toml`). There is no
web view. This page is the map; each module's header comment has the details.

```
crates/core    tephra-core — platform-agnostic core
               buffer.rs    Document: rope holding the note's exact text, byte-offset
                            selections, undo/redo with time-based grouping
               file.rs      load (UTF-8; else read-only), atomic save with conflict check; a byte
                            order mark stays out of the text and in the file
               markdown/    Obsidian-flavoured parser: block splitter + inline tokenizer
                            (wikilinks, embeds, ==highlight==, $math$, callouts, tables,
                            ^block-id, %%…%%); every node carries its source byte range
               index.rs     vault index: links, headings, tags, block ids, callouts,
                            backlinks, rename/merge plans; unique generation counter
               links.rs     what a link points at, whatever the case or the Unicode form of names
               merge.rs     joins two notes: their texts, and their properties in one frontmatter
               search.rs    full-text search, subset of Obsidian's query syntax; match-case,
                            whole-word and regex options (also used by find in note)
               replace.rs   search and replace: the edits for every match, $1-style references
               sort.rs      file-list sort orders (alphanumeric, case/accent-insensitive)
crates/app     tephra — the GPUI app
               editor/      live-preview editor on gpui-kit's editor-host API: a projection
                            maps document+selection to a BlockNode tree whose text leaves
                            hold Text / Hidden / Atom segments; constructs intersecting the
                            caret reveal their source; blocks are cached by (text, reveal),
                            so a keystroke rebuilds one block; find.rs is the find and replace bar,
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
               plugins/external.rs  runs WebAssembly plugins: limits, answers kept, slow blocks
                            finished on a thread; plugins/draw.rs paints their vector figures
                            and turns them into Typst
               plugins/external_notes.rs  callouts, labels and references as external plugins
                            define them; note_items.rs finds them, set_lines.rs draws pseudocode
               plugins/environments/  the settings pages where such callout types are added and
                            changed; share.rs reads and writes the file they are exported to
               plugins/external_typing.rs  external plugins that take part in typing: matches their
                            triggers natively, keeps an instance of each, makes their edits
               plugins/picture_cache.rs  the obsidian-desmos SVG cache: same file names, kept
                            tidy (the plugin draws, the app writes)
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
                            see themes.md
crates/plugin-api   tephra-plugin-api — the interface between the app and WebAssembly plugins
plugins/       external plugins that ship with the app, one crate each: charts,
               dot-graphs (DOT parser; stress, layered, circular and radial layouts; label placement),
               academic-notes (callout types, numbering, pseudocode parser), plots (LaTeX expression parser and evaluator, adaptive sampling, marching squares),
               mermaid (parsing and layout by the `merman` crate; turns its shapes or SVG into figures) and
               latex-suite (snippets; runs the user's JavaScript in its own QuickJS)
tools/build-plugins.sh   builds them into target/release/plugins/
tools/check-release-config.sh   finds leftover entries for new crates in release-plz.toml
tools/js-bundles   builds the embedded MathJax-SVG and headless-CM6 bundles (Node, esbuild)
tools/perf         `make perf` harness: proctree.py (process-tree memory), run_perf.sh,
                   obsidian_run.mjs (Obsidian baseline, isolated profile)
tools/winshot      KWin screenshot tool used by the scripted UI tests
tests/ui/          scripted UI tests: they drive the real binary with TEPHRA_SCRIPT=<file>
packaging/         Arch / Debian / Windows packages (see packaging/README.md)
themes/            the bundled themes, files that come with the app (dark/light variants follow the
                   base scheme); the default look is embedded, in crates/app/assets/
```

## From a file to the screen

1. `core/file.rs` loads the note and `core/buffer.rs` holds its exact text in a rope.
2. `core/markdown/` parses the text into nodes that carry their source byte range.
3. `editor/projection.rs` maps the document and the selection to blocks. A construct the caret is in
   shows its source, everything else is rendered.
4. `editor/render.rs` and `editor/element.rs` lay the blocks out and draw them. Blocks are cached by
   their text and whether they are revealed, so a keystroke rebuilds one block.
5. Autosave writes the buffer back through `core/file.rs`, which refuses to overwrite a file that
   changed on disk in the meantime.

## Plugins

Every feature, including search, backlinks and the outline, is a bundled plugin on one API
(`crates/app/src/plugins/api.rs`). A `Plugin` registers what it adds through a `Registrar`, which
records every registration, so turning a plugin off removes all of it without a restart. Plugins
read the vault index; every write to a note goes through the core. [plugins.md](plugins.md) is the
full guide.

Plugins can also be WebAssembly modules, found at start-up in the app's folder and in the per-user config
folder (`crates/app/src/plugins/external.rs`). They run in an interpreter without access to files or the
network, and appear to the rest of the app as ordinary plugins. [external-plugins.md](external-plugins.md)
explains the format.

## Vaults and saved state

- One process has one vault open. Opening another vault starts a new window in its own process.
- `.obsidian/` in the vault is only ever read. The app's own files are in `.tephra/` beside it:
  `app.json`, `plugins.json`, `plugins/<id>.json`, `hotkeys.json` and `workspace.json` (open tabs,
  panes and view modes, in Obsidian's format).
- Settings that belong to the user and not to a vault are in the per-user config folder
  (`~/.config/tephra`, `%APPDATA%\tephra`): the vault list, installed themes and logs.
- UI fonts are embedded in the binary, so text looks the same on every machine.
