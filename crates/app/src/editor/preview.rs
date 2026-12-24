//! What a link's hover preview shows (Obsidian's Page preview, Academic Notes' reference
//! previews): the callout a `#^block` sits in, a heading's section, or the start of the note.

use tephra_core::markdown::{callouts::flatten, parse_blocks, parse_quote, BlockKind};

/// Lines of the preview at most.
const MAX_LINES: usize = 40;

/// The source to preview for `sub` (the part after `#`, empty = whole note) in `text`, and the
/// line it starts on.
pub fn snippet(text: &str, sub: &str) -> Option<(String, usize)> {
    let line_of = |off: usize| text[..off].matches('\n').count();
    let cap = |s: &str| s.lines().take(MAX_LINES).collect::<Vec<_>>().join("\n");
    let blocks = parse_blocks(text);
    if let Some(id) = sub.strip_prefix('^') {
        let pat = format!("^{id}");
        let mut off = 0;
        let mut at = None;
        for l in text.split('\n') {
            let t = l.trim_end();
            if t.ends_with(&pat) && t[..t.len() - pat.len()].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '>') {
                at = Some(off);
                break;
            }
            off += l.len() + 1;
        }
        let at = at?;
        let b = blocks.iter().find(|b| b.range.start <= at && at <= b.range.end)?;
        if b.kind == BlockKind::Quote {
            // the innermost callout holding the block id
            if let Some(c) = flatten(&parse_quote(text, b.range.clone())).into_iter().filter(|c| c.range.start <= at && at <= c.range.end).max_by_key(|c| c.header.start) {
                let start = text[..c.header.start].rfind('\n').map_or(0, |i| i + 1);
                return Some((cap(&text[start..c.range.end]), line_of(start)));
            }
        }
        return Some((cap(&text[b.range.clone()]), line_of(b.range.start)));
    }
    if sub.is_empty() {
        let start = blocks.iter().find(|b| b.kind != BlockKind::Frontmatter && b.kind != BlockKind::Blank).map_or(0, |b| b.range.start);
        return Some((cap(&text[start..]), line_of(start)));
    }
    let (at, headings): (Vec<usize>, Vec<(u8, &str)>) = blocks.iter().enumerate().filter_map(|(i, b)| match b.kind {
        BlockKind::Heading { level } => Some((i, (level, &text[b.content.clone()]))),
        _ => None,
    }).unzip();
    let h = tephra_core::links::find_heading(&headings, sub)?;
    let (i, level) = (at[h], headings[h].0);
    let end = blocks[i + 1..].iter().find(|b| matches!(b.kind, BlockKind::Heading { level: l } if l <= level)).map_or(text.len(), |b| b.range.start);
    let start = blocks[i].range.start;
    Some((cap(&text[start..end]), line_of(start)))
}

/// Plugin labels (callout and equation numbers) of `text`, for preview lines from `first` on,
/// keyed by line within the preview.
pub fn numbers(rel: &str, text: &str, first: usize, index: &tephra_core::index::VaultIndex, cx: &gpui_kit::App) -> std::collections::HashMap<usize, String> {
    let mut numbers = std::collections::HashMap::new();
    if let Some(h) = cx.try_global::<crate::plugins::PluginHost>() {
        let ctx = crate::plugins::NoteCtx { path: rel, text, index };
        for (_, r) in &h.reg.callout_renderers {
            for (line, label) in r.numbers(&ctx) {
                if line >= first {
                    numbers.entry(line - first).or_insert(label);
                }
            }
        }
    }
    numbers
}

/// The popup card: `snippet` rendered with `md` (links and images resolved from its note),
/// anchored below `at`.
pub fn card(md: &super::render::MarkdownRenderer, snippet: &str, numbers: std::collections::HashMap<usize, String>, at: gpui_kit::Point<gpui_kit::Pixels>, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> gpui_kit::AnyElement {
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::*;
    let theme = cx.theme().clone();
    let md = md.clone().with_numbers(numbers);
    let body = md.render(snippet, window, cx);
    let card = div()
        .id("link-preview")
        .w(crate::ui::r(520.))
        .max_h(crate::ui::r(380.))
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .px_4()
        .py_3()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .rounded(px(8.))
        .shadow_lg()
        .child(body);
    deferred(anchored().position(point(at.x, at.y + px(14.))).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::snippet;

    #[test]
    fn block_heading_and_note() {
        let t = "---\na: 1\n---\n# T\n\n## S\n> [!thm] x\n> body\n> > [!lemma]\n> > inner\n> > ^lem1\n\n## Next\nmore\n";
        let (s, line) = snippet(t, "^lem1").unwrap();
        assert_eq!((s.as_str(), line), ("> > [!lemma]\n> > inner\n> > ^lem1", 8));
        let (s, line) = snippet(t, "S").unwrap();
        assert!(s.starts_with("## S") && !s.contains("Next"), "{s}");
        assert_eq!(line, 5);
        assert!(snippet(t, "").unwrap().0.starts_with("# T"));
        assert!(snippet(t, "^nope").is_none());
    }

    #[test]
    fn headings_and_blocks_that_are_easy_to_mistake() {
        let t = "# One: a\nx\n## Proof\n1\n# Two\n## Proof\n2\n- a\n- b ^b\n\n```\n# Code\n^c\n```\n";
        assert_eq!(snippet(t, "One a").unwrap().1, 0);
        assert_eq!(snippet(t, "Two#Proof").unwrap(), ("## Proof\n2\n- a\n- b ^b\n\n```\n# Code\n^c\n```".into(), 5));
        assert_eq!(snippet(t, "Proof").unwrap(), ("## Proof\n1".into(), 2));
        assert!(snippet(t, "Code").is_none(), "code has no headings");
        assert_eq!(snippet(t, "^b").unwrap(), ("- b ^b".into(), 8));
        let long: String = (0..100).map(|i| format!("line {i}\n")).collect();
        assert_eq!(snippet(&long, "").unwrap().0.lines().count(), super::MAX_LINES);
        assert_eq!(snippet("", ""), Some((String::new(), 0)));
    }
}
