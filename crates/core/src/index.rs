//! The vault index: per-note metadata (headings, links, block ids, tags, callouts), link
//! resolution, backlinks, and rename plans that keep links pointing at moved files.
//!
//! Pure data structure: the caller feeds it file contents (initial scan, watcher events,
//! saves). Concurrency stays with the caller (the app updates it on its main thread).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::file::read_text;
use crate::links::{encode_address, link_path, without_alias, Resolver};
use crate::markdown::callouts::{flatten, parse_quote};
use crate::markdown::inline::is_web_address;
use crate::markdown::{parse_blocks, parse_inline, BlockKind, Inline, InlineKind};
use crate::search::{self, Expr, FileHit, SearchDoc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingRef {
    pub level: u8,
    pub text: String,
    pub line: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRef {
    /// Link text without wrapper and alias, e.g. `note#heading` or `Pasted image 1.png`.
    pub target: String,
    pub embed: bool,
    /// Markdown `[t](url)` link rather than a wikilink.
    pub markdown: bool,
    /// Byte range of the whole link in the note.
    pub range: Range<usize>,
    /// Byte range of the path part (what a rename rewrites).
    pub path_range: Range<usize>,
    /// The quotation mark around the link when it is the value of a property.
    pub quote: Option<char>,
    pub line: usize,
    pub resolved: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutRef {
    pub kind: String,
    pub meta: String,
    pub title: String,
    pub line: usize,
    /// Last line of the callout (its body included).
    pub end_line: usize,
    pub depth: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteMeta {
    pub path: String,
    pub frontmatter: Option<String>,
    pub headings: Vec<HeadingRef>,
    pub links: Vec<LinkRef>,
    pub block_ids: Vec<(String, usize)>,
    pub tags: Vec<String>,
    pub callouts: Vec<CalloutRef>,
    pub words: usize,
}

fn line_of(text: &str, off: usize) -> usize {
    text[..off].matches('\n').count()
}

fn walk<'a>(v: &'a [Inline], f: &mut impl FnMut(&'a Inline)) {
    for n in v {
        f(n);
        walk(&n.children, f);
    }
}

/// Parses one note's metadata (links unresolved).
pub fn parse_note(path: &str, text: &str) -> NoteMeta {
    let mut m = NoteMeta { path: path.to_string(), ..Default::default() };
    for b in parse_blocks(text) {
        match &b.kind {
            BlockKind::Frontmatter => {
                let fm = &text[b.content.clone()];
                m.tags.extend(frontmatter_tags(fm));
                m.links.extend(property_links(text, b.content.clone()));
                m.frontmatter = Some(fm.to_string());
            }
            BlockKind::Code { .. } | BlockKind::MathBlock | BlockKind::Blank | BlockKind::Rule => {}
            kind => {
                if let BlockKind::Heading { level } = kind {
                    m.headings.push(HeadingRef { level: *level, text: text[b.content.clone()].trim().to_string(), line: line_of(text, b.range.start), offset: b.range.start });
                }
                if *kind == BlockKind::Quote {
                    for c in flatten(&parse_quote(text, b.range.clone())) {
                        m.callouts.push(CalloutRef { kind: c.kind.clone(), meta: c.meta.clone(), title: text[c.title.clone()].to_string(), line: line_of(text, c.header.start), end_line: line_of(text, c.range.end.saturating_sub(1).max(c.header.start)), depth: c.depth });
                    }
                }
                let inl = parse_inline(text, b.content.clone());
                walk(&inl, &mut |n| match n.kind {
                    InlineKind::WikiLink { embed } => {
                        let open = if embed { 3 } else { 2 };
                        let body = n.range.start + open..n.range.end - 2;
                        let raw = &text[body.clone()];
                        let target = without_alias(raw);
                        m.links.push(LinkRef {
                            target: target.to_string(),
                            embed,
                            markdown: false,
                            range: n.range.clone(),
                            path_range: body.start..body.start + target.find('#').unwrap_or(target.len()),
                            quote: None,
                            line: line_of(text, n.range.start),
                            resolved: None,
                        });
                    }
                    InlineKind::Link | InlineKind::Image => {
                        let url = n.link_target(text);
                        if !url.is_empty() && !is_web_address(&url) && !url.starts_with('#') {
                            let at = n.address(text);
                            let raw = &text[at.clone()];
                            m.links.push(LinkRef {
                                target: url.into_owned(),
                                embed: n.kind == InlineKind::Image,
                                markdown: true,
                                range: n.range.clone(),
                                path_range: at.start..at.start + raw.find('#').unwrap_or(raw.len()),
                                quote: None,
                                line: line_of(text, n.range.start),
                                resolved: None,
                            });
                        }
                    }
                    InlineKind::BlockId => m.block_ids.push((text[n.range.start + 1..n.range.end].to_string(), line_of(text, n.range.start))),
                    InlineKind::Tag => m.tags.push(text[n.range.start + 1..n.range.end].to_string()),
                    _ => {}
                });
                m.words += text[b.content.clone()].split_whitespace().count();
            }
        }
    }
    m
}

/// The links in the properties of a note (`content` = its frontmatter without the `---` lines).
/// As in Obsidian, a property is a link when the link is the whole value, in quotes: `"[[Note]]"`.
fn property_links(text: &str, content: Range<usize>) -> Vec<LinkRef> {
    let mut out = Vec::new();
    // the indentation of a property whose text is on the lines below it (`|` or `>`)
    let mut block: Option<usize> = None;
    let mut start = content.start;
    for (i, line) in text[content.clone()].split('\n').enumerate() {
        let at = start;
        start += line.len() + 1;
        let mut rest = line.trim_start();
        let indent = line.len() - rest.len();
        if rest.is_empty() || block.is_some_and(|b| indent > b) {
            continue;
        }
        block = None;
        while let Some(r) = rest.strip_prefix("- ") {
            rest = r.trim_start();
        }
        rest = after_key(rest);
        if rest.starts_with(['|', '>']) {
            block = Some(indent);
            continue;
        }
        let mut pos = at + line.len() - rest.len();
        let list = rest.starts_with('[');
        if list {
            (rest, pos) = (&rest[1..], pos + 1);
        }
        // the value, or each value of a `[a, b]` list, which can go on over several lines
        loop {
            let blank = rest.len() - rest.trim_start().len();
            (rest, pos) = (&rest[blank..], pos + blank);
            let len = match quoted_len(rest) {
                Some(n) => {
                    let after = rest[n..].trim_start();
                    let ends = after.is_empty() || after.starts_with(['#', ',', ']']);
                    out.extend(property_link(rest, n, pos, i + 1).filter(|_| ends));
                    n
                }
                None => 0,
            };
            match rest[len..].find(',') {
                Some(c) if list || len > 0 => (rest, pos) = (&rest[len + c + 1..], pos + len + c + 1),
                _ => break,
            }
        }
    }
    out
}

/// The value on a line of YAML: what follows `name: `, or the whole line without one.
fn after_key(s: &str) -> &str {
    let from = quoted_len(s).unwrap_or(0);
    if from == 0 && s.starts_with(['[', '{', '#', '"', '\'']) {
        return s;
    }
    match s[from..].find(": ") {
        Some(i) if from == 0 || s[from..from + i].trim().is_empty() => s[from + i + 2..].trim_start(),
        _ => s,
    }
}

/// The length of the quoted YAML text that `s` starts with, quotes included.
pub(crate) fn quoted_len(s: &str) -> Option<usize> {
    let quote = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let mut chars = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        if c == quote {
            if quote == '"' || chars.peek().is_none_or(|n| n.1 != quote) {
                return Some(i + 1);
            }
            chars.next();
        } else if c == '\\' && quote == '"' {
            chars.next();
        }
    }
    None
}

/// The link that the quoted text of `len` bytes at the start of `s` consists of, if it is one;
/// `at` = where `s` is in the note.
fn property_link(s: &str, len: usize, at: usize, line: usize) -> Option<LinkRef> {
    let quote = s.chars().next()?;
    let raw = s[1..len - 1].strip_prefix("[[")?.strip_suffix("]]")?;
    if raw.contains("[[") || raw.contains("]]") {
        return None;
    }
    let target = without_alias(raw);
    let body = at + 3;
    (!target.trim().is_empty()).then(|| LinkRef {
        target: without_quoting(target, quote),
        embed: false,
        markdown: false,
        range: at + 1..at + len - 1,
        path_range: body..body + target.find('#').unwrap_or(target.len()),
        quote: Some(quote),
        line,
        resolved: None,
    })
}

/// Quoted YAML text as it reads.
fn without_quoting(s: &str, quote: char) -> String {
    if quote == '\'' {
        return s.replace("''", "'");
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next().unwrap_or(c) } else { c });
    }
    out
}

/// `s` as it is written inside quoted YAML text.
pub(crate) fn in_quotes(s: &str, quote: char) -> String {
    if quote == '"' { s.replace('\\', "\\\\").replace('"', "\\\"") } else { s.replace('\'', "''") }
}

/// Tags listed in YAML frontmatter (`tags:` or `tag:`), as Obsidian reads them:
/// `tags: [a, b]`, `tags: a, b`, `tags: a b`, or a `- a` list on the following lines.
pub fn frontmatter_tags(fm: &str) -> Vec<String> {
    frontmatter_list(fm, &["tags", "tag"]).into_iter().map(|t| t.trim_start_matches('#').to_string()).filter(|t| !t.is_empty()).collect()
}

/// The values of a list property (any of `keys`) in YAML frontmatter, in the same forms as
/// [`frontmatter_tags`].
pub fn frontmatter_list(fm: &str, keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_list = false;
    let clean = |t: &str| t.trim().trim_matches(['"', '\'']).to_string();
    for line in fm.lines() {
        if in_list {
            if let Some(item) = line.trim_start().strip_prefix("- ") {
                let t = clean(item);
                if !t.is_empty() {
                    out.push(t);
                }
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            in_list = false;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        if !keys.contains(&key.trim()) || line.starts_with([' ', '\t']) {
            continue;
        }
        let value = value.trim().trim_start_matches('[').trim_end_matches(']');
        if value.is_empty() {
            in_list = true;
            continue;
        }
        out.extend(value.split([',', ' ']).map(clean).filter(|t| !t.is_empty()));
    }
    out
}

/// The properties in YAML frontmatter, in order, each with its values: none for an empty
/// property, several for a list. None if any of it goes beyond `name: value` and plain lists
/// (nested maps, comments, multi-line text), so that nothing is silently left out.
pub fn properties(fm: &str) -> Option<Vec<(String, Vec<String>)>> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut in_list = false;
    for line in fm.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            let item = item.trim();
            let (_, values) = out.last_mut().filter(|_| in_list)?;
            values.push(scalar(item)?);
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return None;
        }
        let (key, value) = line.split_once(':')?;
        if key.is_empty() || key.starts_with(['#', '-', '?', '{', '[']) || !(value.is_empty() || value.starts_with(' ')) {
            return None;
        }
        let value = value.trim();
        in_list = value.is_empty();
        let values = if value.is_empty() {
            Vec::new()
        } else if value.starts_with("[[") {
            vec![value.to_string()]
        } else if let Some(list) = value.strip_prefix('[') {
            let list = list.strip_suffix(']')?;
            split_list(list).into_iter().map(str::trim).filter(|v| !v.is_empty()).map(scalar).collect::<Option<_>>()?
        } else {
            vec![scalar(value)?]
        };
        out.push((key.trim().to_string(), values));
    }
    Some(out)
}

/// A YAML value without its quotes; None if it isn't plain text.
pub(crate) fn scalar(v: &str) -> Option<String> {
    for q in ['"', '\''] {
        if let Some(rest) = v.strip_prefix(q) {
            return rest.strip_suffix(q).filter(|t| !t.contains(q)).map(str::to_string);
        }
    }
    (!v.starts_with(['|', '>', '{', '&', '*', '!', '#']) && !v.contains(": ") && !v.contains(" #")).then(|| v.to_string())
}

/// Splits at the commas outside quotes.
pub(crate) fn split_list(list: &str) -> Vec<&str> {
    let mut quote = None;
    list.split(move |c| match quote {
        Some(q) => {
            if c == q {
                quote = None;
            }
            false
        }
        None => {
            if c == '"' || c == '\'' {
                quote = Some(c);
            }
            c == ','
        }
    })
    .collect()
}

/// The note's `cssclasses` (and the older `cssclass`), from its frontmatter.
pub fn cssclasses(text: &str) -> Vec<String> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(body) = t.strip_prefix("---\n").or_else(|| t.strip_prefix("---\r\n")) else { return Vec::new() };
    let end = body.find("\n---").map(|i| i + 1).unwrap_or(0);
    if end == 0 && !body.starts_with("---") {
        return Vec::new();
    }
    frontmatter_list(&body[..end], &["cssclasses", "cssclass"])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backlink {
    pub source: String,
    /// Index into the source note's `links`.
    pub link: usize,
}

/// Edits to one note's text (byte ranges in its current text, non-overlapping, ascending).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEdit {
    pub note: String,
    pub edits: Vec<(Range<usize>, String)>,
}

pub fn is_note(rel: &str) -> bool {
    rel.to_lowercase().ends_with(".md")
}

pub fn is_sync_conflict(rel: &str) -> bool {
    rel.contains(".sync-conflict-")
}

fn hidden(rel: &str) -> bool {
    rel.split('/').any(|c| c.starts_with('.'))
}

#[derive(Clone, Debug, Default)]
pub struct VaultIndex {
    pub root: PathBuf,
    files: BTreeSet<String>,
    resolver: Resolver,
    notes: HashMap<String, NoteMeta>,
    backlinks: HashMap<String, Vec<Backlink>>,
    /// Note texts for full-text search (kept folded, see `search::fold`).
    docs: HashMap<String, SearchDoc>,
    /// Bumped on every change, so views can cache what they derive from the index.
    generation: u64,
}

impl VaultIndex {
    /// Scans the vault folder and indexes every note (dot-folders such as `.obsidian` skipped).
    pub fn build(root: &Path) -> Self {
        let mut files = Vec::new();
        fn rec(root: &Path, d: &Path, out: &mut Vec<String>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let p = e.path();
                if p.is_dir() {
                    rec(root, &p, out);
                } else if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        rec(root, root, &mut files);
        let mut idx = Self { root: root.to_path_buf(), ..Default::default() };
        for f in &files {
            idx.files.insert(f.clone());
            idx.resolver.add(f);
        }
        for f in &files {
            if is_note(f) {
                if let Ok(text) = read_text(&root.join(f)) {
                    idx.put_note(f, &text);
                }
            }
        }
        idx.resolve_all();
        idx
    }

    /// Resolves a link from `from`; `[[#heading]]` / `[[#^id]]` (empty path) is the note itself.
    fn resolve_in(resolver: &Resolver, target: &str, from: &str) -> Option<String> {
        if link_path(target).is_none() {
            return target.trim_start().starts_with('#').then(|| from.to_string());
        }
        resolver.resolve(target, from)
    }

    /// Stores a note's metadata and search text; true if its metadata changed.
    fn put_note(&mut self, rel: &str, text: &str) -> bool {
        let meta = parse_note(rel, text);
        let changed = self.notes.get(rel) != Some(&meta);
        self.docs.insert(rel.to_string(), SearchDoc::new(rel, text, meta.tags.clone()));
        self.notes.insert(rel.to_string(), meta);
        self.bump();
        changed
    }

    fn drop_note(&mut self, rel: &str) {
        self.notes.remove(rel);
        self.docs.remove(rel);
        self.bump();
    }

    /// A new generation, unique in this process (a rebuilt index never repeats an old one,
    /// so caches keyed by it can't be fooled).
    fn bump(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.generation = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Changes whenever anything in the index changes.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Full-text search over every note (see [`crate::search`]).
    pub fn search(&self, q: &Expr) -> Vec<FileHit> {
        let docs: Vec<&SearchDoc> = self.docs.values().collect();
        search::search(q, &docs)
    }

    /// [`Self::search`] with match-case / whole-word / regex options.
    pub fn search_with(&self, q: &Expr, o: &search::SearchOptions) -> Result<Vec<FileHit>, String> {
        let docs: Vec<&SearchDoc> = self.docs.values().collect();
        search::search_with(q, &docs, o)
    }

    /// A note's text as last indexed (its saved content).
    pub fn text(&self, rel: &str) -> Option<&str> {
        self.docs.get(rel).map(|d| d.text.as_str())
    }

    /// Every tag in the vault (as first written, case-insensitively merged) with the number of
    /// occurrences, sorted by name.
    pub fn tags(&self) -> Vec<(String, usize)> {
        let mut by_key: std::collections::BTreeMap<String, (String, usize)> = Default::default();
        for n in self.notes.values() {
            for t in &n.tags {
                let e = by_key.entry(search::fold(t)).or_insert_with(|| (t.clone(), 0));
                e.1 += 1;
            }
        }
        by_key.into_values().collect()
    }

    fn resolve_all(&mut self) {
        self.bump();
        let resolver = &self.resolver;
        self.backlinks.clear();
        for (path, n) in self.notes.iter_mut() {
            for (i, l) in n.links.iter_mut().enumerate() {
                l.resolved = Self::resolve_in(resolver, &l.target, path);
                if let Some(t) = &l.resolved {
                    self.backlinks.entry(t.clone()).or_default().push(Backlink { source: path.clone(), link: i });
                }
            }
        }
        for v in self.backlinks.values_mut() {
            v.sort_by(|a, b| a.source.cmp(&b.source).then(a.link.cmp(&b.link)));
        }
    }

    pub fn files(&self) -> impl Iterator<Item = &String> {
        self.files.iter()
    }
    pub fn contains(&self, rel: &str) -> bool {
        self.files.contains(rel)
    }
    pub fn note(&self, rel: &str) -> Option<&NoteMeta> {
        self.notes.get(rel)
    }
    pub fn notes(&self) -> impl Iterator<Item = &NoteMeta> {
        self.notes.values()
    }
    /// Shortest link text resolving to `target` (vault path) from the note `from`.
    pub fn shortest_link(&self, target: &str, from: &str) -> String {
        self.resolver.shortest_link(target, from, !is_note(target))
    }

    pub fn resolve(&self, link: &str, from: &str) -> Option<String> {
        Self::resolve_in(&self.resolver, link, from)
    }
    pub fn backlinks(&self, rel: &str) -> &[Backlink] {
        self.backlinks.get(rel).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn relative(&self, p: &Path) -> Option<String> {
        p.strip_prefix(&self.root).ok().map(|r| r.to_string_lossy().replace('\\', "/"))
    }

    /// A note was created or changed (text = its current content).
    pub fn upsert_note(&mut self, rel: &str, text: &str) {
        let new_file = self.files.insert(rel.to_string());
        if new_file {
            self.resolver.add(rel);
        }
        self.put_note(rel, text);
        // a new file can change how other links resolve; otherwise only this note's links changed
        self.resolve_all();
    }

    /// A non-note file appeared (image, pdf…).
    pub fn add_file(&mut self, rel: &str) {
        if self.files.insert(rel.to_string()) {
            self.resolver.add(rel);
            self.resolve_all();
        }
    }

    pub fn remove_file(&mut self, rel: &str) {
        if self.files.remove(rel) {
            self.resolver.remove(rel);
            self.drop_note(rel);
            self.resolve_all();
        }
    }

    /// Applies a watcher event for `rel`: re-reads the file from disk, or removes it if gone.
    pub fn refresh(&mut self, rel: &str) {
        self.refresh_batch(&[rel.to_string()]);
    }

    /// Applies a batch of watcher events with a single link-resolution pass at the end.
    /// A folder path indexes only that folder's contents (a folder moved in), never the vault.
    pub fn refresh_batch(&mut self, rels: &[String]) {
        let mut touched = false;
        for rel in rels {
            if hidden(rel) {
                continue;
            }
            let p = self.root.join(rel);
            if p.is_file() {
                touched |= self.load_file(rel);
            } else if p.is_dir() {
                let mut inside = Vec::new();
                fn rec(root: &Path, d: &Path, out: &mut Vec<String>) {
                    let Ok(rd) = std::fs::read_dir(d) else { return };
                    for e in rd.flatten() {
                        if e.file_name().to_string_lossy().starts_with('.') {
                            continue;
                        }
                        let p = e.path();
                        if p.is_dir() {
                            rec(root, &p, out);
                        } else if let Ok(r) = p.strip_prefix(root) {
                            out.push(r.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
                rec(&self.root, &p, &mut inside);
                for f in inside {
                    if !self.files.contains(&f) {
                        touched |= self.load_file(&f);
                    }
                }
            } else {
                let prefix = format!("{rel}/");
                let gone: Vec<String> = self.files.iter().filter(|f| *f == rel || f.starts_with(&prefix)).cloned().collect();
                for f in gone {
                    self.files.remove(&f);
                    self.resolver.remove(&f);
                    self.drop_note(&f);
                    touched = true;
                }
            }
        }
        if touched {
            self.resolve_all();
        }
    }

    /// (Re)reads one existing file into the index; no resolution pass. Returns whether anything changed.
    fn load_file(&mut self, rel: &str) -> bool {
        let new_file = self.files.insert(rel.to_string());
        if new_file {
            self.resolver.add(rel);
        }
        if is_note(rel) {
            match read_text(&self.root.join(rel)) {
                Ok(text) => self.put_note(rel, &text) || new_file,
                Err(_) => new_file,
            }
        } else {
            true
        }
    }

    /// Link edits needed when files move (`moves`: old -> new vault paths, files not folders).
    /// Every link whose target would change is rewritten to the shortest text that resolves to
    /// the moved target from its note's new location; `#subpath` and `|alias` are kept.
    /// Notes are identified by their path *after* the move.
    pub fn rename_plan(&self, moves: &[(String, String)]) -> Vec<NoteEdit> {
        self.link_plan(moves, false)
    }

    /// Link edits for merging note `src` into `dst` (note composer): every link to `src` is
    /// made to point at `dst`, keeping headings, block ids and aliases. Edits are reported by
    /// each note's current path (`src`'s own edits under `src`).
    pub fn merge_plan(&self, src: &str, dst: &str) -> Vec<NoteEdit> {
        self.link_plan(&[(src.to_string(), dst.to_string())], true)
    }

    /// [`Self::rename_plan`] for the notes as they are on disk: those another app has changed
    /// since they were indexed are read again first, or the edits would land in the wrong places.
    pub fn current_rename_plan(&mut self, moves: &[(String, String)]) -> Vec<NoteEdit> {
        let before = |p: &str| moves.iter().find(|(_, n)| n == p).map_or(p, |(o, _)| o).to_string();
        let plan = self.rename_plan(moves);
        if self.read_changed(plan.iter().map(|e| before(&e.note))) { self.rename_plan(moves) } else { plan }
    }

    /// [`Self::merge_plan`] for the notes as they are on disk, as [`Self::current_rename_plan`].
    pub fn current_merge_plan(&mut self, src: &str, dst: &str) -> Vec<NoteEdit> {
        let plan = self.merge_plan(src, dst);
        if self.read_changed(plan.iter().map(|e| e.note.clone())) { self.merge_plan(src, dst) } else { plan }
    }

    /// Reads those of `notes` again whose text on disk isn't the indexed one; true if any.
    fn read_changed(&mut self, notes: impl Iterator<Item = String>) -> bool {
        let changed: Vec<String> = notes.filter(|n| read_text(&self.root.join(n)).ok().as_deref() != self.text(n)).collect();
        self.refresh_batch(&changed);
        !changed.is_empty()
    }

    fn link_plan(&self, moves: &[(String, String)], by_current_path: bool) -> Vec<NoteEdit> {
        let map = |p: &str| moves.iter().find(|(o, _)| o == p).map(|(_, n)| n.clone()).unwrap_or_else(|| p.to_string());
        let mut after = self.resolver.clone();
        for (o, n) in moves {
            after.remove(o);
            after.add(n);
        }
        let mut out = Vec::new();
        let mut paths: Vec<&String> = self.notes.keys().collect();
        paths.sort();
        for path in paths {
            let note = &self.notes[path];
            let new_path = map(path);
            let mut edits = Vec::new();
            for l in &note.links {
                let Some(old_target) = &l.resolved else { continue };
                let want = map(old_target);
                // still points at the (possibly moved) target: leave the text alone
                if Self::resolve_in(&after, &l.target, &new_path).as_deref() == Some(want.as_str()) {
                    continue;
                }
                let old_path_text = link_path(&l.target).unwrap_or("");
                let keep_ext = is_note(old_path_text) || !is_note(&want);
                let text = if l.markdown {
                    encode_address(&want)
                } else {
                    after.shortest_link(&want, &new_path, keep_ext)
                };
                let text = l.quote.map_or(text.clone(), |q| in_quotes(&text, q));
                edits.push((l.path_range.clone(), text));
            }
            if !edits.is_empty() {
                out.push(NoteEdit { note: if by_current_path { path.clone() } else { new_path }, edits });
            }
        }
        out
    }
}

/// Applies non-overlapping ascending edits to a text.
pub fn apply_edits(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for (r, t) in edits {
        out.push_str(&text[pos..r.start]);
        out.push_str(t);
        pos = r.end;
    }
    out.push_str(&text[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(files: &[(&str, &str)]) -> (PathBuf, VaultIndex) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ol-index-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (p, t) in files {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        let idx = VaultIndex::build(&root);
        (root, idx)
    }

    #[test]
    fn metadata_links_and_backlinks() {
        let (root, idx) = vault(&[
            ("A.md", "---\ncssclasses: Plain\n---\n# Title\nsee [[B#Sec|here]] and ![[img.png]] and [[Missing]] #tag\n> [!thm|x=1] Theorem\n> testo ^blk\n"),
            ("sub/B.md", "## Sec\n[[A]]"),
            ("Images/img.png", ""),
        ]);
        let a = idx.note("A.md").unwrap();
        assert_eq!(a.frontmatter.as_deref(), Some("cssclasses: Plain"));
        assert_eq!(a.headings[0].text, "Title");
        let r: Vec<_> = a.links.iter().map(|l| (l.target.as_str(), l.resolved.as_deref())).collect();
        assert_eq!(r, vec![("B#Sec", Some("sub/B.md")), ("img.png", Some("Images/img.png")), ("Missing", None)]);
        assert_eq!(a.tags, vec!["tag"]);
        assert_eq!(a.block_ids, vec![("blk".to_string(), 6)]);
        assert_eq!((a.callouts[0].kind.as_str(), a.callouts[0].meta.as_str(), a.callouts[0].title.as_str()), ("thm", "x=1", "Theorem"));
        assert_eq!(idx.backlinks("sub/B.md"), &[Backlink { source: "A.md".into(), link: 0 }]);
        assert_eq!(idx.backlinks("A.md")[0].source, "sub/B.md");
        assert_eq!(idx.resolve("#^blk", "A.md").as_deref(), Some("A.md"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rename_keeps_subpath_alias_and_uses_shortest_path() {
        let (root, idx) = vault(&[
            ("A.md", "[[B#Sec|here]] ![[img.png]] [[B]] [[B#^lem1]]"),
            ("sub/B.md", "x"),
            ("other/B2.md", ""),
            ("Images/img.png", ""),
        ]);
        let plan = idx.rename_plan(&[("sub/B.md".into(), "sub/New name.md".into())]);
        assert_eq!(plan.len(), 1);
        let a = std::fs::read_to_string(root.join("A.md")).unwrap();
        assert_eq!(apply_edits(&a, &plan[0].edits), "[[New name#Sec|here]] ![[img.png]] [[New name]] [[New name#^lem1]]", "references keep their block id");
        // a move that creates a name clash needs a longer path
        let (root2, idx2) = vault(&[("A.md", "[[B]]"), ("x/B.md", ""), ("y/C.md", "")]);
        let plan = idx2.rename_plan(&[("y/C.md".into(), "B.md".into()), ("x/B.md".into(), "x/B.md".into())]);
        // root-level B.md now wins "B" (exact path), so A's link to x/B.md must become "x/B"
        let a = std::fs::read_to_string(root2.join("A.md")).unwrap();
        assert_eq!(apply_edits(&a, &plan[0].edits), "[[x/B]]");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn image_rename_keeps_extension_and_unrelated_links_untouched() {
        let (root, idx) = vault(&[("A.md", "![[a.png]] [[C]]"), ("Images/a.png", ""), ("C.md", "")]);
        let plan = idx.rename_plan(&[("Images/a.png".into(), "Images/b.png".into())]);
        let a = std::fs::read_to_string(root.join("A.md")).unwrap();
        assert_eq!(apply_edits(&a, &plan[0].edits), "![[b.png]] [[C]]");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn frontmatter_tags_and_search() {
        assert_eq!(frontmatter_tags("tags: [work, \"#exam\"]\ncssclasses: x"), vec!["work", "exam"]);
        assert_eq!(frontmatter_tags("tags:\n  - a/b\n  - c\naliases: x"), vec!["a/b", "c"]);
        assert_eq!(frontmatter_tags("tag: a, b"), vec!["a", "b"]);
        assert!(frontmatter_tags("cssclasses: Plain").is_empty());
        let (root, mut idx) = vault(&[("A.md", "---\ntags: [course]\n---\nGraphs #Course and trees"), ("B.md", "graphs")]);
        assert_eq!(idx.tags(), vec![("course".to_string(), 2)]);
        let q = crate::search::parse_query("graphs tag:course").unwrap();
        assert_eq!(idx.search(&q).iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), vec!["A.md"]);
        let g = idx.generation();
        std::fs::write(root.join("B.md"), "graphs #course").unwrap();
        idx.refresh("B.md");
        assert!(idx.generation() > g);
        assert_eq!(idx.search(&q).len(), 2, "search sees the new text");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn incremental_updates() {
        let (root, mut idx) = vault(&[("A.md", "[[New]]")]);
        assert_eq!(idx.note("A.md").unwrap().links[0].resolved, None);
        std::fs::write(root.join("New.md"), "").unwrap();
        idx.refresh("New.md");
        assert_eq!(idx.note("A.md").unwrap().links[0].resolved.as_deref(), Some("New.md"));
        std::fs::remove_file(root.join("New.md")).unwrap();
        idx.refresh("New.md");
        assert_eq!(idx.note("A.md").unwrap().links[0].resolved, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn merge_points_links_at_the_target() {
        let dir = std::env::temp_dir().join(format!("ol-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("x")).unwrap();
        std::fs::write(dir.join("x/Src.md"), "# H\nsee [[#H]] and [[Src#H]]\n").unwrap();
        std::fs::write(dir.join("Dst.md"), "dst [[Src|alias]]\n").unwrap();
        std::fs::write(dir.join("Other.md"), "[[Src#^b1]] ![[Src]] [[Dst]]\n").unwrap();
        let ix = VaultIndex::build(&dir);
        let plan = ix.merge_plan("x/Src.md", "Dst.md");
        let get = |n: &str| plan.iter().find(|e| e.note == n).map(|e| apply_edits(ix.text(n).unwrap(), &e.edits));
        assert_eq!(get("x/Src.md").as_deref(), Some("# H\nsee [[#H]] and [[Dst#H]]\n"));
        assert_eq!(get("Dst.md").as_deref(), Some("dst [[Dst|alias]]\n"));
        assert_eq!(get("Other.md").as_deref(), Some("[[Dst#^b1]] ![[Dst]] [[Dst]]\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn properties_of_plain_frontmatter() {
        let p = |t: &str| properties(t).map(|v| v.into_iter().map(|(k, v)| (k, v.join("|"))).collect::<Vec<_>>());
        let of = |v: &[(&str, &str)]| Some(v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>());
        assert_eq!(p("tags: [a, \"b, c\"]\ndue: 2026-12-22\nsource: \"[[Note]]\"\r\n"), of(&[("tags", "a|b, c"), ("due", "2026-12-22"), ("source", "[[Note]]")]));
        assert_eq!(p("aliases:\n  - One\n- Two\n\nempty:"), of(&[("aliases", "One|Two"), ("empty", "")]));
        assert_eq!(p("url: https://example.org/a:b"), of(&[("url", "https://example.org/a:b")]));
        assert_eq!(p(""), of(&[]));
        for complex in ["a:\n  b: c", "# note\na: b", "a: |\n  text", "a: {b: c}", "- a", "a: b # note", "text", "a: 'it''s'"] {
            assert_eq!(p(complex), None, "{complex}");
        }
    }

    #[test]
    fn css_classes_from_frontmatter() {
        assert_eq!(cssclasses("---\ncssclasses: Plain\n---\n# x"), ["Plain"]);
        assert_eq!(cssclasses("---\ntitle: a\ncssclasses: [wide, \"Plain\"]\n---\n"), ["wide", "Plain"]);
        assert_eq!(cssclasses("---\ncssclasses:\n  - a\n  - b\ntags: x\n---\n"), ["a", "b"]);
        assert_eq!(cssclasses("---\ncssclass: old\n---\n"), ["old"]);
        assert!(cssclasses("# no frontmatter\ncssclasses: x").is_empty());
        assert!(cssclasses("---\ncssclasses: x\n").is_empty(), "unclosed");
    }

    /// The note `rel` after `plan`.
    fn after(idx: &VaultIndex, plan: &[NoteEdit], rel: &str) -> String {
        let text = idx.text(rel).unwrap();
        plan.iter().find(|e| e.note == rel).map_or(text.to_string(), |e| apply_edits(text, &e.edits))
    }

    #[test]
    fn links_in_table_cells_escape_their_pipe() {
        let (root, idx) = vault(&[("A.md", "| a | b |\n|---|---|\n| [[B\\|x]] | ![[i.png\\|200]] |\n"), ("sub/B.md", ""), ("i.png", "")]);
        let l = &idx.note("A.md").unwrap().links;
        assert_eq!(l.iter().map(|l| (l.target.as_str(), l.resolved.as_deref())).collect::<Vec<_>>(), [("B", Some("sub/B.md")), ("i.png", Some("i.png"))]);
        assert_eq!(idx.backlinks("sub/B.md").len(), 1);
        let plan = idx.rename_plan(&[("sub/B.md".into(), "sub/C.md".into())]);
        assert_eq!(after(&idx, &plan, "A.md"), "| a | b |\n|---|---|\n| [[C\\|x]] | ![[i.png\\|200]] |\n", "the pipe stays escaped");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn renaming_a_note_with_a_dot_in_its_name() {
        let (root, idx) = vault(&[("A.md", "[[Node.js]] [[Node.js#Setup|js]] [[Node.js.md]]"), ("Node.js.md", "")]);
        let to = |n: &str| after(&idx, &idx.rename_plan(&[("Node.js.md".into(), n.into())]), "A.md");
        assert_eq!(to("Deno.md"), "[[Deno]] [[Deno#Setup|js]] [[Deno.md]]", "only a written .md stays");
        assert_eq!(to("v1.2.md"), "[[v1.2]] [[v1.2#Setup|js]] [[v1.2.md]]");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn markdown_links_with_encoded_paths_and_parentheses() {
        let text = "[a](My%20note.md) [b](Caff%C3%A8.md#Sez) [c](Copy%20(1).md) ![d](<my pic.png> \"title\") [e](100%.md) [f](https://x.y/a%20b)";
        let (root, idx) = vault(&[("A.md", text), ("My note.md", ""), ("Caffè.md", ""), ("Copy (1).md", ""), ("my pic.png", ""), ("100%.md", "")]);
        let l: Vec<_> = idx.note("A.md").unwrap().links.iter().map(|l| (l.target.as_str(), l.resolved.as_deref())).collect();
        assert_eq!(l, [("My note.md", Some("My note.md")), ("Caffè.md#Sez", Some("Caffè.md")), ("Copy (1).md", Some("Copy (1).md")), ("my pic.png", Some("my pic.png")), ("100%.md", Some("100%.md"))]);
        // the new address reads back as the new name
        for new in ["Other note.md", "a) b.md", "50% (x).md", "sub/x y.md"] {
            let moved = after(&idx, &idx.rename_plan(&[("My note.md".into(), new.into())]), "A.md");
            assert_eq!(parse_note("A.md", &moved).links[0].target, new, "{moved}");
            let moved = after(&idx, &idx.rename_plan(&[("Caffè.md".into(), new.into())]), "A.md");
            assert_eq!(parse_note("A.md", &moved).links[1].target, format!("{new}#Sez"), "{moved}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn moving_a_folder_keeps_links_inside_and_into_it() {
        let (root, idx) = vault(&[
            ("P/A.md", "[[B]] [[P/B|b]] [r](../Out.md) ![[pic.png]]"),
            ("P/B.md", "[[A#H]]"),
            ("P/pic.png", ""),
            ("Out.md", "[[P/A]] [m](P/B.md)"),
        ]);
        let moves: Vec<(String, String)> = ["A.md", "B.md", "pic.png"].iter().map(|f| (format!("P/{f}"), format!("Old/P2/{f}"))).collect();
        let plan = idx.rename_plan(&moves);
        let edited = |note: &str, old: &str| plan.iter().find(|e| e.note == note).map(|e| apply_edits(idx.text(old).unwrap(), &e.edits));
        assert_eq!(edited("Old/P2/A.md", "P/A.md").as_deref(), Some("[[B]] [[B|b]] [r](Out.md) ![[pic.png]]"));
        assert_eq!(edited("Old/P2/B.md", "P/B.md"), None, "the short link still works");
        assert_eq!(edited("Out.md", "Out.md").as_deref(), Some("[[A]] [m](Old/P2/B.md)"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn case_only_renames_keep_their_links() {
        let (root, mut idx) = vault(&[("A.md", "[[note]]"), ("note.md", "")]);
        std::fs::rename(root.join("note.md"), root.join("tmp")).unwrap();
        std::fs::rename(root.join("tmp"), root.join("Note.md")).unwrap();
        idx.refresh_batch(&["Note.md".into(), "note.md".into()]);
        // where the file system ignores case both names exist, and either is right
        let to = idx.note("A.md").unwrap().links[0].resolved.clone();
        assert!(to.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("note.md")), "{to:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn links_in_code_math_and_comments_are_not_links() {
        let m = parse_note("A.md", "`[[a]]` $[[b]]$ %%[[c]]%% \\[[d]] [[]] [[e\n]]\n```\n[[f]]\n```\n$$\n[[g]]\n$$\n[[h]]\n");
        assert_eq!(m.links.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["h"]);
        assert_eq!(m.links[0].line, 8);
    }

    #[test]
    fn windows_line_endings_leave_no_trace_in_the_metadata() {
        let m = parse_note("A.md", "---\r\ntags: [x]\r\n---\r\n# Title\r\n\r\ntext [[B]] #t\r\nx ^id\r\n> [!note] Head\r\n> body\r\n");
        assert_eq!((m.headings[0].text.as_str(), m.links[0].target.as_str()), ("Title", "B"));
        assert_eq!((m.tags, m.block_ids), (vec!["x".to_string(), "t".into()], vec![("id".to_string(), 6)]));
        assert_eq!((m.callouts[0].title.as_str(), m.callouts[0].line, m.callouts[0].end_line), ("Head", 7, 8));
    }

    #[test]
    fn folders_appear_and_disappear_as_a_whole() {
        let (root, mut idx) = vault(&[("A.md", "[[In]] ![[p.png]]")]);
        std::fs::create_dir_all(root.join("New/deep")).unwrap();
        std::fs::create_dir_all(root.join("New/.git")).unwrap();
        std::fs::write(root.join("New/deep/In.md"), "[[A]]").unwrap();
        std::fs::write(root.join("New/p.png"), "").unwrap();
        std::fs::write(root.join("New/.git/x.md"), "").unwrap();
        idx.refresh_batch(&["New".into(), ".obsidian/app.json".into()]);
        assert_eq!(idx.files().map(String::as_str).collect::<Vec<_>>(), ["A.md", "New/deep/In.md", "New/p.png"]);
        assert!(idx.note("A.md").unwrap().links.iter().all(|l| l.resolved.is_some()));
        assert_eq!(idx.backlinks("A.md").len(), 1);
        std::fs::create_dir_all(root.join("Newer")).unwrap();
        std::fs::write(root.join("Newer/B.md"), "").unwrap();
        idx.refresh("Newer");
        std::fs::remove_dir_all(root.join("New")).unwrap();
        idx.refresh("New");
        assert_eq!(idx.files().map(String::as_str).collect::<Vec<_>>(), ["A.md", "Newer/B.md"], "a folder with a longer name stays");
        assert!(idx.backlinks("A.md").is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_note_that_is_not_text_can_still_be_linked() {
        let (root, mut idx) = vault(&[("A.md", "[[Bin]] [[Bin2]]")]);
        std::fs::write(root.join("Bin.md"), [0xff, 0xfe, 0]).unwrap();
        idx.refresh("Bin.md");
        assert_eq!(idx.note("A.md").unwrap().links[0].resolved.as_deref(), Some("Bin.md"));
        assert!(idx.note("Bin.md").is_none());
        std::fs::write(root.join("Bin2.md"), [0xff, 0xfe, 0]).unwrap();
        assert_eq!(VaultIndex::build(&root).backlinks("Bin2.md").len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tags_merge_across_case_and_keep_unicode() {
        let (root, idx) = vault(&[("A.md", "#Città #città/x #a-b_c, #1 #1a (#no) x#no"), ("B.md", "---\ntag: CITTÀ\n---\n")]);
        let tags = idx.tags();
        let get = |t: &str| tags.iter().find(|(n, _)| n.to_lowercase() == t).map(|t| t.1);
        assert_eq!((get("città"), get("città/x"), get("a-b_c"), get("1a"), get("1")), (Some(2), Some(1), Some(1), Some(1), None));
        assert_eq!(tags.len(), 4, "{tags:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn plans_follow_what_another_app_just_wrote() {
        let (root, mut idx) = vault(&[("A.md", "[[B]]"), ("sub/B.md", "[[B#x]]"), ("C.md", "[[B]]")]);
        std::fs::write(root.join("A.md"), "è longer first line\n[[B|b]] [[B]]").unwrap();
        std::fs::write(root.join("sub/B.md"), "é [[B#x]]").unwrap();
        std::fs::remove_file(root.join("C.md")).unwrap();
        let plan = idx.current_rename_plan(&[("sub/B.md".into(), "sub/D.md".into())]);
        assert_eq!(plan.iter().map(|e| e.note.as_str()).collect::<Vec<_>>(), ["A.md", "sub/D.md"]);
        assert_eq!(after(&idx, &plan, "A.md"), "è longer first line\n[[D|b]] [[D]]");
        assert_eq!(apply_edits("é [[B#x]]", &plan[1].edits), "é [[D#x]]");
        std::fs::write(root.join("A.md"), "[[B]]").unwrap();
        let plan = idx.current_merge_plan("sub/B.md", "Dst.md");
        assert_eq!(after(&idx, &plan, "A.md"), "[[Dst]]");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn links_in_properties_are_links() {
        let (root, idx) = vault(&[
            ("A.md", "---\nup: \"[[B]]\"\nrelated:\n  - \"[[B|other name]]\"\n  - '[[B#Sec]]'\nflow: [\"[[B]]\", x, '[[Missing]]']\n---\ntext [[B]]\n"),
            ("sub/B.md", "## Sec\n"),
        ]);
        let a = idx.note("A.md").unwrap();
        let l: Vec<_> = a.links.iter().map(|l| (l.target.as_str(), l.line, l.resolved.is_some())).collect();
        assert_eq!(l, [("B", 1, true), ("B", 3, true), ("B#Sec", 4, true), ("B", 5, true), ("Missing", 5, false), ("B", 7, true)]);
        assert_eq!(idx.backlinks("sub/B.md").len(), 5);
        let text = idx.text("A.md").unwrap();
        assert_eq!(a.links.iter().map(|l| &text[l.range.clone()]).collect::<Vec<_>>(), ["[[B]]", "[[B|other name]]", "[[B#Sec]]", "[[B]]", "[[Missing]]", "[[B]]"]);
        let plan = idx.rename_plan(&[("sub/B.md".into(), "sub/C.md".into())]);
        assert_eq!(after(&idx, &plan, "A.md"), "---\nup: \"[[C]]\"\nrelated:\n  - \"[[C|other name]]\"\n  - '[[C#Sec]]'\nflow: [\"[[C]]\", x, '[[Missing]]']\n---\ntext [[C]]\n");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_property_is_a_link_only_as_a_whole_quoted_value() {
        let links = |fm: &str| parse_note("A.md", &format!("---\n{fm}\n---\n")).links.into_iter().map(|l| l.target).collect::<Vec<_>>();
        for none in ["a: \"see [[B]]\"", "a: \"[[B]] and [[C]]\"", "a: [[B]]", "a: \"[[B]]", "a: \"[[]]\"", "# a: \"[[B]]\"", "a: |\n  \"[[B]]\"\n  - \"[[B]]\"", "a: \"B\"", "\"[[B]]\": x"] {
            assert!(links(none).is_empty(), "{none}");
        }
        assert_eq!(links("a: |\n  \"[[B]]\"\nb: \"[[C]]\""), ["C"], "after the text of another property");
        assert_eq!(links("a: \"[[B]]\" # comment"), ["B"]);
        assert_eq!(links("a:\n- \"[[B]]\"\r\nb:\n  c: \"[[D]]\"\r"), ["B", "D"]);
        assert_eq!(links("a: ['x, [[B]]', \"[[C, D]]\"]"), ["C, D"], "a comma in quotes");
        assert_eq!(links("\"a: b\": \"[[B]]\""), ["B"]);
        assert_eq!(links("a: [\n  \"[[B]]\",\n  \"[[C]]\"\n]"), ["B", "C"]);
    }

    #[test]
    fn a_renamed_link_in_a_property_keeps_its_quotes_valid() {
        let text = "---\na: \"[[B]]\"\nb: '[[B|it''s]]'\n---\n[[B]]";
        let (root, idx) = vault(&[("A.md", text), ("B.md", "")]);
        let plan = idx.rename_plan(&[("B.md".into(), "It's \"C\".md".into())]);
        let new = after(&idx, &plan, "A.md");
        assert_eq!(new, "---\na: \"[[It's \\\"C\\\"]]\"\nb: '[[It''s \"C\"|it''s]]'\n---\n[[It's \"C\"]]");
        assert_eq!(parse_note("A.md", &new).links.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["It's \"C\""; 3]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_note() {
        let (root, mut idx) = vault(&[("A.md", "\u{feff}---\ntags: [x]\n---\n[[B]]"), ("B.md", "\u{feff}# Title\ntext"), ("C.md", "\u{feff}[[B]]")]);
        assert_eq!(idx.note("A.md").unwrap().tags, ["x"]);
        assert_eq!(idx.note("B.md").unwrap().headings[0].text, "Title");
        std::fs::write(root.join("B.md"), "\u{feff}# Other").unwrap();
        idx.refresh("B.md");
        assert_eq!(idx.note("B.md").unwrap().headings[0].text, "Other");
        // the edits of a rename are for the text that `file::load` gives
        let plan = idx.current_rename_plan(&[("B.md".into(), "New.md".into())]);
        for (note, want) in [("A.md", "\u{feff}---\ntags: [x]\n---\n[[New]]"), ("C.md", "\u{feff}[[New]]")] {
            let l = crate::file::load(&root.join(note)).unwrap();
            let edits = &plan.iter().find(|e| e.note == note).unwrap().edits;
            crate::file::save(&root.join(note), &apply_edits(&l.text, edits), Some(l.disk)).unwrap();
            assert_eq!(std::fs::read_to_string(root.join(note)).unwrap(), want);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn links_find_names_with_accents_written_the_other_way() {
        let (nfc, nfd) = ("Caff\u{e8}", "Caffe\u{300}");
        for (file, link) in [(nfd, nfc), (nfc, nfd)] {
            let path = format!("{file}/{file}.md");
            let (root, idx) = vault(&[("A.md", &format!("[[{link}]] [[{link}/{link}|x]] [m]({link}/{link}.md)")), (&path, "")]);
            assert_eq!(idx.backlinks(&path).len(), 3, "{file:?}");
            assert!(idx.files().any(|f| *f == path), "the path stays as it is on disk");
            let plan = idx.rename_plan(&[(path.clone(), format!("{file}/T\u{e8}.md"))]);
            assert_eq!(after(&idx, &plan, "A.md"), format!("[[T\u{e8}]] [[T\u{e8}|x]] [m]({file}/T\u{e8}.md)"));
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
