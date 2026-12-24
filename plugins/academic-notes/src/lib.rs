//! Academic Notes (replaces the community plugin of the same name; reimplemented from its
//! observed behaviour, none of its code): callout styling for its environments with its palettes,
//! numbering per section, references (`[[#^lemma1]]` shows "lem 1.1"), algorithm pseudocode with
//! line numbers, the end-of-proof mark, numbered figures, tables and referenced equations,
//! environments that people change and add in the settings, and the ```` ```academic-toc ````
//! contents block.

mod environments;
mod numbering;
mod pseudocode;

use environments::{Catalogue, Group};
use serde_json::{Map, Value};
use tephra_plugin_api::{export_plugin, BlockRequest, BodyRequest, Callout, CalloutRules, Item, Label, Line, Output, Plugin};

pub struct AcademicNotes;

export_plugin!(AcademicNotes);

impl Plugin for AcademicNotes {
    /// ```` ```academic-toc ````: `depth: N` inside the block overrides the setting. The H1 is
    /// the title, so it is never listed.
    fn render_block(request: &BlockRequest) -> Output {
        let own = request.code.lines().find_map(|l| l.trim().strip_prefix("depth:").and_then(|d| d.trim().parse::<u8>().ok()));
        Output::Contents { title: "Contents".into(), depth: own.unwrap_or(toc_depth(&request.settings)).clamp(2, 6) }
    }

    fn callout_rules(settings: &Map<String, Value>) -> CalloutRules {
        let callouts = environments::all(settings)
            .into_iter()
            .map(|env| {
                let algorithm = env.group == Group::Algorithm;
                Callout {
                    kinds: env.kinds,
                    look: env.look,
                    light: env.light,
                    dark: env.dark,
                    // a subfigure has a letter and no name
                    name: if env.group == Group::Subfigure { String::new() } else { env.about.name.clone() },
                    end_mark: (env.about.key == "proof").then(|| "\u{25A1}".into()),
                    draws_body: algorithm,
                    closers: if algorithm { CLOSERS.iter().map(|(o, c)| (o.to_string(), c.to_string())).collect() } else { Vec::new() },
                    environment: Some(env.about),
                }
            })
            .collect();
        CalloutRules { callouts, preview_references: true, contents_depth: toc_depth(settings) }
    }

    fn labels(items: &[Item], settings: &Map<String, Value>) -> Vec<Option<Label>> {
        numbering::number(items, &Catalogue::new(settings))
    }

    fn callout_body(request: &BodyRequest) -> Output {
        // a block id on its own line isn't part of the algorithm
        let source: Vec<&str> = request.body.lines().filter(|l| !(l.trim().starts_with('^') && !l.trim().contains(' '))).collect();
        let algorithm = match pseudocode::parse(&source.join("\n")) {
            Ok(a) => a,
            Err(e) => return Output::Message { text: format!("Algorithm syntax error: {e}"), error: true },
        };
        let default = request.settings.get("algorithmLineNumbers").and_then(Value::as_bool).unwrap_or(true);
        let numbered = line_numbers(&request.meta, default, algorithm.line_numbers);
        let mut last = 0;
        let lines = algorithm.lines.into_iter().map(|l| {
            let number = (numbered && l.numbered).then(|| {
                last += 1;
                last
            });
            Line { depth: l.depth, number, parts: l.parts }
        });
        Output::Lines(lines.collect())
    }
}

fn toc_depth(settings: &Map<String, Value>) -> u8 {
    settings.get("tocDepth").and_then(Value::as_f64).unwrap_or(3.0).clamp(1.0, 6.0) as u8
}

const CLOSERS: &[(&str, &str)] = &[
    ("IF", "\\ENDIF"),
    ("FOR", "\\ENDFOR"),
    ("FORALL", "\\ENDFOR"),
    ("WHILE", "\\ENDWHILE"),
    ("REPEAT", "\\UNTIL{}"),
    ("UPON", "\\ENDUPON"),
    ("PROCEDURE", "\\ENDPROCEDURE"),
    ("FUNCTION", "\\ENDFUNCTION"),
];

/// Whether an algorithm callout numbers its lines: the setting, the `|lines=true|false` meta and
/// `\begin{algorithmic}[0|1]` in the source must all allow it (as the plugin's switch, callout
/// metadata and environment flag combine).
fn line_numbers(meta: &str, default: bool, parsed: Option<bool>) -> bool {
    let meta_flag = meta.split(['|', ',', ' ']).find_map(|m| match m.trim() {
        "lines=true" => Some(true),
        "lines=false" => Some(false),
        _ => None,
    });
    default && meta_flag != Some(false) && parsed != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tephra_plugin_api::{Look, Rgba};

    fn body(meta: &str, body: &str) -> Output {
        AcademicNotes::callout_body(&BodyRequest { kind: "algorithm".into(), meta: meta.into(), body: body.into(), settings: Default::default() })
    }

    #[test]
    fn lines_are_numbered_unless_told_otherwise() {
        let numbers = |o: Output| match o {
            Output::Lines(l) => l.into_iter().map(|l| l.number).collect::<Vec<_>>(),
            o => panic!("{o:?}"),
        };
        let code = "\\INPUT x\n\\STATE a\n\\STATE b\n^alg1";
        assert_eq!(numbers(body("", code)), [None, Some(1), Some(2)]);
        assert_eq!(numbers(body("lines=false", code)), [None; 3]);
        assert!(matches!(body("", "\\IF x"), Output::Message { text, error: true } if text.starts_with("Algorithm syntax error")));
    }

    #[test]
    fn every_type_has_one_look() {
        let rules = AcademicNotes::callout_rules(&Default::default());
        let mut kinds: Vec<String> = rules.callouts.iter().flat_map(|c| c.kinds.clone()).collect();
        let n = kinds.len();
        kinds.sort();
        kinds.dedup();
        assert_eq!(kinds.len(), n);
        let of = |k: &str| rules.callouts.iter().find(|c| c.kinds.iter().any(|x| x == k)).unwrap();
        assert_eq!((of("axm").name.as_str(), of("axm").look, of("axm").dark), ("Axiom", Look::Badge, Rgba(0x83, 0xbb, 0xce, 1.0)));
        assert!(of("alg").draws_body && of("pf").end_mark.is_some());
        assert_eq!(rules.contents_depth, 3);
    }

    #[test]
    fn settings_change_and_add_environments() {
        let settings = json!({
            "customEnvironments": r##"{"observation": {"name": "Observation", "abbr": "obs", "style": "remark", "numbered": true}, "fact": {"name": "Fact", "style": "lem", "light": "#010203"}, "tbl": {"name": "Taken"}}"##,
            "referenceOverrides": r#"{"thm": {"name": "Satz", "abbr": "S."}, "fig": {"name": "x"}, "equation": {"format": "({number})"}}"#,
            "paletteAppearance": r##"{"forest": {"thm": {"light": "#a0b0c0"}}, "sky": {"thm": {"light": "#ffffff"}}}"##,
            "lightPalette": "forest",
            "darkPalette": "gone"
        });
        let settings = settings.as_object().unwrap();
        let rules = AcademicNotes::callout_rules(settings);
        let of = |k: &str| rules.callouts.iter().find(|c| c.environment.as_ref().unwrap().key == k).unwrap();
        assert_eq!((of("thm").name.as_str(), of("thm").light, of("thm").dark), ("Satz", Rgba(0xa0, 0xb0, 0xc0, 1.0), Rgba(0x83, 0xbb, 0xce, 1.0)));
        assert_eq!((of("observation").look, of("observation").light, of("observation").kinds.len()), (Look::Soft, of("def").light, 1));
        assert_eq!((of("fact").look, of("fact").light, of("fact").dark), (Look::Badge, Rgba(1, 2, 3, 1.0), of("lem").dark));
        assert!(!rules.callouts.iter().any(|c| c.name == "Taken"));
        let item = |kind: &str| Item::Callout { kind: kind.into(), parent: None };
        let items = [item("theorem"), item("observation"), item("fact"), Item::Equation { tag: None, referenced: true }];
        let shown = |s: &Map<String, Value>| AcademicNotes::labels(&items, s).into_iter().flatten().map(|l| (l.text, l.reference)).collect::<Vec<_>>();
        let expected = [("Satz 1", "S. 1"), ("Observation 1", "obs 1"), ("Fact 1", "fact 1"), ("(1)", "(1)")].map(|(a, b)| (a.to_string(), b.to_string()));
        assert_eq!(shown(settings), expected);
        let mut long = settings.clone();
        long.insert("shortReferences".into(), false.into());
        assert_eq!(shown(&long)[0].1, "Satz 1");
    }

    #[test]
    fn the_contents_block_can_set_its_depth() {
        let c = Rgba::default();
        let colors = tephra_plugin_api::Colors { text: c, muted: c, line: c, background: c };
        let depth = |code: &str| match AcademicNotes::render_block(&BlockRequest { language: "academic-toc".into(), code: code.into(), width: 600.0, colors, settings: Default::default() }) {
            Output::Contents { depth, .. } => depth,
            o => panic!("{o:?}"),
        };
        assert_eq!((depth(""), depth("depth: 5"), depth("depth: 1")), (3, 5, 2));
    }
}
