//! The environments: the ones that come with the plugin, and what the settings change and add.

use std::collections::HashMap;

use serde_json::{Map, Value};
use tephra_plugin_api::environments::{appearance, changes, customs, fill, Change, Environment};
use tephra_plugin_api::{Look, Rgba};

/// What an environment's number counts with, and where its reference format comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Theorem,
    Algorithm,
    Figure,
    Subfigure,
    Table,
    Equation,
}

#[derive(Clone, Debug)]
pub struct Env {
    pub about: Environment,
    pub group: Group,
    pub look: Look,
    pub light: Rgba,
    pub dark: Rgba,
    /// The callout types.
    pub kinds: Vec<String>,
}

type Row = (&'static str, &'static str, &'static str, Group, &'static str, bool, &'static [&'static str]);

/// Key, name, short name, group, the colour of the palette, whether it is numbered, and the types.
const BUILT_IN: &[Row] = &[
    ("thm", "Theorem", "thm", Group::Theorem, "thm", true, &["thm", "theorem"]),
    ("def", "Definition", "def", Group::Theorem, "def", true, &["def", "definition"]),
    ("lem", "Lemma", "lem", Group::Theorem, "lem", true, &["lem", "lemma"]),
    ("prop", "Proposition", "prop", Group::Theorem, "prop", true, &["prop", "prp", "proposition"]),
    ("cor", "Corollary", "cor", Group::Theorem, "cor", true, &["cor", "corollary"]),
    ("claim", "Claim", "clm", Group::Theorem, "claim", true, &["claim", "clm"]),
    ("conjecture", "Conjecture", "conj", Group::Theorem, "claim", true, &["conjecture", "cnj"]),
    ("axiom", "Axiom", "ax", Group::Theorem, "thm", true, &["axiom", "axm"]),
    ("assumption", "Assumption", "asm", Group::Theorem, "def", true, &["asm", "assumption"]),
    ("hypothesis", "Hypothesis", "hyp", Group::Theorem, "thm", true, &["hyp", "hypothesis"]),
    ("example", "Example", "ex", Group::Theorem, "example", true, &["example", "exm", "ex", "exa"]),
    ("exercise", "Exercise", "exr", Group::Theorem, "example", true, &["exercise", "exr"]),
    ("solution", "Solution", "sol", Group::Theorem, "proof", false, &["solution", "sol"]),
    ("proof", "Proof", "pf", Group::Theorem, "proof", false, &["proof", "pf"]),
    ("remark", "Remark", "rem", Group::Theorem, "def", false, &["remark", "rem", "rmk"]),
    ("algorithm", "Algorithm", "alg", Group::Algorithm, "def", true, &["algorithm", "alg"]),
    ("figure", "Figure", "fig", Group::Figure, "proof", true, &["figure", "fig"]),
    ("subfigure", "Subfigure", "fig", Group::Subfigure, "proof", true, &["subfigure", "subfig"]),
    ("table", "Table", "tab", Group::Table, "proof", true, &["table", "tab", "tbl"]),
    ("equation", "Equation", "eq", Group::Equation, "proof", true, &[]),
];

/// The palettes of Obsidian's Academic Notes (MIT, copyright 2026 Academic Notes contributors),
/// each with the colours of [`ROLES`].
const PALETTES: &[(&str, [u32; 8])] = &[
    ("sakura", [0xa94d70, 0x83507f, 0xad5d79, 0x8d657a, 0xa8616f, 0x965b8f, 0xa26756, 0x806771]),
    ("mint", [0x23786b, 0x2d6a79, 0x507d70, 0x657b59, 0x32827e, 0x527988, 0x647e57, 0x536c67]),
    ("sky", [0x326d99, 0x475f95, 0x586faa, 0x467e90, 0x527b97, 0x6c719a, 0x637b78, 0x5e6c7b]),
    ("forest", [0x2e7055, 0x296a70, 0x537354, 0x73723d, 0x367d69, 0x477486, 0x87653e, 0x5c6d61]),
    ("mauve", [0x7c588c, 0x615b8d, 0x8f6a90, 0x7f6a80, 0x766283, 0x6b6c94, 0x946a7f, 0x726574]),
    ("golden", [0x88712e, 0x8a603d, 0x89744a, 0x727039, 0x8c733f, 0x806344, 0x9f6b41, 0x70644c]),
    ("cherry", [0x9c3a55, 0x873950, 0xa94d59, 0x905466, 0xa95e64, 0x865275, 0xa56650, 0x7e5d65]),
    ("prussian", [0x28558a, 0x324775, 0x456a91, 0x356876, 0x465c86, 0x5b5b83, 0x5d756e, 0x4e6073]),
    ("vampire", [0xdf939e, 0xc897ba, 0xe6a7ab, 0xcba2b2, 0xe4b2ae, 0xb8a3ce, 0xe0b995, 0xbfa8b0]),
    ("abyss", [0x82b6df, 0x8aa0d8, 0x9ab7dd, 0x87c3ca, 0x9dc9d6, 0xb0b1d7, 0xa9c8bc, 0x9daebc]),
    ("radiation", [0xb8ce86, 0x9dc7b8, 0xafcf9b, 0xcfca89, 0xa6c99b, 0x9abfbf, 0xd4bd8f, 0xacb7a0]),
    ("colorful", [0x247651, 0x286b76, 0x71628c, 0x62752e, 0x42786b, 0x44698c, 0x946b2f, 0x687252]),
    ("colorful-dark", [0x86ca98, 0x83bbce, 0xb7a7ca, 0xb8c984, 0x8dcbb4, 0x9baed0, 0xdec178, 0xa8b898]),
];
const ROLES: [&str; 8] = ["def", "thm", "lem", "prop", "cor", "claim", "example", "proof"];

fn palette(name: &str) -> Option<&'static [u32; 8]> {
    PALETTES.iter().find(|(n, _)| *n == name).map(|(_, colors)| colors)
}

fn rgba(hex: u32) -> Rgba {
    Rgba((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 1.0)
}

pub fn text<'a>(settings: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    settings.get(key).and_then(Value::as_str).unwrap_or(default)
}

/// Whether `kind` is a type of the plugin's own, which nobody can add.
fn taken(kind: &str) -> bool {
    BUILT_IN.iter().any(|(key, .., kinds)| *key == kind || kinds.contains(&kind))
}

/// Every environment, with the settings applied.
pub fn all(settings: &Map<String, Value>) -> Vec<Env> {
    let (changes, colors) = (changes(settings), appearance(settings));
    let accent = |key: &str, role: &str, own: Option<&str>, setting: &str, mode: &str, default: &'static str| {
        let name = text(settings, setting, default);
        let chosen = colors.get(name).and_then(|p| p.get(key)?.get(mode)?.as_str()).or(own);
        let chosen = chosen.and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok());
        let role = ROLES.iter().position(|r| *r == role).unwrap_or(0);
        rgba(chosen.unwrap_or_else(|| palette(name).or(palette(default)).map_or(0, |p| p[role])))
    };
    let format = |group: Group| {
        let (setting, stock, own) = match group {
            Group::Theorem => return Some(text(settings, "theoremFormat", "")).filter(|f| f.contains("{number}")).unwrap_or("{type} {number}").to_string(),
            Group::Algorithm => ("algorithmFormat", "alg {number}", "{abbr} {number}"),
            Group::Figure | Group::Subfigure => ("figureFormat", "fig {number}", "{abbr} {number}"),
            Group::Table => ("tableFormat", "tab {number}", "{abbr} {number}"),
            Group::Equation => ("eqFormat", "eq:{number}", "{abbr}:{number}"),
        };
        // the stock format spells the short name out, which would then not change with it
        Some(text(settings, setting, stock)).filter(|f| *f != stock && f.contains("{number}")).unwrap_or(own).to_string()
    };
    let look = |key: &str| match key {
        "proof" | "remark" => Look::Soft,
        "algorithm" => Look::Rules,
        "figure" | "subfigure" => Look::CaptionBelow,
        "table" => Look::CaptionAbove,
        _ => Look::Badge,
    };
    let env = |key: &str, name: &str, abbr: &str, group: Group, role: &str, numbered: bool| {
        let change = changes.get(key).cloned().unwrap_or_default();
        let Change { name: own_name, abbr: own_abbr, format: own_format } = change;
        Env {
            about: Environment {
                key: key.into(),
                name: own_name.unwrap_or_else(|| name.into()),
                abbr: own_abbr.unwrap_or_else(|| abbr.into()),
                format: own_format.unwrap_or_else(|| format(group)),
                numbered,
                colored: matches!(group, Group::Theorem | Group::Algorithm),
            },
            group,
            look: look(key),
            light: accent(key, role, None, "lightPalette", "light", "forest"),
            dark: accent(key, role, None, "darkPalette", "dark", "colorful-dark"),
            kinds: Vec::new(),
        }
    };
    let built_in = BUILT_IN.iter().map(|&(key, name, abbr, group, role, numbered, kinds)| Env { kinds: kinds.iter().map(|k| k.to_string()).collect(), ..env(key, name, abbr, group, role, numbered) });
    let added = customs(settings, taken).into_iter().map(|(key, c)| {
        let role = if c.style == "remark" { "def" } else { &c.style };
        Env {
            look: look(&c.style),
            light: accent(&key, role, c.light.as_deref(), "lightPalette", "light", "forest"),
            dark: accent(&key, role, c.dark.as_deref(), "darkPalette", "dark", "colorful-dark"),
            kinds: vec![key.clone()],
            ..env(&key, &c.name, &c.abbr, Group::Theorem, role, c.numbered)
        }
    });
    built_in.chain(added).collect()
}

/// The environments by callout type, for numbering a note.
pub struct Catalogue {
    envs: Vec<Env>,
    by_kind: HashMap<String, usize>,
    /// `{type}` is the short name.
    short: bool,
}

impl Catalogue {
    pub fn new(settings: &Map<String, Value>) -> Self {
        let envs = all(settings);
        let by_kind = envs.iter().enumerate().flat_map(|(i, e)| e.kinds.iter().map(move |k| (k.clone(), i))).collect();
        Self { envs, by_kind, short: settings.get("shortReferences").and_then(Value::as_bool).unwrap_or(true) }
    }

    pub fn of(&self, kind: &str) -> Option<&Env> {
        self.envs.get(*self.by_kind.get(kind)?)
    }

    pub fn equation(&self) -> &Env {
        self.envs.iter().find(|e| e.group == Group::Equation).expect("it is built in")
    }

    /// What links to an environment show. Without a number, its name and title.
    pub fn reference(&self, env: &Env, number: Option<&str>) -> String {
        let about = &env.about;
        let kind = if self.short { &about.abbr } else { &about.name };
        let format = if number.is_some() { &about.format } else { "{type} \u{b7} {title}" };
        fill(format, |word| match word {
            "type" => Some(kind),
            "name" => Some(&about.name),
            "abbr" => Some(&about.abbr),
            "number" => number,
            _ => None,
        })
    }
}
