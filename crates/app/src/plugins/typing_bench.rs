//! Times what an editor hook adds to each key, in a headless editor. Run with
//! `cargo test --release -p tephra typing_bench -- --ignored --nocapture`.

use std::time::Instant;

use tephra_core::{EditKind, Selection};

use super::api::{EditorHook, EditorKey};
use crate::editor::api::{Backend as _, Headless};
use crate::editor::EditorApi;

const PROSE: &str = "The theorem says that every bounded sequence of real numbers has a limit point, and that the set of such points is closed; we use it twice below. ";
/// Terms, operators and macros as they are written in a formula. Some of it expands.
const MATH: &str = "f + g = u - v, \\alpha w + \\beta q = 5 z < 7 h \\cdot t ";

/// Paragraphs and formulas, about `kib` KiB of them.
fn note(kib: usize) -> String {
    let mut t = String::from("# Limits\n\n");
    let mut i = 0;
    while t.len() < kib * 1024 {
        i += 1;
        t.push_str(&format!("Let $x_{{{i}}}$ be a point of the set $A_{{{i}}}$, and **suppose** that it is closed.\n\n- first item\n- second item with $\\frac{{a}}{{b}}$\n\n$$\n\\sum_{{k=1}}^{{{i}}} k^2 = \\int_0^1 f(x) \\, dx\n$$\n\n"));
    }
    t
}

struct Keys {
    ms: Vec<f64>,
    consumed: usize,
}

/// Types `keys` over and over, `rounds` times, each time in a fresh copy of the note.
fn type_keys(hook: &dyn EditorHook, text: &str, at: usize, keys: &str, rounds: usize) -> Keys {
    let mut out = Keys { ms: Vec::new(), consumed: 0 };
    for _ in 0..rounds {
        let mut h = Headless::new(text);
        h.doc.set_selection(Selection::caret(at));
        for c in keys.chars() {
            let s = c.to_string();
            let t = Instant::now();
            let done = if c == '\t' { hook.on_key(&mut EditorApi::new(&mut h), EditorKey::Tab) } else { hook.on_char(&mut EditorApi::new(&mut h), &s) };
            out.ms.push(t.elapsed().as_secs_f64() * 1000.0);
            out.consumed += done as usize;
            if !done {
                let r = h.doc.selection().range();
                h.edit(r, &s, EditKind::Insert);
            }
        }
    }
    out
}

/// The time of the last of `keys` only.
fn last_key(hook: &dyn EditorHook, text: &str, at: usize, keys: &str, rounds: usize) -> Keys {
    let n = keys.chars().count();
    let k = type_keys(hook, text, at, keys, rounds);
    let ms = k.ms.iter().copied().enumerate().filter(|(i, _)| i % n == n - 1).map(|(_, m)| m).collect();
    Keys { ms, consumed: k.consumed }
}

fn show(name: &str, k: Keys) {
    let mut ms = k.ms;
    ms.sort_by(f64::total_cmp);
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q) as usize];
    println!("BENCH {name:<34} n {:>5}  consumed {:>4}  p50 {:.4}  p95 {:.4}  max {:.4} ms", ms.len(), k.consumed, at(0.5), at(0.95), ms[ms.len() - 1]);
}

pub fn run(load: &dyn Fn() -> Box<dyn EditorHook>) {
    let mut loads = Keys { ms: Vec::new(), consumed: 0 };
    for _ in 0..10 {
        let t = Instant::now();
        let hook = load();
        loads.ms.push(t.elapsed().as_secs_f64() * 1000.0);
        drop(hook);
    }
    show("load", loads);
    for kib in [15, 100] {
        let hook = load();
        let half = note(kib / 2);
        let text = format!("{half}\n\n{half}");
        let prose = half.len() + 1;
        let maths = half.rfind("k^2").expect("a formula");
        let name = |s: &str| format!("{s}, {kib} KiB");
        let rounds = if kib == 15 { 20 } else { 4 };
        // the first syntax tree of a run, then later ones
        show(&name("first dm"), last_key(&*hook, &text, prose, "dm", 1));
        show(&name("later dm"), last_key(&*hook, &text, prose, "dm", 20));
        show(&name("prose"), type_keys(&*hook, &text, prose, PROSE, rounds));
        show(&name("maths"), type_keys(&*hook, &text, maths, MATH, rounds));
        show(&name("text snippet @a"), last_key(&*hook, &text, maths, " @a", 20));
        show(&name("function snippet iden3"), last_key(&*hook, &text, maths, " iden3", 20));
        show(&name("macro \\alp"), last_key(&*hook, &text, maths, " \\alp", 20));
        show(&name("auto-fraction"), last_key(&*hook, &text, maths, "+ab/", 20));
        show(&name("Tab in a formula"), last_key(&*hook, &text, maths, "\t", 20));
    }
}
