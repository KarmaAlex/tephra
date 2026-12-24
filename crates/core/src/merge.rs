//! Joining the texts of two notes: the text of one goes below (or above) the other's, and the
//! properties of both are combined in one frontmatter.
//!
//! A property only one of the notes has is taken over as it is written. When both have it, lists
//! are joined and any other value stays the target's.

use crate::index::{in_quotes, quoted_len, scalar, split_list};
use crate::markdown::{parse_blocks, BlockKind};
use crate::search::fold;

/// `source` merged into `target`. `wrap` gets the text of `source` without its properties and
/// gives what is added. Properties that can't be combined (they aren't a list of names and
/// values) stay in the text.
pub fn merge(target: &str, source: &str, wrap: &dyn Fn(&str) -> String, above: bool) -> String {
    if let (Some(properties), text) = split_frontmatter(source) {
        if let Some(target) = with_properties(target, properties, line_ending(target, source)) {
            return join(&target, &wrap(text.trim_start_matches(['\n', '\r'])), above);
        }
    }
    join(target, &wrap(source), above)
}

/// `added` at the end of `target` after a blank line, or `above` its text but below its properties.
pub fn join(target: &str, added: &str, above: bool) -> String {
    if added.is_empty() {
        return target.to_string();
    }
    let (_, text) = split_frontmatter(target);
    let mut out = target[..target.len() - text.len()].to_string();
    let eol = line_ending(target, added);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    if text.trim().is_empty() {
        out.push_str(added);
        return out;
    }
    let (first, second) = if above { (added, text) } else { (text, added) };
    for part in [first.trim_end_matches(['\n', '\r']), eol, eol, second] {
        out.push_str(part);
    }
    out
}

/// The lines between the `---` of a note's frontmatter, if it has one, and the text below it.
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    if !text.starts_with("---") {
        return (None, text);
    }
    match parse_blocks(text).first() {
        Some(b) if b.kind == BlockKind::Frontmatter => {
            let after = &text[b.range.end..];
            (Some(&text[b.content.clone()]), after.split_once('\n').map_or("", |(_, t)| t))
        }
        _ => (None, text),
    }
}

/// The line ending of `text`, or of `other` when `text` has a single line.
fn line_ending(text: &str, other: &str) -> &'static str {
    let t = if text.contains('\n') { text } else { other };
    if t.contains("\r\n") { "\r\n" } else { "\n" }
}

/// `target` with the properties `added` combined with its own; None if either can't be read.
fn with_properties(target: &str, added: &str, eol: &str) -> Option<String> {
    let lines = |v: Vec<&str>| v.iter().flat_map(|l| [*l, eol]).collect::<String>();
    let (own, text) = split_frontmatter(target);
    let Some(own) = own else {
        if added.trim().is_empty() {
            return Some(target.to_string());
        }
        return Some(format!("---{eol}{}---{eol}{target}", lines(added.lines().collect())));
    };
    let mut properties = read(own)?;
    for p in read(added)? {
        match properties.iter_mut().find(|o| o.id() == p.id()) {
            Some(o) => o.combine(&p),
            None => properties.push(p),
        }
    }
    let all = lines(properties.iter().flat_map(|p| p.above.iter().chain(&p.lines)).map(String::as_str).collect());
    Some(format!("---{eol}{all}---{eol}{text}"))
}

/// One property as it is written.
struct Property {
    name: String,
    /// Comments and blank lines above it.
    above: Vec<String>,
    /// `name: value`, and the lines below that belong to it.
    lines: Vec<String>,
}

/// A property's value; the parts of a list are as written, quotes included.
enum Value {
    Empty,
    One(String),
    /// `[a, b]`
    Inline(Vec<String>),
    /// `- a` lines with this indentation.
    Lines(Vec<String>, String),
}

/// Splits frontmatter into its properties; None if it isn't a list of names and values.
fn read(frontmatter: &str) -> Option<Vec<Property>> {
    let mut out: Vec<Property> = Vec::new();
    let mut above = Vec::new();
    for line in frontmatter.lines() {
        let line = line.to_string();
        if line.trim().is_empty() || line.starts_with('#') {
            above.push(line);
        } else if line.starts_with([' ', '\t']) || line.starts_with("- ") {
            let last = out.last_mut()?;
            last.lines.append(&mut above);
            last.lines.push(line);
        } else {
            let from = quoted_len(&line).unwrap_or(0);
            let end = from + line[from..].find(':').filter(|i| matches!(line.as_bytes().get(from + i + 1), None | Some(b' ')))?;
            let name = &line[..end];
            if name.is_empty() || (from == 0 && name.starts_with(['[', '{', '?', '"', '\'', '&', '*', '!', '|', '>'])) {
                return None;
            }
            out.push(Property { name: name.to_string(), above: std::mem::take(&mut above), lines: vec![line] });
        }
    }
    if let Some(last) = out.last_mut() {
        last.lines.append(&mut above);
    }
    Some(out)
}

impl Property {
    /// The name, the same for both forms of Obsidian's own lists (`tag` and `tags`).
    fn id(&self) -> &str {
        match self.name.trim().trim_matches(['"', '\'']) {
            "tag" => "tags",
            "alias" => "aliases",
            "cssclass" => "cssclasses",
            name => name,
        }
    }

    /// None if the value is more than plain text or a list of it.
    fn value(&self) -> Option<Value> {
        let first = self.lines[0][self.name.len() + 1..].trim();
        let mut below = self.lines[1..].iter().filter(|l| !l.trim().is_empty()).peekable();
        let plain = |v: &str| scalar(v).map(|_| v.to_string());
        if first.is_empty() {
            let Some(line) = below.peek() else { return Some(Value::Empty) };
            let indent = line[..line.len() - line.trim_start().len()].to_string();
            return below.map(|l| plain(l.trim().strip_prefix("- ")?.trim())).collect::<Option<_>>().map(|v| Value::Lines(v, indent));
        }
        if below.next().is_some() {
            return None;
        }
        match first.strip_prefix('[').filter(|_| !first.starts_with("[[")) {
            Some(list) => split_list(list.strip_suffix(']')?).into_iter().map(str::trim).filter(|v| !v.is_empty()).map(plain).collect::<Option<_>>().map(Value::Inline),
            None => plain(first).map(Value::One),
        }
    }

    /// Adds what `other`, the same property of another note, has and this one doesn't.
    fn combine(&mut self, other: &Property) {
        let own = self.value();
        if let Some(Value::Empty) = own {
            self.lines = other.lines.clone();
            self.lines[0] = format!("{}{}", self.name, &other.lines[0][other.name.len()..]);
            return;
        }
        let (Some(own), Some(new)) = (own, other.value()) else { return };
        // a single value is a list of one, or of several (`tags: a, b`), in Obsidian's own lists
        let separators: &[char] = match self.id() {
            "tags" | "cssclasses" => &[',', ' '],
            "aliases" => &[','],
            _ => &[],
        };
        let one = |v: String| -> Vec<String> {
            if v.starts_with(['"', '\'']) { vec![v] } else { v.split(separators).map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect() }
        };
        let (mut all, indent) = match own {
            Value::One(_) if separators.is_empty() => return,
            Value::One(v) => (one(v), None),
            Value::Inline(v) => (v, None),
            Value::Lines(v, indent) => (v, Some(indent)),
            Value::Empty => return,
        };
        let new = match new {
            Value::One(v) => one(v),
            Value::Inline(v) | Value::Lines(v, _) => v,
            Value::Empty => return,
        };
        let is_tags = self.id() == "tags";
        let key = |v: &str| {
            let v = scalar(v).unwrap_or_default();
            if is_tags { fold(v.trim_start_matches('#')) } else { v }
        };
        let before = all.len();
        for v in new {
            if !all.iter().any(|o| key(o) == key(&v)) {
                all.push(v);
            }
        }
        if all.len() == before {
            return;
        }
        match indent {
            Some(indent) => {
                let end = self.lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
                self.lines.splice(end..end, all[before..].iter().map(|v| format!("{indent}- {v}")));
            }
            None => {
                // what separates values inside brackets has to be in quotes there
                let inline = |v: &String| if v.starts_with(['"', '\'']) || !v.contains([',', '[', ']', '{', '}']) { v.clone() } else { format!("\"{}\"", in_quotes(v, '"')) };
                self.lines[0] = format!("{}: [{}]", self.name, all.iter().map(inline).collect::<Vec<_>>().join(", "));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(target: &str, source: &str) -> String {
        merge(target, source, &|t| t.to_string(), false)
    }

    /// The properties after merging a note with `source` into one with `target`.
    fn both(target: &str, source: &str) -> String {
        let out = plain(&format!("---\n{target}\n---\na\n"), &format!("---\n{source}\n---\nb\n"));
        out.strip_prefix("---\n").and_then(|t| t.strip_suffix("\n---\na\n\nb\n")).unwrap_or_else(|| panic!("{out:?}")).to_string()
    }

    #[test]
    fn texts_without_properties() {
        assert_eq!(plain("dst\n", "# Src\nbody\n"), "dst\n\n# Src\nbody\n");
        assert_eq!(plain("dst\n\n\n", "src"), "dst\n\nsrc");
        assert_eq!((plain("", "src"), plain("\n", "src"), plain("dst\n", "")), ("src".into(), "src".into(), "dst\n".into()));
        assert_eq!(merge("dst\n", "src\n", &|t| t.to_string(), true), "src\n\ndst\n");
        assert_eq!(plain("a\r\nb", "c"), "a\r\nb\r\n\r\nc");
    }

    #[test]
    fn properties_in_one_of_the_notes() {
        assert_eq!(plain("dst\n", "---\ntags: [x]\n---\n# Src\nbody\n"), "---\ntags: [x]\n---\ndst\n\n# Src\nbody\n");
        assert_eq!(plain("---\ntags: [x]\n---\ndst\n", "src\n"), "---\ntags: [x]\n---\ndst\n\nsrc\n");
        assert_eq!(plain("", "---\na: b\n---\n\nsrc"), "---\na: b\n---\nsrc");
        assert_eq!(plain("---\na: b\n---", "src"), "---\na: b\n---\nsrc");
        assert_eq!(plain("dst\n", "---\na: b\n---"), "---\na: b\n---\ndst\n", "nothing but properties");
        assert_eq!(plain("dst\n", "---\n---\nsrc"), "dst\n\nsrc", "no properties between the lines");
        assert_eq!(plain("dst", "text\n\n---\na: b\n---\n"), "dst\n\ntext\n\n---\na: b\n---\n", "two rules in the text");
    }

    #[test]
    fn text_added_above_stays_below_the_properties() {
        let above = |t: &str, s: &str| merge(t, s, &|t| t.to_string(), true);
        assert_eq!(above("---\na: b\n---\ndst\n", "src\n"), "---\na: b\n---\nsrc\n\ndst\n");
        assert_eq!(above("---\na: b\n---\ndst\n", "---\nc: d\n---\nsrc\n"), "---\na: b\nc: d\n---\nsrc\n\ndst\n");
        assert_eq!(above("dst\n", "---\nc: d\n---\nsrc\n"), "---\nc: d\n---\nsrc\n\ndst\n");
    }

    #[test]
    fn a_template_wraps_the_text_without_the_properties() {
        let wrap = |t: &str| format!("From Src:\n{t}");
        assert_eq!(merge("dst", "---\ntags: [x]\n---\nbody", &wrap, false), "---\ntags: [x]\n---\ndst\n\nFrom Src:\nbody");
    }

    #[test]
    fn lists_are_joined_and_single_values_stay() {
        assert_eq!(both("tags: [a, b]", "tags: [B, c]"), "tags: [a, b, c]", "tags ignore case");
        assert_eq!(both("tags:\n  - a\n\nx: 1", "tags: [c, \"#a\", d]"), "tags:\n  - a\n  - c\n  - d\n\nx: 1");
        assert_eq!(both("tags: a b", "tag: c"), "tags: [a, b, c]");
        assert_eq!(both("aliases: One name", "aliases:\n- \"Two, too\"\n- one name\n- One name"), "aliases: [One name, \"Two, too\", one name]");
        assert_eq!(both("aliases: [One]", "aliases:\n  - It's, well"), "aliases: [One, \"It's, well\"]");
        assert_eq!(both("related:\n- \"[[A]]\"", "related: \"[[B]]\""), "related:\n- \"[[A]]\"\n- \"[[B]]\"");
        assert_eq!(both("author: Ann\ndue: 2026-01-01", "due: 2027-01-01\nauthor: [Bob]\nyear: 2026"), "author: Ann\ndue: 2026-01-01\nyear: 2026");
        assert_eq!(both("tags: [a]", "tags: [a]"), "tags: [a]");
        assert_eq!(both("tags:   [ a ]", "tags:"), "tags:   [ a ]", "left as it is written");
    }

    #[test]
    fn an_empty_property_takes_the_other_value() {
        assert_eq!(both("tags:\ntitle:", "title: T\ntag:\n  - x"), "tags:\n  - x\ntitle: T");
    }

    #[test]
    fn anything_else_is_carried_over_as_written() {
        let other = "# about\nnested:\n  a:\n    b: \"c\"\n\n  d: 1\ntext: |\n  one\n  two\n\"a key\": x # comment";
        assert_eq!(both("k: v", other), format!("k: v\n{other}"));
        assert_eq!(both(other, "k: v"), format!("{other}\nk: v"));
        assert_eq!(both("text: |\n  mine", "text: |\n  theirs"), "text: |\n  mine");
    }

    #[test]
    fn frontmatter_that_is_no_list_of_properties_stays_in_the_text() {
        assert_eq!(plain("---\na: b\n---\ndst", "---\njust text\n---\nsrc"), "---\na: b\n---\ndst\n\n---\njust text\n---\nsrc");
        assert_eq!(plain("---\njust text\n---\ndst", "---\na: b\n---\nsrc"), "---\njust text\n---\ndst\n\n---\na: b\n---\nsrc");
    }

    #[test]
    fn windows_line_endings() {
        assert_eq!(plain("---\r\ntags:\r\n  - a\r\n---\r\ndst\r\n", "---\ntags: [b]\nc: d\n---\nsrc\n"), "---\r\ntags:\r\n  - a\r\n  - b\r\nc: d\r\n---\r\ndst\r\n\r\nsrc\n");
        assert_eq!(plain("dst\r\n", "---\r\ntags: [x]\r\n---\r\nsrc\r\n"), "---\r\ntags: [x]\r\n---\r\ndst\r\n\r\nsrc\r\n");
        assert_eq!(plain("dst\n", "---\r\ntags: [x]\r\n---\r\nsrc"), "---\ntags: [x]\n---\ndst\n\nsrc");
        assert_eq!(plain("", "---\r\na: b\r\n---\r\nsrc"), "---\r\na: b\r\n---\r\nsrc");
    }
}
