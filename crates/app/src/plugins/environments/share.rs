//! Environments as a file, in the format Obsidian's Academic Notes imports and exports: the added
//! types, the names, link texts and colours that were changed, and the palettes and general
//! options that go with them. Obsidian refuses a file with a setting missing or an unknown one.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};
use tephra_plugin_api::environments::{self as env, Appearance, Changes, Customs, APPEARANCE, CHANGES, CUSTOM, MAX_CUSTOM};

const KIND: &str = "academic-notes-style";
const MAX_FILE: usize = 700_000;
const PALETTES: &str = "customPalettes";

/// The general options, with the value of a vault that has none.
fn options() -> [(&'static str, Value); 10] {
    [
        ("lightPalette", json!("forest")),
        ("darkPalette", json!("colorful-dark")),
        ("neutralBody", json!(false)),
        ("hideMotif", json!(false)),
        ("shortReferences", json!(true)),
        ("theoremFormat", json!("{type} {number}")),
        ("eqFormat", json!("eq:{number}")),
        ("figureFormat", json!("fig {number}")),
        ("tableFormat", json!("tab {number}")),
        ("algorithmFormat", json!("alg {number}")),
    ]
}

/// What a file can hold.
pub struct Known<'a> {
    /// Keys of the plugin's own environments.
    pub keys: Vec<&'a str>,
    /// Callout types that can't be added.
    pub taken: Vec<&'a str>,
    /// Keys of the ones that have colours.
    pub colored: Vec<&'a str>,
    /// The palettes for light and for dark themes.
    pub palettes: [Vec<&'a str>; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    pub customs: Customs,
    pub changes: Changes,
    pub appearance: Appearance,
    palettes: Map<String, Value>,
    options: Map<String, Value>,
}

impl Shared {
    /// What `settings` hold, without what an environment that isn't there would need.
    pub fn of(settings: &Map<String, Value>, known: &Known) -> Self {
        let customs = env::customs(settings, |k| known.taken.contains(&k));
        let palettes = match settings.get(PALETTES) {
            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_default(),
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        let mut changes = env::changes(settings);
        changes.retain(|k, _| known.keys.contains(&k.as_str()) || customs.contains_key(k));
        let mut appearance = env::appearance(settings);
        appearance.retain(|palette, entries| {
            entries.retain(|k, _| known.colored.contains(&k.as_str()) || customs.contains_key(k));
            let there = palette == "theme" || palettes.contains_key(palette) || known.palettes.iter().any(|p| p.contains(&palette.as_str()));
            there && !entries.is_empty()
        });
        let option = |(key, default): (&str, Value)| {
            let v = settings.get(key).filter(|v| std::mem::discriminant(*v) == std::mem::discriminant(&default)).cloned();
            (key.to_string(), v.unwrap_or(default))
        };
        Self { customs, changes, appearance, palettes, options: options().into_iter().map(option).collect() }
    }

    pub fn to_file(&self) -> String {
        let mut settings = self.options.clone();
        settings.insert(CUSTOM.into(), json!(self.customs));
        settings.insert(CHANGES.into(), json!(self.changes));
        settings.insert(APPEARANCE.into(), json!(self.appearance));
        settings.insert(PALETTES.into(), Value::Object(self.palettes.clone()));
        serde_json::to_string_pretty(&json!({ "kind": KIND, "version": 1, "settings": settings })).unwrap_or_default()
    }

    /// Reads a file. The error is a sentence for people.
    pub fn from_file(text: &str, known: &Known) -> Result<Self, &'static str> {
        const OTHER: &str = "This isn't a file with environments. Use one exported from Tephra or from Academic Notes in Obsidian.";
        if text.len() > MAX_FILE {
            return Err("This file is too large. Use one exported from Tephra or from Academic Notes in Obsidian.");
        }
        let file: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| OTHER)?;
        if file["kind"] != KIND {
            return Err(OTHER);
        }
        if file["version"] != 1 {
            return Err("This file was made by a newer version of Academic Notes and can't be imported. Check for an update of Tephra.");
        }
        let shared = Self::of(file["settings"].as_object().ok_or(OTHER)?, known);
        Ok(shared)
    }

    fn entry(&self, key: &str) -> [Option<Value>; 3] {
        let colors: BTreeMap<_, _> = self.appearance.iter().filter_map(|(palette, e)| Some((palette, e.get(key)?))).collect();
        [self.customs.get(key).map(|c| json!(c)), self.changes.get(key).map(|c| json!(c)), (!colors.is_empty()).then(|| json!(colors))]
    }

    /// The environments it says something about: the added ones first.
    fn keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.customs.keys().map(String::as_str).collect();
        for key in self.changes.keys().chain(self.appearance.values().flat_map(|e| e.keys())) {
            if !keys.contains(&key.as_str()) {
                keys.push(key);
            }
        }
        keys
    }

    /// Each environment in `other`, and how it compares with this one's.
    pub fn compare<'a>(&self, other: &'a Shared) -> Vec<(&'a str, State)> {
        let state = |key: &str| {
            let (mine, theirs) = (self.entry(key), other.entry(key));
            let pairs = || mine.iter().zip(&theirs).filter(|(_, t)| t.is_some());
            if pairs().all(|(m, t)| m == t) {
                State::Same
            } else if pairs().any(|(m, t)| m.is_some() && m != t) {
                State::Differs
            } else {
                State::New
            }
        };
        other.keys().into_iter().map(|k| (k, state(k))).collect()
    }

    /// Takes over what `other` has. `replace`: also where both have something. `activate`: its
    /// palettes and options too, except a palette that isn't one of `known`.
    pub fn merge(&mut self, other: &Shared, replace: bool, activate: bool, known: &Known) -> Result<(), String> {
        fn add<V: Clone>(mine: &mut BTreeMap<String, V>, theirs: &BTreeMap<String, V>, replace: bool) {
            for (k, v) in theirs {
                if replace || !mine.contains_key(k) {
                    mine.insert(k.clone(), v.clone());
                }
            }
        }
        let mut customs = self.customs.clone();
        add(&mut customs, &other.customs, replace);
        if customs.len() > MAX_CUSTOM {
            return Err(format!("You can add up to {MAX_CUSTOM} environments, and this import would make {}. Delete some first.", customs.len()));
        }
        self.customs = customs;
        add(&mut self.changes, &other.changes, replace);
        for (palette, entries) in &other.appearance {
            add(self.appearance.entry(palette.clone()).or_default(), entries, replace);
        }
        for (k, v) in &other.palettes {
            if replace || !self.palettes.contains_key(k) {
                self.palettes.insert(k.clone(), v.clone());
            }
        }
        if activate {
            for (k, v) in &other.options {
                let there = match k.as_str() {
                    "lightPalette" => v.as_str().is_some_and(|p| known.palettes[0].contains(&p)),
                    "darkPalette" => v.as_str().is_some_and(|p| known.palettes[1].contains(&p)),
                    _ => true,
                };
                if there {
                    self.options.insert(k.clone(), v.clone());
                }
            }
        }
        Ok(())
    }

    /// The settings that hold it.
    pub fn to_settings(&self) -> Vec<(String, Value)> {
        let text = |v: Value| Value::from(v.to_string());
        let maps = [(CUSTOM, json!(self.customs)), (CHANGES, json!(self.changes)), (APPEARANCE, json!(self.appearance)), (PALETTES, Value::Object(self.palettes.clone()))];
        maps.into_iter().map(|(k, v)| (k.to_string(), text(v))).chain(self.options.clone()).collect()
    }
}

/// How an environment of a file compares with the one here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    New,
    Same,
    Differs,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known<'static> {
        Known { keys: vec!["thm", "lem", "figure"], taken: vec!["thm", "theorem", "lem", "figure"], colored: vec!["thm", "lem"], palettes: [vec!["forest", "sky"], vec!["abyss", "colorful-dark"]] }
    }

    fn shared(v: Value) -> Shared {
        Shared::of(v.as_object().unwrap(), &known())
    }

    fn full() -> Shared {
        shared(json!({
            "customEnvironments": {"fact": {"name": "Fact", "abbr": "fact", "style": "lem", "numbered": true}},
            "referenceOverrides": {"thm": {"name": "Satz"}, "gone": {"name": "x"}},
            "paletteAppearance": {"sky": {"fact": {"light": "#112233"}, "figure": {"light": "#112233"}}, "nowhere": {"thm": {"light": "#112233"}}},
            "lightPalette": "sky", "darkPalette": "abyss", "shortReferences": "yes", "secret": "stays here"
        }))
    }

    #[test]
    fn a_file_comes_back_as_it_was() {
        let file = full().to_file();
        assert!(!file.contains("gone") && !file.contains("nowhere") && !file.contains("secret") && !file.contains("figure\""), "{file}");
        assert_eq!(Shared::from_file(&file, &known()), Ok(full()));
        let v: Value = serde_json::from_str(&file).unwrap();
        assert_eq!((v["settings"].as_object().unwrap().len(), &v["settings"]["shortReferences"]), (14, &json!(true)));
        for bad in ["", "[]", "{\"kind\": \"other\"}", "{\"kind\": \"academic-notes-style\", \"version\": 1}"] {
            assert!(Shared::from_file(bad, &known()).unwrap_err().starts_with("This isn't"), "{bad}");
        }
        assert!(Shared::from_file("{\"kind\": \"academic-notes-style\", \"version\": 2}", &known()).unwrap_err().contains("newer"));
    }

    #[test]
    fn a_file_is_compared_and_merged() {
        let mut mine = shared(json!({"referenceOverrides": {"thm": {"name": "Teorema"}, "lem": {"abbr": "l."}}}));
        assert_eq!(mine.compare(&full()), [("fact", State::New), ("thm", State::Differs)]);
        mine.merge(&full(), false, false, &known()).unwrap();
        assert_eq!((mine.changes["thm"].name.as_deref(), mine.customs.len(), mine.changes.len()), (Some("Teorema"), 1, 2));
        assert_eq!(mine.options["lightPalette"], "forest");
        assert_eq!(mine.compare(&full())[0], ("fact", State::Same));
        let mut other = full();
        other.options.insert("darkPalette".into(), json!("custom-mine"));
        mine.merge(&other, true, true, &known()).unwrap();
        assert_eq!((mine.changes["thm"].name.as_deref(), &mine.options["lightPalette"], &mine.options["darkPalette"]), (Some("Satz"), &json!("sky"), &json!("colorful-dark")));
        let many: Map<String, Value> = (0..MAX_CUSTOM).map(|i| (format!("e{i}"), json!({"name": "E"}))).collect();
        let before = mine.clone();
        assert!(mine.merge(&shared(json!({"customEnvironments": many})), true, true, &known()).unwrap_err().contains("65"));
        assert_eq!(mine, before, "nothing is taken over halfway");
    }
}
