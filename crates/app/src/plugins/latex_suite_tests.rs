//! The LaTeX snippets plugin in a headless editor: the module that `make plugins` builds, asked
//! through [`external_typing`](super::external_typing). `typed()` replays keys the way the editor
//! does: hooks first, the default action otherwise.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{Map, Value};
use tephra_core::{EditKind, Selection};

use super::api::*;
use super::external::{discover_in, External};
use super::external_typing::Typing;
use crate::editor::api::{Backend as _, Headless};
use crate::editor::EditorApi;

/// The plugin, for a vault. None (with a note) when it wasn't built.
fn plugin(vault: &Path) -> Option<External> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release/plugins");
    let found = discover_in(vault, &[(folder.clone(), true)], Default::default()).into_iter().find(|p| p.manifest().id == "latex-suite");
    if found.is_none() {
        eprintln!("skipped: no latex-suite in {}", folder.display());
    }
    found
}

fn defaults(p: &External) -> Map<String, Value> {
    p.manifest().settings.iter().map(|s| (s.key.to_string(), s.default.clone())).collect()
}

/// An empty folder that takes the vault's place.
fn folder() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("tephra-ls-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The plugin running with the default settings, except for `change`, in a vault with `src` in
/// `snippets.js`.
fn engine(src: &str, change: &[(&str, Value)]) -> Option<Arc<Typing>> {
    let vault = folder();
    std::fs::write(vault.join("snippets.js"), src).unwrap();
    let p = plugin(&vault)?;
    let mut settings = defaults(&p);
    settings.extend(change.iter().map(|(k, v)| (k.to_string(), v.clone())));
    let e = p.typing(&settings);
    assert!(e.wait(), "{:?}", e.status());
    std::fs::remove_dir_all(&vault).unwrap();
    Some(e)
}

fn engine_with(src: &str) -> Option<Arc<Typing>> {
    engine(src, &[("snippetsFileLocation", "snippets.js".into())])
}

fn errors(e: &Typing) -> Vec<String> {
    e.status().into_iter().filter(|s| s.error).map(|s| s.text).collect()
}

/// `|` = caret, `[`…`]` = selection.
fn doc(marked: &str) -> Headless {
    let (text, sel) = if let Some(a) = marked.find('[') {
        let b = marked.find(']').unwrap();
        (format!("{}{}{}", &marked[..a], &marked[a + 1..b], &marked[b + 1..]), Selection::new(a, b - 1))
    } else {
        let a = marked.find('|').unwrap();
        (marked.replacen('|', "", 1), Selection::caret(a))
    };
    let mut h = Headless::new(&text);
    h.doc.set_selection(sel);
    h
}

/// Replays keys: plain characters, or `<Tab>`, `<S-Tab>`, `<CR>`, `<S-CR>`, `<BS>`.
fn typed(e: &Arc<Typing>, h: &mut Headless, keys: &str) {
    let mut rest = keys;
    while !rest.is_empty() {
        let special = ["<Tab>", "<S-Tab>", "<CR>", "<S-CR>", "<BS>"].iter().find(|k| rest.starts_with(**k)).copied();
        if let Some(k) = special {
            rest = &rest[k.len()..];
            let key = match k {
                "<Tab>" => EditorKey::Tab,
                "<S-Tab>" => EditorKey::ShiftTab,
                "<CR>" => EditorKey::Enter,
                "<S-CR>" => EditorKey::ShiftEnter,
                _ => EditorKey::Backspace,
            };
            if !e.on_key(&mut EditorApi::new(h), key) {
                let r = h.doc.selection().range();
                match key {
                    EditorKey::Tab => h.edit(r, "\t", EditKind::Insert),
                    EditorKey::Enter | EditorKey::ShiftEnter => h.edit(r, "\n", EditKind::Insert),
                    EditorKey::Backspace => {
                        let r = if r.is_empty() { h.doc.prev_grapheme(r.start)..r.start } else { r };
                        h.edit(r, "", EditKind::Delete)
                    }
                    EditorKey::ShiftTab => {}
                }
            }
            continue;
        }
        let c = rest.chars().next().unwrap();
        rest = &rest[c.len_utf8()..];
        let s = c.to_string();
        if !e.on_char(&mut EditorApi::new(h), &s) {
            let r = h.doc.selection().range();
            h.edit(r, &s, EditKind::Insert);
        }
    }
}

fn run(e: &Arc<Typing>, start: &str, keys: &str) -> String {
    let mut h = doc(start);
    typed(e, &mut h, keys);
    h.marked()
}

#[test]
fn builtin_defaults_expand() {
    let Some(e) = engine("", &[]) else { return };
    let m = |s: &str| format!("$$\n{s}\n$$");
    // text mode: inline math (the "${}$0{}$" trick) and display math via the dm function snippet
    assert_eq!(run(&e, "a |", "mk"), "a ${}|{}$");
    assert_eq!(run(&e, "|", "dm"), "$$\n|\n$$");
    assert_eq!(run(&e, "> |", "dm"), "> \n> $$\n|\n> $$", "only the delimiters are quoted");
    // plain, regex and function snippets
    assert_eq!(run(&e, &m("|"), "@a"), m("\\alpha|"));
    assert_eq!(run(&e, &m("|"), "xsr"), m("x^{2}|"));
    // auto-subscript: a plain variable and a Greek macro
    assert_eq!(run(&e, &m("|"), "x3"), m("x_{3}|"));
    assert_eq!(run(&e, &m("|"), "@a3"), m("\\alpha_{3}|"));
    // a JavaScript function replacement
    assert_eq!(run(&e, &m("|"), "iden2"), m("\\begin{pmatrix}\n1 & 0 \\\\\n0 & 1\n\\end{pmatrix}|"));
    // typing a macro is left alone; an unknown continuation gets a space
    assert_eq!(run(&e, &m("|"), "\\alp"), m("\\alp|"));
    assert_eq!(run(&e, &m("|"), "\\tox"), m("\\to x|"));
    // tabstops
    assert_eq!(run(&e, &m("|"), "//1<Tab>2<Tab>"), m("\\frac{1}{2}|"));
    assert_eq!(run(&e, &m("|"), "sq"), m("\\sqrt{ | }"));
    assert_eq!(run(&e, &m("|"), "dint"), m("\\int_{[0]}^{1}  \\, dx "));
    assert_eq!(run(&e, &m("|"), "dint<Tab>"), m("\\int_{0}^{[1]}  \\, dx "));
    // mirrored placeholders: one tabstop repeated in the replacement, all showing its default
    assert_eq!(run(&e, &m("|"), "tayl"), m("[f](x + h) = f(x) + f'(x)h + f''(x) \\frac{h^{2}}{2!} + \\dots"), "mirrored placeholder");
    // non-automatic snippet on Tab
    assert_eq!(run(&e, &m("|"), "par<Tab>"), m("\\frac{ \\partial [y] }{ \\partial x } "));
    // environments: a regex with a capture, then matrix shortcuts (Tab adds a cell, Enter a row, Shift+Enter leaves)
    assert_eq!(run(&e, &m("|"), "pmat"), m("\\begin{pmatrix}\n|\n\\end{pmatrix}"));
    assert_eq!(run(&e, &m("|"), "pmat<Tab>b<CR>c"), m("\\begin{pmatrix}\n & b \\\\\n & c|\n\\end{pmatrix}"));
    assert_eq!(run(&e, &m("|"), "pmat<S-CR>"), m("\\begin{pmatrix}\n\n\\end{pmatrix}|"));
    // visual snippet on a selection
    assert_eq!(run(&e, &m("[x+y]"), "U"), m("\\underbrace{ x+y }_{ | }"));
    // inline math: tabstops inside $…$
    assert_eq!(run(&e, "$x|$", "lim"), "$x\\lim_{ [n] \\to \\infty }$");
}

#[test]
fn editor_features() {
    let Some(e) = engine_with("export default []") else { return };
    let m = |s: &str| format!("$$\n{s}\n$$");
    // auto-fraction
    assert_eq!(run(&e, "$$\nx+ab|\n$$", "/"), m("x+\\frac{ab}{|}"));
    assert_eq!(run(&e, "$$\n(a+b)|\n$$", "/"), m("\\frac{a+b}{|}"));
    assert_eq!(run(&e, "$$\n\\alpha b|\n$$", "/"), m("\\frac{\\alpha b}{|}"), "space after a Greek letter");
    assert_eq!(run(&e, "$$\nx^{a|}\n$$", "/"), m("x^{a/|}"), "excluded inside ^{{}}");
    assert_eq!(run(&e, "a|", "/"), "a/|", "text mode");
    // tabout
    assert_eq!(run(&e, &m("\\sqrt{ x| }"), "<Tab>"), m("\\sqrt{ x }|"));
    assert_eq!(run(&e, "$x|$ y", "<Tab>"), "$x$| y");
    assert_eq!(run(&e, &m("x|"), "<Tab>"), "$$\nx\n$$\n|", "leaves multi-line math onto a new line");
    assert_eq!(run(&e, &m("\\frac{a}{b|}"), "<S-Tab>"), m("\\frac{a}|{b}"));
    assert_eq!(run(&e, &m("(a|)"), ")"), m("(a)|"), "typing a closing bracket steps over it");
    assert_eq!(run(&e, "a|", "<Tab>"), "a\t|", "outside math Tab is a tab");
    // auto-delete $
    assert_eq!(run(&e, "a $|$ b", "<BS>"), "a | b");
    assert_eq!(run(&e, "a $x|$ b", "<BS>"), "a $|$ b");
}

#[test]
fn auto_enlarge_and_undo() {
    let Some(e) = engine_with(r#"export default [ {trigger: "sum", replacement: "\\sum", options: "mA"}, {trigger: "sr", replacement: "^{2}", options: "mA"} ]"#) else { return };
    assert_eq!(run(&e, "$$\n(|)\n$$", "sum"), "$$\n\\left( \\sum| \\right)\n$$");
    let mut h = doc("$$\nx|\n$$");
    typed(&e, &mut h, "sr");
    assert_eq!(h.marked(), "$$\nx^{2}|\n$$");
    assert!(h.doc.undo());
    assert_eq!(h.doc.text(), "$$\nxsr\n$$", "undo restores the typed trigger");
}

#[test]
fn builtin_defaults_load() {
    let Some(e) = engine("", &[]) else { return };
    assert_eq!(e.status()[0].text, "199 snippets loaded.");
    assert!(errors(&e).is_empty(), "{:?}", errors(&e));
    assert_eq!(run(&e, "$$\n|\n$$", "@b"), "$$\n\\beta|\n$$");
}

#[test]
fn snippet_keys_reach_the_headless_backend() {
    // sanity: the harness edits through the same backend the editor uses
    let mut h = doc("ab|");
    h.edit(2..2, "c", EditKind::Insert);
    assert_eq!(h.marked(), "abc|");
    h.select(Selection::caret(0));
    assert_eq!(h.marked(), "|abc");
}

#[test]
fn inline_math_snippet_brackets_and_fractions() {
    // inline snippets, so the test is self-contained
    let Some(e) = engine_with(
        r#"export default [
        {trigger: "mk", replacement: "${}$0{}$", options: "tA"},
        {trigger: "(", replacement: "($0)$1", options: "mA"},
        {trigger: "sum", replacement: "\\sum", options: "mA"},
    ]"#,
    ) else { return };
    // backspace in an empty inline formula removes all of it
    assert_eq!(run(&e, "a |", "mk<BS>"), "a |");
    assert_eq!(run(&e, "a |", "mkx<BS><BS>"), "a |");
    // Tab at the end leaves the formula, past the trailing {}
    assert_eq!(run(&e, "a |", "mkx<Tab>"), "a ${}x{}$|");
    assert_eq!(run(&e, "$$\nx^{|}\n$$", "<Tab>"), "$$\nx^{}|\n$$", "a {{}} around the caret is still left");
    // auto-fraction leaves the leading {} alone
    assert_eq!(run(&e, "a |", "mkab/"), "a ${}\\frac{ab}{|}{}$");
    // enlarged brackets: Tab leaves the fraction, then the brackets, then the formula
    assert_eq!(run(&e, "a |", "mk(1-1/k<Tab>"), "a ${}\\left( 1-\\frac{1}{k}| \\right){}$");
    assert_eq!(run(&e, "a |", "mk(1-1/k<Tab><Tab>"), "a ${}\\left( 1-\\frac{1}{k} \\right)|{}$");
    assert_eq!(run(&e, "a |", "mk(1-1/k<Tab><Tab><Tab>"), "a ${}\\left( 1-\\frac{1}{k} \\right){}$|");
    // typing ) before an enlarged \right) steps over it
    assert_eq!(run(&e, "a |", "mk(sum 1/k<Tab>)"), "a ${}\\left( \\sum \\frac{1}{k} \\right)|{}$");
    // \left( … \right) around a numerator goes, like ( … )
    assert_eq!(run(&e, "a |", "mk(sum 1/k<Tab><Tab>/"), "a ${}\\frac{\\sum \\frac{1}{k}}{|}{}$");
    assert_eq!(run(&e, "$$\n\\left( a \\right)\\left( b \\right)|\n$$", "/"), "$$\n\\frac{\\left( a \\right)\\left( b \\right)}{|}\n$$", "two groups keep theirs");
    // and Tab keeps going forward, never back into the replaced fraction's tabstops
    assert_eq!(run(&e, "a |", "mk(sum 1/k<Tab>)/k<Tab>"), "a ${}\\frac{\\sum \\frac{1}{k}}{k}|{}$");
    assert_eq!(run(&e, "a |", "mk(sum 1/k<Tab>)/k<Tab><Tab>"), "a ${}\\frac{\\sum \\frac{1}{k}}{k}{}$|");
}

#[test]
fn nested_snippets_keep_their_tabstops() {
    let Some(e) = engine_with(
        r#"export default [
        {trigger: "set", replacement: "\\{ $0 \\}$1", options: "wmA"},
        {trigger: "(", replacement: "($0)$1", options: "mA"},
        {trigger: "([^\\\\])(pi)", replacement: "[[0]]\\[[1]]", options: "rmA"},
        {trigger: "_", replacement: "_{$0}$1", options: "mA"},
        {trigger: "cal", replacement: "\\mathcal{$0}", options: "mA"},
    ]"#,
    ) else { return };
    assert!(errors(&e).is_empty(), "{:?}", errors(&e));
    let m = |s: &str| format!("$$\n{s}\n$$");
    // a regex snippet that also matched the `(` before it leaves the bracket snippet's tabstops alone
    assert_eq!(run(&e, &m("|"), "set f(pi'<Tab>"), m("\\{  f(\\pi')| \\}"));
    assert_eq!(run(&e, &m("|"), "set f(pi'<Tab><Tab>"), m("\\{  f(\\pi') \\}|"));
    // a nested snippet with a single tabstop: Tab leaves it, then the outer snippet
    assert_eq!(run(&e, &m("|"), "x_calT<Tab>"), m("x_{\\mathcal{T}|}"));
    assert_eq!(run(&e, &m("|"), "x_calT<Tab><Tab>"), m("x_{\\mathcal{T}}|"));
}


#[test]
fn math_preview_setting_shows_the_popup() {
    for (on, above) in [(true, true), (true, false), (false, true)] {
        let Some(e) = engine("", &[("mathPreviewEnabled", on.into()), ("mathPreviewPositionIsAbove", above.into())]) else { return };
        let popup = e.popup("x $y$", 3);
        assert_eq!(popup.map(|p| (p.markdown, p.anchor, p.above)), on.then(|| ("$y$".to_string(), 2..5, above)));
    }
}

#[test]
fn settings_come_from_obsidian() {
    let vault = folder();
    let theirs = vault.join(".obsidian/plugins/obsidian-latex-suite");
    std::fs::create_dir_all(&theirs).unwrap();
    for from_file in [true, false] {
        let data = serde_json::json!({"loadSnippetsFromFile": from_file, "snippetsFileLocation": "s.js", "taboutEnabled": false, "snippetRecursion": 2});
        std::fs::write(theirs.join("data.json"), data.to_string()).unwrap();
        let Some(p) = plugin(&vault) else { return };
        let d = defaults(&p);
        assert_eq!(d["snippetsFileLocation"], if from_file { "s.js" } else { "" });
        assert_eq!((&d["taboutEnabled"], &d["snippetRecursion"]), (&Value::from(false), &Value::from(2)));
    }
    std::fs::remove_dir_all(&vault).unwrap();
}

#[test]
fn a_snippets_file_outside_the_vault_is_not_read() {
    let outside = folder().join("s.js");
    std::fs::write(&outside, "export default []").unwrap();
    let Some(e) = engine("", &[("snippetsFileLocation", outside.to_str().unwrap().into())]) else { return };
    assert!(errors(&e)[0].contains("not found"), "{:?}", errors(&e));
}

#[test]
fn triggers_that_look_around_or_back() {
    let e = engine_with(
        r#"export default [
        {trigger: /(?<!\\)sum/, replacement: "\\sum", options: "mA"},
        {trigger: /(?<!q)\bint/, replacement: "\\int", options: "mA"},
        {trigger: /([a-z])\1\1/, replacement: "[[0]]^{3}", options: "mA"},
    ]"#,
    );
    let Some(e) = e else { return };
    assert!(errors(&e).is_empty(), "{:?}", errors(&e));
    assert_eq!(run(&e, "$$\n|\n$$", "sum"), "$$\n\\sum|\n$$");
    assert_eq!(run(&e, "$$\n|\n$$", "\\sum"), "$$\n\\sum|\n$$");
    assert_eq!(run(&e, "$$\n|\n$$", "x int pint"), "$$\nx \\int pint|\n$$");
    assert_eq!(run(&e, "$$\nè|\n$$", "xxx"), "$$\nèx^{3}|\n$$");
}

#[test]
fn snippets_expand_inside_what_others_inserted() {
    let src = r#"export default [{trigger: "a", replacement: "xb", options: "mA"}, {trigger: "xb", replacement: "(\\sum c)", options: "mA"}]"#;
    let file = ("snippetsFileLocation", Value::from("snippets.js"));
    let Some(once) = engine(src, std::slice::from_ref(&file)) else { return };
    assert_eq!(run(&once, "$$\n|\n$$", "a"), "$$\nxb|\n$$");
    let twice = engine(src, &[file, ("snippetRecursion", 1.into())]).unwrap();
    assert_eq!(run(&twice, "$$\n|\n$$", "a"), "$$\n\\left( \\sum c \\right)|\n$$");
}

#[test]
fn a_function_that_fails_or_never_ends_leaves_the_key_alone() {
    let e = engine_with(
        r#"export default [
        {trigger: "loop", replacement: () => { for (;;); }, options: "tA"},
        {trigger: "deep", replacement: () => { const f = () => f() + 1; return f(); }, options: "tA"},
        {trigger: "throw", replacement: () => { throw new Error("no"); }, options: "tA"},
        {trigger: "date", replacement: () => String(new Date().getFullYear()), options: "tA"},
    ]"#,
    );
    let Some(e) = e else { return };
    for word in ["loop", "deep", "throw"] {
        let t = std::time::Instant::now();
        assert_eq!(run(&e, "|", word), format!("{word}|"));
        println!("{word}: {:?}", t.elapsed());
    }
    use chrono::Datelike as _;
    let year = chrono::Local::now().year();
    assert_eq!(run(&e, "|", "date"), format!("{year}|"), "the same instance still answers");
}

#[test]
#[ignore = "a benchmark"]
fn typing_bench() {
    super::typing_bench::run(&|| {
        let e = engine("", &[]).expect("make plugins");
        Box::new(e)
    });
}
