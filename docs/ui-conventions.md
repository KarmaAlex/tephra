# UI conventions

How Tephra's interface is laid out, worded and drawn. Follow it for anything a user can see,
including what plugins add.

[Where the code differs](#where-the-code-differs) lists what doesn't
follow this document yet. New code follows the document. When you close a gap, remove its line.

## Principles

1. **The note comes first.** Controls stay quiet until they are needed. Nothing new is always on
   screen unless most people use it every day.
2. **One place for each thing.** An action may have a button, a menu item and a shortcut, but a
   setting or a panel lives in one place.
3. **Every action is a command.** Buttons and menu items run commands, so everything can be
   searched, bound to a key and reached without a mouse.
4. **Name it or make it obvious.** Navigation has a text label. An icon alone is for actions whose
   symbol is well known, and it always has a tooltip.
5. **Phones are a layout, not another app.** Design the narrow version together with the wide one.
6. **Cheap to draw.** No effect is worth a slower keystroke.

## Layout

| Region | Holds | Doesn't hold |
|---|---|---|
| Left sidebar, top | Vault name with the vault selector, New note, search for notes and commands | Decoration |
| Left sidebar, middle | Files, Bookmarks, Tags: ways to find a note | Anything about the open note |
| Left sidebar, bottom | Today, Graph, Settings: labelled destinations | Settings such as the theme |
| Tab row | Sidebar toggles, Back and Forward, tabs | Formatting |
| Note header | Folder and note name, toolbar toggle, Edit / Read / Source, note menu | Actions on the whole vault |
| Toolbar | Formatting, only when the user turns it on | Navigation |
| Right sidebar | Outline, Links, Graph: views of the open note | Vault-wide views |
| Status line | Word and character count, and what plugins report | Buttons |

- **Sidebar tabs are one short word**, and views of the same kind share a tab: Links holds backlinks
  and outgoing links. Text search has no tab; it opens over the tabs with a button to go back.
- **Outline shows the linked mentions under the headings**, so the two things people look up most
  about a note share a panel. The Links tab counts them.
- **The active tab joins the note below it.** No gap or line comes between them.
- **Saving is automatic, so only its absence shows:** a dot after the name in the tab while there are
  unsaved changes. Nothing says "Saved".
- **Tabs and history are separate.** Tabs are switched by clicking or with Ctrl+Tab. Back and
  Forward (Alt+Left, Alt+Right) step through the notes visited in the current tab, because
  following a link replaces the note shown there.
- **The status line describes the selection when there is one**, and otherwise the whole note.
  Counts name their unit: "138 words", "1,083 characters".
- **Properties are chips above the text.** Tags search for themselves, the rest open the source at
  their line. Frontmatter too complex for chips stays source.
- **A panel can be hidden and resized**, and the app remembers both.

### Widths

Lay out by the width a part actually has, not by the window's: an open sidebar narrows the note
as much as a small window does.

| Window | Shows |
|---|---|
| Over 1100 px | Both sidebars and the note |
| 720 to 1100 px | Left sidebar and the note; the right sidebar opens over the note |
| Under 720 px | The note; both sidebars open over it |
| Phone | One screen at a time, with a bottom bar |

- Sidebars are 264 px (left) and 300 px (right) wide until the user drags their edge or runs the
  commands to widen and narrow them, from 220 to 560 px. The note beside them keeps at least
  400 px. A narrower window shows less of a sidebar without changing the width that was chosen.
- The window can't be made smaller than 640 × 480 px (`MIN_WINDOW` in `main.rs`).
- A list uses the full height it has. Empty space after its last row, for a right-click or a drop,
  scrolls with the rows.
- Text lines stop at 720 px, however wide the window is.
- Buttons that don't fit move into the last menu of their row. They are never cut off, and a
  toolbar never wraps onto a second line.

## Formatting controls

- **Popup:** appears next to selected text, never over it, and closes on typing, Esc or a click
  elsewhere. It holds common formatting only.
- **Toolbar:** optional, above the note. Its toggle uses the top-panel icon, which matches the two
  sidebar toggles. "Aa" always means match case.
- **Text colour and background colour are two buttons.** Each remembers its own last colour, shows
  it as a bar under the icon, applies it on click, and opens its own picker from the arrow beside
  it. Don't merge them into one colour menu.
- **Arranging:** the popup and the toolbar are arranged separately, both in Settings → Toolbar.
  The saved layout keeps the Editing Toolbar plugin's format, and layouts people already have keep
  working.
- Formatting that needs no selection, such as a table or a callout, goes in the Insert menu.

## Settings

- **Pages:** Editor, Toolbar, Appearance, Files and links, Shortcuts, Plugins, Advanced, About.
  A new page needs a subject that fits none of these. Logs and other debugging options go in
  Advanced.
- **A plugin never adds a page to the list.** Its settings open from the gear beside its switch,
  as "Plugins / Daily notes".
- **An entry with settings of its own** opens as a page in the same window ("Academic Notes /
  Theorem"), never as a dialog over it. Deleting or resetting it can be undone on the page that
  opens next.
- **Rows:** title and short description on the left, control in one fixed-width column on the
  right. Build them with `settings_row::item`. Group related rows under a small heading.
- **Changes apply at once.** There is no Save button.
- **Descriptions** say what changes for the user, in one sentence. Leave the description out when
  the title is enough.
- Every row can be found from the search box by its title, its description and its key.
- Themes are chosen here and nowhere else.

## Controls

| Use | For |
|---|---|
| Switch | On or off, applied at once |
| Segmented control | Two to four short choices, all visible |
| Dropdown | Five or more choices, or long names |
| Icon button | A well-known action in a row of actions |
| Text button | Anything else; one filled button per dialog, for its main action |
| Menu | Less common actions, and the ones that act on a single item |

- **Nothing is reachable only by right-click, drag or hover.** Touch has none of them. Offer the
  same action in a visible menu.
- **Toggles that are on** get the accent tint (`ui::toggled`). In a segmented control the chosen
  item is raised and in medium weight (`ui::segment`).
- **Rows of a sidebar list** come from `ui::list_row`: the current one has the accent tint and medium
  weight.
- **Disabled controls** stay in place and their tooltip says why. Hide a control only when it can
  never apply.
- **Dialogs** are for decisions and for settings. Confirm only what can't be undone; otherwise do
  it and offer Undo.
- **Empty panels** say what would appear there and how to get it.
- **Errors** appear where the action was, say what happened and what to do next.

## Sizes

At 100% interface scale. Use `ui::r` and `ui::p`, never bare pixels, so the scale setting applies.

| Element | Desktop | Phone |
|---|---:|---:|
| Smallest click target | 24 px | 44 px |
| Icon button | 30 px | 44 px |
| List row | 28 px | 48 px |
| Menu row | 32 px | 48 px |
| Tab, text field | 32 to 34 px | 44 px |
| Icon | 15 to 17 px | 20 px |
| Interface text | 13.5 to 14 px | 16 px |
| Smallest text | 12 px | 12 px |

- **Spacing** comes from 4, 8, 12, 16, 24 and 32 px.
- **Corners:** 6 to 8 px for controls, 10 px for menus and cards, 14 px for windows inside the app.
- **Shadows** are only for things that float: popups, menus and dialogs. Regions are separated by
  their background or a 1 px line, not by both a line and a shadow.
- **Icons** are Lucide, one symbol per meaning across the whole app.
- **Fonts** are the embedded ones. Hierarchy comes from size and weight, with at most three text
  sizes in one panel.

## Colour and themes

Take every colour from the theme, by its role. No fixed colours in components, except the
swatches in colour pickers.

| Role | Used for | Variable |
|---|---|---|
| Page | Note background | `--background-primary` |
| Side | Sidebars, tab row | `--background-secondary` |
| Raised | Menus, popups, the chosen item of a segmented control | `--menu-background` |
| Text | Notes and main labels | `--text-normal` |
| Muted | Secondary labels, inactive tabs | `--text-muted` |
| Faint | Hints, shortcuts, counts | `--text-faint` |
| Line | Separators | `--background-modifier-border` |
| Edge | Outlines of text fields, checkboxes and switches that are off | `--background-modifier-border-hover` |
| Accent | Active item, main button, switches | `--interactive-accent` |
| On accent | Text on the accent | `--text-on-accent` |
| Link | Links | `--link-color` |

**Contrast.** Bundled themes meet these in dark and light:

- 4.5:1 for all text that carries information, including faint text, links, callout titles and
  text on the accent colour, on each background it appears on.
- 3:1 for the edges of text fields, checkboxes and switches, and for the focus ring.
- Separators may be fainter, because nothing depends on seeing them.

The test `bundled_themes_are_readable` in `theme.rs` checks this.

Installed Obsidian themes are shown as their authors made them.

- **Colour is never the only sign.** Links are underlined, errors have text, active items also
  change weight or shape.
- **The accent is for one thing at a time:** where you are, or the main action.
- **A bundled theme has a dark and a light variant** and only sets variables, as described in
  [themes.md](themes.md). The bundled set is Default, Tephra, Catppuccin Macchiato (Latte when
  light), Tidepool and Heather.

## Keyboard and accessibility

- Every control can be reached with Tab and shows a visible focus ring. Esc closes the topmost
  popup or dialog and returns the focus to where it was.
- Menus and lists move with the arrow keys, and Enter chooses.
- Icon buttons have an accessible name, the same text as their tooltip.
- Tooltips and the command palette show the shortcut the user has set (`PluginHost::hotkeys_of`),
  not the default one.
- A default shortcut must not clash with an existing one or with the desktop. Match Obsidian's
  where it has one.

## Wording

- Buttons and commands start with a verb: "Create new note", "Export to PDF".
- Sentence case everywhere. No full stop on labels; descriptions are sentences and have one.
- "…" at the end means that something else opens before anything happens.
- Use the user's words: "folder", "note", "shortcut". Keep file formats and variable names for
  the places where people choose them.
- The same thing has the same name in the menu, the command, the settings and the documentation.
- Software has no human traits. It doesn't know, say, want or hold things: "Logs include file names",
  not "Logs hold file names". Established terms such as "the plugin stopped" are fine.
- A description makes sense to someone who doesn't know the feature yet: "Where pasted and dropped
  images are saved.", not "Pasted and dropped images."
- When the off state needs explaining, describe the on state first, then add "When off, …".
- British spelling: "colour", "centre", "maths". Syntax and the names of other products and file
  formats keep their own.

## Performance

- The [performance targets](performance.md) apply to interface work. Run `make perf` for a change
  to the editor, the tab row or the sidebars.
- A render callback doesn't read files, parse a note or walk the vault. Cache by generation, as
  described in [plugins.md](plugins.md).
- What depends on a width is laid out once that width is known, in the same frame, as `NoteView` in
  `editor/element.rs` does. Correcting it in the next frame shows as flicker.
- Long lists draw only the rows on screen.
- **Motion** is optional: at most 150 ms, for opening and closing only, never on typing or
  scrolling. The app must feel complete without it.
- No blur and no animated backgrounds. Nothing redraws while the app is idle.
- Changing the note's width wraps all of its text again. While the width keeps changing, only the
  blocks near the view are measured (`measure_for` in `editor/mod.rs`); check a change there by
  dragging a sidebar beside a long note with many formulas.

## Phones

There is no phone version yet, and whether GPUI can run on one has not been checked. These rules
keep the option open:

- `crates/core` stays free of interface code.
- The same commands, settings and names are used on both. Only the arrangement changes.
- Sidebars become screens, and the bottom bar holds Files, Search, New note, Today and More.
- Formatting sits above the keyboard while editing, in place of the popup.
- The main actions are within reach of a thumb, at the bottom of the screen.

## Checklist

Before merging a change to the interface:

- [ ] It is a command, and it can be used from the keyboard.
- [ ] Nothing depends on hover, drag or right-click alone.
- [ ] It works at 700, 1000 and 1440 px, and at 75% and 200% interface scale.
- [ ] It looks right in a dark theme and a light one, with colours taken from the theme.
- [ ] Its name matches the rest of the app.
- [ ] A test in `tests/ui/` covers it, and `make perf` was run if it draws while typing.

## Where the code differs

| Area | Today | Goal |
|---|---|---|
| Sizes | 26 × 24 px option buttons in the find bar and the search; 28 × 24 px sort button; 24 px rows in the search results; 28 px menu rows, whose height gpui-kit sets | The table above |
