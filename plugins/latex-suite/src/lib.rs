//! LaTeX snippets (replaces Latex Suite 1.14, MIT — see `NOTICE` in this folder): snippets from
//! the vault's snippets file (Latex Suite syntax, function snippets run in QuickJS), tabstops,
//! tabout, auto-fraction, matrix shortcuts, auto-enlarge brackets, auto-delete `$`, and the
//! math preview for inline formulas (which the app draws).
//!
//! The app matches the triggers ([`Engine::triggers`]) and knows the formula the caret is in; what
//! to do about them is decided here.

pub mod context;
pub mod features;
pub mod js;
pub mod note;
pub mod regex_js;
pub mod snippets;
pub mod tex;

use std::cell::RefCell;
use std::rc::Rc;

use serde_json::{Map, Value};
use tephra_plugin_api::{self as api, export_plugin, Before, Event, Hit, Key, Place, Plugin, Problem, Reply, Selected, Side, Status, Typed, TypingRules, TypingSetup, Undo};

use context::{default_mathless_macros, Ctx, MacroArgs};
use note::Note;
use snippets::{Insert, Replacement, Snippet, Trigger};

static DEFAULT_SNIPPETS: &str = include_str!("default_snippets.js");
static DEFAULT_VARIABLES: &str = include_str!("default_snippet_variables.js");

/// Everything the engine reads from the plugin's settings.
#[derive(Clone, Debug)]
pub struct Settings {
    pub snippets_enabled: bool,
    pub remove_whitespace: bool,
    pub auto_delete_dollar: bool,
    pub autofraction: bool,
    pub autofraction_symbol: String,
    pub autofraction_breaking: String,
    pub autofraction_excluded: Vec<(String, String)>,
    pub matrix_shortcuts: bool,
    pub matrix_envs: Vec<String>,
    pub matrix_macros: Vec<String>,
    pub tabout: bool,
    pub tabout_exit_on_eol: bool,
    pub tabout_closing: Vec<String>,
    pub enlarge_brackets: bool,
    pub enlarge_space: bool,
    pub enlarge_triggers: Vec<String>,
    pub word_delimiters: String,
    pub recursion: usize,
    pub force_math_languages: Vec<String>,
    pub mathless: Vec<MacroArgs>,
}

fn list(v: &str) -> Vec<String> {
    v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

impl Settings {
    pub fn from_map(m: &Map<String, Value>) -> Self {
        let b = |k: &str, d: bool| m.get(k).and_then(Value::as_bool).unwrap_or(d);
        let s = |k: &str, d: &str| m.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        let excluded: Vec<(String, String)> = serde_json::from_str::<Vec<(String, String)>>(&s("autofractionExcludedEnvs", r#"[["^{", "}"], ["\\pu{", "}"]]"#)).unwrap_or_default();
        let mut mathless = default_mathless_macros();
        if let Ok(Value::Object(tm)) = serde_json::from_str::<Value>(&s("textMacros", "{}")) {
            for (kind, restricted) in [("text", false), ("restricted", true)] {
                for item in tm.get(kind).and_then(Value::as_array).into_iter().flatten() {
                    match item {
                        Value::String(n) => mathless.push(MacroArgs { name: n.clone(), args: Some(vec![0]), restricted }),
                        Value::Object(o) => mathless.push(MacroArgs {
                            name: o.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                            args: o.get("arguments").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()),
                            restricted,
                        }),
                        _ => {}
                    }
                }
            }
        }
        Settings {
            snippets_enabled: b("snippetsEnabled", true),
            remove_whitespace: b("removeSnippetWhitespace", true),
            auto_delete_dollar: b("autoDelete$", true),
            autofraction: b("autofractionEnabled", true),
            autofraction_symbol: s("autofractionSymbol", "\\frac"),
            autofraction_breaking: s("autofractionBreakingChars", "+-=\t"),
            autofraction_excluded: excluded,
            matrix_shortcuts: b("matrixShortcutsEnabled", true),
            matrix_envs: list(&s("matrixShortcutsEnvNames", "pmatrix, cases, align, gather, bmatrix, Bmatrix, vmatrix, Vmatrix, array, matrix, aligned")),
            matrix_macros: list(&s("matrixShortcutsMacroNames", "eqalign")),
            tabout: b("taboutEnabled", true),
            tabout_exit_on_eol: b("taboutExitEquationOnlyOnEOL", true),
            tabout_closing: list(&s("taboutClosingSymbols", "), ], \\rbrack, \\}, \\rbrace, \\rangle, \\rvert, \\rVert, \\rfloor, \\rceil, \\urcorner, }")),
            enlarge_brackets: b("autoEnlargeBrackets", true),
            enlarge_space: b("autoEnlargeBracketsSpace", true),
            enlarge_triggers: list(&s("autoEnlargeBracketsTriggers", "sum, int, frac, prod, bigcup, bigcap")),
            word_delimiters: s("wordDelimiters", "., +-\\n\t:;!?\\/{}[]()=~$'\"|`<>*^%#@&").replace("\\n", "\n"),
            recursion: m.get("snippetRecursion").and_then(Value::as_f64).unwrap_or(0.0) as usize,
            force_math_languages: list(&s("forceMathLanguages", "math")),
            mathless,
        }
    }
}

/// Inserts an expanded replacement over `start..to`, Latex Suite style: with `key`, the key is
/// first typed as its own undo step (so undo restores what was typed); newlines keep the line's
/// quote marks and indentation.
pub(crate) fn apply_insert(e: &mut Note, start: usize, to: usize, mut ins: Insert, key: Option<&str>, text: &str) {
    let ls = text[..start].rfind('\n').map_or(0, |i| i + 1);
    ins.text = tex::keep_indent_and_callout(&ins.text, &mut ins.tabstops, &text[ls..start]);
    // pure continuation of what is there (e.g. "keep typing this macro"): just type the rest
    if ins.tabstops.is_empty() && ins.text.starts_with(&text[start..to]) && !e.has_tabstops() {
        let rest = ins.text[to - start..].to_string();
        e.replace(to..to, &rest, Undo::Typing);
        return;
    }
    let mut end = to;
    if let Some(k) = key {
        e.replace(to..to, k, Undo::Step);
        end = to + k.len();
    }
    e.insert_snippet(start..end, &ins.text, &ins.tabstops);
}

/// What a trigger is for. When several fire, they are tried in the order of [`Engine::triggers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// The snippet with this index. `typed`: the key is part of what it matched.
    Snippet { index: usize, typed: bool },
    Fraction,
    CloseBracket,
    Tab,
    ShiftTab,
    Enter,
    ShiftEnter,
    DeleteDollars,
}

pub struct Engine {
    pub settings: Settings,
    pub snippets: Vec<Snippet>,
    pub js: Option<js::Js>,
    /// Load problems (shown in the plugin's settings).
    pub errors: Vec<String>,
    /// By trigger.
    acts: Vec<Act>,
    /// Snippet functions that failed on the key being handled.
    problems: RefCell<Vec<Problem>>,
}

/// [`Reply::again`]: brackets around the snippet may have to grow, and this many more snippets may
/// expand in what it inserted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Again {
    enlarge: bool,
    snippets: usize,
}

impl Again {
    fn encode(self) -> Option<u32> {
        (self != Self::default()).then_some((self.snippets as u32) << 1 | self.enlarge as u32)
    }
    fn decode(n: u32) -> Self {
        Self { enlarge: n & 1 == 1, snippets: (n >> 1) as usize }
    }
}

impl Engine {
    pub fn load(setup: &TypingSetup) -> Self {
        let settings = &setup.settings;
        let read = |key: &str| setup.files.get(key).cloned();
        let s = Settings::from_map(settings);
        let mut errors = Vec::new();
        let js = match js::Js::new() {
            Ok(j) => Some(j),
            Err(e) => {
                errors.push(format!("JavaScript engine: {e}"));
                None
            }
        };
        let get = |k: &str| settings.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let mut snippets = Vec::new();
        if let Some(js) = &js {
            let vars_src = if settings.get("loadSnippetVariablesFromFile").and_then(Value::as_bool) == Some(true) {
                read("snippetVariablesFileLocation").unwrap_or_else(|| {
                    errors.push(format!("snippet variables file not found: {}", get("snippetVariablesFileLocation")));
                    DEFAULT_VARIABLES.to_string()
                })
            } else {
                let v = get("snippetVariables");
                if v.is_empty() { DEFAULT_VARIABLES.to_string() } else { v }
            };
            let vars = js.load_variables(&vars_src).unwrap_or_else(|e| {
                errors.push(e);
                js.load_variables(DEFAULT_VARIABLES).unwrap_or_default()
            });
            let file = get("snippetsFileLocation");
            let src = if file.is_empty() {
                Some(DEFAULT_SNIPPETS.to_string())
            } else {
                let r = read("snippetsFileLocation");
                if r.is_none() {
                    errors.push(format!("snippets file not found: {file}"));
                }
                r
            };
            if let Some(src) = src {
                match js.load_snippets(&src) {
                    Ok(descs) => {
                        let (sn, warnings) = snippets::build(&descs, &vars);
                        snippets = sn;
                        errors.extend(warnings);
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        if let Some(js) = &js {
            // else the first `$$` typed would wait for it
            if snippets.iter().any(|s| matches!(s.replacement, Replacement::Js { needs_state: true, .. })) {
                errors.extend(js.ensure_cm6().err());
            }
        }
        Engine { settings: s, snippets, js, errors, acts: Vec::new(), problems: RefCell::default() }
    }

    /// What the app has to look out for.
    fn triggers(&mut self) -> Vec<api::Trigger> {
        let s = &self.settings;
        let math = || {
            let blocks = s.force_math_languages.iter().map(|l| Place::CodeBlock(Some(l.clone())));
            Some([Place::InlineFormula, Place::DisplayFormula].into_iter().chain(blocks).collect::<Vec<_>>())
        };
        let mut out: Vec<(Act, api::Trigger)> = Vec::new();
        if s.snippets_enabled {
            let trigger = |sn: &Snippet, key| api::Trigger {
                key,
                before: match &sn.trigger {
                    Trigger::Str(t) => Before::Text(t.clone()),
                    Trigger::Regex { pattern: Some(p), .. } => Before::Pattern(p.clone()),
                    Trigger::Regex { pattern: None, .. } | Trigger::Visual => Before::Anything,
                },
                places: sn.mode.places(&s.force_math_languages),
                selection: if matches!(sn.trigger, Trigger::Visual) { Selected::Something } else { Selected::Nothing },
                whole_note: matches!(sn.replacement, Replacement::Js { needs_state: true, .. }),
                in_snippet: false,
            };
            let usable = || self.snippets.iter().enumerate().filter(|(_, sn)| !matches!(&sn.trigger, Trigger::Str(t) if t.is_empty()));
            out.extend(usable().filter(|(_, sn)| sn.automatic).map(|(i, sn)| (Act::Snippet { index: i, typed: true }, trigger(sn, None))));
            for (i, sn) in usable() {
                // a visual snippet's key is never automatic
                if !sn.trigger_key.is_empty() && sn.trigger_key != "Tab" {
                    out.push((Act::Snippet { index: i, typed: false }, trigger(sn, Some(Key::Char(sn.trigger_key.clone())))));
                } else if !sn.automatic {
                    out.push((Act::Snippet { index: i, typed: false }, trigger(sn, Some(Key::Tab))));
                }
            }
        }
        let on = |key, places| api::Trigger { key: Some(key), places, ..Default::default() };
        if s.autofraction {
            out.push((Act::Fraction, api::Trigger { selection: Selected::Either, ..on(Key::Char("/".into()), math()) }));
        }
        if s.tabout {
            out.extend([")", "]", "}"].map(|c| (Act::CloseBracket, on(Key::Char(c.into()), math()))));
        }
        let stops = |key| api::Trigger { in_snippet: true, selection: Selected::Either, ..on(key, math()) };
        out.push((Act::Tab, stops(Key::Tab)));
        out.push((Act::ShiftTab, stops(Key::ShiftTab)));
        if s.matrix_shortcuts {
            out.push((Act::Enter, api::Trigger { selection: Selected::Either, ..on(Key::Enter, math()) }));
            out.push((Act::ShiftEnter, api::Trigger { selection: Selected::Either, ..on(Key::ShiftEnter, math()) }));
        }
        if s.auto_delete_dollar {
            out.extend(["$", "${}"].map(|t| (Act::DeleteDollars, api::Trigger { before: Before::Text(t.into()), ..on(Key::Backspace, None) })));
        }
        let (acts, triggers) = out.into_iter().unzip();
        self.acts = acts;
        triggers
    }

    /// Expands snippet `sn` if everything the app couldn't check allows it. Some(whether brackets
    /// around it may have to grow).
    fn expand(&self, e: &mut Note, sn: &Snippet, hit: &Hit, key: Option<&str>, t: &Typed, ctx: &Ctx) -> Option<bool> {
        if !sn.mode.runs_in(&ctx.mode) {
            return None;
        }
        let text = t.text.as_str();
        let sel = e.selection().range();
        let to = sel.end;
        let k = key.unwrap_or("");
        let visual = matches!(sn.trigger, Trigger::Visual);
        let selected = visual.then(|| &text[sel.clone()]);
        let line = format!("{}{k}", &text[..to]);
        let (start, groups) = if visual {
            (sel.start, Vec::new())
        } else {
            let m = sn.matched(hit, &line, to, self.js.as_ref())?;
            (m.start, m.groups)
        };
        if !sn.excluded_envs.is_empty() && ctx.envs.iter().any(|en| matches!(en, context::EnvName::Environment { name, .. } if sn.excluded_envs.contains(name))) {
            return None;
        }
        if sn.word_boundary && !snippets::on_word_boundary(text, start, to, &self.settings.word_delimiters) {
            return None;
        }
        let captures: Vec<String> = groups.iter().skip(1).map(|g| g.clone().unwrap_or_default()).collect();
        let mut ins = match &sn.replacement {
            Replacement::Text(r) => snippets::expand(r, &captures, selected),
            Replacement::Js { index, needs_state } => {
                let utf16 = |b| t.start_utf16 + snippets::byte_to_utf16(text, b);
                let arg = match &sn.trigger {
                    Trigger::Visual => js::CallArg::Visual(selected.unwrap_or("")),
                    Trigger::Regex { .. } => js::CallArg::Regex { groups: &groups, index: snippets::byte_to_utf16(&line, start), input: &line },
                    Trigger::Str(t) => js::CallArg::Str(t),
                };
                let region = t.section.map_or(0..0, |(a, b)| utf16(a)..utf16(b));
                let doc = Rc::new(if *needs_state { text.to_string() } else { String::new() });
                match self.js.as_ref()?.call(*index, arg, utf16(sel.start)..utf16(sel.end), doc, region, *needs_state) {
                    Ok(r) => snippets::expand_tabstops(&r?),
                    // the same as declining
                    Err(e) => {
                        let message = format!("snippet \"{}\" failed: {e}", sn.description);
                        self.problems.borrow_mut().push(Problem { definition: *index, message });
                        return None;
                    }
                }
            }
        };
        if visual && ins.tabstops.is_empty() {
            ins.tabstops.push((0, 0..ins.text.len()));
        }
        if ctx.mode.inline_math && self.settings.remove_whitespace {
            snippets::trim_end(&mut ins);
        }
        let enlarge = self.settings.enlarge_triggers.iter().any(|w| ins.text.contains(w.as_str()));
        let undo_key = (sn.automatic && !visual && sn.undo_key).then_some(k).filter(|k| !k.is_empty());
        apply_insert(e, start, to, ins, undo_key, text);
        Some(enlarge)
    }

    pub fn typed(&self, t: &Typed) -> Option<Reply> {
        let reply = self.handle(t);
        let problems = self.problems.take();
        if problems.is_empty() {
            return reply;
        }
        Some(Reply { problems, ..reply.unwrap_or(Reply { pass_on: true, ..Default::default() }) })
    }

    fn handle(&self, t: &Typed) -> Option<Reply> {
        js::set_clock(t.local_time);
        let ctx = Ctx::new(t, &self.settings.force_math_languages, &self.settings.mathless);
        let mut e = Note::new(t);
        let done = |e: Note, again: Again| Some(Reply { edits: e.edits, again: again.encode(), ..Default::default() });
        let mut again = match t.event {
            Event::Again(n) => Again::decode(n),
            Event::Key(_) => Again { enlarge: false, snippets: self.settings.recursion + 1 },
        };
        if again.enlarge {
            again.enlarge = false;
            // the snippets have to see the note with the larger brackets
            if features::enlarge_brackets(&mut e, &self.settings, &ctx, &t.text) {
                return done(e, again);
            }
        }
        for hit in &t.hits {
            let act = *self.acts.get(hit.trigger)?;
            if let Act::Snippet { index, typed } = act {
                if again.snippets == 0 {
                    continue;
                }
                let sn = &self.snippets[index];
                let key = match &t.event {
                    Event::Key(Key::Char(c)) if typed => Some(c.as_str()),
                    _ => None,
                };
                if let Some(enlarge) = self.expand(&mut e, sn, hit, key, t, &ctx) {
                    // only automatic snippets expand one after another
                    let snippets = if typed { again.snippets - 1 } else { 0 };
                    return done(e, Again { enlarge: enlarge && self.settings.enlarge_brackets, snippets });
                }
            } else if matches!(t.event, Event::Key(_)) && self.feature(&mut e, act, t, &ctx) {
                return done(e, Again { enlarge: act == Act::Fraction && self.settings.enlarge_brackets, snippets: 0 });
            }
        }
        // reverse tabout moves the caret and leaves the key its usual effect
        (!e.edits.is_empty()).then(|| Reply { edits: e.edits, pass_on: true, ..Default::default() })
    }

    fn feature(&self, e: &mut Note, act: Act, t: &Typed, ctx: &Ctx) -> bool {
        let (s, text) = (&self.settings, t.text.as_str());
        match act {
            Act::Snippet { .. } => false,
            Act::Fraction => features::autofraction(e, s, ctx, text),
            Act::CloseBracket => match &t.event {
                Event::Key(Key::Char(c)) => features::tabout_by_close_bracket(e, s, ctx, text, c),
                _ => false,
            },
            Act::Tab if t.next_stop => {
                e.edits.push(api::Edit::NextStop);
                true
            }
            Act::Tab => features::matrix_priority_tabout(e, s, ctx, text) || features::matrix_cell(e, s, ctx) || (s.tabout && features::tabout(e, s, ctx, text)),
            Act::ShiftTab if t.previous_stop => {
                e.edits.push(api::Edit::PreviousStop);
                true
            }
            Act::ShiftTab => s.tabout && features::reverse_tabout(e, s, ctx, text),
            Act::Enter => features::matrix_newline(e, s, ctx, text),
            Act::ShiftEnter => features::matrix_exit(e, s, ctx, text),
            Act::DeleteDollars => features::auto_delete_dollar(e, s, text),
        }
    }
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub struct LatexSnippets;

export_plugin!(LatexSnippets);

impl Plugin for LatexSnippets {
    fn typing_rules(setup: &TypingSetup) -> TypingRules {
        let mut engine = Engine::load(setup);
        let triggers = engine.triggers();
        let mut status = vec![Status { text: format!("{} snippets loaded.", engine.snippets.len()), error: false }];
        status.extend(engine.errors.iter().map(|e| Status { text: e.clone(), error: true }));
        ENGINE.with(|e| *e.borrow_mut() = Some(engine));
        let flag = |k: &str| setup.settings.get(k).and_then(Value::as_bool).unwrap_or(true);
        let side = if flag("mathPreviewPositionIsAbove") { Side::Above } else { Side::Below };
        TypingRules { triggers, formula_preview: flag("mathPreviewEnabled").then_some(side), status }
    }

    fn typed(typed: &Typed) -> Option<Reply> {
        ENGINE.with(|e| e.borrow().as_ref()?.typed(typed))
    }
}

#[cfg(test)]
mod tests;
