//! Academic Notes (replaces the community plugin of the same name; reimplemented from its
//! observed behaviour, none of its code): callout styling for its environments with its palettes,
//! numbering per section, references (`[[#^lemma1]]` shows "lem 1.1"), algorithm pseudocode with
//! line numbers, the end-of-proof mark, numbered figures, tables and referenced equations, and
//! the ```` ```academic-toc ```` contents block.

mod numbering;
mod pseudocode;

use serde_json::{Map, Value};
use tephra_plugin_api::{export_plugin, BlockRequest, BodyRequest, Callout, CalloutRules, Item, Label, Line, Look, Output, Plugin, Rgba};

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
        let (light, dark) = (palette(text(settings, "lightPalette", "forest")), palette(text(settings, "darkPalette", "colorful-dark")));
        let callouts = ENVS
            .iter()
            .map(|&(group, name, kinds)| {
                let accent = match group {
                    "def" | "algorithm" => 0,
                    "thm" => 1,
                    "lem" => 2,
                    "prop" => 3,
                    "cor" => 4,
                    "claim" => 5,
                    "example" => 6,
                    _ => 7,
                };
                let look = match group {
                    "proof" | "remark" => Look::Soft,
                    "algorithm" => Look::Rules,
                    "figure" => Look::CaptionBelow,
                    "table" => Look::CaptionAbove,
                    _ => Look::Badge,
                };
                let algorithm = group == "algorithm";
                Callout {
                    kinds: kinds.iter().map(|k| k.to_string()).collect(),
                    look,
                    light: color(light[accent]),
                    dark: color(dark[accent]),
                    name: name.into(),
                    end_mark: (group == "proof").then(|| "\u{25A1}".into()),
                    draws_body: algorithm,
                    closers: if algorithm { CLOSERS.iter().map(|(o, c)| (o.to_string(), c.to_string())).collect() } else { Vec::new() },
                }
            })
            .collect();
        CalloutRules { callouts, preview_references: true, contents_depth: toc_depth(settings) }
    }

    fn labels(items: &[Item], settings: &Map<String, Value>) -> Vec<Option<Label>> {
        let format = |key, default| Some(text(settings, key, default)).filter(|f| f.contains("{number}")).unwrap_or(default).to_string();
        let formats = numbering::Formats {
            theorem: format("theoremFormat", "{type} {number}"),
            figure: format("figureFormat", "fig {number}"),
            table: format("tableFormat", "tab {number}"),
            algorithm: format("algorithmFormat", "alg {number}"),
            equation: format("eqFormat", "eq:{number}"),
        };
        numbering::number(items, &formats)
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

fn text<'a>(settings: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    settings.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn toc_depth(settings: &Map<String, Value>) -> u8 {
    settings.get("tocDepth").and_then(Value::as_f64).unwrap_or(3.0).clamp(1.0, 6.0) as u8
}

/// Groups with a colour and a look, the name shown, and the types.
const ENVS: &[(&str, &str, &[&str])] = &[
    ("def", "Definition", &["def", "definition"]),
    ("def", "Assumption", &["asm", "assumption"]),
    ("thm", "Theorem", &["thm", "theorem"]),
    ("thm", "Axiom", &["axiom", "axm"]),
    ("thm", "Hypothesis", &["hyp", "hypothesis"]),
    ("lem", "Lemma", &["lem", "lemma"]),
    ("prop", "Proposition", &["prop", "prp", "proposition"]),
    ("cor", "Corollary", &["cor", "corollary"]),
    ("claim", "Claim", &["claim", "clm"]),
    ("claim", "Conjecture", &["conjecture", "cnj"]),
    ("example", "Example", &["example", "exm", "ex", "exa"]),
    ("example", "Exercise", &["exercise", "exr"]),
    ("solution", "Solution", &["solution", "sol"]),
    ("proof", "Proof", &["proof", "pf"]),
    ("remark", "Remark", &["remark", "rem", "rmk"]),
    ("algorithm", "Algorithm", &["algorithm", "alg"]),
    ("figure", "Figure", &["figure", "fig"]),
    ("figure", "", &["subfigure"]),
    ("table", "Table", &["table", "tab"]),
];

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

fn color(hex: u32) -> Rgba {
    Rgba((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 1.0)
}

/// (def, thm, lem, prop, cor, claim, example, proof) accents per palette.
fn palette(name: &str) -> [u32; 8] {
    match name {
        "colorful-dark" => [0x86ca98, 0x83bbce, 0xb7a7ca, 0xb8c984, 0x8dcbb4, 0x9baed0, 0xdec178, 0xa8b898],
        "colorful" => [0x247651, 0x286b76, 0x71628c, 0x62752e, 0x42786b, 0x44698c, 0x946b2f, 0x687252],
        _ /* forest */ => [0x2e7055, 0x296a70, 0x537354, 0x73723d, 0x367d69, 0x477486, 0x87653e, 0x5c6d61],
    }
}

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
