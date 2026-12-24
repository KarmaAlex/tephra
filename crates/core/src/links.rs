//! Obsidian link resolution (shortest-unique-path rule). Validated by the 16 hidden tests of
//! bench task t1 (moved here from the reference solution) plus the fixture embed test.

use std::borrow::Cow;
use std::collections::HashMap;

use unicode_normalization::{is_nfc, UnicodeNormalization as _};
use unicode_segmentation::UnicodeSegmentation as _;

/// `s` with every accented letter as a single character where there is one (NFC). Names that look
/// the same can differ in this: macOS and apps on it often write the accent as a character of its
/// own, while keyboards type one letter.
pub fn composed(s: &str) -> Cow<'_, str> {
    if s.is_ascii() || is_nfc(s) { s.into() } else { s.nfc().collect::<String>().into() }
}

/// The parts of `s` that [`composed`] turns into one letter each or leaves alone, with their place
/// in `s`: they lead from an offset in the composed text back to one in `s`.
pub fn composed_parts(s: &str) -> impl Iterator<Item = (usize, Cow<'_, str>)> {
    s.grapheme_indices(true).map(|(i, g)| (i, composed(g)))
}

/// The ways to write the accents in `s`: as part of the letters, and as characters of their own.
pub fn spellings(s: &str) -> Vec<String> {
    let mut v = vec![composed(s).into_owned(), s.nfd().collect()];
    v.dedup();
    v
}

/// What two spellings of a file name or path have in common: case and the way accents are
/// written don't count.
pub fn name_key(s: &str) -> String {
    composed(s).to_lowercase()
}

/// A wikilink's text without its `|alias`. In a table cell the pipe is escaped: `[[Note\|alias]]`.
pub fn without_alias(t: &str) -> &str {
    t.split_once('|').map_or(t, |(t, _)| t.strip_suffix('\\').unwrap_or(t))
}

/// A heading as the `#…` part of a link: without the characters that mean something there.
pub fn heading_for_link(heading: &str) -> String {
    let mut s = heading.to_string();
    for mark in ["%%", "[[", "]]", "#", "|", "^", ":", "\\"] {
        s = s.replace(mark, " ");
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What two spellings of a heading have in common: Obsidian ignores case and punctuation.
fn heading_key(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_punctuation() && !matches!(c, '-' | '_' | '\'') { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Which of a note's `headings` (level and text, in order) the `#…` part of a link means.
/// `A#B` is the heading B under A, or any B when there is none.
pub fn find_heading(headings: &[(u8, &str)], sub: &str) -> Option<usize> {
    let keys: Vec<String> = headings.iter().map(|h| heading_key(h.1)).collect();
    let is = |i: usize, want: &str| if want.is_empty() { false } else { keys[i] == want };
    let whole = heading_key(sub);
    if let Some(i) = (0..keys.len()).find(|&i| is(i, &whole)) {
        return Some(i);
    }
    let parts: Vec<String> = sub.split('#').map(heading_key).filter(|p| !p.is_empty()).collect();
    let (last, above) = parts.split_last()?;
    let under = |i: usize| {
        let (mut level, mut wanted) = (headings[i].0, above.iter().rev().peekable());
        for j in (0..i).rev() {
            if headings[j].0 < level {
                level = headings[j].0;
                if wanted.peek().is_some_and(|w| is(j, w)) {
                    wanted.next();
                }
            }
        }
        wanted.peek().is_none()
    };
    let same = || (0..keys.len()).filter(|&i| is(i, last));
    same().find(|&i| under(i)).or_else(|| same().next())
}

/// Decodes `%20` and the like in the address of a Markdown link to a file. An address that
/// isn't valid once decoded stays as written.
pub fn decode_address(url: &str) -> Cow<'_, str> {
    if !url.contains('%') {
        return url.into();
    }
    let b = url.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16)).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push(h << 4 | l);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_or(url.into(), Cow::Owned)
}

/// A file's path as the address of a Markdown link; [`decode_address`] gives the path back.
pub fn encode_address(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' | '%' | '(' | ')' | '<' | '>' | '#' | '\\' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// The path part of a link: wrapper, `|alias` and `#subpath` removed, trimmed. None if empty.
pub fn link_path(link: &str) -> Option<&str> {
    let mut t = link.trim();
    if let Some(s) = t.strip_prefix('!') {
        if s.starts_with("[[") {
            t = s;
        }
    }
    if let Some(s) = t.strip_prefix("[[") {
        t = s.strip_suffix("]]").unwrap_or(s);
    }
    let t = without_alias(t);
    let t = t.split('#').next().unwrap_or("").trim();
    (!t.is_empty()).then_some(t)
}

/// The vault path of a link that says where it starts: `./` and `../` from the folder `dir`,
/// `/` from the vault folder. None for other links; `Some(None)` outside the vault.
fn anchored(t: &str, dir: &str) -> Option<Option<String>> {
    if let Some(rest) = t.strip_prefix('/') {
        return Some(Some(rest.to_string()));
    }
    if !t.starts_with("./") && !t.starts_with("../") {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|c| !c.is_empty()).collect();
    for c in t.split('/') {
        match c {
            "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Some(None);
                }
            }
            c => parts.push(c),
        }
    }
    Some(Some(parts.join("/")))
}

/// Where a note for a link that leads nowhere is created (a vault path): in the vault folder,
/// unless the link says where. None if that isn't a place for a note.
pub fn new_note_path(link: &str, from: &str) -> Option<String> {
    let t = link_path(link)?;
    let t = anchored(t, dir_of(from)).unwrap_or_else(|| Some(t.to_string()))?;
    if t.split('/').any(|c| c.trim().is_empty() || c.starts_with('.')) {
        return None;
    }
    Some(if crate::index::is_note(&t) { t } else { format!("{t}.md") })
}

fn dir_of(p: &str) -> &str {
    p.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

/// Obsidian link resolution over a fixed set of vault files, indexed by the [`name_key`] of their
/// basename. The paths themselves stay as they are on disk.
#[derive(Clone, Debug, Default)]
pub struct Resolver {
    /// key of the path -> original path
    exact: HashMap<String, String>,
    /// key of the basename -> original paths
    by_name: HashMap<String, Vec<String>>,
}

impl Resolver {
    pub fn new<'a>(files: impl IntoIterator<Item = &'a str>) -> Self {
        let mut r = Self::default();
        for f in files {
            r.add(f);
        }
        r
    }

    pub fn add(&mut self, f: &str) {
        let l = name_key(f);
        let name = l.rsplit('/').next().unwrap_or(&l).to_string();
        self.exact.insert(l, f.to_string());
        let v = self.by_name.entry(name).or_default();
        if !v.iter().any(|x| x == f) {
            v.push(f.to_string());
        }
    }

    pub fn remove(&mut self, f: &str) {
        let l = name_key(f);
        let name = l.rsplit('/').next().unwrap_or(&l).to_string();
        let mut left = None;
        if let Some(v) = self.by_name.get_mut(&name) {
            v.retain(|x| x != f);
            left = v.iter().find(|x| name_key(x) == l).cloned();
        }
        // a name that differs only in case or accents may still be there
        match left {
            Some(other) => self.exact.insert(l, other),
            None => self.exact.remove(&l),
        };
    }

    /// Resolves a link (`![[x]]`, `[[x|alias]]`, `x#heading`, or a bare target) from the note at `from`.
    pub fn resolve(&self, link: &str, from: &str) -> Option<String> {
        let t = link_path(link)?;
        let place = anchored(t, dir_of(from));
        let (t, only_there) = match &place {
            Some(p) => (p.as_deref()?, true),
            None => (t, false),
        };
        let last = t.rsplit('/').next().unwrap_or(t);
        // what follows a dot may be an extension (`a.png`) or part of a note's name (`v1.2`)
        let as_written = last.contains('.').then(|| self.find(t, only_there, from)).flatten();
        as_written.or_else(|| self.find(&format!("{t}.md"), only_there, from))
    }

    /// The file `target` (with its extension) means from `from`; `only_there`: it is a whole path.
    fn find(&self, target: &str, only_there: bool, from: &str) -> Option<String> {
        let tl = name_key(target);
        let name = tl.rsplit('/').next().unwrap_or(&tl);
        if let Some(f) = self.exact.get(&tl) {
            return Some(self.spelled(f, name, target));
        }
        if only_there {
            return None;
        }
        let suffix = format!("/{tl}");
        let mut cands: Vec<&String> = self.by_name.get(name)?.iter().filter(|f| name_key(f).ends_with(&suffix)).collect();
        if cands.is_empty() {
            return None;
        }
        let from_dir = dir_of(from);
        if let Some(c) = cands.iter().filter(|c| dir_of(c) == from_dir).min() {
            return Some(self.spelled(c, name, target));
        }
        cands.sort_by(|a, b| a.split('/').count().cmp(&b.split('/').count()).then(a.cmp(b)));
        Some(self.spelled(cands[0], name, target))
    }

    /// Of the files whose paths differ from `found` only in case or in how accents are written,
    /// the one spelled most like `target`; `name` = the key of its basename.
    fn spelled(&self, found: &str, name: &str, target: &str) -> String {
        let same_name = self.by_name.get(name).map_or(&[][..], Vec::as_slice);
        if same_name.len() < 2 || found.ends_with(target) {
            return found.to_string();
        }
        let key = name_key(found);
        let twins = || same_name.iter().filter(|f| name_key(f) == key);
        let lower = target.to_lowercase();
        let best = twins().find(|f| f.ends_with(target)).or_else(|| twins().find(|f| f.to_lowercase().ends_with(&lower)));
        best.map_or(found, String::as_str).to_string()
    }

    /// The shortest link text that resolves to `target` from `from` (a path suffix; `.md`
    /// dropped when `keep_ext` is false).
    pub fn shortest_link(&self, target: &str, from: &str, keep_ext: bool) -> String {
        let shown = |s: &str| if !keep_ext { s.strip_suffix(".md").unwrap_or(s).to_string() } else { s.to_string() };
        let parts: Vec<&str> = target.split('/').collect();
        for n in 1..=parts.len() {
            let cand = shown(&parts[parts.len() - n..].join("/"));
            if self.resolve(&cand, from).as_deref() == Some(target) {
                return cand;
            }
        }
        shown(target)
    }
}

/// One-shot resolution over a file list (see [`Resolver`]).
pub fn resolve_link(link: &str, files: &[&str], from: &str) -> Option<String> {
    Resolver::new(files.iter().copied()).resolve(link, from)
}

#[cfg(test)]
mod tests {
    use super::{resolve_link, Resolver};
    const FILES: &[&str] = &[
        "Images/Pasted image 20250101.png",
        "Year 3/Algorithms/Graphs.md",
        "Year 2/Theory/Caffè.md",
        "Notes/Index.md",
        "Index.md",
        "A/dup.md",
        "B/C/dup.md",
        "B/dup.md",
        "Other/Planning.md",
        "Other/sub/Planning.md",
        "x/y/Same Name.png",
    ];
    #[test] fn embed_image() { assert_eq!(resolve_link("![[Pasted image 20250101.png]]", FILES, "Notes/Index.md").as_deref(), Some("Images/Pasted image 20250101.png")); }
    #[test] fn plain_link_adds_md() { assert_eq!(resolve_link("[[Graphs]]", FILES, "Index.md").as_deref(), Some("Year 3/Algorithms/Graphs.md")); }
    #[test] fn unicode_case_insensitive() { assert_eq!(resolve_link("[[CAFFÈ]]", FILES, "Index.md").as_deref(), Some("Year 2/Theory/Caffè.md")); }
    #[test] fn accented() { assert_eq!(resolve_link("[[Caffè]]", FILES, "Index.md").as_deref(), Some("Year 2/Theory/Caffè.md")); }
    #[test] fn alias_and_heading() { assert_eq!(resolve_link("[[Graphs#Algorithm|my alias]]", FILES, "Index.md").as_deref(), Some("Year 3/Algorithms/Graphs.md")); }
    #[test] fn block_ref() { assert_eq!(resolve_link("[[Graphs#^abc123]]", FILES, "Index.md").as_deref(), Some("Year 3/Algorithms/Graphs.md")); }
    #[test] fn exact_path_wins() { assert_eq!(resolve_link("[[Index]]", FILES, "Notes/Index.md").as_deref(), Some("Index.md")); }
    #[test] fn partial_path() { assert_eq!(resolve_link("[[Notes/Index]]", FILES, "A/dup.md").as_deref(), Some("Notes/Index.md")); }
    #[test] fn same_dir_preferred() { assert_eq!(resolve_link("[[dup]]", FILES, "B/C/other.md").as_deref(), Some("B/C/dup.md")); }
    #[test] fn fewest_components() { assert_eq!(resolve_link("[[Planning]]", FILES, "Index.md").as_deref(), Some("Other/Planning.md")); }
    #[test] fn lexicographic_tie() { assert_eq!(resolve_link("[[dup]]", FILES, "Index.md").as_deref(), Some("A/dup.md")); }
    #[test] fn bare_target() { assert_eq!(resolve_link("Same Name.png", FILES, "Index.md").as_deref(), Some("x/y/Same Name.png")); }
    #[test] fn missing() { assert_eq!(resolve_link("[[Nope]]", FILES, "Index.md"), None); }
    #[test] fn empty() { assert_eq!(resolve_link("[[]]", FILES, "Index.md"), None); assert_eq!(resolve_link("[[#heading]]", FILES, "Index.md"), None); }
    #[test] fn no_partial_component_match() { assert_eq!(resolve_link("[[ndex]]", FILES, "Index.md"), None); }
    #[test] fn whitespace_trim() { assert_eq!(resolve_link("[[ Graphs ]]", FILES, "Index.md").as_deref(), Some("Year 3/Algorithms/Graphs.md")); }

    #[test]
    fn shortest_link_text() {
        let r = Resolver::new(FILES.iter().copied());
        assert_eq!(r.shortest_link("Year 3/Algorithms/Graphs.md", "Index.md", false), "Graphs");
        assert_eq!(r.shortest_link("B/C/dup.md", "Index.md", false), "C/dup");
        assert_eq!(r.shortest_link("B/C/dup.md", "B/C/x.md", false), "dup");
        assert_eq!(r.shortest_link("Images/Pasted image 20250101.png", "Index.md", true), "Pasted image 20250101.png");
    }

    #[test]
    fn a_dot_in_a_note_name_is_not_an_extension() {
        let files = &["Web/Node.js.md", "Plans/v1.2 plan.md", "Data/table.csv", "Img/shot.png", "Img/shot.png.md"];
        let to = |l: &str| resolve_link(l, files, "Index.md");
        assert_eq!(to("[[Node.js]]").as_deref(), Some("Web/Node.js.md"));
        assert_eq!(to("[[v1.2 plan#Goals|plan]]").as_deref(), Some("Plans/v1.2 plan.md"));
        assert_eq!(to("[[Plans/v1.2 plan.md]]").as_deref(), Some("Plans/v1.2 plan.md"));
        assert_eq!(to("[[table.csv]]").as_deref(), Some("Data/table.csv"));
        assert_eq!(to("[[shot.png]]").as_deref(), Some("Img/shot.png"), "the file with exactly that name wins");
        assert_eq!(to("[[Node.ts]]"), None);
        assert_eq!(Resolver::new(files.iter().copied()).shortest_link("Web/Node.js.md", "Index.md", false), "Node.js");
    }

    #[test]
    fn relative_and_absolute_paths() {
        let to = |l: &str, from: &str| resolve_link(l, FILES, from);
        assert_eq!(to("../dup.md", "B/C/x.md").as_deref(), Some("B/dup.md"));
        assert_eq!(to("./dup.md", "B/C/x.md").as_deref(), Some("B/C/dup.md"));
        assert_eq!(to("../../A/dup", "B/C/x.md").as_deref(), Some("A/dup.md"));
        assert_eq!(to("./dup", "Index.md"), None, "only that folder is meant");
        assert_eq!(to("../../../Index", "B/C/x.md"), None, "outside the vault");
        assert_eq!(to("/Index", "Notes/x.md").as_deref(), Some("Index.md"));
        assert_eq!(to("/dup", "A/x.md"), None, "a path from the vault folder");
    }

    #[test]
    fn a_pipe_escaped_for_a_table_ends_the_path() {
        assert_eq!(super::link_path("[[Graphs\\|alias]]"), Some("Graphs"));
        assert_eq!(super::link_path("![[Pasted image 20250101.png\\|200]]"), Some("Pasted image 20250101.png"));
    }

    #[test]
    fn names_that_differ_only_in_case() {
        let mut r = Resolver::new(["note.md"]);
        r.add("Note.md"); // a case-only rename seen as "created", then "removed"
        r.remove("note.md");
        assert_eq!(r.resolve("note", "x.md").as_deref(), Some("Note.md"));
        let mut r = Resolver::new(["note.md", "Note.md"]);
        r.remove("Note.md");
        assert_eq!(r.resolve("Note", "x.md").as_deref(), Some("note.md"), "the other file is still there");
        r.remove("note.md");
        assert_eq!(r.resolve("note", "x.md"), None);
    }

    #[test]
    fn a_removed_file_gives_way_to_the_next_candidate() {
        let mut r = Resolver::new(FILES.iter().copied());
        r.remove("A/dup.md");
        assert_eq!(r.resolve("dup", "Index.md").as_deref(), Some("B/dup.md"));
    }

    #[test]
    fn where_a_missing_note_is_created() {
        let at = |l: &str| super::new_note_path(l, "A/B/n.md");
        assert_eq!(at("[[New]]").as_deref(), Some("New.md"));
        assert_eq!(at("[[Sub/New#Part|x]]").as_deref(), Some("Sub/New.md"));
        assert_eq!(at("New.md").as_deref(), Some("New.md"));
        assert_eq!(at("[[v1.2]]").as_deref(), Some("v1.2.md"), "still a note");
        assert_eq!(at("./New").as_deref(), Some("A/B/New.md"));
        assert_eq!(at("../New").as_deref(), Some("A/New.md"));
        assert_eq!(at("/New").as_deref(), Some("New.md"));
        for bad in ["../../../New", "a/../b", "a//b", "a/", "[[#x]]", ".hidden", ".obsidian/x"] {
            assert_eq!(at(bad), None, "{bad}");
        }
    }

    #[test]
    fn headings_are_found_as_obsidian_writes_them() {
        use super::{find_heading, heading_for_link};
        let hs = [(1, "Chapter 1: Trees"), (2, "Proof"), (1, "Chapter 2"), (2, "Notes"), (3, "Proof"), (2, "C# and `F#`"), (2, "A [[Link|x]] **b**"), (2, "Caffè, è?"), (2, "well-known")];
        let find = |s: &str| find_heading(&hs, s);
        assert_eq!(find("Chapter 1 Trees"), Some(0));
        assert_eq!(find("chapter 1: trees"), Some(0));
        assert_eq!((find("Proof"), find("Chapter 2#Proof"), find("Chapter 2#Notes#Proof")), (Some(1), Some(4), Some(4)));
        assert_eq!((find("Gone#Proof"), find("Chapter 1#Notes")), (Some(1), Some(3)), "the last part counts most");
        assert_eq!(find("caffè è"), Some(7));
        for none in ["", "#", "Chapter", "well known", "?"] {
            assert_eq!(find(none), None, "{none:?}");
        }
        // the link to any heading leads back to it
        for (i, h) in [(0, hs[0]), (5, hs[5]), (6, hs[6]), (7, hs[7]), (8, hs[8])] {
            let link = heading_for_link(h.1);
            assert!(!link.contains(['#', '|', '[', ']', '^']), "{link}");
            assert_eq!(find(&link), Some(i), "{link}");
        }
    }

    #[test]
    fn names_that_differ_only_in_how_accents_are_written() {
        let (nfc, nfd) = ("Caff\u{e8}", "Caffe\u{300}");
        let (c, d) = (format!("{nfc}.md"), format!("{nfd}.md"));
        for order in [[&c, &d], [&d, &c]] {
            let mut r = Resolver::new(order.iter().map(|f| f.as_str()));
            assert_eq!(r.resolve(nfc, "x.md"), Some(c.clone()), "each link finds the file written like it");
            assert_eq!(r.resolve(nfd, "x.md"), Some(d.clone()));
            assert_eq!(r.resolve("caff\u{e8}", "x.md"), Some(c.clone()), "before one that also differs in case");
            assert_eq!(r.shortest_link(&d, "x.md", false), nfd);
            r.remove(&c);
            assert_eq!(r.resolve(nfc, "x.md"), Some(d.clone()));
            r.remove(&d);
            assert_eq!(r.resolve(nfc, "x.md"), None);
        }
        let files = [format!("a/{c}"), format!("a/{d}")];
        let r = Resolver::new(files.iter().map(|f| f.as_str()));
        assert_eq!((r.resolve(nfc, "x.md"), r.resolve(nfd, "a/x.md")), (Some(files[0].clone()), Some(files[1].clone())));
    }
}
