// Builds the two JS bundles (gitignored):
//   mathjax-svg.js    in crates/app/assets/: MathJax 3 TeX -> SVG, run in the embedded QuickJS   (entry: mathjax-entry.js in this folder)
//   cm6-headless.js   headless CM6 state + Lezer Markdown (GFM), compiled into the LaTeX snippets plugin
//                     (entry and output: plugins/latex-suite/)
// Usage: npm ci && npm run build            [-- <folder for mathjax-svg.js>, default crates/app/assets]
// Cross-platform on purpose: this is what a fresh clone on Windows runs too.
import { build } from "esbuild";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const plugin = path.join(root, "plugins/latex-suite");
const out = path.resolve(process.argv[2] ?? path.join(root, "crates/app/assets"));
const common = {
  bundle: true, minify: true, format: "iife", platform: "neutral", target: "es2020",
  mainFields: ["module", "main"], nodePaths: [path.join(here, "node_modules")], logLevel: "warning",
};

await build({
  ...common,
  entryPoints: [path.join(here, "mathjax-entry.js")],
  outfile: path.join(out, "mathjax-svg.js"),
  define: { PACKAGE_VERSION: '"3.2.1"' },
  banner: { js: 'var require=function(m){throw new Error("require("+m+") unavailable")};var __dirname="/";' },
});
await build({
  ...common,
  entryPoints: [path.join(plugin, "cm6-entry.js")],
  outfile: path.join(plugin, "cm6-headless.js"),
});
console.log(`bundles written to ${out} and ${plugin}`);
