//! Numbering of theorem-like callouts and algorithms, reimplemented from Academic Notes'
//! observed output (its code is not used): with the vault's settings (`numbering: section`,
//! `sectionNumberSource: order`, separate counters per type) a note's H2 headings are its
//! sections, numbered in order. Inside section `s` the n-th callout of a type is `s.n`; before
//! the first H2 it is `0.n`; a note without H2 headings numbers plainly (`n`). Proofs,
//! remarks and solutions are not numbered; references to them show their name and title.
//!
//! Also observed on a synthetic vault:
//! - `[!figure]` and `[!table]` callouts: "Figure 1.2" / "Table 1.1" (own counters, same
//!   sections); `[!subfigure]`s inside a figure are (a), (b)…
//! - Equations (`equationMode: referenced`): a `$$…$$` block is numbered "(1.2)" only if a link
//!   somewhere in the vault points at it, by its block id (`^eq1` on the line after the closing
//!   `$$`) or by a `\label{eq:x}` inside it (`[[#^eq:x]]`). Equations have their own counter per
//!   section; unreferenced ones take no number. `\tag{…}` keeps its own tag and doesn't count.
//! - References show "fig 1.2", "tab 1.1", "eq:1.2" (the formats in Academic Notes' settings).

use std::collections::HashMap;

use tephra_plugin_api::{Item, Label};

use crate::environments::{Catalogue, Group};

/// The label of each item (None: it has neither a number nor a name).
pub fn number(items: &[Item], envs: &Catalogue) -> Vec<Option<Label>> {
    let sectioned = items.contains(&Item::Heading { level: 2 });
    let mut section = 0usize;
    let mut counters: HashMap<&str, usize> = HashMap::new();
    // figures by position: their number, and subfigures so far
    let mut figures: HashMap<usize, (String, u8)> = HashMap::new();
    let mut labels = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let env = match item {
            Item::Heading { level } => {
                if *level == 2 {
                    section += 1;
                    counters.clear();
                }
                None
            }
            Item::Callout { kind, .. } => envs.of(kind),
            Item::Equation { referenced, .. } => referenced.then(|| envs.equation()),
        };
        let Some(env) = env else {
            labels.push(None);
            continue;
        };
        let mut next = || {
            let n = counters.entry(&env.about.key).or_insert(0);
            *n += 1;
            if sectioned { format!("{section}.{n}") } else { n.to_string() }
        };
        let label = |text: String, num: Option<&str>| Label { text, reference: envs.reference(env, num) };
        labels.push(match item {
            Item::Equation { tag: Some(tag), .. } => Some(label(String::new(), Some(tag))),
            Item::Equation { .. } => {
                let num = next();
                Some(label(format!("({num})"), Some(&num)))
            }
            Item::Callout { parent, .. } if env.group == Group::Subfigure => {
                let mut around = *parent;
                while let Some(p) = around.filter(|p| !figures.contains_key(p)) {
                    around = match items.get(p) {
                        Some(Item::Callout { parent, .. }) if parent.is_none_or(|q| q < p) => *parent,
                        _ => None,
                    };
                }
                around.and_then(|p| figures.get_mut(&p)).map(|(num, k)| {
                    let letter = (b'a' + *k % 26) as char;
                    *k = k.wrapping_add(1);
                    label(format!("({letter})"), Some(&format!("{num} ({letter})")))
                })
            }
            _ if !env.about.numbered => Some(label(String::new(), None)),
            _ => {
                let num = next();
                let label = label(format!("{} {num}", env.about.name), Some(&num));
                if env.group == Group::Figure {
                    figures.insert(at, (num, 0));
                }
                Some(label)
            }
        });
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    const H2: Item = Item::Heading { level: 2 };

    fn c(kind: &str) -> Item {
        inside(None, kind)
    }

    fn inside(parent: Option<usize>, kind: &str) -> Item {
        Item::Callout { kind: kind.into(), parent }
    }

    fn eq(referenced: bool, tag: Option<&str>) -> Item {
        Item::Equation { tag: tag.map(String::from), referenced }
    }

    fn labels(items: &[Item]) -> Vec<(String, String)> {
        let l = number(items, &Catalogue::new(&Default::default()));
        assert_eq!(l.len(), items.len());
        l.into_iter().flatten().map(|l| (l.text, l.reference)).collect()
    }

    fn texts(items: &[Item]) -> Vec<String> {
        labels(items).into_iter().map(|l| l.0).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn sections_are_h2_headings() {
        let items = [Item::Heading { level: 1 }, c("def"), H2, c("prop"), c("thm"), inside(Some(4), "pf"), Item::Heading { level: 3 }, c("thm"), H2, c("lem"), c("lemma"), c("algorithm"), c("rem")];
        assert_eq!(texts(&items), ["Definition 0.1", "Proposition 1.1", "Theorem 1.1", "Theorem 1.2", "Lemma 2.1", "Lemma 2.2", "Algorithm 2.1"]);
    }

    #[test]
    fn no_h2_numbers_plainly() {
        let items = [Item::Heading { level: 3 }, c("thm"), c("def"), c("def"), c("claim"), c("pf"), inside(Some(5), "claim")];
        assert_eq!(texts(&items), ["Theorem 1", "Definition 1", "Definition 2", "Claim 1", "Claim 2"]);
    }

    #[test]
    fn figures_tables_subfigures() {
        let items = [c("figure"), H2, c("figure"), c("figure"), inside(Some(3), "subfigure"), inside(Some(3), "note"), inside(Some(5), "subfigure"), c("table"), c("thm"), H2, c("table"), c("subfigure")];
        let got = labels(&items);
        let got: Vec<(&str, &str)> = got.iter().map(|l| (l.0.as_str(), l.1.as_str())).collect();
        assert_eq!(got, [("Figure 0.1", "fig 0.1"), ("Figure 1.1", "fig 1.1"), ("Figure 1.2", "fig 1.2"), ("(a)", "fig 1.2 (a)"), ("(b)", "fig 1.2 (b)"), ("Table 1.1", "tab 1.1"), ("Theorem 1.1", "thm 1.1"), ("Table 2.1", "tab 2.1")]);
    }

    #[test]
    fn unnumbered_environments_have_a_reference() {
        assert_eq!(labels(&[c("pf"), c("thm")]), [(String::new(), "pf \u{b7} {title}".into()), ("Theorem 1".into(), "thm 1".into())]);
    }

    #[test]
    fn each_type_counts_on_its_own() {
        assert_eq!(texts(&[c("claim"), c("conjecture"), c("clm"), c("def"), c("asm")]), ["Claim 1", "Conjecture 1", "Claim 2", "Definition 1", "Assumption 1"]);
    }

    #[test]
    fn only_referenced_equations_are_numbered() {
        let items = [H2, eq(true, None), eq(false, None), eq(true, None), eq(true, Some("7")), eq(true, None), H2, eq(true, None)];
        let got = labels(&items);
        let got: Vec<(&str, &str)> = got.iter().map(|l| (l.0.as_str(), l.1.as_str())).collect();
        assert_eq!(got, [("(1.1)", "eq:1.1"), ("(1.2)", "eq:1.2"), ("", "eq:7"), ("(1.3)", "eq:1.3"), ("(2.1)", "eq:2.1")]);
        assert_eq!(labels(&[eq(true, None), c("figure")]).into_iter().map(|l| l.1).collect::<Vec<_>>(), ["eq:1", "fig 1"], "no H2: plain numbers");
    }

    #[test]
    fn a_parent_that_makes_no_sense_ends_the_search() {
        assert!(labels(&[inside(Some(0), "subfigure"), inside(Some(9), "subfigure")]).is_empty());
    }
}
