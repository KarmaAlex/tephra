//! Search and replace. A [`Replacer`] turns a text into the edits that replace every match, for
//! find in note and for the search over all notes.
//!
//! With a regular expression the replacement may refer to what was matched, written as in
//! JavaScript: `$1`…`$99`, `$<name>` (or `${name}`), `$&` or `$0` for the whole match, `$$` for a
//! dollar sign. A reference to a group the expression doesn't have stays as typed. `\n` is a line
//! break and `\t` a tab, unless a letter follows: `\nu` and `\text` are LaTeX. Without a regular
//! expression the replacement is literal text.

use std::ops::Range;

use crate::search::{build_regex, Expr, Matcher, SearchOptions, Term};

/// Byte ranges of a text, ascending and not overlapping, each with its new content.
pub type Edits = Vec<(Range<usize>, String)>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Group(usize),
    LineBreak,
}

pub struct Replacer {
    matcher: Matcher,
    parts: Vec<Part>,
}

impl Replacer {
    /// Replaces the matches of `pattern` (literal text unless `o.regex`) with `replacement`.
    /// Fails on an invalid regular expression.
    pub fn new(pattern: &str, replacement: &str, o: &SearchOptions) -> Result<Self, String> {
        Ok(Self::with(Matcher::Re(build_regex(pattern, o)?), replacement, o.regex))
    }

    /// Replaces what a search for `q` highlights; `q` comes from `parse_query_with` with the same
    /// options. Filters such as `path:` choose notes and aren't replaced, so the query needs
    /// exactly one text to find; the error says how to get there.
    pub fn for_query(q: &Expr, replacement: &str, o: &SearchOptions) -> Result<Self, String> {
        let mut found = Vec::new();
        content_terms(q, &mut found);
        match found[..] {
            [] => Err("Enter the text to replace in the search box.".into()),
            [(t, regex)] => Ok(Self::with(Matcher::new(t, regex, o)?, replacement, regex)),
            _ => Err("Only one term can be replaced at a time. Put a phrase in \"quotes\".".into()),
        }
    }

    fn with(matcher: Matcher, replacement: &str, regex: bool) -> Self {
        let parts = match &matcher {
            Matcher::Re(re) if regex => parse(replacement, re),
            _ => vec![Part::Text(replacement.to_string())],
        };
        Self { matcher, parts }
    }

    /// The edits that replace every match in `text`. Empty matches are skipped, as in the search.
    pub fn edits(&self, text: &str) -> Edits {
        match &self.matcher {
            Matcher::Re(re) => {
                let line_break = if text.contains("\r\n") { "\r\n" } else { "\n" };
                re.captures_iter(text).filter(|c| !c[0].is_empty()).map(|c| (c.get_match().range(), self.expand(&c, line_break))).collect()
            }
            m => {
                let folded = if matches!(m, Matcher::Folded(_)) { crate::search::fold(text) } else { String::new() };
                let mut ranges = Vec::new();
                m.ranges(text, &folded, &mut ranges);
                let new = match &self.parts[..] {
                    [Part::Text(t)] => t.as_str(),
                    _ => "",
                };
                ranges.into_iter().map(|r| (r, new.to_string())).collect()
            }
        }
    }

    fn expand(&self, c: &regex::Captures, line_break: &str) -> String {
        let mut out = String::new();
        for p in &self.parts {
            out.push_str(match p {
                Part::Text(t) => t,
                Part::Group(n) => c.get(*n).map_or("", |m| m.as_str()),
                Part::LineBreak => line_break,
            });
        }
        out
    }
}

/// The texts `q` looks for in the content, outside any negation; true: a regular expression.
fn content_terms<'a>(q: &'a Expr, out: &mut Vec<(&'a str, bool)>) {
    match q {
        Expr::Term(Term::Word(t) | Term::Phrase(t) | Term::Content(t)) => out.push((t, false)),
        Expr::Term(Term::Regex(t)) => out.push((t, true)),
        Expr::Term(_) | Expr::Not(_) => {}
        Expr::And(v) | Expr::Or(v) => v.iter().for_each(|e| content_terms(e, out)),
    }
}

/// Splits the replacement for `re` into text and references.
fn parse(s: &str, re: &regex::Regex) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let (len, part) = match c {
            '$' => match reference(&rest[1..], re) {
                Some((n, part)) => (n + 1, part),
                None => (1, Part::Text("$".into())),
            },
            '\\' => {
                let mut after = rest[1..].chars();
                let (next, letter) = (after.next(), after.next().is_some_and(|c| c.is_ascii_alphabetic()));
                match next {
                    Some('\\') => (2, Part::Text("\\\\".into())),
                    Some('n') if !letter => (2, Part::LineBreak),
                    Some('t') if !letter => (2, Part::Text("\t".into())),
                    _ => (1, Part::Text("\\".into())),
                }
            }
            c => (c.len_utf8(), Part::Text(c.into())),
        };
        rest = &rest[len..];
        match part {
            Part::Text(t) => text.push_str(&t),
            part => {
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(part);
            }
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// The reference at the start of `s` (just after a `$`) and its length.
fn reference(s: &str, re: &regex::Regex) -> Option<(usize, Part)> {
    let numbered = |d: &str| d.parse::<usize>().ok().filter(|n| *n < re.captures_len());
    match s.chars().next()? {
        '$' => Some((1, Part::Text("$".into()))),
        '&' => Some((1, Part::Group(0))),
        open @ ('{' | '<') => {
            let end = s.find(if open == '{' { '}' } else { '>' })?;
            let name = &s[1..end];
            let n = numbered(name).or_else(|| re.capture_names().position(|n| n == Some(name)))?;
            Some((end + 1, Part::Group(n)))
        }
        _ => {
            // `$12` is group 12 where there is one, else group 1 and a 2
            let digits = s.bytes().take(2).take_while(u8::is_ascii_digit).count();
            (1..=digits).rev().find_map(|n| Some((n, Part::Group(numbered(&s[..n])?))))
        }
    }
}

/// The edits that turn the result of applying `edits` to `text` back into `text`.
pub fn inverse(text: &str, edits: &[(Range<usize>, String)]) -> Edits {
    let mut delta = 0isize;
    edits
        .iter()
        .map(|(r, new)| {
            let start = (r.start as isize + delta) as usize;
            delta += new.len() as isize - r.len() as isize;
            (start..start + new.len(), text[r.clone()].to_string())
        })
        .collect()
}
