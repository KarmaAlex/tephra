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
- **Theme**: one of these:
  - **Default**: Obsidian's own default light and dark variables. This is the default look.
  - **Tephra**: the built-in theme, a volcanic-ash palette. It is one theme with a dark and a
    light variant, and the base color scheme picks which one applies.
  - Any installed theme (see below).
- **CSS snippets**: switch each snippet in the vault's `.obsidian/snippets/` on or off.

These choices are saved in the vault's `.tephra/app.json` (`baseTheme`, `cssTheme`,
`enabledCssSnippets`). Until you change them, they default to what Obsidian has in
`.obsidian/appearance.json`. That file is read, never written, so a vault opens with the theme
and snippets you chose in Obsidian.

## Where themes are loaded from

A theme is a folder `<name>/theme.css`, or the older single file `<name>.css`. Themes are
looked for in two places:

1. **Per user**, for every vault: `themes/` in the app's config folder.
   - Linux: `~/.config/tephra/themes/` (or `$XDG_CONFIG_HOME/tephra/themes/`).
   - Windows: `%APPDATA%\tephra\themes\`.
   - `$TEPHRA_CONFIG_DIR/themes/` when that variable is set (the tests use it).
2. **Per vault**: `.obsidian/themes/` in the vault, where Obsidian installs themes. These are
   offered only in that vault.

When the same name appears in more than one place, the per-user theme wins, then the vault's,
then the built-in one. So a per-user `Tephra` folder replaces the built-in Tephra theme.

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
| Window and UI | `--background-primary`, `--background-secondary`, `--background-modifier-border`, `--background-modifier-hover`, `--text-normal`, `--text-muted`, `--text-faint`, `--interactive-accent`, `--interactive-accent-hover`, `--text-on-accent`, `--text-selection`, `--tab-background-active` |
| Text | `--font-text-size`, `--text-normal`, `--text-muted`, `--link-color`, `--text-highlight-bg` |
| Headings | `--h1-size` … `--h6-size`, `--h1-color` … `--h6-color`, `--h1-weight` … `--h6-weight` |
| Code | `--code-background` |
| Quotes and rules | `--blockquote-border-color`, `--hr-color`, `--hr-thickness` |
| Tables | `--table-border-width`, `--table-border-color`, `--table-header-background`, `--table-header-weight`, `--table-white-space` (`nowrap` keeps cells on one line) |
| Callouts | `--callout-color` (per type, see above) |

Hovered buttons, list rows and menu items use a stronger version of a translucent
`--background-modifier-hover`, so they stay visible on a dim screen; an opaque colour is used as
it is. Toggles that are on get a border and tint of `--interactive-accent`.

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

The built-in [`themes/Tephra/theme.css`](../themes/Tephra/theme.css) is a complete example
with both variants and per-variant callout colours. A theme written this way also works in
Obsidian.

To check a theme, open Settings → Appearance. Each theme and snippet lists how many global,
class and callout variables it contributed and how many rules were ignored.

When the theming rules in `theme.rs` change, update this file as well.
