//! Full-text search: query syntax and matching.

use tephra_core::search::{fold, parse_query, parse_query_with, search, search_with, Expr, FileHit, SearchDoc, SearchOptions, Term};

fn doc(path: &str, text: &str, tags: &[&str]) -> SearchDoc {
    SearchDoc::new(path, text, tags.iter().map(|t| t.to_string()).collect())
}

fn paths(hits: &[FileHit]) -> Vec<&str> {
    hits.iter().map(|h| h.path.as_str()).collect()
}

fn run(q: &str, docs: &[SearchDoc]) -> Vec<FileHit> {
    let refs: Vec<&SearchDoc> = docs.iter().collect();
    match parse_query(q) {
        Some(e) => search(&e, &refs),
        None => Vec::new(),
    }
}

fn w(s: &str) -> Expr {
    Expr::Term(Term::Word(s.into()))
}

#[test]
fn fold_keeps_byte_offsets() {
    assert_eq!(fold("Caffè ÀÈ Δx"), "caffè àè δx");
    for s in ["İstanbul", "ẞ straße", "ΣΑΣ", "ǅ", "K"] {
        assert_eq!(fold(s).len(), s.len(), "{s}");
    }
    assert_eq!(fold("İx"), "İx", "İ lowercases to two chars: kept as is");
}

#[test]
fn parse_words_phrases_or_not_groups() {
    assert_eq!(parse_query(""), None);
    assert_eq!(parse_query("   "), None);
    assert_eq!(parse_query("Graph"), Some(w("graph")));
    assert_eq!(parse_query("a b"), Some(Expr::And(vec![w("a"), w("b")])));
    assert_eq!(parse_query("\"divide and conquer\" sort"), Some(Expr::And(vec![Expr::Term(Term::Phrase("divide and conquer".into())), w("sort")])));
    assert_eq!(parse_query("a b OR c"), Some(Expr::Or(vec![Expr::And(vec![w("a"), w("b")]), w("c")])));
    assert_eq!(parse_query("a -b"), Some(Expr::And(vec![w("a"), Expr::Not(Box::new(w("b")))])));
    assert_eq!(parse_query("a (b OR c)"), Some(Expr::And(vec![w("a"), Expr::Or(vec![w("b"), w("c")])])));
    assert_eq!(parse_query("-(b c)"), Some(Expr::Not(Box::new(Expr::And(vec![w("b"), w("c")])))));
    // lowercase "or" is a word, not the operator
    assert_eq!(parse_query("a or b"), Some(Expr::And(vec![w("a"), w("or"), w("b")])));
}

#[test]
fn parse_operators_and_leniency() {
    assert_eq!(parse_query("path:Algo"), Some(Expr::Term(Term::Path("algo".into()))));
    assert_eq!(parse_query("PATH:\"Spring term\""), Some(Expr::Term(Term::Path("spring term".into()))));
    assert_eq!(parse_query("file:sor"), Some(Expr::Term(Term::File("sor".into()))));
    assert_eq!(parse_query("tag:#Work/CS"), Some(Expr::Term(Term::Tag("work/cs".into()))));
    assert_eq!(parse_query("tag:exam"), Some(Expr::Term(Term::Tag("exam".into()))));
    assert_eq!(parse_query("content:x"), Some(Expr::Term(Term::Content("x".into()))));
    assert_eq!(parse_query("-path:other"), Some(Expr::Not(Box::new(Expr::Term(Term::Path("other".into()))))));
    // unknown operator: the whole token is a word
    assert_eq!(parse_query("http://x.org"), Some(w("http://x.org")));
    // empty operator value, lone '-', stray ')' and empty groups are ignored
    assert_eq!(parse_query("path: a"), Some(w("a")));
    assert_eq!(parse_query("- a )"), Some(w("a")));
    assert_eq!(parse_query("() a"), Some(w("a")));
    // unterminated quote / group run to the end
    assert_eq!(parse_query("\"open phrase"), Some(Expr::Term(Term::Phrase("open phrase".into()))));
    assert_eq!(parse_query("(a b"), Some(Expr::And(vec![w("a"), w("b")])));
    // OR at the edges is dropped
    assert_eq!(parse_query("OR a OR"), Some(w("a")));
}

fn vault() -> Vec<SearchDoc> {
    vec![
        doc("Work/Algorithms/Sorting.md", "# Sorting\nThe comparison sorting problem.\nUses divide and conquer.\n", &["work/cs"]),
        doc("Work/Theory.md", "Turing machines\nDecidability\n", &["work"]),
        doc("Other/Planning.md", "Planning the project.\nA tree of ideas, tree everywhere.\n", &[]),
        doc("b.md", "nothing here", &["uniform"]),
    ]
}

#[test]
fn matching_is_case_insensitive_and_and_by_default() {
    let v = vault();
    assert_eq!(paths(&run("tree", &v)), vec!["Other/Planning.md"]);
    assert_eq!(paths(&run("TREE project", &v)), vec!["Other/Planning.md"]);
    assert_eq!(paths(&run("decidability", &v)), vec!["Work/Theory.md"]);
    assert_eq!(paths(&run("sorting", &v)), vec!["Work/Algorithms/Sorting.md"]);
    assert!(run("tree turing", &v).is_empty());
}

#[test]
fn results_sorted_by_file_name_then_path() {
    let v = vec![doc("z/beta.md", "x", &[]), doc("a/Gamma.md", "x", &[]), doc("y/alpha.md", "x", &[]), doc("b/alpha.md", "x", &[])];
    assert_eq!(paths(&run("x", &v)), vec!["b/alpha.md", "y/alpha.md", "z/beta.md", "a/Gamma.md"]);
}

#[test]
fn words_also_match_the_path() {
    let v = vault();
    // "planning" is in Planning.md's text and path; "other" only in its path
    assert_eq!(paths(&run("other", &v)), vec!["Other/Planning.md"]);
    let hits = run("other", &v);
    assert!(hits[0].lines.is_empty(), "a path-only match lists no lines");
}

#[test]
fn phrases_or_not_and_operators() {
    let v = vault();
    assert_eq!(paths(&run("\"divide and conquer\"", &v)), vec!["Work/Algorithms/Sorting.md"]);
    assert!(run("\"conquer divide\"", &v).is_empty());
    assert_eq!(paths(&run("turing OR sorting", &v)), vec!["Work/Algorithms/Sorting.md", "Work/Theory.md"]);
    assert_eq!(paths(&run("tree -sorting", &v)), vec!["Other/Planning.md"]);
    assert_eq!(paths(&run("tree path:other", &v)), vec!["Other/Planning.md"]);
    assert_eq!(paths(&run("file:sor", &v)), vec!["Work/Algorithms/Sorting.md"]);
    assert!(run("file:algorithms", &v).is_empty(), "file: is the file name only");
    assert_eq!(paths(&run("content:other", &v)), Vec::<&str>::new());
    assert_eq!(paths(&run("-path:work", &v)), vec!["b.md", "Other/Planning.md"]);
}

#[test]
fn tags_match_exactly_or_as_parent() {
    let v = vault();
    assert_eq!(paths(&run("tag:#work", &v)), vec!["Work/Algorithms/Sorting.md", "Work/Theory.md"]);
    assert_eq!(paths(&run("tag:work/cs", &v)), vec!["Work/Algorithms/Sorting.md"]);
    assert!(run("tag:cs", &v).is_empty(), "only whole leading segments match");
    assert_eq!(paths(&run("tag:UNIFORM", &v)), vec!["b.md"]);
}

#[test]
fn line_hits_with_merged_ranges() {
    let text = "# Sorting\nA tree of cases, TREE and treetop.\nUses divide and conquer.\n";
    let v = vec![doc("n.md", text, &[])];
    let hits = run("tree OR conquer", &v);
    assert_eq!(hits.len(), 1);
    let lines: Vec<(usize, usize, Vec<&str>)> = hits[0].lines.iter().map(|l| (l.line, l.start, l.ranges.iter().map(|r| &text[r.clone()]).collect())).collect();
    assert_eq!(
        lines,
        vec![
            (1, 10, vec!["tree", "TREE", "tree"]),
            (2, 45, vec!["conquer"]),
        ]
    );
    // overlapping matches of different terms merge into one range
    let v = vec![doc("n.md", "divide and conquer", &[])];
    let hits = run("\"divide and conquer\" conquer", &v);
    assert_eq!(hits[0].lines[0].ranges, vec![0..18]);
    // negated terms are not highlighted; a file matched only through tag/path lists no lines
    let v = vec![doc("n.md", "alpha beta\ngamma", &["t"])];
    let hits = run("alpha -gamma", &v);
    assert!(hits.is_empty());
    let hits = run("tag:t", &v);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].lines.is_empty());
    let hits = run("beta -delta", &v);
    assert_eq!(hits[0].lines.len(), 1);
    assert_eq!(hits[0].lines[0].ranges, vec![6..10]);
}

#[test]
fn crlf_lines_and_last_line_without_newline() {
    let text = "one\r\ntwo red\r\nred";
    let v = vec![doc("n.md", text, &[])];
    let hits = run("red", &v);
    let lines: Vec<(usize, usize)> = hits[0].lines.iter().map(|l| (l.line, l.start)).collect();
    assert_eq!(lines, vec![(1, 5), (2, 14)]);
    assert_eq!(&text[hits[0].lines[0].ranges[0].clone()], "red");
}

#[test]
fn large_vault_is_fast() {
    // ~1.2 MB of text; one query must stay far below the 100 ms budget
    let para = "Pack my box with five dozen liquor jugs, and a few more words to pad the line. ";
    let docs: Vec<SearchDoc> = (0..240).map(|i| doc(&format!("d{i}/n{i}.md"), &para.repeat(57), &[])).collect();
    let refs: Vec<&SearchDoc> = docs.iter().collect();
    let q = parse_query("box liquor -zebra").unwrap();
    let t = std::time::Instant::now();
    let hits = search(&q, &refs);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(hits.len(), 240);
    assert!(ms < if cfg!(debug_assertions) { 500.0 } else { 50.0 }, "search took {ms:.1} ms");
}

const CASE: SearchOptions = SearchOptions { match_case: true, whole_word: false, regex: false };
const WORD: SearchOptions = SearchOptions { match_case: false, whole_word: true, regex: false };
const REGEX: SearchOptions = SearchOptions { match_case: false, whole_word: false, regex: true };

fn run_with(q: &str, docs: &[SearchDoc], o: SearchOptions) -> Result<Vec<FileHit>, String> {
    let refs: Vec<&SearchDoc> = docs.iter().collect();
    match parse_query_with(q, &o) {
        Some(e) => search_with(&e, &refs, &o),
        None => Ok(Vec::new()),
    }
}

fn found(q: &str, docs: &[SearchDoc], o: SearchOptions) -> Vec<String> {
    run_with(q, docs, o).unwrap().iter().map(|h| h.path.clone()).collect()
}

/// The matched text of every highlighted range, in order.
fn marked(q: &str, d: &SearchDoc, o: SearchOptions) -> Vec<String> {
    let hits = run_with(q, std::slice::from_ref(d), o).unwrap();
    hits.iter().flat_map(|h| h.lines.iter().flat_map(|l| l.ranges.iter().map(|r| d.text[r.clone()].to_string()))).collect()
}

fn opt_vault() -> Vec<SearchDoc> {
    vec![
        doc("a.md", "Graph theory and graphs", &["math"]),
        doc("b.md", "graph paper\nthe GRAPH", &[]),
        doc("c.md", "paragraph only", &["work/cs"]),
        doc("Notes/Cat.md", "a cat; concatenate", &[]),
        doc("d.md", "id-42 and id-7, x.y", &[]),
    ]
}

#[test]
fn options_off_match_the_default_search() {
    let v = opt_vault();
    for q in ["graph", "\"graph paper\"", "graph -theory", "cat OR paper", "path:notes", "file:CAT", "tag:work", "content:id"] {
        assert_eq!(found(q, &v, SearchOptions::default()), paths(&run(q, &v)), "{q}");
    }
    assert_eq!(parse_query_with("Graph", &SearchOptions::default()), parse_query("Graph"));
}

#[test]
fn match_case() {
    let v = opt_vault();
    assert_eq!(found("GRAPH", &v, CASE), ["b.md"]);
    assert_eq!(found("Graph", &v, CASE), ["a.md"]);
    assert_eq!(found("graph", &v, CASE), ["a.md", "b.md", "c.md"]);
    assert_eq!(marked("graph", &v[1], CASE), ["graph"]);
    assert_eq!(parse_query_with("Graph", &CASE), Some(w("Graph")));
}

#[test]
fn match_case_keeps_query_syntax() {
    let v = opt_vault();
    assert_eq!(found("graph -GRAPH", &v, CASE), ["a.md", "c.md"]);
    assert_eq!(found("Graph OR GRAPH", &v, CASE), ["a.md", "b.md"]);
    assert_eq!(found("\"the GRAPH\"", &v, CASE), ["b.md"]);
    assert_eq!(found("path:Notes", &v, CASE), ["Notes/Cat.md"]);
    assert!(found("path:notes", &v, CASE).is_empty());
    assert_eq!(found("file:Cat", &v, CASE), ["Notes/Cat.md"]);
    // tags are case-insensitive in Obsidian whatever the toggle
    assert_eq!(found("tag:#Work", &v, CASE), ["c.md"]);
}

#[test]
fn whole_word() {
    let v = opt_vault();
    assert_eq!(found("graph", &v, WORD), ["a.md", "b.md"], "not inside 'paragraph'; ignores case");
    assert_eq!(marked("graph", &v[0], WORD), ["Graph"], "not inside 'graphs'");
    assert_eq!(found("cat", &v, WORD), ["Notes/Cat.md"]);
    assert_eq!(marked("cat", &v[3], WORD), ["cat"], "concatenate is not highlighted");
    assert_eq!(found("graph paper", &v, WORD), ["b.md"]);
    assert_eq!(found("\"graph paper\"", &v, WORD), ["b.md"]);
    assert_eq!(found("graph -paper", &v, WORD), ["a.md"]);
    assert_eq!(found("id-42", &v, WORD), ["d.md"], "punctuation inside the term is literal");
    assert_eq!(found("x.y", &v, WORD), ["d.md"]);
    assert!(found("x", &v, WORD).len() == 1 && found("y", &v, WORD).len() == 1);
}

#[test]
fn whole_word_and_match_case() {
    let v = opt_vault();
    let o = SearchOptions { match_case: true, whole_word: true, regex: false };
    assert_eq!(found("GRAPH", &v, o), ["b.md"]);
    assert_eq!(found("Graph", &v, o), ["a.md"]);
    assert_eq!(found("graph", &v, o), ["b.md"]);
    assert_eq!(marked("graph", &v[1], o), ["graph"]);
}

#[test]
fn regex() {
    let v = opt_vault();
    assert_eq!(found(r"id-\d{2}\b", &v, REGEX), ["d.md"]);
    assert_eq!(marked(r"id-\d+", &v[4], REGEX), ["id-42", "id-7"]);
    assert_eq!(found("^the", &v, REGEX), ["b.md"], "^ anchors at each line");
    assert_eq!(found("graphs?$", &v, REGEX), ["a.md", "b.md"], "$ anchors at each line, ignoring case");
    assert_eq!(found(r"x\.y", &v, REGEX), ["d.md"]);
    assert_eq!(found("x.y", &v, SearchOptions::default()), ["d.md"]);
    assert!(found(r"x\.y", &v, SearchOptions::default()).is_empty(), "without regex, backslashes are literal");
    assert_eq!(found("^Notes/", &v, REGEX), ["Notes/Cat.md"], "matches the path too");
}

#[test]
fn regex_ignores_query_syntax() {
    let v = opt_vault();
    assert_eq!(parse_query_with(" a|b -c ", &REGEX), Some(Expr::Term(Term::Regex("a|b -c".into()))));
    assert_eq!(found("cat OR paper", &v, REGEX), Vec::<String>::new(), "OR is literal text");
    assert_eq!(found("cat|paper", &v, REGEX), ["b.md", "Notes/Cat.md"]);
    assert_eq!(found("path:", &v, REGEX), Vec::<String>::new());
    assert_eq!(parse_query_with("   ", &REGEX), None);
}

#[test]
fn regex_with_case_and_whole_word() {
    let v = opt_vault();
    let case = SearchOptions { match_case: true, ..REGEX };
    assert_eq!(found("GR[A-Z]PH", &v, case), ["b.md"]);
    assert_eq!(found("GR[A-Z]PH", &v, REGEX), ["a.md", "b.md", "c.md"]);
    let word = SearchOptions { whole_word: true, ..REGEX };
    assert_eq!(found("graph|cat", &v, word), ["a.md", "b.md", "Notes/Cat.md"], "the boundary wraps the whole alternation");
    assert_eq!(marked("graph|cat", &v[3], word), ["cat"]);
    let all = SearchOptions { match_case: true, whole_word: true, regex: true };
    assert_eq!(found("Gr\\w+", &v, all), ["a.md"]);
}

#[test]
fn invalid_regex_is_an_error_not_a_panic() {
    let v = opt_vault();
    let err = run_with("(unclosed", &v, REGEX).unwrap_err();
    assert!(!err.is_empty());
    assert!(run_with("(unclosed", &v, SearchOptions::default()).is_ok(), "literal without regex");
    assert!(run_with("[", &v, WORD).is_ok(), "whole word escapes the term");
}

#[test]
fn empty_regex_matches_are_not_highlighted() {
    let d = doc("n.md", "abc", &[]);
    assert!(marked("x*", &d, REGEX).is_empty());
    assert_eq!(marked("b*", &d, REGEX), ["b"]);
}

#[test]
fn match_case_keeps_unicode_offsets() {
    let d = doc("n.md", "Caffè CAFFÈ caffè", &[]);
    assert_eq!(marked("CAFFÈ", &d, CASE), ["CAFFÈ"]);
    assert_eq!(marked("caffè", &d, WORD), ["Caffè", "CAFFÈ", "caffè"]);
    assert_eq!(marked("caff.", &d, REGEX), ["Caffè", "CAFFÈ", "caffè"]);
}

#[test]
fn large_vault_is_fast_with_every_option() {
    let para = "Pack my box with five dozen liquor jugs, and a few more words to pad the line. ";
    let docs: Vec<SearchDoc> = (0..240).map(|i| doc(&format!("d{i}/n{i}.md"), &para.repeat(57), &[])).collect();
    let refs: Vec<&SearchDoc> = docs.iter().collect();
    let budget = if cfg!(debug_assertions) { 2000.0 } else { 100.0 };
    for (q, o) in [("box liquor -zebra", CASE), ("box liquor -zebra", WORD), (r"b\w+ with", REGEX), (r"\bj\w+s\b", SearchOptions { whole_word: true, match_case: true, regex: true })] {
        let e = parse_query_with(q, &o).unwrap();
        let t = std::time::Instant::now();
        let hits = search_with(&e, &refs, &o).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(hits.len(), 240, "{q} {o:?}");
        assert!(ms < budget, "{q} {o:?} took {ms:.1} ms");
    }
}

#[test]
fn regex_lines_end_before_a_windows_line_ending() {
    let v = [doc("w.md", "one\r\ntwo\r\n", &[])];
    assert_eq!(marked("^t.o$", &v[0], REGEX), ["two"]);
    assert_eq!(marked("o.*", &v[0], REGEX), ["one", "o"], "the line ending isn't part of the line");
}

#[test]
fn whole_word_next_to_symbols() {
    let o = SearchOptions { whole_word: true, ..Default::default() };
    let d = doc("A.md", "C++ and C, not ABC++; see #tag, #tags and x#tag. (it)", &[]);
    assert_eq!(marked("C++", &d, o), ["C++"]);
    assert_eq!(marked("#tag", &d, o), ["#tag", "#tag"]);
    assert_eq!(marked("\"(it)\"", &d, o), ["(it)"]);
    assert_eq!(marked("c", &d, o), ["C", "C"]);
    let d = doc("B.md", "perché perch è_a è", &[]);
    assert_eq!(marked("perch", &d, o).len(), 1, "accented letters are part of the word");
    assert_eq!(marked("è", &d, o).len(), 1);
}

#[test]
fn unfinished_queries_find_what_is_there_so_far() {
    let d = [doc("A.md", "alpha beta", &["work"])];
    for q in ["\"alpha", "(alpha", "alpha)", "alpha OR", "OR alpha", "alpha -", "((alpha) beta", "alpha tag:", "-(", ")(", "\"\" alpha"] {
        let hits = parse_query(q).map(|_| run(q, &d).len());
        assert!(matches!(hits, None | Some(1)), "{q}: {hits:?}");
    }
    assert!(parse_query("()").is_none() && parse_query("- \"\" tag:").is_none());
}

#[test]
fn names_are_found_however_their_accents_are_written() {
    let (nfc, nfd) = ("caff\u{e8}", "caffe\u{300}");
    let d = [doc(&format!("Menu/{nfd}.md"), "x", &[]), doc(&format!("{nfc}/b.md"), "x", &[])];
    for q in [nfc, nfd] {
        assert_eq!(run(q, &d).len(), 2, "{q:?}");
        assert_eq!(run(&format!("path:{q}"), &d).len(), 2);
        assert_eq!(run(&format!("file:{q}"), &d).len(), 1);
        let o = SearchOptions { whole_word: true, match_case: true, regex: false };
        assert_eq!(search_with(&parse_query_with(q, &o).unwrap(), &d.iter().collect::<Vec<_>>(), &o).unwrap().len(), 2);
    }
    // text is found as it was typed
    let d = [doc("A.md", nfd, &[])];
    assert_eq!((run(nfd, &d).len(), run(nfc, &d).len()), (1, 0));
}
