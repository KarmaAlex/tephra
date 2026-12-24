//! Full-text search over the vault, with a subset of Obsidian's query syntax:
//! words (all must match), `"phrases"`, `-negation`, `OR`, `( groups )`, and the operators
//! `path:`, `file:`, `tag:` and `content:`. Matching ignores case unless [`SearchOptions`]
//! asks for exact case, whole words or a regular expression.
//!
//! Texts are folded once (when indexed) with [`fold`], which keeps byte offsets, so a match in
//! the folded text is also the range to highlight in the original.

use std::ops::Range;

use crate::links::composed;

/// Lowercases `s` char by char where that keeps the UTF-8 length (so offsets map 1:1);
/// characters whose lowercase form is longer, shorter or several chars are kept as they are.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mut low = c.to_lowercase();
        match (low.next(), low.next()) {
            (Some(l), None) if l.len_utf8() == c.len_utf8() => out.push(l),
            _ => out.push(c),
        }
    }
    out
}

/// How terms match, as toggled next to a search box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
    /// The whole query is one regular expression (no query syntax).
    pub regex: bool,
}

/// The regex for `pattern` under `o` (`pattern` is literal text unless `o.regex`). `.`, `^` and
/// `$` treat `\r\n` as one line ending.
pub fn build_regex(pattern: &str, o: &SearchOptions) -> Result<regex::Regex, String> {
    let pat = if o.regex { pattern.to_string() } else { regex::escape(pattern) };
    let pat = if o.whole_word {
        // a word boundary next to a symbol (`C++`, `#tag`) would ask for a letter after it
        let edge = |c: Option<char>| if o.regex || c.is_none_or(|c| c.is_alphanumeric() || c == '_') { r"\b" } else { "" };
        format!("{}(?:{pat}){}", edge(pattern.chars().next()), edge(pattern.chars().next_back()))
    } else {
        pat
    };
    regex::RegexBuilder::new(&pat).case_insensitive(!o.match_case).multi_line(true).crlf(true).build().map_err(|e| match e {
        regex::Error::Syntax(s) => s.lines().last().unwrap_or("invalid pattern").trim_start_matches("error: ").to_string(),
        e => e.to_string(),
    })
}

/// One searchable note.
#[derive(Clone, Debug)]
pub struct SearchDoc {
    /// Vault path, e.g. `Folder/Note.md`.
    pub path: String,
    pub text: String,
    /// `fold(text)`.
    pub folded: String,
    /// The path folded, its accents composed.
    pub path_folded: String,
    /// Tags without `#`, folded (`work/cs`).
    pub tags: Vec<String>,
}

impl SearchDoc {
    pub fn new(path: &str, text: &str, tags: Vec<String>) -> Self {
        Self { path: path.to_string(), text: text.to_string(), folded: fold(text), path_folded: fold(&composed(path)), tags: tags.iter().map(|t| fold(t.trim_start_matches('#'))).collect() }
    }

    fn file_name_folded(&self) -> &str {
        self.path_folded.rsplit('/').next().unwrap_or(&self.path_folded)
    }

    fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// A search term (values are folded unless parsed with `match_case`; tags always are).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// Matches the content or the path.
    Word(String),
    /// A `"quoted phrase"`: matches the content or the path.
    Phrase(String),
    /// `path:` — part of the vault path.
    Path(String),
    /// `file:` — part of the file name.
    File(String),
    /// `tag:` — the tag or one of its subtags (`tag:work` matches `work/cs`).
    Tag(String),
    /// `content:` — the content only.
    Content(String),
    /// A regular expression over the content or the path.
    Regex(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Term(Term),
    Not(Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
}

// ---- parsing ---------------------------------------------------------------------------------

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    fold: bool,
}

impl<'a> Parser<'a> {
    fn value(&self, v: &str) -> String {
        if self.fold { fold(v) } else { v.to_string() }
    }
    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }
    fn skip_ws(&mut self) {
        let r = self.rest();
        self.pos += r.len() - r.trim_start().len();
    }
    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    /// Text up to whitespace or a parenthesis.
    fn bare(&mut self) -> &'a str {
        let r = self.rest();
        let end = r.find(|c: char| c.is_whitespace() || c == '(' || c == ')').unwrap_or(r.len());
        self.pos += end;
        &r[..end]
    }
    /// After an opening quote: up to the closing quote (or the end).
    fn quoted(&mut self) -> &'a str {
        let r = self.rest();
        match r.find('"') {
            Some(i) => {
                self.pos += i + 1;
                &r[..i]
            }
            None => {
                self.pos += r.len();
                r
            }
        }
    }
    /// `OR` as a token of its own.
    fn at_or(&self) -> bool {
        let r = self.rest();
        r.starts_with("OR") && r[2..].chars().next().is_none_or(|c| c.is_whitespace() || c == '(' || c == ')' || c == '"')
    }

    /// alternatives separated by OR, until `)` (when nested) or the end
    fn or(&mut self, nested: bool) -> Option<Expr> {
        let mut alts = Vec::new();
        let mut cur = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                None => break,
                Some(')') => {
                    self.pos += 1;
                    if nested {
                        break;
                    }
                    continue; // stray ')'
                }
                _ => {}
            }
            if self.at_or() {
                self.pos += 2;
                alts.extend(simplify(Expr::And(std::mem::take(&mut cur))));
                continue;
            }
            if let Some(e) = self.operand() {
                cur.push(e);
            }
        }
        alts.extend(simplify(Expr::And(cur)));
        simplify(Expr::Or(alts))
    }

    fn operand(&mut self) -> Option<Expr> {
        match self.peek()? {
            '-' => {
                self.pos += 1;
                match self.peek() {
                    None => None,
                    Some(c) if c.is_whitespace() => None,
                    _ => self.operand().map(|e| Expr::Not(Box::new(e))),
                }
            }
            '(' => {
                self.pos += 1;
                self.or(true)
            }
            '"' => {
                self.pos += 1;
                let p = self.quoted();
                (!p.is_empty()).then(|| Expr::Term(Term::Phrase(self.value(p))))
            }
            _ => {
                let start = self.pos;
                let word = self.bare();
                if let Some((op, after)) = word.split_once(':') {
                    let make: Option<fn(String) -> Term> = match op.to_ascii_lowercase().as_str() {
                        "path" => Some(Term::Path),
                        "file" => Some(Term::File),
                        "tag" => Some(Term::Tag),
                        "content" => Some(Term::Content),
                        _ => None,
                    };
                    if let Some(make) = make {
                        let value = if after.starts_with('"') {
                            self.pos = start + op.len() + 2; // just after the opening quote
                            self.quoted()
                        } else {
                            after
                        };
                        let value = if op.eq_ignore_ascii_case("tag") { fold(value.trim_start_matches('#')) } else { self.value(value) };
                        return (!value.is_empty()).then(|| Expr::Term(make(value)));
                    }
                }
                (!word.is_empty()).then(|| Expr::Term(Term::Word(self.value(word))))
            }
        }
    }
}

/// One child: the child; none: dropped.
fn simplify(e: Expr) -> Option<Expr> {
    match e {
        Expr::And(mut v) | Expr::Or(mut v) if v.len() <= 1 => v.pop(),
        e => Some(e),
    }
}

/// Parses a query; None when it is blank or everything in it is ignored.
pub fn parse_query(q: &str) -> Option<Expr> {
    parse_query_with(q, &SearchOptions::default())
}

/// Parses a query for these options: with `regex` the whole (trimmed) query is one pattern,
/// with `match_case` values keep their case.
pub fn parse_query_with(q: &str, o: &SearchOptions) -> Option<Expr> {
    if o.regex {
        let p = q.trim();
        return (!p.is_empty()).then(|| Expr::Term(Term::Regex(p.to_string())));
    }
    Parser { s: q, pos: 0, fold: !o.match_case }.or(false)
}

// ---- matching ----------------------------------------------------------------------------------

/// How one text term is tested. The default options keep to substring search in the folded
/// text, which is far cheaper than a regex.
pub(crate) enum Matcher {
    Folded(String),
    Exact(String),
    Re(regex::Regex),
}

impl Matcher {
    pub(crate) fn new(t: &str, regex: bool, o: &SearchOptions) -> Result<Self, String> {
        Ok(if regex || o.whole_word {
            Matcher::Re(build_regex(t, &SearchOptions { regex, ..*o })?)
        } else if o.match_case {
            Matcher::Exact(t.to_string())
        } else {
            Matcher::Folded(t.to_string())
        })
    }

    fn is_match(&self, raw: &str, folded: &str) -> bool {
        match self {
            Matcher::Folded(t) => folded.contains(t.as_str()),
            Matcher::Exact(t) => raw.contains(t.as_str()),
            Matcher::Re(r) => r.is_match(raw),
        }
    }

    pub(crate) fn ranges(&self, raw: &str, folded: &str, out: &mut Vec<Range<usize>>) {
        match self {
            Matcher::Folded(t) if !t.is_empty() => out.extend(folded.match_indices(t.as_str()).map(|(i, m)| i..i + m.len())),
            Matcher::Exact(t) if !t.is_empty() => out.extend(raw.match_indices(t.as_str()).map(|(i, m)| i..i + m.len())),
            Matcher::Re(r) => out.extend(r.find_iter(raw).map(|m| m.range()).filter(|r| !r.is_empty())),
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Field {
    ContentOrPath,
    Content,
    Path,
    File,
}

/// An [`Expr`] with its terms compiled; text terms index into `Compiled::matchers`: the term for
/// the content, as typed, and the one for names, with its accents composed.
enum CExpr {
    Text(usize, usize, Field),
    Tag(String),
    Not(Box<CExpr>),
    And(Vec<CExpr>),
    Or(Vec<CExpr>),
}

struct Compiled {
    root: CExpr,
    matchers: Vec<Matcher>,
    /// Content terms outside any negation (what gets highlighted).
    positive: Vec<usize>,
}

impl Compiled {
    fn new(e: &Expr, o: &SearchOptions) -> Result<Self, String> {
        let mut c = Compiled { root: CExpr::And(Vec::new()), matchers: Vec::new(), positive: Vec::new() };
        c.root = c.compile(e, o, true)?;
        Ok(c)
    }

    fn compile(&mut self, e: &Expr, o: &SearchOptions, positive: bool) -> Result<CExpr, String> {
        Ok(match e {
            Expr::Term(Term::Tag(t)) => CExpr::Tag(t.clone()),
            Expr::Term(t) => {
                let (v, field, regex) = match t {
                    Term::Word(v) | Term::Phrase(v) => (v, Field::ContentOrPath, false),
                    Term::Regex(v) => (v, Field::ContentOrPath, true),
                    Term::Content(v) => (v, Field::Content, false),
                    Term::Path(v) => (v, Field::Path, false),
                    Term::File(v) => (v, Field::File, false),
                    Term::Tag(_) => unreachable!(),
                };
                let ix = self.matchers.len();
                self.matchers.push(Matcher::new(v, regex, o)?);
                if positive && matches!(field, Field::ContentOrPath | Field::Content) {
                    self.positive.push(ix);
                }
                let name = match composed(v) {
                    std::borrow::Cow::Borrowed(_) => ix,
                    std::borrow::Cow::Owned(v) => {
                        self.matchers.push(Matcher::new(&v, regex, o)?);
                        ix + 1
                    }
                };
                CExpr::Text(ix, name, field)
            }
            Expr::Not(e) => CExpr::Not(Box::new(self.compile(e, o, false)?)),
            Expr::And(v) => CExpr::And(v.iter().map(|e| self.compile(e, o, positive)).collect::<Result<_, _>>()?),
            Expr::Or(v) => CExpr::Or(v.iter().map(|e| self.compile(e, o, positive)).collect::<Result<_, _>>()?),
        })
    }

    fn matches(&self, e: &CExpr, d: &SearchDoc) -> bool {
        match e {
            CExpr::Text(ix, name, field) => {
                let (m, name) = (&self.matchers[*ix], &self.matchers[*name]);
                match field {
                    Field::ContentOrPath => m.is_match(&d.text, &d.folded) || name.is_match(&composed(&d.path), &d.path_folded),
                    Field::Content => m.is_match(&d.text, &d.folded),
                    Field::Path => name.is_match(&composed(&d.path), &d.path_folded),
                    Field::File => name.is_match(&composed(d.file_name()), d.file_name_folded()),
                }
            }
            CExpr::Tag(t) => d.tags.iter().any(|x| x == t || (x.starts_with(t.as_str()) && x.as_bytes().get(t.len()) == Some(&b'/'))),
            CExpr::Not(e) => !self.matches(e, d),
            CExpr::And(v) => v.iter().all(|e| self.matches(e, d)),
            CExpr::Or(v) => v.iter().any(|e| self.matches(e, d)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineHit {
    /// 0-based line number.
    pub line: usize,
    /// Byte offset of the line start in the note.
    pub start: usize,
    /// Matched byte ranges in the note's text, sorted and merged.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: String,
    pub lines: Vec<LineHit>,
}

fn line_hits(d: &SearchDoc, c: &Compiled) -> Vec<LineHit> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for &ix in &c.positive {
        c.matchers[ix].ranges(&d.text, &d.folded, &mut ranges);
    }
    if ranges.is_empty() {
        return Vec::new();
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    // group by line, walking the text once
    let bytes = d.text.as_bytes();
    let (mut line, mut line_start, mut scanned) = (0usize, 0usize, 0usize);
    let mut out: Vec<LineHit> = Vec::new();
    for r in merged {
        for (i, &b) in bytes[scanned..r.start].iter().enumerate() {
            if b == b'\n' {
                line += 1;
                line_start = scanned + i + 1;
            }
        }
        scanned = r.start;
        match out.last_mut() {
            Some(h) if h.line == line => h.ranges.push(r),
            _ => out.push(LineHit { line, start: line_start, ranges: vec![r] }),
        }
    }
    out
}

/// Every note matching `q`, sorted by file name then path, with the lines to show.
pub fn search(q: &Expr, docs: &[&SearchDoc]) -> Vec<FileHit> {
    search_with(q, docs, &SearchOptions::default()).unwrap_or_default()
}

/// [`search`] with options; `q` should come from [`parse_query_with`] with the same ones.
/// Fails only on an invalid regular expression.
pub fn search_with(q: &Expr, docs: &[&SearchDoc], o: &SearchOptions) -> Result<Vec<FileHit>, String> {
    let c = Compiled::new(q, o)?;
    let mut hits: Vec<(&SearchDoc, FileHit)> = docs.iter().filter(|d| c.matches(&c.root, d)).map(|d| (*d, FileHit { path: d.path.clone(), lines: line_hits(d, &c) })).collect();
    hits.sort_by(|(a, _), (b, _)| a.file_name_folded().cmp(b.file_name_folded()).then_with(|| a.path_folded.cmp(&b.path_folded)).then_with(|| a.path.cmp(&b.path)));
    Ok(hits.into_iter().map(|(_, h)| h).collect())
}
