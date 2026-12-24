//! Search and replace: references in the replacement, and which matches of a query are replaced.

use tephra_core::index::apply_edits;
use tephra_core::replace::{inverse, Replacer};
use tephra_core::search::{parse_query_with, SearchOptions};

const TEXT: SearchOptions = SearchOptions { match_case: false, whole_word: false, regex: false };
const REGEX: SearchOptions = SearchOptions { match_case: false, whole_word: false, regex: true };

fn replace(text: &str, pattern: &str, with: &str, o: SearchOptions) -> String {
    let edits = Replacer::new(pattern, with, &o).unwrap().edits(text);
    let new = apply_edits(text, &edits);
    assert_eq!(apply_edits(&new, &inverse(text, &edits)), text, "the inverse restores the text");
    new
}

fn replace_query(text: &str, q: &str, with: &str, o: SearchOptions) -> Result<String, String> {
    let r = Replacer::for_query(&parse_query_with(q, &o).unwrap(), with, &o)?;
    Ok(apply_edits(text, &r.edits(text)))
}

#[test]
fn literal_text() {
    assert_eq!(replace("Cat cat concat", "cat", "dog", TEXT), "dog dog condog");
    assert_eq!(replace("Cat cat concat", "cat", "dog", SearchOptions { match_case: true, whole_word: true, ..TEXT }), "Cat dog concat");
    assert_eq!(replace("a.b axb", "a.b", r"$1 $& $$ \n", TEXT), r"$1 $& $$ \n axb", "nothing is special without a regex");
    assert_eq!(replace("perché no", "è", "e", TEXT), "perché no");
    assert_eq!(replace("aaaa", "aa", "b", TEXT), "bb");
    assert_eq!(replace("one two", "one ", "", TEXT), "two");
}

#[test]
fn groups() {
    assert_eq!(replace("2026-12-24", r"(\d+)-(\d+)-(\d+)", "$3/$2/$1", REGEX), "24/12/2026");
    assert_eq!(replace("Ada Lovelace", r"(?<first>\w+) (?<last>\w+)", "$<last>, ${first}", REGEX), "Lovelace, Ada");
    assert_eq!(replace("ab", r"\w+", "[$&|$0]", REGEX), "[ab|ab]");
    assert_eq!(replace("ab", "(a)(x)?b", "<$1$2>", REGEX), "<a>", "a group that took no part is empty");
    assert_eq!(replace("cat cats", r"(c)at", "$1ut", SearchOptions { whole_word: true, ..REGEX }), "cut cats");
}

#[test]
fn references_next_to_text() {
    assert_eq!(replace("a", "(a)", "$1st", REGEX), "ast");
    assert_eq!(replace("a", "(a)", "$12", REGEX), "a2", "there is no group 12");
    assert_eq!(replace("a", "(a)", "${1}2", REGEX), "a2");
    let eleven = "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)";
    assert_eq!(replace("abcdefghijk", eleven, "$11", REGEX), "k");
}

#[test]
fn dollars_that_refer_to_nothing_stay() {
    assert_eq!(replace("a", "(a)", "$x$ $2 ${b} $<b> $", REGEX), "$x$ $2 ${b} $<b> $");
    assert_eq!(replace("a", "(a)", "$$1 $$$$", REGEX), "$1 $$");
    assert_eq!(replace("x", "x", "${", REGEX), "${");
    assert_eq!(replace("x", "x", "$è", REGEX), "$è");
}

#[test]
fn line_breaks_and_latex_commands() {
    assert_eq!(replace("a, b", ", ", r"\n", REGEX), "a\nb");
    assert_eq!(replace("a, b\r\n", ", ", r"\n", REGEX), "a\r\nb\r\n", "the note's own line ending");
    assert_eq!(replace("a, b", ", ", r"\t- ", REGEX), "a\t- b");
    assert_eq!(replace("a", "a", r"\nu \text{x} \alpha", REGEX), r"\nu \text{x} \alpha");
    assert_eq!(replace("a", "a", r"\\n", REGEX), r"\\n");
}

#[test]
fn whole_lines_keep_their_line_ending() {
    assert_eq!(replace("one\r\ntwo\r\n", "^(.+)$", "- $1.", REGEX), "- one.\r\n- two.\r\n");
    assert_eq!(replace("one\ntwo\n", "^(.+)$", "- $1.", REGEX), "- one.\n- two.\n");
}

#[test]
fn invalid_expressions_are_errors() {
    assert!(Replacer::new("(", "x", &REGEX).is_err());
}

#[test]
fn queries_replace_what_they_highlight() {
    assert_eq!(replace_query("Cat cat", "cat path:Notes -dog", "cow", TEXT).unwrap(), "cow cow");
    assert_eq!(replace_query("the big cat, big Cat", "\"big cat\"", "dog", TEXT).unwrap(), "the dog, dog");
    assert_eq!(replace_query("Cat cat", "cat", "cow", SearchOptions { match_case: true, ..TEXT }).unwrap(), "Cat cow");
    assert_eq!(replace_query("cat cats", "cat", "$1", SearchOptions { whole_word: true, ..TEXT }).unwrap(), "$1 cats");
    assert_eq!(replace_query("k=v", r"(\w)=(\w)", "$2=$1", REGEX).unwrap(), "v=k");
}

#[test]
fn queries_without_a_single_text_are_refused() {
    for q in ["big cat", "big OR cat", "tag:work", "-cat"] {
        assert!(replace_query("big cat", q, "x", TEXT).is_err(), "{q}");
    }
}

#[test]
fn whole_words_with_symbols_at_their_edges() {
    let o = SearchOptions { whole_word: true, ..TEXT };
    assert_eq!(replace("C++ or C", "C++", "Rust", o), "Rust or C");
    assert_eq!(replace("#todo #todos", "#todo", "#done", o), "#done #todos");
}

#[test]
fn matches_next_to_each_other_and_characters_that_fold_differently() {
    assert_eq!(replace("ÈÈè", "è", "ab", TEXT), "ababab");
    // İ lowercases to two characters, ẞ to a shorter one: neither moves what follows
    assert_eq!(replace("İẞ cat İ Cat", "cat", "dog", TEXT), "İẞ dog İ dog");
    assert_eq!(replace("a\r\nb\r\n", r"\r?\n", r"\n", REGEX), "a\r\nb\r\n");
    assert_eq!(replace("a  b", " *", "-", REGEX), "a-b", "empty matches are skipped");
}
