# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.1](https://github.com/KarmaAlex/tephra/compare/v0.10.0...v0.10.1) - 2026-12-24

### Fixed

- combine the properties of merged notes
- find notes whose names write accents differently
- treat links in properties as links
- recognise properties and a heading at the start of notes with a byte order mark
- reopen the vault on the tab that was active
- number weeks around New Year as Obsidian does
- treat every kind of list alike in the editor and the toolbar
- keep other notes intact when renaming and merging
- embed the file that was dropped when another has the same name
- follow links to headings with punctuation
- find the notes that more kinds of links point at
- restore the selection when undoing a change made by a plugin
- find whole words that start or end with a symbol
- don't read colours in HTML as tags
- save notes behind symbolic links and with very long names
- multiply by square brackets in graphs

### Other

- cover lists, formatting, export and dates in the app
- make loose checks exact, and accept any fixture vault
- cover links, renames, saving and line endings in the core
- cover the settings and expressions of graphs

## [0.10.0](https://github.com/KarmaAlex/tephra/compare/v0.9.0...v0.10.0) - 2026-12-24

### Added

- add, edit, import and export the environments of Academic Notes
- report snippet functions that fail
- make LaTeX snippets a WebAssembly plugin
- make Academic Notes a WebAssembly plugin
- make Plots a WebAssembly plugin
- load WebAssembly plugins, and make Charts the first one
- draw graphs of nodes and edges from DOT blocks
- draw Mermaid diagrams

### Fixed

- clearer and more consistent wording across the app
- clearer wording in the settings of Academic Notes
- keep the settings open when Enter is pressed in a text box

## [0.9.0](https://github.com/KarmaAlex/tephra/compare/v0.8.0...v0.9.0) - 2026-12-24

### Added

- replace in a note and in all notes
- draw Mermaid diagrams
- report snippet functions that fail
- make LaTeX snippets a WebAssembly plugin
- make Academic Notes a WebAssembly plugin
- make Plots a WebAssembly plugin
- load WebAssembly plugins, and make Charts the first one
- draw graphs of nodes and edges from DOT blocks

### Fixed

- make the find and search fields and buttons easier to hit
- undo the link updates of a rename in one step
- keep tall figures whole and their text in place in PDF export
- match regular expressions by line in notes with Windows line endings

## [0.8.0](https://github.com/KarmaAlex/tephra/compare/v0.7.0...v0.8.0) - 2026-12-24

### Added

- draw graphs of nodes and edges from DOT blocks
- report snippet functions that fail
- make LaTeX snippets a WebAssembly plugin
- make Academic Notes a WebAssembly plugin
- make Plots a WebAssembly plugin
- load WebAssembly plugins, and make Charts the first one

### Fixed

- keep the note drawn after scrolling far past its top

### Other

- Merge branch 'main' into fix/blank-after-scroll

## [0.7.0](https://github.com/KarmaAlex/tephra/compare/v0.6.0...v0.7.0) - 2026-12-23

### Added

- report snippet functions that fail
- make LaTeX snippets a WebAssembly plugin
- ship the bundled themes as files
- make Academic Notes a WebAssembly plugin
- make Plots a WebAssembly plugin
- load WebAssembly plugins, and make Charts the first one

### Fixed

- build plugins that take part in typing on Windows
- silence an unused touch event outside Linux

### Other

- say when plugins are asked about callouts
- add a contributing guide and split up AGENTS.md
- build each package on the system it is for

## [0.6.0](https://github.com/KarmaAlex/tephra/compare/v0.5.0...v0.6.0) - 2026-12-22

### Added

- add a formatting popup, new settings and resizable sidebars
- rearrange the window around the open note
- add three themes and make every bundled theme readable

### Fixed

- fill the pane after the window gets wider

## [0.5.0](https://github.com/KarmaAlex/tephra/compare/v0.4.1...v0.5.0) - 2026-12-22

### Added

- support touchscreens

### Fixed

- show tooltips on touch only while a finger is held
- notice files changed by other apps while a note or vault is opening

### Other

- drop workarounds that gpui-kit 1.1 makes unnecessary
- update crates to gpui-kit 1.1, notify 9 and resvg 0.49
- wait for conditions instead of fixed times in the UI tests
- make the file recovery test independent of start-up time

## [0.4.1](https://github.com/KarmaAlex/tephra/compare/v0.4.0...v0.4.1) - 2026-12-22

### Fixed

- make hovered and toggled buttons and list rows easier to see
- switch tooltips instantly between all buttons
- quote only the delimiters of display math inserted in a quote
- show a list item's marker while the caret is on it
- picking a toolbar colour no longer edits the text
- give Split right its own icon
- keep collapsed folders collapsed when the file list refreshes

### Other

- parse only the text around the caret for function snippets

## [0.4.0](https://github.com/KarmaAlex/tephra/compare/v0.3.1...v0.4.0) - 2026-12-15

### Added

- log to rotating files on every OS, with a Logging settings page
