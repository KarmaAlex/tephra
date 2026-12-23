//! Draws the set text of external plugins (pseudocode, for example) on screen and as Typst: lines
//! with an optional number, indented by level, of plain text, maths and a few styles.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tephra_plugin_api::{Line, Part, Style};

use super::api::MarkdownRenderer;

fn transform_text(s: &str, st: &Style) -> String {
    if st.uppercase {
        s.to_uppercase()
    } else if st.lowercase {
        s.to_lowercase()
    } else {
        s.to_string()
    }
}

fn merge_style(base: &Style, over: &Style) -> Style {
    Style {
        size: over.size.or(base.size),
        bold: base.bold || over.bold,
        light: base.light || over.light,
        italic: base.italic || over.italic,
        smallcaps: base.smallcaps || over.smallcaps,
        uppercase: base.uppercase || over.uppercase,
        lowercase: base.lowercase || over.lowercase,
        mono: base.mono || over.mono,
    }
}

/// Escapes the inline tokenizer's trigger characters, so text renders literally.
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

/// One segment of a line: either Markdown (rendered with the note's renderer, so `$…$`
/// math flows inline) or an element (small-caps names, sized spans, spacers).
enum Seg {
    Md(String),
    El(AnyElement),
}

fn push_parts(segs: &mut Vec<Seg>, buf: &mut String, parts: &[Part], st: &Style, em: f32, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) {
    fn flush(segs: &mut Vec<Seg>, buf: &mut String) {
        if !buf.is_empty() {
            segs.push(Seg::Md(std::mem::take(buf)));
        }
    }
    for p in parts {
        match p {
            Part::Space => {
                if buf.is_empty() && !segs.is_empty() {
                    // a space between two element segments would collapse: draw it as a gap
                    flush(segs, buf);
                    segs.push(Seg::El(div().flex_none().w(px(em * 0.28)).into_any_element()));
                } else {
                    buf.push(' ');
                }
            }
            Part::Text(s) => {
                let s = transform_text(s, st);
                if st.smallcaps {
                    flush(segs, buf);
                    segs.push(Seg::El(smallcaps_element(&s, em)));
                } else {
                    buf.push_str(&escape_md(&s));
                }
            }
            Part::Math(tex) => buf.push_str(&format!("${tex}$")),
            Part::Keyword(s) => {
                // keep the keyword's own spaces outside the `**…**` markers
                let lead = s.len() - s.trim_start().len();
                let trail = s.len() - s.trim_end().len();
                buf.push_str(&s[..lead]);
                buf.push_str("**");
                buf.push_str(&escape_md(s.trim()));
                buf.push_str("**");
                buf.push_str(&s[s.len() - trail..]);
            }
            Part::Name(name) => {
                flush(segs, buf);
                segs.push(Seg::El(smallcaps_element(name, em)));
            }
            Part::Comment(children) => {
                flush(segs, buf);
                let muted = cx.theme().muted_foreground;
                let mut plain = String::new();
                let mut simple = true;
                for c in children {
                    match c {
                        Part::Space => plain.push(' '),
                        Part::Text(s) => plain.push_str(&transform_text(s, st)),
                        _ => {
                            simple = false;
                            break;
                        }
                    }
                }
                let el = if simple {
                    div().flex_none().italic().text_color(muted).child(format!(" // {plain}")).into_any_element()
                } else {
                    let cst = Style { italic: true, ..st.clone() };
                    let inner = segments(children, &cst, em, md, window, cx);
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
            Part::Break => buf.push_str("  \n"), // a hard break inside the line
            Part::Span(style, children) => {
                let m = merge_style(st, style);
                if m.size.is_some() || m.smallcaps {
                    flush(segs, buf);
                    let sz = em * m.size.unwrap_or(1.0);
                    let inner = segments(children, &m, sz, md, window, cx);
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

/// The inline content of one line.
fn segments(parts: &[Part], st: &Style, em: f32, md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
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

/// One line as Typst, matching what `render` draws (strong keywords,
/// small-caps names, muted italic comments, math through the note's Markdown).
fn typst_parts(parts: &[Part], md: &dyn Fn(&str) -> String, st: &Style) -> String {
    let lit = crate::export::typst::lit;
    let mut o = String::new();
    for p in parts {
        match p {
            Part::Space => o.push(' '),
            Part::Text(s) => {
                let s = transform_text(s, st);
                if st.smallcaps {
                    o.push_str(&format!("#smallcaps[{}]", lit(&s)));
                } else {
                    o.push_str(&lit(&s));
                }
            }
            Part::Math(tex) => o.push_str(&md(&format!("${tex}$"))),
            Part::Keyword(s) => o.push_str(&format!("#strong[{}]", lit(s))),
            Part::Name(name) => o.push_str(&format!("#smallcaps[{}]", lit(name))),
            Part::Comment(children) => {
                let cst = Style { italic: true, ..st.clone() };
                o.push_str(&format!("#text(fill: c_.muted, style: \"italic\")[ // {}]", typst_parts(children, md, &cst)));
            }
            Part::Break => o.push_str("#linebreak()"),
            Part::Span(style, children) => {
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
                if m.mono {
                    props.push("font: \"DejaVu Sans Mono\"".to_string());
                }
                o.push_str(&if props.is_empty() { inner } else { format!("#text({})[{inner}]", props.join(", ")) });
            }
        }
    }
    o
}

pub fn render(lines: &[Line], md: &MarkdownRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let em = match window.text_style().font_size {
        AbsoluteLength::Pixels(p) => f32::from(p),
        AbsoluteLength::Rems(r) => r.0 * 16.0,
    };
    let numbered = lines.iter().any(|l| l.number.is_some());
    // numbers are .85em, in a cell at least 2ch wide: measure ch in the note's
    // font and widen the cell to fit the largest number, so "10"+ never wraps to a second line.
    let num_size = em * 0.85;
    let ch = {
        let ts = window.text_style();
        let font = ts.font().clone();
        let text_system = window.text_system();
        text_system.ch_width(text_system.resolve_font(&font), px(num_size)).map(f32::from).unwrap_or(num_size * 0.6)
    };
    let max_serial = lines.iter().filter_map(|l| l.number).max().unwrap_or(1);
    let num_w = ch * (max_serial.to_string().len().max(2)) as f32 + em * 0.05;
    let rows: Vec<AnyElement> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let content = segments(&l.parts, &Style::default(), em, md, window, cx);
            // the number, then the content indented 1.2em per level,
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
                            .child(l.number.map(|n| n.to_string()).unwrap_or_default())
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
    div().flex().flex_col().px(px(em * 0.5)).py(px(em * 0.4)).children(rows).into_any_element()
}

/// The lines as [`render`] draws them: a number column as wide as its widest number (Typst has no
/// `ch` unit; the minimum is two digits' worth at .85em), .85em muted numbers, .65em from the
/// line, which is indented 1.2em per level.
pub fn to_typst(lines: &[Line], md: &dyn Fn(&str) -> String) -> String {
    let numbered = lines.iter().any(|l| l.number.is_some());
    let mut cells = Vec::new();
    for l in lines {
        if numbered {
            cells.push(l.number.map(|n| format!("box(width: 1.1em, align(right, text(size: 0.85em, fill: c_.muted)[{n}]))")).unwrap_or_default());
        }
        cells.push(format!("pad(left: {:.2}em)[{}]", 1.2 * l.depth as f32, typst_parts(&l.parts, md, &Style::default())));
    }
    let cols = if numbered { "(auto, 1fr)" } else { "(1fr,)" };
    format!("#grid(columns: {cols}, column-gutter: 0.65em, row-gutter: 0.24em, {})", cells.join(", "))
}
