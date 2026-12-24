<p align="center"><img src="assets/tephra-banner.png" alt="Tephra" width="340"></p>

<p align="center">
  <em>A lightweight, Obsidian-compatible notes app for the desktop</em>
</p>

![A note in Tephra, with the file list on the left and its outline and linked mentions on the right](assets/screenshots/editor.png)

Tephra opens your existing Obsidian vaults in place. It is a native app (Rust and
[GPUI](https://gpui.rs), no Electron) that starts in about half a second and uses about a quarter of
Obsidian's memory on a math-heavy note ([measurements](docs/performance.md)).

- **Live preview** that shows the Markdown source only where the caret is, plus reading and source
  views, tabs and split panes.
- **Typeset math**, LaTeX snippets, numbered theorems and equations, function plots, charts,
  [Mermaid diagrams](docs/mermaid.md), and [graphs of nodes and edges](docs/dot-graphs.md).
- **Links and discovery:** backlinks, graph, outline, tags, bookmarks, and full-text search with
  Obsidian's query syntax, and replacing in one note or all of them.
- **Everyday tools:** daily notes, templates, spell check, file recovery and PDF export.
- **Your vault stays yours:** `.obsidian/` is only read, notes stay plain Markdown, and a file that
  changed on disk is never overwritten.

Each feature is a plugin that you can turn off in Settings → Plugins; the
[full list](docs/plugins.md#bundled-plugins) says what each one does. Obsidian's community plugins
don't run in Tephra, but you can install [plugins made for it](docs/external-plugins.md); so far these can
draw code blocks.

| | |
|---|---|
| ![Numbered definition and theorem callouts above a function plot](assets/screenshots/maths.png) | ![The formatting popup under selected text, in the light Tidepool theme](assets/screenshots/formatting.png) |
| Theorems, proofs and plots | Formatting popup, in the light Tidepool theme |

## Install

Download the package for your system from the
[latest release](https://github.com/KarmaAlex/tephra/releases/latest):

| System | Install |
|---|---|
| Arch Linux | `sudo pacman -U tephra-*-x86_64.pkg.tar.zst` |
| Debian 12+, Ubuntu 22.04+ | `sudo apt install ./tephra_*_amd64.deb` |
| Windows 10 (1903) or later | Unpack the zip and run `tephra.exe` |

To build it yourself, see [CONTRIBUTING.md](CONTRIBUTING.md#get-it-running).

## Use

Start Tephra from the application menu and choose a vault, or give it a folder or a note:

```sh
tephra path/to/vault
```

```sh
tephra path/to/note.md
```

A note opens in the vault that contains it, on top of the tabs you had open. A file that is in no
vault opens on top of the last vault; if there is none, its folder opens as a vault.

`Ctrl+O` opens a note by name and `Ctrl+P` runs any command. Shortcuts can be changed in
Settings → Shortcuts.

## Themes

Four themes are included beside the default look, each in dark and light: **Tephra**,
**Catppuccin Macchiato**, **Tidepool** and **Heather**. Obsidian themes and CSS snippets work too, but
only their CSS variables (colours, sizes) apply. Themes installed in the vault are offered in
Settings → Appearance, and so are those in the `themes/` folder described below.
[docs/themes.md](docs/themes.md) explains what a theme can change and how to write one.

## Settings and files

| Where | What |
|---|---|
| `<vault>/.tephra/` | The vault's settings, plugin settings, shortcuts and open tabs |
| `~/.config/tephra/` (Windows: `%APPDATA%\tephra\`) | The list of vaults, `themes/`, `plugins/` and `logs/` |

Where Tephra has no setting of its own yet, it starts from the one in `.obsidian/`: the theme, for
example, or the folder for pasted images.

### Logs

Each session writes `logs/latest.log` in the per-user folder; earlier sessions' logs are named
after the time they began (`2026-12-15_14-36-01.log`). Settings → Advanced sets the level
(errors, warnings, info or debug; info by default) and how many past logs are kept (5 by
default). `TEPHRA_LOG_LEVEL=error|warn|info|debug` overrides the level for one run, and
`TEPHRA_LOG=<file>` logs to another file. Logs contain file names and paths, never note text.

## Reporting issues

Found a bug? Open an issue with the
[bug report template](https://github.com/KarmaAlex/tephra/issues/new?template=bug_report.yml).
It asks for the app version, your OS, a description and the steps to reproduce; a log and a
small Markdown sample that shows the problem help a lot. Issues are public, so leave out
private note content.

## Contributing

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers setting up, the rules of the
project and how to send a change, and links to the rest of the developer documentation.

## Attributions

Tephra itself is MIT-licensed (see [LICENSE](LICENSE), © 2026 Alessandro Di Martino).

It stands on these works:

- **[GPUI](https://gpui.rs)** (via the `gpui-kit` crate, by Zed) — the UI framework.
- **[RaTeX](https://crates.io/crates/ratex-parser)** — a native Rust port of KaTeX used to
  typeset math; [MathJax](https://www.mathjax.org) (run in [QuickJS](https://bellard.org/quickjs/)
  via `rquickjs`) is the fallback for the few formulas RaTeX rejects. The headless
  [CodeMirror 6](https://codemirror.net) bundle (`@codemirror/state`, `@lezer/markdown`) is
  embedded for the editor's source-mode engine.
- **[Typst](https://typst.app)** (with `typst-pdf`, `resvg`) — PDF export, run in a separate
  worker process.
- **[merman](https://github.com/Latias94/merman)**, a version of [Mermaid](https://mermaid.js.org) in
  Rust, and **[usvg](https://github.com/linebender/resvg)** — Mermaid diagrams. The licenses of
  everything in that plugin are in [`THIRD-PARTY.txt`](plugins/mermaid/THIRD-PARTY.txt).
- **[spellbook](https://crates.io/crates/spellbook)** with Hunspell dictionaries — spellcheck.
- **[DejaVu fonts](https://dejavu-fonts.github.io)** (Bitstream Vera license) and
  **[IBM Plex Sans](https://github.com/IBM/plex)** (SIL Open Font License 1.1) — embedded into
  the binary so rendering is identical on every machine; their licenses are in
  `crates/app/assets/fonts/`.
- The full dependency list, with exact versions, is in `Cargo.lock`.

Obsidian is a trademark of Obsidian.md. Tephra is an independent project, not affiliated with
or endorsed by Obsidian; it reads Obsidian vaults and their `.obsidian/` settings but ships
none of Obsidian's code.

## License

MIT — see [LICENSE](LICENSE). The embedded UI fonts (DejaVu, IBM Plex Sans) carry their own
licenses in `crates/app/assets/fonts/`.
