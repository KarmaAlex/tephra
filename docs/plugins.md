# Plugins

Every feature in Tephra is a plugin, including the ones Obsidian ships as core plugins
(search, backlinks, outline, …) and the ones it gets from community plugins (LaTeX Suite,
Academic Notes, Horizontal Blocks, …). All of them use the same API. None of them has a private
hook into the app. That API lives in
[`crates/app/src/plugins/api.rs`](../crates/app/src/plugins/api.rs), and the host that loads
and unloads plugins lives in [`crates/app/src/plugins/mod.rs`](../crates/app/src/plugins/mod.rs).

This page is about built-in plugins: Rust code compiled into the app. Plugins can also be WebAssembly
modules in a folder of their own, which anyone can write and install. They can do less so far, and
have their own guide: [external-plugins.md](external-plugins.md).

## Bundled plugins

These are listed in load order (`bundled()` in `plugins/mod.rs`, then the external ones). Each one can be turned off in
Settings → Plugins; unless noted, it is on by default.

| Id | Name | What it does |
|---|---|---|
| `spellcheck` | Spell check | Underlines misspelled words using Hunspell dictionaries. Right-click for suggestions or to add a word. |
| `search` | Search | Searches all notes (Ctrl+Shift+F): words, "phrases", exclusions, OR, and the `path:`, `file:`, `tag:` and `content:` filters, with match case, whole word and regex toggles (Alt+C / Alt+W / Alt+R). Ctrl+Shift+H replaces what was found, see [Replacing](#replacing). |
| `switcher` | Quick switcher | Opens a note by name (Ctrl+O), or creates it. |
| `command-palette` | Command palette | Runs any command by name (Ctrl+P). |
| `daily-notes` | Daily notes | Opens today's note, created from a template the first time, and steps to the previous or next one. |
| `templates` | Templates | Inserts a template note at the caret, with the title, date and time filled in. |
| `note-composer` | Note composer | Merges notes, and extracts the selection or a heading's section into a new note. Links follow, and the properties of merged notes are combined: lists are joined, other values stay the target's. |
| `file-recovery` | File recovery | Keeps local snapshots of your notes (on this computer, not synced) so lost text can be recovered. |
| `page-preview` | Page preview | Previews a linked note when you hover the link. |
| `graph` | Graph view | Shows the whole vault as a graph in a tab, or the active note's neighbourhood in the sidebar. |
| `bookmarks` | Bookmarks | Bookmarks notes, folders, headings and searches. |
| `backlinks` | Backlinks | Notes that link to the active note, and unlinked mentions of its name. |
| `outgoing-links` | Outgoing links | Notes and files the active note links to or embeds. |
| `outline` | Outline | The active note's headings; click one to jump to it. |
| `tag-pane` | Tags | All tags in the vault with their counts; click one to search for it. |
| `academic-notes` | Academic Notes | Numbered theorem-like, figure, table and algorithm callouts, numbered equations, references that show numbers, pseudocode, and the contents block. Environments can be added, changed, imported and exported in its settings. An [external plugin](external-plugins.md) that comes with the app. |
| `copy-block-link` | Copy block link | Copies a link or embed to a heading or block, adding a `^id` when needed. |
| `editing-toolbar` | Editing toolbar | A formatting popup beside selected text, a + button on empty lines, and an optional toolbar above the note. Every button is also a command. |
| `charts` | Charts | Draws ```` ```chart ```` blocks (Obsidian Charts syntax), also in PDF export. An [external plugin](external-plugins.md) that comes with the app. |
| `dot-graphs` | DOT graphs | Draws ```` ```dot ```` and ```` ```graphviz ```` blocks, graphs of nodes and edges in [Graphviz's language](dot-graphs.md), also in PDF export. An [external plugin](external-plugins.md) that comes with the app. |
| `latex-suite` | LaTeX snippets | Snippets, tabstops, tabout, auto-fraction, matrix shortcuts, auto-enlarged brackets and the inline math preview, compatible with Latex Suite. An [external plugin](external-plugins.md) that comes with the app. |
| `mermaid` | Mermaid | Draws ```` ```mermaid ```` blocks: [flowcharts, sequence diagrams and the other Mermaid diagrams](mermaid.md), also in PDF export. An [external plugin](external-plugins.md) that comes with the app. |
| `pdf-export` | PDF export | Exports a note to PDF through Typst, with a preview before saving. |
| `word-count` | Word count | Words and characters of the note or the selection, in the status line. |
| `plots` | Plots | `desmos-graph` blocks (the Desmos plugin's syntax) drawn natively as vectors: functions, implicit curves, shaded inequalities, points; also in PDF export. An [external plugin](external-plugins.md) that comes with the app. Setting "Save graphs for Obsidian" (automatic / on / off): on save, writes each graph as the SVG obsidian-desmos looks for and trashes the files of graphs edited away; a command removes unused ones. |
| `horizontal-blocks` | Horizontal blocks | Off by default. Side-by-side, resizable columns from ```` ```horizontal ```` / ```` ```hblock ```` blocks, compatible with the community plugin. |

### Replacing

Ctrl+H replaces in the open note and Ctrl+Shift+H in all notes. Both use the search's options for
case, whole words and regular expressions.

![Dates being rewritten in the open note and in all notes, each new date shown beside the struck-out old one](../assets/screenshots/replace.png)

- **In a note**, Enter replaces the selected match and moves to the next, and Ctrl+Enter replaces all
  of them as one undo step.
- **In all notes**, the results show each change before it is made. Ctrl+Enter replaces everything,
  and the button beside a note only what is in that note. Undo puts the notes back, except the ones
  that changed since.
- **Filters** such as `path:` and `tag:` choose the notes. The search needs exactly one text to
  replace, so a phrase goes in quotes. With regular expressions on, the whole search is the
  expression and there are no filters.

With regular expressions on, the replacement can use what was matched:

| Write | For |
|---|---|
| `$1`, `$2`, … | The text of a group. `${1}` separates it from a digit that follows. |
| `$<name>` or `${name}` | The text of a named group, `(?<name>…)` |
| `$&` or `$0` | The whole match |
| `$$` | A dollar sign. A `$` that refers to nothing stays as it is. |
| `\n`, `\t` | A line break, a tab. Before a letter they stay as they are, so `\nu` and `\text` are LaTeX. |

Expressions use the syntax of Rust's [regex](https://docs.rs/regex/latest/regex/#syntax) library,
which has no look-around and no backreferences inside the expression. Empty matches are skipped.

## How a plugin works

A plugin is a type that implements `Plugin`:

```rust
pub trait Plugin: 'static {
    fn manifest(&self) -> &PluginManifest;
    fn on_load(&mut self, settings: &serde_json::Map<String, Value>, reg: &mut Registrar);
    fn on_unload(&mut self) {}
}
```

- **`manifest`** describes the plugin: its id, name, version, description, whether it is
  enabled by default, its settings, and the code-block languages it renders.
- **`on_load`** gets the plugin's current settings, with defaults filled in, and registers
  everything the plugin contributes through the `Registrar`. Loading has no access to the app
  or a window. Anything that needs them runs later, from a callback the plugin registered.
- **`on_unload`** is only for extra cleanup. The host removes every registration itself: the
  `Registrar` tags each entry with the plugin's id, and unloading drops all of them.

Turning a plugin on or off in Settings → Plugins takes effect immediately, with no restart.
Changing one of its settings unloads and reloads it, so `on_load` sees the new values.

### Where state lives

All of it lives in the vault's `.tephra/` folder, next to `.obsidian/`, never inside it.
`.obsidian/` is read-only for the app and for plugins:

| File | What it holds |
|---|---|
| `.tephra/plugins.json` | `{"enabled": [...], "known": [...]}`: which plugins are on. A plugin missing from `known` (one added in a newer version) starts with its `enabled_by_default`. |
| `.tephra/plugins/<id>.json` | That plugin's settings. Keys the plugin no longer declares are kept, not dropped. |
| `.tephra/hotkeys.json` | Your hotkey overrides, by command id. |

A plugin that imports an Obsidian community plugin's data (Horizontal Blocks reads
`.obsidian/plugins/horizontal-blocks/data.json`, for example) reads that file and writes its
own copy under `.tephra/`.

## The manifest and settings

```rust
PluginManifest {
    id: "word-count",            // also the settings file name and the command namespace
    name: "Word count",
    version: "0.1.0",
    description: "Shows the word and character count in the status line.",
    group: PluginGroup::Writing, // its section in Settings → Plugins
    enabled_by_default: true,
    settings: vec![/* SettingSpec */],
    code_languages: &[],         // e.g. &["chart"]
}
```

Keep the description to a few words: it stands under the name in the list of plugins.

Each `SettingSpec` has a `key`, `label`, `description`, `kind` and `default` (a JSON value).
The plugin's settings page is generated from them and opens from the gear beside its switch.
The kinds are:

- `Toggle`: a switch.
- `Text`: a text box.
- `Number`: a number box.
- `Choice(vec![(value, label), …])`: a dropdown.
- `Format`: a date format. `{}` in the description stands for today's date written that way.
- `Note`: a note of the vault, picked from a list.
- `Hidden`: stored and passed to the plugin, but not shown. Use it for advanced values
  imported from Obsidian.

Settings that a generated row can't express go in a custom section registered with
`settings_tab`.

The host's helpers change settings from inside a running plugin:

- `PluginHost::set_setting` and `PluginHost::set_settings` change values, save them and reload
  the plugin.
- `PluginHost::store_settings` saves values the plugin reads while it runs (the last colour
  picked, for example) without reloading it.

`code_languages` lists the fenced-code languages the plugin renders. While the plugin is off,
those blocks show as plain code with a "<name> plugin disabled" note, instead of silently
looking like ordinary code.

## Registration points

Everything below is a method on `Registrar`. Ids given to commands, sidebar views and tab views
are namespaced automatically as `<plugin id>:<id>`.

| Method | What it adds |
|---|---|
| `command(Command)` | A command in the palette, with an optional default hotkey (`ctrl-shift-l`). You can rebind it in Settings → Shortcuts. |
| `nav_item(NavItem)` | A labelled place at the bottom of the left sidebar (Today, Graph). For places people go to often; everything else is a command. |
| `status_item(StatusItem)` | Text in the status line, recomputed on every render from the active editor. |
| `sidebar_view(SidebarView)` | A view in the left sidebar (ways to find a note) or the right one (views of the open note). `tab` is the one-word label of its tab; views with the same label are stacked in one tab. With `None` it has no tab, and `show_view` opens it. `count` puts a number beside the label. An `extra` view is only shown under the others of its tab (the linked mentions under the outline). |
| `tab_view(TabViewType)` | A view that opens in a tab like a note (the graph, images). |
| `toolbar(ToolbarSlot)` | A toolbar above the focused pane's editor (the editing toolbar). Register it with `shown: false` while it is hidden: the note header has a button that runs its `toggle`. |
| `editor_bar(EditorBar)` | A small bar over the text, beside the selection (`BarPlace::Selection`, the formatting popup) or on an empty line (`BarPlace::EmptyLine`, the + button). `render` is given the room there is and returns the bar's width with the bar, or `None` to show nothing. |
| `menu_item(MenuItem)` | An entry in the file list's right-click menu and the note header's menu (`MenuTarget::File`), in the header's menu only (`MenuTarget::Note`), or in the editor's right-click menu (`MenuTarget::Editor`). |
| `editor_menu(EditorMenuProvider)` | Editor right-click entries computed when the menu opens, such as spelling suggestions. |
| `settings_tab(SettingsTab)` | A custom section under the plugin's generated settings. |
| `settings_pages(SettingsPages)` | More of the settings, built from `settings_row` items. `page("")` is shown under the generated settings; `open_plugin_page(id, path, …)` opens any other path as a page of its own in the same window, as "Academic Notes / Theorem". For lists whose entries have settings of their own. |
| `code_block_renderer(lang, impl CodeBlockRenderer)` | Draws fenced code blocks of one language. The source shows while the caret is inside the block. It can also export the block to Typst for PDF. |
| `callout_renderer(impl CalloutRenderer)` | Claims callout types: their style, numbering (`Theorem 1.2`, `(1.2)`), a custom body, its Typst export and an end mark. |
| `link_labeler(Rc<dyn LinkLabeler>)` | Display text for alias-less internal links (`[[#^lemma1]]` → "Lemma 1.1"). |
| `editor_hook(Rc<dyn EditorHook>)` | Typing behaviour, like a CodeMirror extension. It sees characters and Tab/Enter/Backspace before the editor does, and returns `true` to consume them. |
| `text_decorator(Rc<dyn TextDecorator>)` | Underlines ranges of the text (spell checking). Called once per block and cached until the block's text or the decorator's `revision()` changes. |
| `caret_popup(Rc<dyn CaretPopupProvider>)` | A card that follows the caret while editing (LaTeX Suite's math preview). |
| `hover_policy(Rc<dyn HoverPolicy>)` | Decides whether hovering an internal link shows its preview. |
| `vault_listener(Rc<dyn VaultListener>)` | Hears about renames, deletions and note changes, whether saved from the app or made on disk by something else. |

A plugin whose popup or settings section waits for work on a thread keeps the `Refresher` that `refresher()` returns, and
calls its `refresh()` when the work is done: the windows then ask again.

When several plugins claim the same callout type, the one that loads first wins. Load order is
the order of `bundled()` in `plugins/mod.rs`, which is also the order of the sidebar tabs and of the places under them.

### Keep render callbacks cheap

`SidebarView::render` and `count`, `ToolbarSlot::render`, `EditorBar::render` and `StatusItem::text` run on every render of the
window. Cache results by the document's version or the vault index's generation, or keep state
in an entity created on first use. The [performance targets](performance.md) (under
16 ms of frame work per keystroke) apply to plugins as well.

## What a plugin can reach

- **Commands, places and menu actions** get an `ActionCtx`: the window, the app context, the
  active editor, and `workspace()`.
- **`WorkspaceHandle`** is the workspace as plugins see it. With it a plugin can:
  - open notes (`open`, at a byte offset or a `#Heading` / `#^block` subpath);
  - read and replace a note's text (`note_text`, `set_note_text`); replacing goes through the
    note's editor when it's open, so the change can be undone;
  - edit several notes at once and take that back (`edit_notes`, `undo_edits`);
  - create notes (`create_note`, `create_note_with`, `create_file`) and merge them
    (`merge_notes`);
  - ask for the link text Obsidian would write (`link_to`);
  - open tab views, show sidebar views, preview links, and toggle focus mode.
- **Sidebar views and toolbars** get a `ViewCtx`: the active editor, the vault (index and
  attachments), the active note's vault path, any argument handed over by `show_view`, and the
  `width` the view has.
  Read the vault from here while rendering. The workspace itself can't be read during a render,
  so `ctx.workspace` is only for click handlers.
- **Editor hooks** get an `EditorApi`. It reads the document (`text`, `slice`, `selection`,
  `path`), edits it (`replace`, `set_caret`, `set_selection`), inserts snippets with tabstops,
  and asks about the context at a position (`math_at`, `code_block_at`). `insert_snippet`
  edits only the part of the range that changes, so text the replacement keeps (a character a
  regex trigger matched before the snippet) leaves surrounding tabstops alone. A snippet
  inserted inside another one nests: its tabstops come first, and if it has a single tabstop,
  it gets an extra stop at its end so Tab leaves it before moving on to the outer snippet.
- **The vault index** (`tephra_core::index::VaultIndex`: links, headings, tags, block ids,
  backlinks) is read-only. Borrow it briefly, and never across a call back into the workspace.

Every write to a note goes through the workspace and the core, which own the safety checks.
Saves are atomic, a newer file on disk is never overwritten, and links are updated on rename.
A plugin never writes a note file itself. It may write its own files under `.tephra/`, and it
must write them atomically: write a temporary file, then rename it over the real one, as
`plugins/mod.rs` does with `write_atomic`.

## Adding a built-in plugin

1. Create `crates/app/src/plugins/<name>.rs`, or a folder with a `mod.rs` for a bigger plugin.
   [`word_count.rs`](../crates/app/src/plugins/word_count.rs) is the smallest complete
   example: a manifest, a `status_item`, and a unit test.
2. Add `pub mod <name>;` to `plugins/mod.rs` and add the plugin to `bundled()`. Its position in
   that list is its load order.
3. Give it a unique `id`. The id names its settings file and namespaces its commands, so don't
   change it after release: saved settings and hotkeys would be lost.
4. If it reimplements an Obsidian community plugin, read that plugin's settings and data from
   `.obsidian/plugins/<id>/` (read-only) and keep your own copy in `.tephra/`. Match the
   original's Markdown syntax exactly: notes have to look the same in both apps.
5. Test it:
   - Unit-test the pure parts next to the code.
   - The host's tests (`toggling_registers_and_unregisters_everything` in `plugins/mod.rs`)
     check that unloading leaves no registrations behind. A new registration point must be
     added to `Registry::remove_plugin` and `Registry::count`, and to that test.
   - For behaviour in the running app, add a scripted UI test in `tests/ui/` and list it in
     the `ui-smoke` target of the `Makefile` ([testing.md](testing.md) explains how).

When you add or change a registration point, update this file as well.
