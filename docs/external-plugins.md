# External plugins

An external plugin is a folder with a WebAssembly module that Tephra loads when it starts. The same
file works on Linux and Windows, and across releases of the app as long as the interface version
stays the same.

An external plugin can draw fenced code blocks, on screen and in PDF export, give callouts their look,
numbers and bodies, and take part in typing. Features that need more of the app are [built-in plugins](plugins.md).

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
numbering, the kinds of headings, callouts and formulas in a note, not their text. A plugin that takes part
in typing also gets the text around the caret, or the whole note, when one of its triggers fires, and the
files its settings name. Each call is
limited to about half a second of work, 64 MiB of memory and an answer of 4 MiB, and `plugin.wasm` to 24 MiB. When a plugin
breaks a limit or crashes, the block shows an error and the app carries on. A block that takes longer than
a frame can wait is drawn on a thread and appears when it is ready.

Every call starts a new instance, so a plugin can't remember anything between calls. The app keeps the
answers, and asks again only when the block, its width, the colours or the settings change. Typing is the
exception: see [below](#typing).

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
- **`settings`** become the plugin's settings page. The types are `toggle`, `text`, `number`, `choice`
  (with `options`, a list of `value` and `label`) and `file` (a path in the vault, for plugins that take part
  in typing). The current values arrive in `request.settings`. One with `"hidden": true` isn't on the page.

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

In the text of links, the app fills in `{title}` (the callout's title) and `{file}` (the note's name). A label
with an empty text is only a link text: nothing is shown on the callout, and the Contents panel leaves it out.

With `"environments": true` as well, people can change the callout types and add their own. The app then shows
them under the plugin's settings, with pages to edit, import and export them. It asks `callout_rules` for the
list: each group with an `environment` is an entry, and that field holds its key, name, short name and link text.
What people change is stored in three settings, which the plugin declares as hidden texts and applies in
`callout_rules` and `labels`: `customEnvironments`, `referenceOverrides` and `paletteAppearance`. The module
[`environments`](../crates/plugin-api/src/environments.rs) of the interface crate reads them.

`"contentsPanel": true` adds a sidebar panel with the note's headings and labelled callouts. A code block can
answer `Output::Contents` for the same headings inside the note, or in a PDF.

### Typing

A plugin with `"typing": true` in its manifest can change what a key does: expand a snippet, close a bracket,
move the caret. [`plugins/latex-suite`](../plugins/latex-suite) is the example.

- **`typing_rules`** is asked once, with the settings and the text of the files that settings of the type
  `file` name. It returns the plugin's triggers. A trigger is a key or any typed character, what the text
  before the caret ends with (fixed text or a regular expression), and where the caret has to be: in text,
  in a formula, in a code block.
- **`typed`** is called when a trigger fires. It gets the text around the caret, where the caret is, and what
  matched, and returns a list of edits, or `None` to let the key do what it does otherwise.

The app checks the triggers itself, so a key that fires none costs next to nothing, however slow the plugin
is. Make triggers as narrow as you can: one with neither a text nor a place wakes the plugin on every key.
`whole_note` sends the whole note, which takes longer the longer the note is.

These calls share an instance that lives until the settings change, so `typing_rules` can load what `typed`
needs into a `thread_local!`. The limits differ too:

- `typing_rules` runs on a thread and may take 5 seconds. Until it is done, keys do what they do otherwise.
- `typed` may take 100 ms. The typing waits for it, so aim for a millisecond.
- After a call that crashes or takes too long, the key does what it does otherwise and a new instance starts,
  without anything the old one remembered. After three failures within a minute the plugin is stopped until
  it is turned off and on.

Edits are made only when the call has finished, so a failure never leaves half of them in the note.
The `status` lines of the rules appear on the plugin's settings page, for mistakes in the user's files, for example.
Mistakes that only show while typing, such as a user's function that throws, go into `problems` of the reply. The
app prints their messages to the terminal and logs only the number of the definition, because a message can
quote the user's files.

### Settings from Obsidian

`"obsidianSettings": "<id>"` names a community plugin for Obsidian. Where the vault has settings of that plugin
with the same keys, they are the defaults of yours. They are read, never written. A setting with
`"obsidianSwitch": "<key>"` takes the value only if that setting of the community plugin is on.

### Other languages

Any language that compiles to WebAssembly without imports works. The module exports its `memory` and two
functions, `tephra_alloc` and `tephra_call`. Requests and answers are JSON. The
[interface crate](../crates/plugin-api/src/lib.rs) describes both.

## Shipping a plugin with the app

Add the crate to `plugins/<id>/`, named `tephra-<id>`, with its `plugin.json`. `make plugins` builds everything in
that folder into `target/release/plugins/`, and the packages include it. In `release-plz.toml`,
add the crate to `changelog_include`, and give it an entry that marks it as new. Remove that entry after the first
release with the crate. If it is left in place, `tools/check-release-config.sh` fails in CI and the next release
pull request isn't opened.

A plain `cargo build` doesn't build the plugins, so run `make plugins` after changing one.

A plugin that ships with the app can have an `obsidianCache` in its manifest: pictures that a community plugin
for Obsidian keeps of the same blocks. The plugin answers `cache_key` with the text that is hashed, and the app
writes the figure as an SVG, removes unused ones and adds the settings for it
([`picture_cache.rs`](../crates/app/src/plugins/picture_cache.rs)). In an installed plugin it is ignored.

## Changing the interface

Adding a kind of request, or an optional manifest field, keeps old plugins working. Raise `API_VERSION`
in `crates/plugin-api` when they would stop working: the app leaves out plugins made for another version
and says so in the log.
