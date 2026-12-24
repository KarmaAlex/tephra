//! Backlinks and Outgoing links (Obsidian core plugins), right sidebar views for the active note.
//! - Backlinks: *linked mentions* (notes linking here, with the line of each link) and, on
//!   request, *unlinked mentions* (the note's name written without a link).
//! - Outgoing links: what the note links to and embeds (as currently typed); links whose note
//!   doesn't exist yet are dimmed, and clicking one creates it.
//!
//! Results are cached by note, document version and index generation, so the views cost
//! nothing on frames where neither changed.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tephra_core::index::{is_note, parse_note, LinkRef, VaultIndex};
use tephra_core::links::{link_path, spellings};
use tephra_core::search::{fold, Expr, Term};
use serde_json::{Map, Value};

use super::api::*;
use super::page_preview::PreviewOnHover as _;
use super::search::snippet;

/// One line to show under a note: where clicking goes, the text, what to highlight.
#[derive(Clone, Debug)]
pub struct Mention {
    pub offset: usize,
    pub text: String,
    pub hl: Vec<Range<usize>>,
}

/// Mentions grouped by note (vault path), notes sorted by name.
pub type Grouped = Vec<(String, Vec<Mention>)>;

fn line_start(text: &str, off: usize) -> usize {
    text[..off].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn mention(text: &str, range: Range<usize>) -> Mention {
    let (t, hl) = snippet(text, line_start(text, range.start), std::slice::from_ref(&range));
    Mention { offset: range.start, text: t, hl }
}

/// A link as it reads in the note: its alias or the note's name.
fn link_text(source: &str, l: &LinkRef) -> String {
    let alias = if l.markdown { source.split_once("](").map(|(t, _)| t.trim_start_matches(['!', '['])) } else { source.trim_end_matches("]]").split_once('|').map(|(_, t)| t) };
    match alias.map(str::trim) {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => match l.target.split_once('#') {
            Some((note, sub)) if !note.is_empty() && !sub.starts_with('^') => format!("{} > {sub}", display_name(note)),
            Some((note, _)) if !note.is_empty() => display_name(note),
            _ => display_name(&l.target),
        },
    }
}

/// The line of link `at` of a note: its links as they read, without the marks of a list item,
/// task, quote or heading.
fn link_mention(text: &str, links: &[LinkRef], at: usize) -> Mention {
    let l = &links[at];
    let start = line_start(text, l.range.start);
    let end = text[l.range.end..].find('\n').map_or(text.len(), |i| l.range.end + i);
    let mut from = start;
    while let Some(mark) = ["- [ ] ", "- [x] ", "- ", "* ", "+ ", "> ", "#", " ", "\t"].iter().find(|m| text[from..l.range.start].starts_with(**m)) {
        from += mark.len();
    }
    let (mut line, mut hl) = (String::new(), 0..0);
    for (i, k) in links.iter().enumerate() {
        // not on this line, or inside the link before it
        if k.range.start < from || k.range.end > end {
            continue;
        }
        line.push_str(&text[from..k.range.start]);
        let shown = link_text(&text[k.range.clone()], k);
        if i == at {
            hl = line.len()..line.len() + shown.len();
        }
        line.push_str(&shown);
        from = k.range.end;
    }
    line.push_str(&text[from..end]);
    // short lines whole, long ones around the link
    if hl.start > 80 || line.len() > 200 {
        let (t, hl) = snippet(&line, 0, std::slice::from_ref(&hl));
        return Mention { offset: l.range.start, text: t, hl };
    }
    Mention { offset: l.range.start, text: line.trim_end().to_string(), hl: vec![hl] }
}

fn sort_by_name(g: &mut Grouped) {
    let key = |p: &str| fold(p.rsplit('/').next().unwrap_or(p));
    g.sort_by(|a, b| key(&a.0).cmp(&key(&b.0)).then(a.0.cmp(&b.0)));
}

/// Notes linking to `rel` (embeds included), with the line of each link.
pub fn linked(idx: &VaultIndex, rel: &str) -> Grouped {
    let mut out: Grouped = Vec::new();
    for b in idx.backlinks(rel) {
        if b.source == rel {
            continue; // links within the note itself
        }
        let (Some(meta), Some(text)) = (idx.note(&b.source), idx.text(&b.source)) else { continue };
        if b.link >= meta.links.len() {
            continue;
        }
        let m = link_mention(text, &meta.links, b.link);
        match out.iter_mut().find(|(s, _)| *s == b.source) {
            Some((_, v)) => v.push(m),
            None => out.push((b.source.clone(), vec![m])),
        }
    }
    sort_by_name(&mut out);
    out
}

/// Places in other notes where `rel`'s name appears as plain text (not inside a link).
pub fn unlinked(idx: &VaultIndex, rel: &str) -> Grouped {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let name = name.strip_suffix(".md").unwrap_or(name);
    if name.chars().count() < 3 {
        return Vec::new();
    }
    let q = Expr::Or(spellings(name).iter().map(|n| Expr::Term(Term::Content(fold(n)))).collect());
    let mut out: Grouped = Vec::new();
    for hit in idx.search(&q) {
        if hit.path == rel {
            continue;
        }
        let (Some(meta), Some(text)) = (idx.note(&hit.path), idx.text(&hit.path)) else { continue };
        let mut ms = Vec::new();
        for l in &hit.lines {
            for r in &l.ranges {
                // whole words only, and not inside a link
                let before = text[..r.start].chars().next_back();
                let after = text[r.end..].chars().next();
                if before.is_some_and(char::is_alphanumeric) || after.is_some_and(char::is_alphanumeric) {
                    continue;
                }
                if meta.links.iter().any(|k| k.range.start < r.end && r.start < k.range.end) {
                    continue;
                }
                ms.push(mention(text, r.clone()));
            }
        }
        if !ms.is_empty() {
            out.push((hit.path, ms));
        }
    }
    sort_by_name(&mut out);
    out
}

/// What a note links to: (target vault path or unresolved link text, resolved?, embed?, count),
/// resolved notes first, then other files, then unresolved, each A→Z.
pub fn outgoing(idx: &VaultIndex, rel: &str, text: &str) -> Vec<(String, bool, bool, usize)> {
    let meta = parse_note(rel, text);
    let mut out: Vec<(String, bool, bool, usize)> = Vec::new();
    for l in &meta.links {
        let Some(path) = link_path(&l.target) else { continue }; // [[#heading]]: this note
        let (key, ok) = match idx.resolve(&l.target, rel) {
            Some(p) if p == rel => continue,
            Some(p) => (p, true),
            None => (path.to_string(), false),
        };
        match out.iter_mut().find(|o| o.0 == key) {
            Some(o) => {
                o.3 += 1;
                o.2 &= l.embed;
            }
            None => out.push((key, ok, l.embed, 1)),
        }
    }
    let rank = |o: &(String, bool, bool, usize)| (!o.1, !is_note(&o.0) && o.1, fold(o.0.rsplit('/').next().unwrap_or(&o.0)));
    out.sort_by_key(rank);
    out
}

fn display_name(path: &str) -> String {
    let n = path.rsplit('/').next().unwrap_or(path);
    n.strip_suffix(".md").unwrap_or(n).to_string()
}

fn section_header(id: impl Into<ElementId>, title: String, open: bool, cx: &App) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .id(id)
        .flex_none()
        .gap_1()
        .px(crate::ui::r(4.))
        .py_1()
        .text_size(crate::ui::r(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .cursor_pointer()
        .child(gpui_kit::component::Icon::new(if open { gpui_kit::component::IconName::ChevronDown } else { gpui_kit::component::IconName::ChevronRight }).xsmall_icon())
        .child(title)
}

trait XSmall {
    fn xsmall_icon(self) -> Self;
}
impl XSmall for gpui_kit::component::Icon {
    fn xsmall_icon(self) -> Self {
        use gpui_kit::component::Sizable as _;
        self.xsmall()
    }
}

/// Mentions grouped by note, a card each: the note's name (opens it), then each line (opens it
/// there).
fn render_grouped(prefix: &'static str, g: &Grouped, ws: &WorkspaceHandle, cx: &App) -> Vec<AnyElement> {
    use crate::ui::{p, r};
    let theme = cx.theme();
    let (muted, link) = (theme.muted_foreground, theme.link);
    let as_link = HighlightStyle { color: Some(link), underline: Some(UnderlineStyle { thickness: px(1.), color: Some(link.opacity(0.45)), wavy: false }), ..Default::default() };
    let mut cards = Vec::new();
    for (i, (path, ms)) in g.iter().enumerate() {
        let (ws1, p1) = (ws.clone(), path.clone());
        let name = h_flex()
            .id((prefix, i * 1000))
            .gap(r(6.))
            .px(r(12.))
            .pb(r(1.))
            .text_size(r(13.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .child(div().min_w_0().truncate().child(display_name(path)))
            .when(ms.len() > 1, |d| d.child(div().text_size(r(12.)).font_weight(FontWeight::NORMAL).text_color(muted).child(ms.len().to_string())))
            .preview_on_hover(ws, path, "")
            .on_click(move |ev, w, cx| ws1.open(&p1, OpenAt::Keep, ev.modifiers().secondary(cx), w, cx));
        let lines = ms.iter().enumerate().take(50).map(|(j, m)| {
            let (ws2, p2, off) = (ws.clone(), path.clone(), m.offset);
            let text = StyledText::new(m.text.clone()).with_highlights(m.hl.iter().map(|h| (h.clone(), as_link)));
            div()
                .id((prefix, i * 1000 + j + 1))
                .px(r(12.))
                .py(r(1.))
                .text_size(r(13.))
                .text_color(muted)
                .cursor_pointer()
                .hover(|s| s.bg(theme.list_hover))
                .child(text)
                .on_click(move |ev, w, cx| ws2.open(&p2, OpenAt::Offset(off), ev.modifiers().secondary(cx), w, cx))
        });
        cards.push(v_flex().flex_none().w_full().py(r(10.)).border_1().border_color(theme.border).rounded(p(cx, 10.)).overflow_hidden().child(name).children(lines).into_any_element());
    }
    cards
}

fn none(cx: &App) -> Div {
    div().px(crate::ui::r(8.)).text_size(crate::ui::r(13.)).text_color(cx.theme().muted_foreground).child("No other notes link to this one yet.")
}

type CacheKey = (String, u64, u64);

/// The mentions of the note on screen, looked up once per note and index generation.
#[derive(Default)]
struct Mentions(RefCell<Option<Found>>);

struct Found {
    note: String,
    generation: u64,
    linked: Rc<Grouped>,
    /// Looked up only when asked for.
    unlinked: Option<Rc<Grouped>>,
}

impl Mentions {
    fn with<T>(&self, v: &ViewCtx, rel: &str, f: impl FnOnce(&mut Found, &VaultIndex) -> T) -> T {
        let vault = v.vault.borrow();
        let idx = &vault.index;
        let mut found = self.0.borrow_mut();
        if found.as_ref().is_none_or(|f| f.note != rel || f.generation != idx.generation()) {
            let g = linked(idx, rel);
            if std::env::var_os("TEPHRA_SCRIPT").is_some() {
                println!("BACKLINKS {rel} linked={:?}", g.iter().map(|(p, m)| (p.as_str(), m.len())).collect::<Vec<_>>());
            }
            *found = Some(Found { note: rel.to_string(), generation: idx.generation(), linked: Rc::new(g), unlinked: None });
        }
        f(found.as_mut().expect("just filled"), idx)
    }
    fn linked(&self, v: &ViewCtx, rel: &str) -> Rc<Grouped> {
        self.with(v, rel, |f, _| f.linked.clone())
    }
    fn unlinked(&self, v: &ViewCtx, rel: &str) -> Rc<Grouped> {
        self.with(v, rel, |f, idx| f.unlinked.get_or_insert_with(|| Rc::new(unlinked(idx, rel))).clone())
    }
}

pub struct Backlinks {
    manifest: PluginManifest,
}

impl Backlinks {
    pub fn new() -> Self {
        Self {
            manifest: PluginManifest {
                id: "backlinks",
                name: "Backlinks",
                version: "0.1.0",
                description: "Lists notes that link to the open note or mention its name.",
                group: PluginGroup::Finding,
                enabled_by_default: true,
                settings: vec![],
                code_languages: &[],
            },
        }
    }
}

impl Plugin for Backlinks {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, _: &Map<String, Value>, reg: &mut Registrar) {
        let found: Rc<Mentions> = Rc::default();
        let show_unlinked = Rc::new(Cell::new(false));
        let (counted, below) = (found.clone(), found.clone());
        reg.sidebar_view(SidebarView {
            id: "backlinks".into(),
            title: "Backlinks".into(),
            icon: gpui_kit::assets::IconName::ArrowDownLeft,
            side: Side::Right,
            tab: Some("Links"),
            count: Some(Rc::new(move |v, _| v.active_note.as_ref().map_or(0, |rel| counted.linked(v, rel).iter().map(|(_, m)| m.len()).sum()))),
            extra: false,
            render: Rc::new(move |v: &ViewCtx, _, cx| {
                let Some(rel) = v.active_note.clone() else {
                    return div().text_sm().child("No note open").into_any_element();
                };
                let want_unlinked = show_unlinked.get();
                let linked_g = found.linked(v, &rel);
                let unlinked_g = want_unlinked.then(|| found.unlinked(v, &rel));
                let count = |g: &Grouped| g.iter().map(|(_, m)| m.len()).sum::<usize>();
                let toggle = show_unlinked.clone();
                let mut col = v_flex()
                    .id("backlinks")
                    .size_full()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .gap(crate::ui::r(8.))
                    .child(div().flex_none().px(crate::ui::r(8.)).pt(crate::ui::r(4.)).text_size(crate::ui::r(13.)).font_weight(FontWeight::SEMIBOLD).text_color(cx.theme().muted_foreground).child("Linked mentions"))
                    .children(render_grouped("bl-l", &linked_g, &v.workspace, cx))
                    .when(linked_g.is_empty(), |d| d.child(none(cx)));
                col = col.child(
                    section_header("bl-unlinked", match &unlinked_g {
                        Some(g) => format!("Unlinked mentions ({})", count(g)),
                        None => "Unlinked mentions".into(),
                    }, want_unlinked, cx)
                    .on_click(move |_, _, cx| {
                        toggle.set(!toggle.get());
                        cx.refresh_windows();
                    }),
                );
                if let Some(g) = &unlinked_g {
                    col = col.children(render_grouped("bl-u", g, &v.workspace, cx));
                }
                col.into_any_element()
            }),
        });
        reg.sidebar_view(SidebarView {
            id: "mentions".into(),
            title: "Linked mentions".into(),
            icon: gpui_kit::assets::IconName::ArrowDownLeft,
            side: Side::Right,
            tab: Some("Outline"),
            count: None,
            extra: true,
            render: Rc::new(move |v: &ViewCtx, _, cx| {
                let Some(rel) = &v.active_note else { return div().into_any_element() };
                let g = below.linked(v, rel);
                v_flex().gap(crate::ui::r(8.)).children(render_grouped("mentions", &g, &v.workspace, cx)).when(g.is_empty(), |d| d.child(none(cx))).into_any_element()
            }),
        });
    }
}

pub struct OutgoingLinks {
    manifest: PluginManifest,
}

impl OutgoingLinks {
    pub fn new() -> Self {
        Self {
            manifest: PluginManifest {
                id: "outgoing-links",
                name: "Outgoing links",
                version: "0.1.0",
                description: "Lists the links from the open note to other notes and files.",
                group: PluginGroup::Finding,
                enabled_by_default: true,
                settings: vec![],
                code_languages: &[],
            },
        }
    }
}

impl Plugin for OutgoingLinks {
    fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }
    fn on_load(&mut self, _: &Map<String, Value>, reg: &mut Registrar) {
        type Out = Rc<Vec<(String, bool, bool, usize)>>;
        let cache: Rc<RefCell<Option<(CacheKey, Out)>>> = Rc::default();
        reg.sidebar_view(SidebarView {
            id: "outgoing".into(),
            title: "Outgoing links".into(),
            icon: gpui_kit::assets::IconName::ArrowUpRight,
            side: Side::Right,
            tab: Some("Links"),
            count: None,
            extra: false,
            render: Rc::new(move |v: &ViewCtx, _, cx| {
                let (Some(rel), vault, Some(ed)) = (v.active_note.clone(), v.vault.clone(), v.editor.clone()) else {
                    return div().text_sm().child("No note open").into_any_element();
                };
                let key = (rel.clone(), ed.read(cx).doc.version(), vault.borrow().index.generation());
                let links = {
                    let mut c = cache.borrow_mut();
                    if c.as_ref().is_none_or(|(k, _)| *k != key) {
                        let text = ed.read(cx).doc.text();
                        let o = outgoing(&vault.borrow().index, &rel, &text);
                        if std::env::var_os("TEPHRA_SCRIPT").is_some() {
                            println!("OUTGOING {rel} {:?}", o.iter().map(|l| (l.0.as_str(), l.1)).collect::<Vec<_>>());
                        }
                        *c = Some((key, Rc::new(o)));
                    }
                    c.as_ref().unwrap().1.clone()
                };
                let theme = cx.theme().clone();
                let rows = links.iter().enumerate().map(|(i, (target, ok, embed, n))| {
                    let (ws, t, ok) = (v.workspace.clone(), target.clone(), *ok);
                    let label = if ok && is_note(target) { display_name(target) } else { target.rsplit('/').next().unwrap_or(target).to_string() };
                    crate::ui::list_row(("out", i), 0, false, cx)
                        .text_color(if ok { theme.foreground } else { theme.muted_foreground })
                        .child(gpui_kit::component::Icon::new(if *embed { gpui_kit::assets::IconName::Image } else { gpui_kit::assets::IconName::Link }).xsmall_icon().text_color(theme.muted_foreground))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(*n > 1, |d| d.child(div().text_xs().text_color(theme.muted_foreground).child(n.to_string())))
                        .when(ok && is_note(target), |d| d.preview_on_hover(&v.workspace, target, ""))
                        .on_click(move |ev, w, cx| {
                            let new_tab = ev.modifiers().secondary(cx);
                            if ok {
                                ws.open(&t, OpenAt::Keep, new_tab, w, cx);
                            } else if let Err(e) = ws.create_note(&t, new_tab, w, cx) {
                                log::error!("could not create {t}: {e}");
                            }
                        })
                        .into_any_element()
                });
                let unresolved = links.iter().filter(|l| !l.1).count();
                v_flex()
                    .id("outgoing")
                    .size_full()
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .child(div().px(crate::ui::r(8.)).pb_1().text_size(crate::ui::r(13.)).text_color(theme.muted_foreground).child(if links.is_empty() {
                        "No outgoing links.".to_string()
                    } else if unresolved > 0 {
                        format!("{}, {unresolved} not created yet", crate::ui::counted(links.len(), "link"))
                    } else {
                        crate::ui::counted(links.len(), "link")
                    }))
                    .children(rows)
                    .into_any_element()
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{linked, outgoing, unlinked};
    use tephra_core::index::VaultIndex;

    fn vault(files: &[(&str, &str)]) -> (std::path::PathBuf, VaultIndex) {
        let root = std::env::temp_dir().join(format!("ol-links-{}-{}", std::process::id(), files.len()));
        let _ = std::fs::remove_dir_all(&root);
        for (p, t) in files {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        let idx = VaultIndex::build(&root);
        (root, idx)
    }

    #[test]
    fn mentions_read_like_the_note() {
        let (root, idx) = vault(&[("A.md", "a"), ("C.md", "- [ ] Compare [[A|this]] with [[B#Part]]\n> ## See [the note](A.md)")]);
        let l = linked(&idx, "A.md");
        let texts: Vec<(&str, &str)> = l[0].1.iter().map(|m| (m.text.as_str(), &m.text[m.hl[0].clone()])).collect();
        assert_eq!(texts, vec![("Compare this with B > Part", "this"), ("See the note", "the note")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn linked_unlinked_and_outgoing() {
        let (root, idx) = vault(&[
            ("Grafi.md", "# Grafi\n[[#Sez]] e [[Alberi]]"),
            ("A/Alberi.md", "Vedi [[Grafi#^b1]].\nI grafi sono belli. Grafi! grafico\n![[Grafi]]"),
            ("B.md", "Parlo di grafi, non di [[Grafi|altro]]."),
        ]);
        let l = linked(&idx, "Grafi.md");
        let summary: Vec<(&str, usize)> = l.iter().map(|(p, m)| (p.as_str(), m.len())).collect();
        assert_eq!(summary, vec![("A/Alberi.md", 2), ("B.md", 1)]);
        assert_eq!(&l[0].1[0].text[l[0].1[0].hl[0].clone()], "Grafi");
        assert_eq!((l[0].1[0].text.as_str(), l[1].1[0].text.as_str()), ("Vedi Grafi.", "Parlo di grafi, non di altro."));
        let u = unlinked(&idx, "Grafi.md");
        let summary: Vec<(&str, usize)> = u.iter().map(|(p, m)| (p.as_str(), m.len())).collect();
        assert_eq!(summary, vec![("A/Alberi.md", 2), ("B.md", 1)], "whole words, links excluded, 'grafico' excluded");
        let text = std::fs::read_to_string(root.join("Grafi.md")).unwrap();
        let o = outgoing(&idx, "Grafi.md", &(text + " [[Nuova]] ![[Grafi]]"));
        assert_eq!(o, vec![("A/Alberi.md".to_string(), true, false, 1), ("Nuova".to_string(), false, false, 1)], "self links skipped");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn links_in_properties_are_listed_as_the_property_reads() {
        let (root, idx) = vault(&[("B.md", "b"), ("A.md", "---\nup: \"[[B]]\"\nseen:\n  - \"[[B|other name]]\"\n---\ntext"), ("C.md", ""), ("D.md", ""), ("E.md", "")]);
        let l = linked(&idx, "B.md");
        assert_eq!(l.len(), 1);
        let texts: Vec<(&str, &str)> = l[0].1.iter().map(|m| (m.text.as_str(), &m.text[m.hl[0].clone()])).collect();
        assert_eq!(texts, [("up: \"B\"", "B"), ("\"other name\"", "other name")]);
        assert!(unlinked(&idx, "B.md").is_empty());
        assert_eq!(outgoing(&idx, "A.md", idx.text("A.md").unwrap()), [("B.md".to_string(), true, false, 2)]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_name_is_mentioned_however_its_accents_are_written() {
        let (nfc, nfd) = ("Caff\u{e8}", "Caffe\u{300}");
        let text = format!("un {nfc} e un {nfd}, non {nfc}ina, [[{nfc}]]");
        let (root, idx) = vault(&[(&format!("{nfd}.md"), ""), ("A.md", &text), ("B.md", ""), ("C.md", "")]);
        let u = unlinked(&idx, &format!("{nfd}.md"));
        assert_eq!(u.iter().map(|(p, m)| (p.as_str(), m.len())).collect::<Vec<_>>(), [("A.md", 2)]);
        let _ = std::fs::remove_dir_all(root);
    }
}
