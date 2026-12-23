use super::*;
use crate::editor::api::Headless;
use serde_json::json;

fn located(marked: &str) -> (Place, Option<String>) {
    let pos = marked.find('|').unwrap();
    let text = marked.replacen('|', "", 1);
    let l = locate(&text, &parse_blocks(&text), pos);
    (l.place, l.bounds.map(|b| text[b.inner_start..b.inner_end].to_string()))
}

#[test]
fn places() {
    assert_eq!(located("ab |c"), (Place::Text, None));
    assert_eq!(located("a $x|$ b"), (Place::InlineFormula, Some("x".into())));
    assert_eq!(located("$$\nx|\n$$").0, Place::DisplayFormula);
    assert_eq!(located("a `co|de` b"), (Place::InlineCode, None));
    assert_eq!(located("```py\nx|\n```").0, Place::CodeBlock(Some("py".into())));
    assert_eq!(located("|"), (Place::Text, None));
    assert!(is_in(&Place::CodeBlock(Some("Math".into())), &Place::CodeBlock(Some("math".into()))));
    assert!(!is_in(&Place::CodeBlock(Some("math".into())), &Place::CodeBlock(Some("py".into()))));
}

#[test]
fn sections_and_surroundings() {
    let at = |t: &str, f: &dyn Fn(&str, &[Block], usize) -> Range<usize>| {
        let pos = t.find('|').unwrap();
        let t = t.replacen('|', "", 1);
        t[f(&t, &parse_blocks(&t), pos)].to_string()
    };
    assert_eq!(at("# T\n\nold\n\n> q\n> x|\n\nafter", &section), "> q\n> x\n");
    assert_eq!(at("a\n\n- one\n\n  dm|\n- two\n\nz", &section), "a\n\n- one\n\n  dm\n- two\n");
    assert_eq!(at("|", &section), "");
    let near = |t: &str, b: &[Block], pos| around(t, locate(t, b, pos).block, pos);
    assert_eq!(at("one\ntwo\n\n$$\nx|\n$$\nafter\nend", &near), "\n$$\nx\n$$\nafter");
    assert_eq!(at("|", &near), "");
}

#[test]
fn matchers() {
    let find = |p: &str, t: &str, from| Matcher::new(Before::Pattern(p.into())).find(t, from);
    assert_eq!(find(r"(?:a(b)?)$", "xxab", 0), Some((Some(2), vec![Some("ab".into()), Some("b".into())])));
    assert_eq!(find(r"(?:^b)$", "ab", 1), None, "the text before the window is seen");
    assert_eq!(find(r"(?:(?<!a)b)$", "ab", 1), None);
    assert_eq!(find(r"(?:(?<!a)(?<=[^b])b)$", " b", 1).map(|m| m.0), Some(Some(1)));
    assert_eq!(find("(", "ab", 0), Some((None, vec![])), "left to the plugin");
}

#[test]
fn inline_formulas_under_the_caret() {
    let t = "text $a+b$ more $$x$$ end\n";
    let at = |s: &str| t.find(s).unwrap();
    // inside, at either edge of the inner text
    assert_eq!(inline_formula(t, at("a+b")), Some(("$a+b$".to_string(), at("$a+b$")..at("$a+b$") + 5)));
    assert_eq!(inline_formula(t, at("+b")).map(|p| p.0), Some("$a+b$".into()));
    assert_eq!(inline_formula(t, at("$ more")).map(|p| p.0), Some("$a+b$".into()));
    // outside math, before the opening `$`, and in inline display math
    assert_eq!(inline_formula(t, at("text")), None);
    assert_eq!(inline_formula(t, at("$a+b$")), None);
    assert_eq!(inline_formula(t, at("x$$")), None);
    // math blocks have their own preview
    let b = "$$\nx^2\n$$\n";
    assert_eq!(inline_formula(b, b.find("x^2").unwrap()), None);
    // empty formulas: nothing to show
    assert_eq!(inline_formula("a $ $ b $$ c", 3), None);
}

#[test]
fn inline_formulas_in_callouts_and_table_cells() {
    let c = "> [!thm] T\n> > where $a + b$ holds\n";
    assert_eq!(inline_formula(c, c.find("a +").unwrap()).map(|p| p.0), Some("$a + b$".into()));
    let t = "| x | y |\n|---|---|\n| $\\|v\\|$ | 2 |\n";
    assert_eq!(inline_formula(t, t.find("v").unwrap()).map(|p| p.0), Some("$|v|$".into()));
}

/// A plugin that gives `rules` first, then `reply` to every key, after running `work`.
fn plugin(rules: serde_json::Value, reply: serde_json::Value, work: &str) -> Arc<Typing> {
    let rules = json!({"typingRules": rules}).to_string();
    let reply = json!({"typed": reply}).to_string();
    let data = |s: &str| s.replace('\\', "\\\\").replace('"', "\\22");
    let module = wat::parse_str(format!(
        r#"(module (memory (export "memory") 2) (global $asked (mut i32) (i32.const 0))
          (data (i32.const 0) "{}") (data (i32.const 8192) "{}")
          (func (export "tephra_alloc") (param i32) (result i32) i32.const 16384)
          (func (export "tephra_call") (param i32 i32) (result i64)
            (if (result i64) (global.get $asked)
              (then {work} i64.const {})
              (else (global.set $asked (i32.const 1)) i64.const {}))))"#,
        data(&rules),
        data(&reply),
        (8192u64 << 32) | reply.len() as u64,
        rules.len(),
    ))
    .unwrap();
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let file = std::env::temp_dir().join(format!("tephra-typing-{}-{}.wasm", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&file, module).unwrap();
    let t = Typing::new(Arc::new(Wasm::new("x", file.clone(), Default::default())), Path::new(""), &[], Refresher::default());
    assert!(t.wait(), "{:?}", t.status());
    std::fs::remove_file(file).unwrap();
    t
}

fn press(t: &Arc<Typing>, h: &mut Headless, c: &str) -> bool {
    t.on_char(&mut EditorApi::new(h), c)
}

#[test]
fn a_key_is_asked_about_only_where_a_trigger_fires() {
    let rules = json!({"triggers": [{"before": {"text": "ab"}, "places": ["inlineFormula"]}]});
    let edits = json!({"edits": [{"replace": {"start": 0, "end": 1, "text": "Z", "undo": "step"}}]});
    let t = plugin(rules, edits, "");
    let mut h = Headless::new("è\n\n$a$ a");
    let mut key = |at: usize, c: &str| {
        h.doc.set_selection(Selection::caret(at));
        (press(&t, &mut h, c), h.doc.text())
    };
    assert!(!key(6, "x").0, "other text");
    assert!(!key(8, "b").0, "outside the formula");
    // the text sent starts at the line before the formula, and so do the positions
    assert_eq!(key(6, "b"), (true, "è\nZ$a$ a".into()));
}

#[test]
fn edits_that_make_no_sense_stay_in_the_note() {
    let far = u32::MAX;
    let edits = json!({"edits": [
        {"replace": {"start": 1, "end": far, "text": "b", "undo": "typing"}},
        {"select": {"anchor": far, "head": 1}},
        {"snippet": {"start": 9, "end": 0, "text": "è", "stops": [{"number": 0, "start": 1, "end": 1}, {"number": 1, "start": 5, "end": 2}]}},
        "nextStop"
    ], "again": 1});
    let t = plugin(json!({"triggers": [{}]}), edits, "");
    let mut h = Headless::new("è");
    assert!(press(&t, &mut h, "x"));
    assert!(h.doc.text().ends_with('è'), "and asking again and again comes to an end");
}

#[test]
fn a_plugin_that_fails_is_started_again_and_given_up_in_the_end() {
    let reply = json!({"edits": [{"replace": {"start": 0, "end": 0, "text": "Z", "undo": "step"}}]});
    for (work, error) in [("unreachable", "stopped with an error"), ("(loop $l (br $l))", "took too long")] {
        let t = plugin(json!({"triggers": [{}]}), reply.clone(), work);
        let mut h = Headless::new("a");
        for _ in 1..MAX_FAILURES {
            let started = Instant::now();
            assert!(!press(&t, &mut h, "x"), "the key does what it does otherwise");
            println!("{error}: {:?}", started.elapsed());
            assert!(t.wait());
        }
        press(&t, &mut h, "x");
        assert!(!t.wait() && t.status()[0].text.contains(error), "{:?}", t.status());
        assert!(!press(&t, &mut h, "x"));
        assert_eq!(h.doc.text(), "a");
    }
}
