// Headless @codemirror/state + @lezer/markdown (GFM) for QuickJS. Used by function snippets that
// read `view.state` or `modifiedSyntaxTree(view.state)`.
// Build: `make cm6-bundle` -> plugins/latex-suite/cm6-headless.js
import { EditorState, Text } from "@codemirror/state";
import { Tree } from "@lezer/common";
import { parser, GFM } from "@lezer/markdown";

const md = parser.configure(GFM);
const trees = new WeakMap();

// `own`, and whatever else is asked for from `whole()`, which is made when it is first needed.
function lazily(own, whole) {
  return new Proxy(own, {
    get(_, key) {
      if (key in own) return own[key];
      const all = whole();
      const value = all[key];
      return typeof value === "function" ? value.bind(all) : value;
    },
  });
}

// The parts of a CodeMirror document that snippets use most, read from the note's text. Building
// the real one means splitting the whole note into lines.
function lazyDoc(text, whole) {
  return lazily(
    {
      length: text.length,
      lineAt(pos) {
        if (!(pos >= 0 && pos <= text.length)) throw new RangeError(`Invalid position ${pos} in document of length ${text.length}`);
        const from = pos === 0 ? 0 : text.lastIndexOf("\n", pos - 1) + 1;
        const end = text.indexOf("\n", pos);
        const to = end < 0 ? text.length : end;
        return {
          from,
          to,
          text: text.slice(from, to),
          length: to - from,
          get number() {
            let n = 1;
            for (let i = text.indexOf("\n"); i >= 0 && i < from; i = text.indexOf("\n", i + 1)) n++;
            return n;
          },
        };
      },
      sliceString(from, to, lineSep) {
        return lineSep === undefined ? text.slice(from, to) : whole().sliceString(from, to, lineSep);
      },
      toString: () => text,
    },
    whole
  );
}

globalThis.__cm6 = {
  state(text) {
    let real = null;
    const whole = () => real || (real = EditorState.create({ doc: Text.of(text.split(/\r\n?|\n/)) }));
    // CodeMirror counts a \r\n as one character
    if (text.includes("\r")) return whole();
    return lazily({ doc: lazyDoc(text, () => whole().doc) }, whole);
  },
  tree(state) {
    let t = trees.get(state);
    if (!t) {
      t = md.parse(state.doc.toString());
      trees.set(state, t);
    }
    return t;
  },
  // The tree of the part from..to of the note, with positions in the note.
  part(state, from, to) {
    const t = md.parse(state.doc.sliceString(from, to));
    return new Tree(t.type, t.children, t.positions.map((p) => p + from), from + t.length, t.propValues);
  },
};
