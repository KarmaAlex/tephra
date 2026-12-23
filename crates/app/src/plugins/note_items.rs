//! What plugins can label in a note, in order: headings, callouts, and display formulas with their
//! block ids (`^eq1` on the line after the closing `$$`) and `\label`s.

use tephra_core::markdown::{callouts::flatten, parse_blocks, parse_quote, BlockKind};
use tephra_plugin_api::Item;

#[derive(Clone, Debug, PartialEq)]
pub struct NoteItem {
    pub line: usize,
    /// The last line; a formula's block id is on it.
    pub end_line: usize,
    /// Formulas: the block id and `\label`s that links use.
    pub ids: Vec<String>,
    pub item: Item,
}

/// The items of a note's text (cheap: blocks and quotes only). `referenced` says whether a link
/// points at a formula's id; it is asked for only when the note has formulas.
pub fn items(text: &str, referenced: impl FnOnce() -> std::collections::HashSet<String>) -> Vec<NoteItem> {
    let mut out: Vec<NoteItem> = Vec::new();
    let (mut line, mut last) = (0usize, 0usize);
    for b in parse_blocks(text) {
        line += text[last..b.range.start].matches('\n').count();
        last = b.range.start;
        let line_of = |off: usize| line + text[b.range.start..off.clamp(b.range.start, text.len())].matches('\n').count();
        match b.kind {
            BlockKind::Heading { level } => out.push(NoteItem { line, end_line: line, ids: Vec::new(), item: Item::Heading { level } }),
            BlockKind::Quote => {
                for c in flatten(&parse_quote(text, b.range.clone())) {
                    let end_line = line_of(c.range.end.saturating_sub(1).max(c.header.start));
                    out.push(NoteItem { line: line_of(c.header.start), end_line, ids: Vec::new(), item: Item::Callout { kind: c.kind.clone(), parent: None } });
                }
            }
            _ => {}
        }
    }
    let mut formulas = equations(text);
    if !formulas.is_empty() {
        let known = referenced();
        for f in &mut formulas {
            if let Item::Equation { referenced, .. } = &mut f.item {
                *referenced = f.ids.iter().any(|i| known.contains(i));
            }
        }
        out.extend(formulas);
        out.sort_by_key(|i| i.line); // stable: a callout before a formula on its line
    }
    // the innermost callout around each one
    let mut around: Vec<(usize, usize)> = Vec::new();
    for (at, i) in out.iter_mut().enumerate() {
        around.retain(|(_, end)| i.line <= *end);
        if let Item::Callout { parent, .. } = &mut i.item {
            *parent = around.last().map(|(p, _)| *p);
            around.push((at, i.end_line));
        }
    }
    out
}

/// Display formulas of a note (also inside callouts; not in code blocks), with their ids.
fn equations(text: &str) -> Vec<NoteItem> {
    // each line without its quote markers
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r').trim_start_matches(|c: char| c == '>' || c == ' ' || c == '\t')).collect();
    let block_id = |l: &str| -> Option<String> {
        let t = l.trim_end();
        let i = t.rfind('^')?;
        let id = &t[i + 1..];
        let ok = !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') && t[..i].chars().next_back().is_none_or(char::is_whitespace);
        ok.then(|| id.to_string())
    };
    let mut out = Vec::new();
    let mut fence: Option<&str> = None;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].trim();
        if let Some(f) = fence {
            if l.starts_with(f) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if l.starts_with("```") || l.starts_with("~~~") {
            fence = Some(&l[..3]);
            i += 1;
            continue;
        }
        let Some(rest) = l.strip_prefix("$$") else {
            i += 1;
            continue;
        };
        // the closing $$: on this line after the opening one, or on a later line
        let (end, body, after) = match rest.find("$$") {
            Some(k) => (i, rest[..k].to_string(), rest[k + 2..].to_string()),
            None => {
                let mut body = rest.to_string();
                let mut j = i + 1;
                let mut found = None;
                while j < lines.len() {
                    if let Some(k) = lines[j].find("$$") {
                        body.push('\n');
                        body.push_str(&lines[j][..k]);
                        found = Some((j, lines[j][k + 2..].to_string()));
                        break;
                    }
                    body.push('\n');
                    body.push_str(lines[j]);
                    j += 1;
                }
                match found {
                    Some((j, after)) => (j, body, after),
                    None => break, // unclosed: not a formula
                }
            }
        };
        let mut ids = Vec::new();
        let mut end_line = end;
        if let Some(id) = block_id(&after) {
            ids.push(id);
        } else if let Some(id) = lines.get(end + 1).filter(|n| n.trim().starts_with('^')).and_then(|n| block_id(n)) {
            ids.push(id);
            end_line = end + 1;
        }
        let mut b = body.as_str();
        while let Some(k) = b.find("\\label{") {
            let r = &b[k + 7..];
            if let Some(e) = r.find('}') {
                ids.push(r[..e].trim().to_string());
            }
            b = &b[k + 7..];
        }
        let tag = ["\\tag*{", "\\tag{"].iter().find_map(|t| {
            let k = body.find(t)?;
            let r = &body[k + t.len()..];
            r.find('}').map(|e| r[..e].trim().to_string())
        });
        out.push(NoteItem { line: i, end_line, ids, item: Item::Equation { tag, referenced: false } });
        i = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(text: &str, known: &[&str]) -> Vec<String> {
        items(text, || known.iter().map(|s| s.to_string()).collect())
            .into_iter()
            .map(|i| {
                let what = match i.item {
                    Item::Heading { level } => format!("h{level}"),
                    Item::Callout { kind, parent } => format!("{kind}{}", parent.map(|p| format!(" in {p}")).unwrap_or_default()),
                    Item::Equation { tag, referenced } => format!("eq{}{}{}", i.ids.iter().map(|i| format!(" {i}")).collect::<String>(), tag.map(|t| format!(" ({t})")).unwrap_or_default(), if referenced { " used" } else { "" }),
                };
                format!("{}-{} {what}", i.line, i.end_line)
            })
            .collect()
    }

    #[test]
    fn items_are_in_order_and_know_the_callout_around_them() {
        let t = "# T\n$$ a $$\n^e1\n## S\n> [!figure] Pair\n> > [!subfigure] L\n> > x\n>\n> > [!subfigure] R\n> > $$ q $$ ^inq\n\n> [!pf]\n> y\n";
        assert_eq!(show(t, &["inq"]), ["0-0 h1", "1-2 eq e1", "3-3 h2", "4-9 figure", "5-6 subfigure in 3", "8-9 subfigure in 3", "9-9 eq inq used", "11-12 pf"]);
    }

    #[test]
    fn equations_have_ids_labels_and_tags() {
        let t = "$$ a $$\n^e1\n\n```\n$$ not math $$\n```\n$$\nc = d \\label{eq:cd}\n$$\n> $$ q $$ ^inq\n$$ g \\tag{7} $$\nx $$ inline-ish $$\n$$\nunclosed";
        assert_eq!(show(t, &["eq:cd"]), ["0-1 eq e1", "6-8 eq eq:cd used", "9-9 eq inq", "10-10 eq (7)"]);
    }

    #[test]
    fn a_lazy_line_belongs_to_the_callout() {
        assert_eq!(show("## S\n>[!lemma]\n>x\n^lemma1\n\n>[!pf] p\n>y\n", &[]), ["0-0 h2", "1-3 lemma", "5-6 pf"]);
    }
}
