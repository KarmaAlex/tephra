//! Academic Notes (replaces the community plugin of the same name; reimplemented from its
//! observed behaviour, none of its code): callout styling for its environments with the
//! vault's palettes, numbering per section, references (`[[#^lemma1]]` shows "lem 1.1"),
//! algorithm pseudocode with line numbers, the end-of-proof mark, numbered figures, tables and
//! referenced equations, and the ```` ```academic-toc ```` contents block.

pub mod algorithm;
pub mod numbering;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Map, Value};

use super::api::*;

/// Environment groups and their aliases, as in the plugin's stylesheet.
const ENVS: &[(&str, &str, &[&str])] = &[
    ("def", "Definition", &["def", "definition", "asm", "assumption"]),
    ("thm", "Theorem", &["thm", "theorem", "axiom", "axm", "hyp", "hypothesis"]),
    ("lem", "Lemma", &["lem", "lemma"]),
    ("prop", "Proposition", &["prop", "prp", "proposition"]),
    ("cor", "Corollary", &["cor", "corollary"]),
    ("claim", "Claim", &["claim", "clm", "conjecture", "cnj"]),
    ("example", "Example", &["example", "exm", "exercise", "exr", "ex", "exa"]),
    ("solution", "Solution", &["solution", "sol"]),
    ("proof", "Proof", &["proof", "pf"]),
    ("remark", "Remark", &["remark", "rem", "rmk"]),
    ("algorithm", "Algorithm", &["algorithm", "alg"]),
    ("figure", "Figure", &["figure", "fig", "subfigure"]),
    ("table", "Table", &["table", "tab"]),
];

/// Display names of aliases that differ from their group's (e.g. `axiom` -> Axiom).
fn alias_label(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "asm" | "assumption" => "Assumption",
        "axiom" | "axm" => "Axiom",
        "hyp" | "hypothesis" => "Hypothesis",
        "conjecture" | "cnj" => "Conjecture",
        "exercise" | "exr" => "Exercise",
        _ => return None,
    })
}

/// (def, thm, lem, prop, cor, claim, example, proof) accents per palette.
fn palette(name: &str) -> [u32; 8] {
    match name {
        "colorful-dark" => [0x86ca98, 0x83bbce, 0xb7a7ca, 0xb8c984, 0x8dcbb4, 0x9baed0, 0xdec178, 0xa8b898],
        "colorful" => [0x247651, 0x286b76, 0x71628c, 0x62752e, 0x42786b, 0x44698c, 0x946b2f, 0x687252],
        _ /* forest */ => [0x2e7055, 0x296a70, 0x537354, 0x73723d, 0x367d69, 0x477486, 0x87653e, 0x5c6d61],
    }
}

struct Styles {
    light: [u32; 8],
    dark: [u32; 8],
    numbers: Rc<NumberCache>,
    /// Number pseudocode lines unless a block says `lines=false` (Academic Notes' setting).
    line_numbers: bool,
}

/// Numbers per note, recomputed when its text or the vault index changes (the editor asks on
/// every change; references ask for other notes too).
#[derive(Default)]
struct NumberCache {
    formats: numbering::Formats,
    notes: RefCell<HashMap<String, (u64, Rc<Vec<numbering::Numbered>>)>>,
}

/// Block ids (and `\label`s) that links point at in `note`: from other notes (the index) and
/// from the note's own text as it is now.
fn referenced_ids(note: &NoteCtx) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut add = |target: &str| {
        if let Some(id) = target.split_once('#').and_then(|(_, sub)| sub.strip_prefix('^')) {
            ids.insert(id.trim().to_string());
        }
    };
    for b in note.index.backlinks(note.path) {
        if b.source != note.path {
            if let Some(l) = note.index.note(&b.source).and_then(|m| m.links.get(b.link)) {
                add(&l.target);
            }
        }
    }
    let mut rest = note.text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { break };
        let inner = after[..j].split('|').next().unwrap_or("");
        if let Some((p, _)) = inner.split_once('#') {
            if p.is_empty() || note.index.resolve(inner, note.path).as_deref() == Some(note.path) {
                add(inner);
            }
        }
        rest = &after[j + 2..];
    }
    ids
}

impl NumberCache {
    fn of_note(&self, note: &NoteCtx) -> Rc<Vec<numbering::Numbered>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        note.text.hash(&mut h);
        note.index.generation().hash(&mut h);
        let key = h.finish();
        let mut c = self.notes.borrow_mut();
        if let Some((k, v)) = c.get(note.path) {
            if *k == key {
                return v.clone();
            }
        }
        let mut items = numbering::items_of_text(note.text);
        if items.iter().any(|i| matches!(i, numbering::Item::Equation { .. })) {
            let refs = referenced_ids(note);
            numbering::mark_referenced(&mut items, |id| refs.contains(id));
        }
        let v = Rc::new(numbering::number_with(&items, &self.formats));
        if c.len() > 32 {
            c.clear();
        }
        c.insert(note.path.to_string(), (key, v.clone()));
        v
    }
}

/// Whether an algorithm callout numbers its lines: the setting, the `|lines=true|false` meta and
/// `\begin{algorithmic}[0|1]` in the source must all allow it (as the plugin's switch, callout
/// metadata and environment flag combine).
pub fn algorithm_numbered(meta: &str, default: bool, parsed: Option<bool>) -> bool {
    let meta_flag = meta.split(['|', ',', ' ']).find_map(|m| match m.trim() {
        "lines=true" => Some(true),
        "lines=false" => Some(false),
        _ => None,
    });
    default && meta_flag != Some(false) && parsed != Some(false)
}

fn transform_text(s: &str, st: &algorithm::Style) -> String {
    if st.uppercase {
        s.to_uppercase()
    } else if st.lowercase {
        s.to_lowercase()
    } else {
        s.to_string()
    }
}

fn merge_style(base: &algorithm::Style, over: &algorithm::Style) -> algorithm::Style {
    algorithm::Style {
        size: over.size.or(base.size),
        bold: base.bold || over.bold,
        light: base.light || over.light,
        italic: base.italic || over.italic,
        smallcaps: base.smallcaps || over.smallcaps,
        uppercase: base.uppercase || over.uppercase,
        lowercase: base.lowercase || over.lowercase,
        mono: base.mono || over.mono,
        interface: base.interface || over.interface,
        comment: base.comment || over.comment,
    }
}

/// Escapes the inline tokenizer's trigger characters, so pseudocode text renders literally (the
/// reference draws it as plain text nodes, never as Markdown or HTML).
fn escape_md(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '%' | '!' | '[' | ']' | '#' | '^' | '*' | '_' | '=' | '~' | '<' | '>' | '$' | '|') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Small caps the way Obsidian's `font-variant: small-caps` synthesises them with fonts that have
/// no `smcp` feature (the bundled ones don't): lowercase letters become capitals at ~0.75em.
fn smallcaps_element(name: &str, em: f32) -> AnyElement {
    let mut groups: Vec<(String, f32)> = Vec::new();
    for c in name.chars() {
        let small = c.is_lowercase();
        let up = c.to_uppercase().collect::<String>();
        let f = if small { 0.75 } else { 1.0 };
        match groups.last_mut() {
            Some((t, g)) if (*g - f).abs() < 0.01 => t.push_str(&up),
            _ => groups.push((up, f)),
        }
    }
    let els: Vec<AnyElement> = groups
        .into_iter()
        .map(|(t, f)| div().flex_none().text_size(px(em * f)).child(t).into_any_element())
        .collect();
    div().flex_none().flex().flex_row().items_baseline().children(els).into_any_element()
}

/// One segment of a pseudocode line: either Markdown (rendered with the note's renderer, so `$…$`
/// math flows inline) or an element (small-caps names, sized spans, spacers).
enum Seg {
    Md(String),
    El(AnyElement),
}

fn push_parts(segs: &mut Vec<Seg>, buf: &mut String, parts: &[algorithm::Part], st: &algorithm::Style, em: f32, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) {
    fn flush(segs: &mut Vec<Seg>, buf: &mut String) {
        if !buf.is_empty() {
            segs.push(Seg::Md(std::mem::take(buf)));
        }
    }
    for p in parts {
        match p {
            algorithm::Part::Space => {
                if buf.is_empty() && !segs.is_empty() {
                    // a space between two element segments would collapse: draw it as a gap
                    flush(segs, buf);
                    segs.push(Seg::El(div().flex_none().w(px(em * 0.28)).into_any_element()));
                } else {
                    buf.push(' ');
                }
            }
            algorithm::Part::Text { s, .. } => {
                let s = transform_text(s, st);
                if st.smallcaps {
                    flush(segs, buf);
                    segs.push(Seg::El(smallcaps_element(&s, em)));
                } else {
                    buf.push_str(&escape_md(&s));
                }
            }
            algorithm::Part::Math { tex, .. } => buf.push_str(&format!("${tex}$")),
            algorithm::Part::Keyword { s, .. } => {
                // keep the keyword's own spaces outside the `**…**` markers
                let lead = s.len() - s.trim_start().len();
                let trail = s.len() - s.trim_end().len();
                buf.push_str(&s[..lead]);
                buf.push_str("**");
                buf.push_str(&escape_md(s.trim()));
                buf.push_str("**");
                buf.push_str(&s[s.len() - trail..]);
            }
            algorithm::Part::Function { name, .. } => {
                flush(segs, buf);
                segs.push(Seg::El(smallcaps_element(name, em)));
            }
            algorithm::Part::Comment { children } => {
                // `.an-algorithm-comment`: a muted italic ` // …` appended to the line
                flush(segs, buf);
                let muted = cx.theme().muted_foreground;
                let mut plain = String::new();
                let mut simple = true;
                for c in children {
                    match c {
                        algorithm::Part::Space => plain.push(' '),
                        algorithm::Part::Text { s, .. } => plain.push_str(&transform_text(s, st)),
                        _ => {
                            simple = false;
                            break;
                        }
                    }
                }
                let el = if simple {
                    div().flex_none().italic().text_color(muted).child(format!(" // {plain}")).into_any_element()
                } else {
                    let cst = algorithm::Style { italic: true, comment: true, ..st.clone() };
                    let inner = algorithm_segments(children, &cst, em, md, window, cx);
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_baseline()
                        .child(div().flex_none().italic().text_color(muted).child(" // "))
                        .children(inner)
                        .into_any_element()
                };
                segs.push(Seg::El(el));
            }
            algorithm::Part::Break => buf.push_str("  \n"), // a hard break inside the line
            algorithm::Part::Span { style, children, .. } => {
                let m = merge_style(st, style);
                if m.size.is_some() || m.smallcaps {
                    flush(segs, buf);
                    let sz = em * m.size.unwrap_or(1.0);
                    let inner = algorithm_segments(children, &m, sz, md, window, cx);
                    segs.push(Seg::El(div().flex_none().flex().flex_row().flex_wrap().items_baseline().text_size(px(sz)).children(inner).into_any_element()));
                } else {
                    let (o, c) = if m.bold && m.italic {
                        ("***", "***")
                    } else if m.bold {
                        ("**", "**")
                    } else if m.italic {
                        ("*", "*")
                    } else if m.mono {
                        ("`", "`")
                    } else {
                        ("", "")
                    };
                    buf.push_str(o);
                    push_parts(segs, buf, children, &m, em, md, window, cx);
                    buf.push_str(c);
                }
            }
        }
    }
}

/// The inline content of one pseudocode line, as the plugin's `.an-algorithm-line-content` lays it
/// out: bold keywords, small-caps procedure/call names, muted `// …` comments, inline math.
fn algorithm_segments(parts: &[algorithm::Part], st: &algorithm::Style, em: f32, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
    let mut segs: Vec<Seg> = Vec::new();
    let mut buf = String::new();
    push_parts(&mut segs, &mut buf, parts, st, em, md, window, cx);
    if !buf.is_empty() {
        segs.push(Seg::Md(std::mem::take(&mut buf)));
    }
    segs.into_iter()
        .map(|s| match s {
            // text may shrink below its one-line width, so a long statement wraps inside the
            // row instead of running past the column
            Seg::Md(m) => div().min_w_0().child(md.render(&m, window, cx)).into_any_element(),
            Seg::El(e) => e,
        })
        .collect()
}

/// The source of an algorithm callout: its body lines without the trailing `^block-id` lines.
fn algorithm_source(body: &[String]) -> String {
    body.iter()
        .map(String::as_str)
        .filter(|l| !(l.trim().starts_with('^') && !l.trim().contains(' ')))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One pseudocode line as Typst, matching what `render_algorithm` draws (strong keywords,
/// small-caps names, muted italic comments, math through the note's Markdown).
fn typst_parts(parts: &[algorithm::Part], md: &dyn Fn(&str) -> String, st: &algorithm::Style) -> String {
    let lit = crate::export::typst::lit;
    let mut o = String::new();
    for p in parts {
        match p {
            algorithm::Part::Space => o.push(' '),
            algorithm::Part::Text { s, .. } => {
                let s = transform_text(s, st);
                if st.smallcaps {
                    o.push_str(&format!("#smallcaps[{}]", lit(&s)));
                } else {
                    o.push_str(&lit(&s));
                }
            }
            algorithm::Part::Math { tex, .. } => o.push_str(&md(&format!("${tex}$"))),
            algorithm::Part::Keyword { s, .. } => o.push_str(&format!("#strong[{}]", lit(s))),
            algorithm::Part::Function { name, .. } => o.push_str(&format!("#smallcaps[{}]", lit(name))),
            algorithm::Part::Comment { children } => {
                let cst = algorithm::Style { italic: true, comment: true, ..st.clone() };
                o.push_str(&format!("#text(fill: c_.muted, style: \"italic\")[ // {}]", typst_parts(children, md, &cst)));
            }
            algorithm::Part::Break => o.push_str("#linebreak()"),
            algorithm::Part::Span { style, children, .. } => {
                let m = merge_style(st, style);
                let inner = typst_parts(children, md, &m);
                if m.smallcaps {
                    o.push_str(&format!("#smallcaps[{inner}]"));
                    continue;
                }
                let mut props = Vec::new();
                if let Some(f) = m.size {
                    props.push(format!("size: {f}em"));
                }
                if m.bold {
                    props.push("weight: \"bold\"".to_string());
                } else if m.light {
                    props.push("weight: 300".to_string());
                }
                if m.italic {
                    props.push("style: \"italic\"".to_string());
                }
                if m.comment {
                    props.push("fill: c_.muted".to_string());
                }
                if m.mono {
                    props.push("font: \"DejaVu Sans Mono\"".to_string());
                }
                o.push_str(&if props.is_empty() { inner } else { format!("#text({})[{inner}]", props.join(", ")) });
            }
        }
    }
    o
}

// ---- typing assistance: closing statements ------------------------------------------------

/// The quote prefix of a line (`> `, `> > `, with its indent) and the rest of the line.
fn quote_prefix(line: &str) -> (&str, &str) {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let mut q = indent;
    while line[q..].starts_with('>') {
        q += 1;
        if line[q..].starts_with([' ', '\t']) {
            q += 1;
        }
    }
    (&line[..q], &line[q..])
}

/// The closing statement of an opening pseudocode command (`\IF{…}` → `\ENDIF`…), when the line
/// starts with it.
fn opener_closer(body: &str) -> Option<&'static str> {
    let rest = body.strip_prefix('\\')?;
    let cmd: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if cmd.is_empty() {
        return None;
    }
    Some(match cmd.to_ascii_uppercase().as_str() {
        "IF" => "\\ENDIF",
        "FOR" | "FORALL" => "\\ENDFOR",
        "WHILE" => "\\ENDWHILE",
        "REPEAT" => "\\UNTIL{}",
        "UPON" => "\\ENDUPON",
        "PROCEDURE" => "\\ENDPROCEDURE",
        "FUNCTION" => "\\ENDFUNCTION",
        _ => return None,
    })
}

/// Braces balance on the line (`\{`/`\}` escaped), as far as the opener is complete.
fn balanced_braces(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate() {
        if (c == b'{' || c == b'}') && (i == 0 || b[i - 1] != b'\\') {
            depth += if c == b'{' { 1 } else { -1 };
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

/// Whether `line` is the body of an `[!algorithm]` callout: scanning up through the quote, the
/// enclosing callout header at the same depth decides.
fn in_algorithm_callout(text: &str, line: usize) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(cur) = lines.get(line) else { return false };
    let (cur_prefix, _) = quote_prefix(cur.trim_end_matches('\r'));
    let cur_depth = cur_prefix.matches('>').count();
    if cur_depth == 0 {
        return false;
    }
    let mut j = line;
    while j > 0 {
        j -= 1;
        let (p, body) = quote_prefix(lines[j].trim_end_matches('\r'));
        let d = p.matches('>').count();
        if d < cur_depth {
            return false; // the quote block ended
        }
        if d == cur_depth {
            let b = body.trim_start();
            if b.starts_with("[!") {
                let kind = b[2..].split([']', '|']).next().unwrap_or("");
                return kind.eq_ignore_ascii_case("algorithm") || kind.eq_ignore_ascii_case("alg");
            }
        }
    }
    false
}

/// Whether the opener on `line` already has its closing statement: across its callout (the
/// quoted lines around it at the same depth), openers and closers of its kind balance. Going
/// back to an existing `\IF{…}` to add a statement then inserts no second `\ENDIF`, while a new
/// loop nested in another of the same kind still gets its own closer.
fn already_closed(text: &str, line: usize, closer: &str) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(cur) = lines.get(line) else { return false };
    let depth_of = |l: &str| quote_prefix(l.trim_end_matches('\r')).0.matches('>').count();
    let depth = depth_of(cur);
    let mut first = line;
    while first > 0 && depth_of(lines[first - 1]) >= depth {
        first -= 1;
    }
    let mut last = line;
    while last + 1 < lines.len() && depth_of(lines[last + 1]) >= depth {
        last += 1;
    }
    let name = |s: &str| s.strip_prefix('\\').map(|r| r.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase());
    let closer_name = name(closer);
    let mut balance = 0isize;
    for l in &lines[first..=last] {
        let (p, body) = quote_prefix(l.trim_end_matches('\r'));
        if p.matches('>').count() != depth {
            continue; // a nested quote has its own statements
        }
        let body = body.trim_start();
        if opener_closer(body) == Some(closer) {
            balance += 1;
        } else if name(body).is_some() && name(body) == closer_name {
            balance -= 1;
        }
    }
    balance <= 0
}

/// Enter at the end of an opening `\IF`/`\FOR`/`\WHILE`/`\REPEAT`/`\UPON`/`\PROCEDURE`/`\FUNCTION`
/// line inside an `[!algorithm]` callout: the closing statement is put on its own quoted line
/// below, and the caret moves to the blank quoted line between them, so other statements can be
/// typed there. The `>` prefix continues on every new line, as the core's Enter does.
struct AlgorithmEnter;

impl EditorHook for AlgorithmEnter {
    fn on_key(&self, e: &mut crate::editor::EditorApi, key: EditorKey) -> bool {
        if key != EditorKey::Enter {
            return false;
        }
        let sel = e.selection();
        if !sel.is_empty() {
            return false;
        }
        let caret = sel.head;
        let doc = e.doc();
        let line = doc.line_of(caret);
        let ls = doc.line_start(line);
        let lt = doc.line_text(line);
        if !lt[caret - ls..].trim().is_empty() {
            return false; // caret not at the end of the line
        }
        let (prefix, rest) = quote_prefix(&lt);
        if prefix.is_empty() {
            return false; // not in a quote
        }
        let Some(closer) = opener_closer(rest.trim_start()) else { return false };
        if !balanced_braces(rest) {
            return false; // the opener's arguments are not complete yet
        }
        let text = e.text();
        if !in_algorithm_callout(&text, line) || already_closed(&text, line, closer) {
            return false; // an opener that has its closer below just gets a new line, like any other
        }
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut p = prefix.to_string();
        if !p.ends_with([' ', '\t']) {
            p.push(' ');
        }
        let insert = format!("{nl}{p}{nl}{p}{closer}");
        e.replace(caret..caret, &insert, tephra_core::EditKind::Other);
        e.set_caret(caret + nl.len() + p.len());
        true
    }
}

fn render_algorithm(meta: &str, body: &[String], line_numbers: bool, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
    let source = algorithm_source(body);
    let muted = cx.theme().muted_foreground;
    let em = match window.text_style().font_size {
        AbsoluteLength::Pixels(p) => f32::from(p),
        AbsoluteLength::Rems(r) => r.0 * 16.0,
    };
    let alg = match algorithm::parse(&source) {
        Ok(alg) => alg,
        Err(err) => {
            return div()
                .flex()
                .flex_col()
                .px(px(em * 0.5))
                .py(px(em * 0.4))
                .child(div().text_color(cx.theme().danger).child(format!("Algorithm syntax error: {err}")))
                .into_any_element();
        }
    };
    let numbered = algorithm_numbered(meta, line_numbers, alg.line_numbers);
    // The plugin's CSS gives the number cell `flex: 0 0 2ch` at .85em; measure ch in the note's
    // font and widen the cell to fit the largest number, so "10"+ never wraps to a second line.
    let num_size = em * 0.85;
    let ch = {
        let ts = window.text_style();
        let font = ts.font().clone();
        let text_system = window.text_system();
        text_system.ch_width(text_system.resolve_font(&font), px(num_size)).map(f32::from).unwrap_or(num_size * 0.6)
    };
    let max_serial = alg.lines.iter().filter(|l| l.numbered).count().max(1);
    let num_w = ch * (max_serial.to_string().len().max(2)) as f32 + em * 0.05;
    let mut serial = 0usize;
    let rows: Vec<AnyElement> = alg
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let num = if l.numbered {
                serial += 1;
                Some(serial)
            } else {
                None
            };
            let content = algorithm_segments(&l.parts, &algorithm::Style::default(), em, md, window, cx);
            // .an-algorithm-line: number cell (2ch, .85em, muted, right) + content indented 1.2em/level
            // aligned to the first line: a long statement wraps below it
            let line_h = window.line_height();
            div()
                .flex()
                .items_start()
                .my(px(em * 0.12))
                .when(numbered, |d| {
                    d.gap(px(em * 0.65)).child(
                        div()
                            .relative()
                            .flex_none()
                            .w(px(num_w))
                            .whitespace_nowrap()
                            .text_right()
                            .text_size(px(num_size))
                            .line_height(line_h)
                            .text_color(muted)
                            .child(num.map(|n| n.to_string()).unwrap_or_default())
                            .children(crate::script::probe(|| format!("alg-num-{i}"), cx)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pl(px(em * 1.2 * l.depth as f32))
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_row()
                                .items_start()
                                .children(crate::script::probe(|| format!("alg-content-{i}"), cx))
                                .children(content),
                        ),
                )
                .into_any_element()
        })
        .collect();
    // .an-algorithm-body padding
    div().flex().flex_col().px(px(em * 0.5)).py(px(em * 0.4)).children(rows).into_any_element()
}

impl CalloutRenderer for Styles {
    fn numbers(&self, note: &NoteCtx) -> HashMap<usize, String> {
        self.numbers.of_note(note).iter().filter(|n| !n.label.is_empty()).map(|n| (n.line, n.label.clone())).collect()
    }

    fn render_body(&self, kind: &str, meta: &str, body: &[String], md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        matches!(kind, "algorithm" | "alg").then(|| render_algorithm(meta, body, self.line_numbers, md, window, cx))
    }

    fn export_body(&self, kind: &str, meta: &str, body: &[String], md: &dyn Fn(&str) -> String) -> Option<String> {
        if !matches!(kind, "algorithm" | "alg") {
            return None;
        }
        let source = algorithm_source(body);
        let alg = match algorithm::parse(&source) {
            Ok(alg) => alg,
            Err(err) => {
                return Some(format!("#text(fill: c_.danger)[{}]", crate::export::typst::lit(&format!("Algorithm syntax error: {err}"))));
            }
        };
        let numbered = algorithm_numbered(meta, self.line_numbers, alg.line_numbers);
        // as `render_algorithm` draws it: a number column as wide as its widest number (Typst
        // has no `ch` unit; the minimum is two digits' worth at .85em), .85em muted numbers,
        // .65em from the line, which is indented 1.2em per level
        let mut serial = 0usize;
        let mut cells = Vec::new();
        for l in &alg.lines {
            let num = if l.numbered {
                serial += 1;
                Some(serial)
            } else {
                None
            };
            if numbered {
                cells.push(match num {
                    Some(n) => format!("box(width: 1.1em, align(right, text(size: 0.85em, fill: c_.muted)[{n}]))"),
                    None => String::new(),
                });
            }
            cells.push(format!("pad(left: {:.2}em)[{}]", 1.2 * l.depth as f32, typst_parts(&l.parts, md, &algorithm::Style::default())));
        }
        let cols = if numbered { "(auto, 1fr)" } else { "(1fr,)" };
        Some(format!("#grid(columns: {cols}, column-gutter: 0.65em, row-gutter: 0.24em, {})", cells.join(", ")))
    }

    fn body_end(&self, kind: &str) -> Option<String> {
        matches!(kind, "proof" | "pf").then(|| "\u{25A1}".to_string())
    }

    fn style(&self, kind: &str, _meta: &str, dark: bool) -> Option<CalloutStyle> {
        let (group, label, _) = ENVS.iter().find(|(_, _, aliases)| aliases.contains(&kind))?;
        let p = if dark { &self.dark } else { &self.light };
        let ix = match *group {
            "def" | "algorithm" => 0,
            "thm" => 1,
            "lem" => 2,
            "prop" => 3,
            "cor" => 4,
            "claim" => 5,
            "example" => 6,
            "figure" | "table" => 7,
            _ => 7, // solution, proof, remark
        };
        let look = match *group {
            "proof" | "remark" => CalloutLook::Soft,
            "algorithm" => CalloutLook::Rules,
            "figure" => CalloutLook::Caption { below: true },
            "table" => CalloutLook::Caption { below: false },
            _ => CalloutLook::Badge,
        };
        if kind == "subfigure" {
            return Some(CalloutStyle { color: rgb(p[ix]).into(), look, icon: None, label: Some(String::new()) });
        }
        let label = alias_label(kind).unwrap_or(label);
        Some(CalloutStyle { color: rgb(p[ix]).into(), look, icon: None, label: Some(label.to_string()) })
    }
}

/// Entries of the Contents panel: (depth, text, offset, is a numbered environment).
pub fn contents(text: &str, depth: u8) -> Vec<(u8, String, usize, bool)> {
    use tephra_core::markdown::{parse_blocks, BlockKind};
    let numbers = numbering::number(&numbering::items_of_text(text));
    let mut out = Vec::new();
    let mut level = 0u8;
    let mut line = 0usize;
    let mut last = 0usize;
    for b in parse_blocks(text) {
        line += text[last..b.range.start].matches('\n').count();
        last = b.range.start;
        match b.kind {
            BlockKind::Heading { level: l } if l <= depth => {
                level = l;
                out.push((l, text[b.content.clone()].trim().to_string(), b.range.start, false));
            }
            BlockKind::Heading { level: l } => level = l,
            BlockKind::Quote => {
                let end_line = line + text[b.range.clone()].matches('\n').count();
                for n in numbers.iter().filter(|n| n.line >= line && n.line <= end_line) {
                    let off = text.split_inclusive('\n').take(n.line).map(str::len).sum();
                    let title = text.lines().nth(n.line).and_then(|h| h.split_once(']')).map(|(_, t)| t.trim_start_matches(['-', '+']).trim().to_string()).unwrap_or_default();
                    let shown = if title.is_empty() { n.label.clone() } else { format!("{} · {title}", n.label) };
                    out.push((level.saturating_add(1).min(7), shown, off, true));
                }
            }
            _ => {}
        }
    }
    out
}

/// `[[#^id]]` / `[[Note#^id]]` pointing at a numbered callout or equation shows its short
/// label ("lem 1.1", "fig 1.2", "eq:1.3"); `id` may also be an equation's `\label`.
struct References {
    numbers: Rc<NumberCache>,
}

impl LinkLabeler for References {
    fn label(&self, target: &NoteCtx, sub: &str) -> Option<String> {
        let id = sub.strip_prefix('^')?;
        let numbers = self.numbers.of_note(target);
        if let Some(n) = numbers.iter().find(|n| n.ids.iter().any(|i| i == id)) {
            return Some(n.short.clone());
        }
        let (line, text) = target.text.lines().enumerate().find(|(_, l)| {
            let l = l.trim_end();
            l.ends_with(&format!("^{id}")) && l[..l.len() - id.len() - 1].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '>')
        })?;
        // an id on its own line after a quote (no `>`) names the whole outer callout (a figure,
        // not its last subfigure); inside a quote, the innermost one
        if text.trim_start().starts_with('>') {
            numbering::at_line(&numbers, line).map(|n| n.short.clone())
        } else {
            numbers.iter().filter(|n| n.line <= line && line <= n.end_line).min_by_key(|n| n.line).map(|n| n.short.clone())
        }
    }
}

/// ```` ```academic-toc ```` : the note's headings (H2 down to the contents depth; the H1 is
/// the title), as links. `depth: N` inside the block overrides the depth. In exported PDFs it
/// becomes the document's outline, so a note without the block exports without contents.
struct Toc {
    depth: u8,
}

impl Toc {
    fn depth(&self, code: &str) -> u8 {
        code.lines().find_map(|l| l.trim().strip_prefix("depth:").and_then(|d| d.trim().parse::<u8>().ok())).unwrap_or(self.depth).clamp(2, 6)
    }
}

/// (level, text, offset) of the headings a contents block lists.
pub fn toc_entries(text: &str, depth: u8) -> Vec<(u8, String, usize)> {
    use tephra_core::markdown::{parse_blocks, BlockKind};
    parse_blocks(text)
        .into_iter()
        .filter_map(|b| match b.kind {
            BlockKind::Heading { level } if (2..=depth).contains(&level) => Some((level, text[b.content.clone()].trim().to_string(), b.range.start)),
            _ => None,
        })
        .collect()
}

impl CodeBlockRenderer for Toc {
    fn render(&self, code: &str, md: &MarkdownRenderer, _window: &mut Window, cx: &mut App) -> AnyElement {
        let depth = self.depth(code);
        let theme = cx.theme().clone();
        let title = div().text_sm().font_weight(FontWeight::BOLD).pb_1().child("Contents");
        let Some((path, text)) = md.note() else { return div().child(title).into_any_element() };
        let path = path.to_string();
        let rows = toc_entries(text, depth).into_iter().enumerate().map(|(i, (level, label, off))| {
            let path = path.clone();
            div()
                .id(("toc-row", i))
                .pl(crate::ui::r(16. * (level - 2) as f32))
                .py_0p5()
                .text_sm()
                .text_color(theme.link)
                .cursor_pointer()
                .child(label)
                // mouse down, not click: a click on the block would first reveal its source
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some(ws) = WorkspaceHandle::current(cx) {
                        ws.open(&path, OpenAt::Offset(off), false, window, cx);
                    }
                })
        });
        div().flex().flex_col().px_3().py_2().border_l_2().border_color(theme.border).child(title).children(rows).into_any_element()
    }

    /// The block as the editor draws it (a bar at the left, "Contents", the H2…H`depth` headings
    /// in the link colour, indented per level), plus page numbers and links, as befits a PDF.
    fn export_typst(&self, code: &str, _md: &dyn Fn(&str) -> String) -> Option<String> {
        Some(format!(
            "#block(width: 100%, stroke: (left: 2 * u_ + c_.hr), inset: (x: 12 * u_, y: 8 * u_), {{\n\
             set text(size: 14 * u_)\n\
             show outline.entry: it => if it.level < 2 {{ }} else {{ pad(left: 16 * u_ * (it.level - 2), y: 2 * u_, link(it.element.location(), text(fill: c_.link, it.body()) + h(1fr) + text(fill: c_.muted, it.page()))) }}\n\
             pad(bottom: 4 * u_, text(weight: 700)[Contents])\n\
             outline(title: none, depth: {})\n}})",
            self.depth(code)
        ))
    }
}

pub struct AcademicNotes {
    manifest: PluginManifest,
}

impl AcademicNotes {
    /// Defaults come from the vault's Academic Notes settings (`data.json`, read only).
    pub fn new(vault: &std::path::Path) -> Self {
        let an: Map<String, Value> = std::fs::read_to_string(vault.join(".obsidian/plugins/academic-notes/data.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let s = |k: &str, d: &str| Value::from(an.get(k).and_then(Value::as_str).unwrap_or(d));
        let b = |k: &str, d: bool| Value::Bool(an.get(k).and_then(Value::as_bool).unwrap_or(d));
        let palettes = vec![("forest", "Forest"), ("colorful", "Colorful"), ("colorful-dark", "Colorful (dark)")];
        Self {
            manifest: PluginManifest {
                id: "academic-notes",
                name: "Academic Notes",
                version: "0.1.0",
                description: "Theorem-like environments, figures and tables as numbered callouts, numbered referenced equations, references that show numbers (lem 1.1, eq:1.2), pseudocode, and the academic-toc contents block.",
                enabled_by_default: true,
                settings: vec![
                    SettingSpec { key: "lightPalette", label: "Light palette", description: "Accent colours in the light theme.", kind: SettingKind::Choice(palettes.clone()), default: s("lightPalette", "forest") },
                    SettingSpec { key: "darkPalette", label: "Dark palette", description: "Accent colours in the dark theme.", kind: SettingKind::Choice(palettes), default: s("darkPalette", "colorful-dark") },
                    SettingSpec { key: "tocDepth", label: "Contents depth", description: "Deepest heading level shown in the Contents panel.", kind: SettingKind::Number, default: Value::from(an.get("tocDepth").and_then(Value::as_u64).unwrap_or(3)) },
                    SettingSpec { key: "algorithmLineNumbers", label: "Number algorithm lines", description: "Line numbers in pseudocode (a block can say lines=false).", kind: SettingKind::Toggle, default: b("algorithmLineNumbers", true) },
                    SettingSpec { key: "theoremFormat", label: "Theorem reference format", description: "How references to theorem-like environments show: {type} and {number}.", kind: SettingKind::Text, default: s("theoremFormat", "{type} {number}") },
                    SettingSpec { key: "figureFormat", label: "Figure reference format", description: "{number} is the figure's number.", kind: SettingKind::Text, default: s("figureFormat", "fig {number}") },
                    SettingSpec { key: "tableFormat", label: "Table reference format", description: "{number} is the table's number.", kind: SettingKind::Text, default: s("tableFormat", "tab {number}") },
                    SettingSpec { key: "algorithmFormat", label: "Algorithm reference format", description: "{number} is the algorithm's number.", kind: SettingKind::Text, default: s("algorithmFormat", "alg {number}") },
                    SettingSpec { key: "eqFormat", label: "Equation reference format", description: "{number} is the equation's number. Only equations something links to are numbered.", kind: SettingKind::Text, default: s("eqFormat", "eq:{number}") },
                ],
                code_languages: &[],
            },
        }
    }
}

struct ReferencePreview;

impl HoverPolicy for ReferencePreview {
    fn wants(&self, target: &str, source: HoverSource, _ctrl: bool) -> bool {
        target.contains("#^") && source != HoverSource::Sidebar
    }
}

impl Plugin for AcademicNotes {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, settings: &Map<String, Value>, reg: &mut Registrar) {
        let get = |k: &str, d: &str| settings.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        let fmt = |k: &str, d: &str| settings.get(k).and_then(Value::as_str).filter(|v| v.contains("{number}")).unwrap_or(d).to_string();
        let formats = numbering::Formats {
            theorem: fmt("theoremFormat", "{type} {number}"),
            figure: fmt("figureFormat", "fig {number}"),
            table: fmt("tableFormat", "tab {number}"),
            algorithm: fmt("algorithmFormat", "alg {number}"),
            equation: fmt("eqFormat", "eq:{number}"),
        };
        let numbers = Rc::new(NumberCache { formats, ..Default::default() });
        reg.callout_renderer(Styles { light: palette(&get("lightPalette", "forest")), dark: palette(&get("darkPalette", "colorful-dark")), numbers: numbers.clone(), line_numbers: settings.get("algorithmLineNumbers").and_then(Value::as_bool).unwrap_or(true) });
        reg.editor_hook(Rc::new(AlgorithmEnter));
        reg.link_labeler(Rc::new(References { numbers }));
        // references (`[[#^lemma1]]`) preview their statement on plain hover in the note
        reg.hover_policy(Rc::new(ReferencePreview));
        let depth = settings.get("tocDepth").and_then(Value::as_f64).unwrap_or(3.0).clamp(1.0, 6.0) as u8;
        reg.code_block_renderer("academic-toc", Toc { depth });
        reg.sidebar_view(SidebarView {
            id: "contents".into(),
            title: "Contents".into(),
            icon: gpui_kit::assets::IconName::ListOrdered,
            side: Side::Right,
            tab: Some("Contents"),
            render: Rc::new(move |v, _window, cx| {
                let Some(editor) = v.editor.clone() else { return div().text_sm().child("No note open").into_any_element() };
                let text = editor.read(cx).doc.text();
                let muted = cx.theme().muted_foreground;
                let rows: Vec<AnyElement> = contents(&text, depth)
                    .into_iter()
                    .enumerate()
                    .map(|(i, (d, label, off, env))| {
                        let editor = editor.clone();
                        div()
                            .id(("toc", i))
                            .pl(crate::ui::r(12. * d.saturating_sub(1) as f32))
                            .py_0p5()
                            .text_sm()
                            .cursor_pointer()
                            .when(env, |e| e.text_color(muted).text_xs())
                            .when(!env && d <= 2, |e| e.font_weight(FontWeight::SEMIBOLD))
                            .child(label)
                            .on_click(move |_, window, cx| {
                                editor.update(cx, |e, cx| {
                                    window.focus(&e.focus, cx);
                                    e.set_selection(tephra_core::Selection::caret(off), false, cx);
                                });
                            })
                            .into_any_element()
                    })
                    .collect();
                div().id("contents").flex().flex_col().size_full().overflow_y_scroll().restrict_scroll_to_axis().children(rows).into_any_element()
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{palette, toc_entries, CalloutLook, CalloutRenderer, LinkLabeler, NoteCtx, References, Styles};
    use gpui_kit::rgb;
    use tephra_core::index::VaultIndex;

    #[test]
    fn algorithm_enter_helpers() {
        use super::{already_closed, balanced_braces, in_algorithm_callout, opener_closer, quote_prefix};
        assert_eq!(quote_prefix("> \\IF{x}"), ("> ", "\\IF{x}"));
        assert_eq!(quote_prefix("  > > \\STATE y"), ("  > > ", "\\STATE y"));
        assert_eq!(quote_prefix("plain"), ("", "plain"));
        assert_eq!(opener_closer("\\IF{$x$}"), Some("\\ENDIF"));
        assert_eq!(opener_closer("\\forall{$i$}"), Some("\\ENDFOR"));
        assert_eq!(opener_closer("\\repeat"), Some("\\UNTIL{}"));
        assert_eq!(opener_closer("\\procedure{A}{b}"), Some("\\ENDPROCEDURE"));
        assert_eq!(opener_closer("\\IFX"), None);
        assert_eq!(opener_closer("\\STATE x"), None);
        assert!(balanced_braces("\\IF{$x \\{ y$}"));
        assert!(!balanced_braces("\\IF{$x$"));
        let note = "> [!algorithm] Euclid\n> \\WHILE{$b \\ne 0$}\n> \\STATE x\n\n> [!note]\n> text\n";
        assert!(in_algorithm_callout(note, 1));
        assert!(in_algorithm_callout(note, 2));
        assert!(!in_algorithm_callout(note, 4), "a different callout");
        assert!(!in_algorithm_callout("no quotes\n\\IF{x}", 1));
        let alg = "> [!algorithm] A\n> \\IF{a}\n> \\STATE x\n> \\ENDIF\n";
        assert!(already_closed(alg, 1, "\\ENDIF"), "an existing if keeps its single end if");
        assert!(!already_closed("> [!algorithm] A\n> \\IF{a}\n> \\STATE x\n", 1, "\\ENDIF"));
        // one end if for two ifs: one of them is still open
        assert!(!already_closed("> [!algorithm] A\n> \\IF{a}\n> \\IF{b}\n> \\ENDIF\n", 1, "\\ENDIF"));
        // a new loop typed inside a closed loop of the same kind needs its own closer
        assert!(!already_closed("> [!algorithm] A\n> \\FOR{i}\n> \\FOR{j}\n> \\ENDFOR\n", 2, "\\ENDFOR"));
        assert!(!already_closed("> [!algorithm] A\n> \\WHILE{a}\n> \\WHILE{b}\n> \\ENDWHILE", 2, "\\ENDWHILE"));
        assert!(already_closed("> [!algorithm] A\n> \\WHILE{a}\n> \\WHILE{b}\n> \\ENDWHILE\n> \\ENDWHILE", 2, "\\ENDWHILE"));
        assert!(already_closed("> [!algorithm] A\n> \\FOR{i}\n> \\FORALL{j}\n> \\ENDFOR\n> \\ENDFOR", 1, "\\ENDFOR"));
        assert!(already_closed("> [!algorithm] A\n> \\REPEAT\n> \\STATE x\n> \\UNTIL{done}", 1, "\\UNTIL{}"));
        // a closer after the callout ends belongs to something else
        assert!(!already_closed("> [!algorithm] A\n> \\IF{a}\n\n> \\ENDIF", 1, "\\ENDIF"));
        let alg_meta = super::algorithm_numbered("lines=false", true, None);
        assert!(!alg_meta);
        assert!(super::algorithm_numbered("", true, Some(true)));
        assert!(!super::algorithm_numbered("", true, Some(false)), "begin-algorithmic-zero");
        assert!(!super::algorithm_numbered("lines=true", false, None), "the setting wins over the meta");
    }

    #[test]
    fn algorithm_export_compiles() {
        let s = Styles { light: palette("forest"), dark: palette("forest"), numbers: Default::default(), line_numbers: true };
        let body: Vec<String> = ["\\STATE first $x$", "\\FOR{$i \\gets 1$ to $n$}", "\\STATE inner", "\\ENDFOR"].iter().map(|l| l.to_string()).chain((0..10).map(|i| format!("\\STATE line {i}"))).collect();
        let typ = s.export_body("algorithm", "", &body, &|m: &str| crate::export::typst::lit(m)).unwrap();
        let source = format!("{}\n{typ}\n", crate::plugins::pdf_export::prelude("n.md", &crate::plugins::pdf_export::Page::simple(10.0), &Default::default()));
        let out = crate::export::compile::run(crate::export::compile::Job { source, math: Vec::new(), files: Vec::new(), sans: vec!["DejaVu Sans".into()], mono: vec!["DejaVu Sans Mono".into()] });
        let out = out.unwrap_or_else(|e| panic!("{e}\n{typ}"));
        assert!(!out.pages.is_empty());
    }

    #[test]
    fn claims_its_environments_only() {
        let s = Styles { light: palette("forest"), dark: palette("colorful-dark"), numbers: Default::default(), line_numbers: true };
        let thm = s.style("thm", "", false).unwrap();
        assert_eq!((thm.look, thm.label.as_deref()), (CalloutLook::Badge, Some("Theorem")));
        assert_eq!(thm.color, rgb(0x296a70).into());
        assert_eq!(s.style("thm", "", true).unwrap().color, rgb(0x83bbce).into());
        assert_eq!(s.style("pf", "", false).unwrap().look, CalloutLook::Soft);
        assert_eq!(s.style("axiom", "", false).unwrap().label.as_deref(), Some("Axiom"));
        assert_eq!(s.style("algorithm", "lines=true", false).unwrap().look, CalloutLook::Rules);
        assert!(s.style("note", "", false).is_none(), "Obsidian's own types stay with the core");
        assert!(s.style("warning", "", false).is_none());
        let t = "## A\n> [!thm] x\n\n> [!lemma]\n> y\n> ^lemma1\n\nsee [[#^lemma1]]\n";
        let idx = VaultIndex::default();
        let note = NoteCtx { path: "n.md", text: t, index: &idx };
        let n = s.numbers(&note);
        assert_eq!((n.get(&1).map(String::as_str), n.get(&3).map(String::as_str)), (Some("Theorem 1.1"), Some("Lemma 1.1")));
        let r = References { numbers: Default::default() };
        assert_eq!(r.label(&note, "^lemma1").as_deref(), Some("lem 1.1"));
        assert_eq!(r.label(&note, "^nope"), None);
        assert_eq!(r.label(&note, "A"), None, "heading links keep their text");
        assert_eq!(s.style("figure", "", false).unwrap().look, CalloutLook::Caption { below: true });
        assert_eq!(s.style("table", "", false).unwrap().look, CalloutLook::Caption { below: false });
        let c: Vec<(u8, String)> = super::contents("# T\n## A\n> [!thm] Big\n> x\n#### deep\n> [!lem]\n> y\n", 3).into_iter().map(|(d, s, _, _)| (d, s)).collect();
        assert_eq!(c, vec![(1, "T".into()), (2, "A".into()), (3, "Theorem 1.1 · Big".into()), (5, "Lemma 1.1".into())]);
    }

    #[test]
    fn equations_numbered_when_referenced_in_the_note_or_elsewhere() {
        let root = std::env::temp_dir().join(format!("ol-an-eq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let n1 = "# N1\n## A\n$$ a $$\n^e1\n\n$$ b $$\n^e2\n\n$$\nc \\label{eq:c}\n$$\n\n> [!figure] F\n> x\n^f1\n\nsee [[#^e1]] and [[#^eq:c]] and [[#^f1]]\n";
        std::fs::write(root.join("N1.md"), n1).unwrap();
        std::fs::write(root.join("N2.md"), "[[N1#^e2]]").unwrap();
        let idx = VaultIndex::build(&root);
        let s = Styles { light: palette("forest"), dark: palette("forest"), numbers: Default::default(), line_numbers: true };
        let note = NoteCtx { path: "N1.md", text: n1, index: &idx };
        let mut n: Vec<(usize, String)> = s.numbers(&note).into_iter().collect();
        n.sort();
        assert_eq!(n, vec![(2, "(1.1)".into()), (5, "(1.2)".into()), (8, "(1.3)".into()), (12, "Figure 1.1".into())]);
        let r = References { numbers: Default::default() };
        let figs = "## S\n> [!figure] Pair\n> > [!subfigure] L\n> > x\n> > ^left\n>\n> > [!subfigure] R\n> > y\n^pair\n";
        let fnote = NoteCtx { path: "F.md", text: figs, index: &idx };
        assert_eq!((r.label(&fnote, "^pair").as_deref(), r.label(&fnote, "^left").as_deref()), (Some("fig 1.1"), Some("fig 1.1 (a)")));
        let labels: Vec<Option<String>> = ["^e1", "^e2", "^eq:c", "^f1", "^c"].iter().map(|id| r.label(&note, id)).collect();
        assert_eq!(labels, vec![Some("eq:1.1".into()), Some("eq:1.2".into()), Some("eq:1.3".into()), Some("fig 1.1".into()), None]);
        // unreferenced once N2 stops linking: e2 loses its number and e.g. c moves up
        std::fs::write(root.join("N2.md"), "nothing").unwrap();
        let idx = VaultIndex::build(&root);
        let note = NoteCtx { path: "N1.md", text: n1, index: &idx };
        assert_eq!(r.label(&note, "^eq:c").as_deref(), Some("eq:1.2"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn toc_lists_h2_to_depth() {
        let t = "# Title\n## A\n### A1\n#### A1a\n## B\n";
        let got: Vec<(u8, String)> = toc_entries(t, 3).into_iter().map(|(l, s, _)| (l, s)).collect();
        assert_eq!(got, vec![(2, "A".into()), (3, "A1".into()), (2, "B".into())]);
        assert_eq!(super::Toc { depth: 3 }.depth("depth: 2\n"), 2);
    }
}

