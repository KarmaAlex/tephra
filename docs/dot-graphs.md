# DOT graphs

The DOT graphs plugin draws graphs of nodes and edges from ```` ```dot ```` and ```` ```graphviz ````
blocks, on screen and in PDF export. The language is [Graphviz's DOT](https://graphviz.org/doc/info/lang.html),
so the blocks also work in plugins for Obsidian that use Graphviz.

````
```dot
graph {
  node [xlabel="1/3"]
  a, e [style=filled, fillcolor=green4]
  a -- b -- c -- a
  c -- d [style=dashed, color=red]
  d -- e [label="7"]
}
```
````

`graph` with `--` is undirected, `digraph` with `->` directed. The two signs may also be mixed.

## What it draws

| For | Write |
|---|---|
| Text inside a node | `label="v"`; without it, the node's name |
| Text beside or below a node | `xlabel="1/4"` |
| A node without text | `label=""`, or `shape=point` for a dot |
| Node shapes | `shape=` `circle`, `ellipse`, `box`, `square`, `doublecircle`, `diamond`, `triangle`, `invtriangle`, `pentagon`, `hexagon`, `octagon`, `point`, `plaintext` |
| Node colours | `fillcolor`, `color` (the border), `fontcolor` |
| Edge styles | `style=dashed`, `dotted`, `bold` or `invis`, `penwidth=2`, `color=red` |
| Text on an edge | `label`, and `headlabel` and `taillabel` for its ends |
| Arrows | `dir=forward`, `back`, `both` or `none`; `arrowhead` and `arrowtail` as `normal`, `vee`, `dot`, `diamond`, `box`, `tee`, `none`, and hollow as `empty`, `odot`, `odiamond`, `obox` |
| An outline around nodes | `subgraph cluster_1 { label="X_1"; a; b }` |
| A caption | `label="…"` in the graph itself, `labelloc=t` to put it on top |

- **Colours** are X11 names (`lightblue`, `green4`), `#rrggbb`, or hue, saturation and value. `black` and `white`
  stand for the theme's text and background, so a graph stays readable in a dark theme. For the same reason
  the fill of an outline can be paler than its colour.
- **Labels** show `X_1` and `x^2` with real subscripts and superscripts. Between dollar signs, commands for
  characters work too: `$\lambda_1 \le 2$`. `\n` starts a new line.
- **Mistakes** cost only the statement they are in, and are listed below the graph with their line.
- A block can have up to 300 nodes and 1,500 edges.

## Where the nodes go

1. **`pos="x,y!"` on the nodes** puts them there, with y growing upwards. Any unit works, because the drawing is
   scaled to fit. Nodes without a position are placed around the others.
2. **`layout`** chooses a way to place them: `neato` by distance, `circo` on a circle in the order they are
   written, `twopi` in rings around `root`, `dot` in layers.
3. **Without either**, a `digraph` is drawn in layers and a `graph` by distance. Short paths go on a
   line, complete graphs on a circle, and complete bipartite graphs in two columns.

Layers follow `rankdir` (`TB`, `LR`, `BT`, `RL`), `rank=same`, `min` and `max`, `minlen`, `constraint`, `nodesep` and
`ranksep`. A `graph` with a `rankdir` or a `rank` is drawn in layers too.

## Differences from Graphviz

- The layouts are Tephra's own, so nodes without `pos` are in other places than in Obsidian.
- `graph` is laid out by distance, not in layers.
- Nodes are circles when their label is short, and outlines follow the nodes instead of being rectangles.
- `fillcolor` fills a node even without `style=filled`.
- A line that would pass through a node bends around it.
- Values with a slash or a `#` need no quotes, and the `graph { }` around a list of edges can be left out.
- Ports, record fields, HTML tables, images and links are not drawn. Of HTML-like labels the text remains.
