//! The engine alone. crates/app/src/plugins/latex_suite_tests.rs types into an editor with the module.

use super::*;

/// The caret at `at` in ordinary text.
pub(crate) fn typed(text: &str, at: usize) -> Typed {
    Typed {
        event: Event::Key(Key::Tab),
        hits: Vec::new(),
        text: text.into(),
        start_utf16: 0,
        anchor: at,
        head: at,
        place: Place::Text,
        bounds: None,
        section: None,
        in_snippet: false,
        next_stop: false,
        previous_stop: false,
        local_time: 0.0,
    }
}

#[test]
fn builtin_defaults_load_completely() {
    let mut e = Engine::load(&TypingSetup::default());
    assert!(e.errors.is_empty(), "load problems: {:?}", e.errors);
    let descs = js::Js::new().unwrap().load_snippets(DEFAULT_SNIPPETS).unwrap();
    assert!(descs.len() > 150, "{} snippets", descs.len());
    assert_eq!(e.snippets.len(), descs.len(), "every snippet registers");
    let fallback = e.snippets.iter().filter(|s| matches!(&s.trigger, Trigger::Regex { pattern: None, .. })).count();
    assert_eq!(fallback, 0, "the app can match all regex triggers");
    assert_eq!(e.triggers().len(), e.acts.len());
}

#[test]
fn a_snippets_file_that_is_missing_or_wrong_is_reported() {
    let mut setup = TypingSetup::default();
    setup.settings.insert("snippetsFileLocation".into(), "a.js".into());
    assert_eq!(Engine::load(&setup).errors, ["snippets file not found: a.js"]);
    setup.files.insert("snippetsFileLocation".into(), "export default [ {".into());
    let e = Engine::load(&setup);
    assert!(e.snippets.is_empty() && e.errors[0].starts_with("snippets file: "), "{:?}", e.errors);
}

#[test]
fn again_round_trips() {
    for a in [Again { enlarge: true, snippets: 0 }, Again { enlarge: false, snippets: 3 }, Again { enlarge: true, snippets: 7 }] {
        assert_eq!(Again::decode(a.encode().unwrap()), a);
    }
    assert_eq!(Again::default().encode(), None);
}

#[test]
fn a_function_that_throws_is_reported_and_leaves_the_key_alone() {
    let mut setup = TypingSetup::default();
    setup.settings.insert("snippetsFileLocation".into(), "a.js".into());
    let src = r#"export default [{trigger: "ab", replacement: "", options: "tA"}, {trigger: "no", replacement: () => { throw new Error("secret"); }, options: "tA", description: "D"}]"#;
    setup.files.insert("snippetsFileLocation".into(), src.into());
    let mut e = Engine::load(&setup);
    e.triggers();
    let hit = Hit { trigger: 1, start: Some(0), groups: vec![Some("no".into())] };
    let reply = e.typed(&Typed { event: Event::Key(Key::Char("o".into())), hits: vec![hit], ..typed("n", 1) }).unwrap();
    assert!(reply.pass_on && reply.edits.is_empty() && reply.again.is_none());
    let [p] = &reply.problems[..] else { panic!("{:?}", reply.problems) };
    assert_eq!(p.definition, 1);
    assert!(p.message.starts_with("snippet \"D\" failed: ") && p.message.contains("secret"), "{}", p.message);
    assert_eq!(e.typed(&typed("n", 1)), None, "reported once");
}
