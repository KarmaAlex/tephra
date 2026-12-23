# Themes and CSS snippets

Tephra reads Obsidian themes and CSS snippets, but it is not a web browser: GPUI has no CSS
engine. Only the **CSS variables** a theme or snippet declares are used. Rules that style
elements directly (`.markdown-preview-view h1 { text-transform: … }`), `@media`, `@font-face`
and the like are ignored. Settings → Appearance counts the ignored rules per file, so you can
see how much of a theme applies.

The code is [`crates/app/src/theme.rs`](../crates/app/src/theme.rs), with the CSS parsing in
[`crates/app/src/css.rs`](../crates/app/src/css.rs).

## Choosing a look

In Settings → Appearance:

- **Base color scheme**: light, dark, or follow the system.
- **Theme**: click a preview to apply it. The previews use the light or dark colours in use.
  - **Default**: Obsidian's own look, with a few colours adjusted so that links, faint text and
    callout titles can be read ([`default-look.css`](../crates/app/assets/default-look.css)).
  - The bundled themes. Each is one theme with a dark and a light variant, and the base color
    scheme picks which one applies:
    - **Tephra**: volcanic ash with ember orange, and warm paper.
    - **Catppuccin Macchiato**: Catppuccin's Macchiato, with Latte as the light variant.
    - **Tidepool**: deep teal with coral, and sea-glass white.
    - **Heather**: dusky plum with pink, and pale lilac.
  - Any installed theme (see below). It applies over Obsidian's own values, without the
    adjustments of the default look, so it looks as its author meant it to.
- **CSS snippets**: switch each snippet in the vault's `.obsidian/snippets/` on or off.

These choices are saved in the vault's `.tephra/app.json` (`baseTheme`, `cssTheme`,
`enabledCssSnippets`). Until you change them, they default to what Obsidian has in
`.obsidian/appearance.json`. That file is read, never written, so a vault opens with the theme
and snippets you chose in Obsidian.

## Where themes are loaded from

A theme is a folder `<name>/theme.css`, or the older single file `<name>.css`. Themes are
looked for in three places:

1. **Per user**, for every vault: `themes/` in the app's config folder.
   - Linux: `~/.config/tephra/themes/` (or `$XDG_CONFIG_HOME/tephra/themes/`).
   - Windows: `%APPDATA%\tephra\themes\`.
   - `$TEPHRA_CONFIG_DIR/themes/` when that variable is set (the tests use it).
2. **Per vault**: `.obsidian/themes/` in the vault, where Obsidian installs themes. These are
   offered only in that vault.
3. **With the app**: the bundled themes, in `themes\` beside `tephra.exe` or in
   `/usr/share/tephra/themes/`. An update replaces them, so put your own in the per-user folder.

When the same name appears in more than one place, the per-user theme wins, then the vault's,
then the bundled one. So a per-user `Tephra` folder replaces the bundled Tephra theme. This is
why the bundled Catppuccin theme is named by its flavour: the community theme is "Catppuccin".

A chosen theme that is in none of them gives the default look.

To install a theme for every vault, copy its folder (the one holding `theme.css`) into the
per-user `themes/` folder. Settings → Appearance shows the real path.

Theme files are read when the app starts and whenever you change a choice in Settings →
Appearance. After editing a theme file, pick the theme again, or restart.

## What applies

Variables count when they are declared in one of three kinds of rule.

**Global rules**: `:root`, `body`, `html` and `*`, optionally combined with `.theme-dark` or
`.theme-light`:

```css
.theme-dark  { --accent-h: 16; }            /* dark mode only */
.theme-light { --color-base-00: #faf7f1; }  /* light mode only */
body         { --h1-color: var(--text-accent); }
```

`body:not(.theme-dark)` counts as light and `body:not(.theme-light)` as dark. Obsidian's
structural classes in a selector (`.markdown-preview-view`, `.markdown-rendered`,
`.cm-s-obsidian`, `.workspace-leaf-content`, …) don't narrow it. A rule that also names an
element, an id or a pseudo-class is ignored.

**Note classes**: a rule scoped by exactly one other class applies to notes that list that
class in their `cssclasses` front matter:

```css
.Plain { --table-border-width: 0px; }
```

Class rules apply from **every** snippet, enabled or not, as they do in Obsidian.

**Callouts**: `--callout-color` in `.callout[data-callout="type"]` rules sets that callout
type's colour, as Obsidian does:

```css
.callout[data-callout="thm"] { --callout-color: 0, 120, 200; }
```

`--callout-icon` is read too, but the app doesn't draw custom callout icons yet.

Variables can refer to each other with `var(--x)`, including fallbacks, and lengths can use
`calc()`. They are resolved the way a browser would. Lengths can be `px`, `pt`, or `em`/`rem`
(relative to the body text size).

## The variables Tephra uses

Under every theme sit Obsidian's default light and dark values, so a theme only needs to set
what it changes. Most themes change the base palette (`--color-base-00` … `--color-base-100`,
`--accent-h/s/l`). The variables below derive from it.

| Area | Variables |
|---|---|
| Window and UI | `--background-primary`, `--background-secondary`, `--background-modifier-border` (separators), `--background-modifier-border-hover` (outlines of text boxes and dropdowns), `--background-modifier-hover`, `--text-normal`, `--text-muted`, `--text-faint`, `--interactive-accent`, `--interactive-accent-hover`, `--text-on-accent`, `--text-selection`, `--tab-background-active`, `--menu-background` (menus, popups and the chosen item of a segmented control) |
| Text | `--font-text-size`, `--text-normal`, `--text-muted`, `--link-color`, `--text-highlight-bg` |
| Headings | `--h1-size` … `--h6-size`, `--h1-color` … `--h6-color`, `--h1-weight` … `--h6-weight` |
| Code | `--code-background` |
| Quotes and rules | `--blockquote-border-color`, `--hr-color`, `--hr-thickness` |
| Tables | `--table-border-width`, `--table-border-color`, `--table-header-background`, `--table-header-weight`, `--table-header-color`, `--table-header-size`, `--table-text-size`, `--table-white-space` (`nowrap` keeps cells on one line), `--table-column-border-width` (Tephra's own: `0` leaves only the lines between rows) |
| Finished tasks | `--checklist-done-decoration` (`none` leaves them muted, without a line through them) |
| Callouts | `--color-red-rgb`, `--color-orange-rgb`, `--color-green-rgb`, `--color-cyan-rgb`, `--color-blue-rgb`, `--color-purple-rgb`; or one type at a time with `--callout-default`, `--callout-info`, `--callout-todo`, `--callout-summary`, `--callout-tip`, `--callout-important`, `--callout-success`, `--callout-question`, `--callout-warning`, `--callout-fail`, `--callout-error`, `--callout-bug`, `--callout-example`, `--callout-quote`; `--callout-color` in a callout rule (see above) wins over both |

Hovered buttons, list rows and menu items use a stronger version of a translucent
`--background-modifier-hover`, so they stay visible on a dim screen; an opaque colour is used as
it is. Selected rows and toggles that are on get a tint of `--interactive-accent`.

Font families from a theme don't apply. The UI and editor fonts are embedded in the app, so
text renders the same on every machine. Font *sizes* do apply.

PDF export draws the note the way the reading view shows it, in the theme's light colours,
with the same heading sizes.

## Writing a theme

A theme is plain Obsidian theme CSS, limited to variables. A minimal one:

```css
.theme-dark {
  --accent-h: 200; --accent-s: 80%; --accent-l: 60%;
  --color-base-00: #101418;
}
.theme-light {
  --accent-h: 200; --accent-s: 70%; --accent-l: 40%;
}
body {
  --h1-color: var(--text-accent);
  --font-text-size: 17px;
}
```

The bundled [`themes/Tephra/theme.css`](../themes/Tephra/theme.css) is a complete example
with both variants and a palette for each. A theme written this way also works in Obsidian.

Bundled themes have to be readable: text, links, callout titles and text on the accent at 4.5:1,
outlines of controls and the focus ring at 3:1 ([ui-conventions.md](ui-conventions.md)). The test
`bundled_themes_are_readable` in `theme.rs` checks every theme in `themes/` and the default
look, in both variants, and names the pairs that fail.

To check a theme, open Settings → Appearance. Each theme and snippet lists how many global,
class and callout variables it contributed and how many rules were ignored.

When the theming rules in `theme.rs` change, update this file as well.
