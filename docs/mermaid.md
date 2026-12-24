# Mermaid diagrams

The Mermaid plugin draws ```` ```mermaid ```` blocks, on screen and in PDF export. The language is
[Mermaid's](https://mermaid.js.org/intro/), so the diagrams also work in Obsidian.

````
```mermaid
flowchart LR
  A[Draft] --> B{Ready?}
  B -->|yes| C[Publish]
  B -->|no| A
```
````

It draws flowcharts, sequence, class, state, entity relationship and requirement diagrams, Gantt charts,
timelines, user journeys, mindmaps, Git graphs, pie, XY, quadrant, radar and Sankey charts, treemaps, C4,
architecture, block and packet diagrams, and Kanban boards.

Parsing and layout come from [merman](https://github.com/Latias94/merman), a version of Mermaid in Rust, so
nodes can be in other places than in Obsidian.

## Colours

A diagram has the colours of the app's theme, light or dark, and those for paper in a PDF. `classDef`, `style`
and `linkStyle` change single nodes and links. A diagram that names one of Mermaid's themes has that theme's
colours:

````
```mermaid
%%{init: {"theme": "forest"}}%%
flowchart LR
  A --> B
```
````

## What is different

- Labels are plain text in one font. Bold, italics and HTML tags have no effect, except that `<br>` breaks
  the line. Font Awesome icons are left out, and formulas between `$$` show their source.
- The hand-drawn look, `themeCSS` and the choice of a layout engine are ignored.
- Links and other actions on nodes do nothing.
- A diagram that is wider than the note is made smaller, and so is one taller than a page in a PDF.
- A very large diagram can take longer than a plugin may. The block then shows an error.
