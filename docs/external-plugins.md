# External plugins

An external plugin is a folder with a WebAssembly module that Tephra loads when it starts. The same
file works on Linux and Windows, and across releases of the app as long as the interface version
stays the same.

An external plugin can draw fenced code blocks, on screen and in PDF export, and give callouts their look,
numbers and bodies. Features that need more of the app are [built-in plugins](plugins.md).

## Installing one

Copy the plugin's folder into `plugins/` in the per-user config folder (`~/.config/tephra/plugins/`,
`%APPDATA%\tephra\plugins\` on Windows), restart Tephra, and turn the plugin on in Settings → Plugins,
under "Installed by you".

Plugins that come with the app are in `plugins\` beside `tephra.exe`, or in `/usr/share/tephra/plugins/`
on Linux, and start turned on. An installed plugin can't take the id of one that came with the app. Plugins
inside a vault are never loaded, so opening someone else's vault doesn't run their code.

A plugin that can't be loaded is left out, and the log says why.

## What a plugin can't do

A module has no access to files, the network, the clock or the rest of the app. It sees only the code
block or callout it is asked to draw, the room for it, the theme's colours, its own settings, and, for
numbering, the kinds of headings, callouts and formulas in a note, not their text. Each call is
limited to about half a second of work, 64 MiB of memory and an answer of 4 MiB. When a plugin
breaks a limit or crashes, the block shows an error and the app carries on. A block that takes longer than
a frame can wait is drawn on a thread and appears when it is ready.

Every call starts a new instance, so a plugin can't remember anything between calls. The app keeps the
answers, and asks again only when the block, its width, the colours or the settings change.

## Writing one

[`plugins/charts`](../plugins/charts) is a complete example. A plugin is a Rust library crate:

```toml
[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
tephra-plugin-api = { git = "https://github.com/KarmaAlex/tephra" }
```

```rust
use tephra_plugin_api::{export_plugin, Align, BlockRequest, Output, Plugin, Prim};

pub struct Shout;

export_plugin!(Shout);

impl Plugin for Shout {
    fn render_block(request: &BlockRequest) -> Output {
        let text = request.code.trim().to_uppercase();
        let prims = vec![Prim::Text { x: request.width / 2.0, y: 8.0, text, size: 24.0, color: request.colors.text, align: Align::Center }];
        Output::Figure { width: request.width, height: 48.0, prims }
    }
}
```

Beside the module goes `plugin.json`:

```json
{
  "api": 1,
  "id": "shout",
  "name": "Shout",
  "version": "1.0.0",
  "description": "Shows text in capitals.",
  "codeLanguages": ["shout"],
  "settings": [
    { "key": "big", "label": "Larger text", "type": "toggle", "default": false }
  ]
}
```

- **`id`** has lowercase letters, digits and hyphens, and is the name of the folder. It also names the
  settings file, so don't change it after a release.
- **`settings`** become the plugin's settings page. The types are `toggle`, `text`, `number` and `choice`
  (with `options`, a list of `value` and `label`). The current values arrive in `request.settings`.

Build it, and put both files in one folder:

```sh
rustup target add wasm32-unknown-unknown
```

```sh
cargo build --release --target wasm32-unknown-unknown
```

```
shout/
  plugin.json
  plugin.wasm      target/wasm32-unknown-unknown/release/shout.wasm, renamed
```

### Drawing

`Output::Figure` has a size, no wider than `request.width`, and a list of shapes (`Prim`) with the origin at
the top left. The app paints them on screen and typesets them in PDFs, where the colours are the ones for
paper, so take colours from `request.colors`. `frame` draws a thin border around the figure, and `errors` are
listed below it on screen. `Output::Message` shows a line of text instead,
for a mistake in the block, for example. A message isn't exported: the PDF shows the block's code.

### Callouts

A plugin with `"callouts": true` in its manifest implements up to three more functions.
[`plugins/academic-notes`](../plugins/academic-notes) uses all of them.

- **`callout_rules`** is asked once. For each group of callout types it gives the look, the colours, the name,
  an optional mark at the end of the body, and commands with their closing statements, which Enter adds.
- **`labels`** gets the note's headings, callouts and formulas in order, and returns the text shown on each
  one ("Theorem 1.2") and the text of links to it ("thm 1.2"). It is asked again only when that list changes,
  so typing costs nothing.
- **`callout_body`** draws the body of the groups whose rules say `draws_body`, as numbered and indented lines of
  text, maths and keywords.

`"contentsPanel": true` adds a sidebar panel with the note's headings and labelled callouts. A code block can
answer `Output::Contents` for the same headings inside the note, or in a PDF.

### Settings from Obsidian

`"obsidianSettings": "<id>"` names a community plugin for Obsidian. Where the vault has settings of that plugin
with the same keys, they are the defaults of yours. They are read, never written.

### Other languages

Any language that compiles to WebAssembly without imports works. The module exports its `memory` and two
functions, `tephra_alloc` and `tephra_call`. Requests and answers are JSON. The
[interface crate](../crates/plugin-api/src/lib.rs) describes both.

## Shipping a plugin with the app

Add the crate to `plugins/<id>/`, named `tephra-<id>`, with its `plugin.json`. `make plugins` builds everything in
that folder into `target/release/plugins/`, and the packages include it. Add the crate to
`changelog_include` in `release-plz.toml`.

A plain `cargo build` doesn't build the plugins, so run `make plugins` after changing one.

A plugin that ships with the app can have an `obsidianCache` in its manifest: pictures that a community plugin
for Obsidian keeps of the same blocks. The plugin answers `cache_key` with the text that is hashed, and the app
writes the figure as an SVG, removes unused ones and adds the settings for it
([`picture_cache.rs`](../crates/app/src/plugins/picture_cache.rs)). In an installed plugin it is ignored.

## Changing the interface

Adding a kind of request, or an optional manifest field, keeps old plugins working. Raise `API_VERSION`
in `crates/plugin-api` when they would stop working: the app leaves out plugins made for another version
and says so in the log.
