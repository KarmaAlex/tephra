//! What people change about a plugin's callouts, for a plugin with `environments` in its manifest.
//! The app's settings pages write it and the plugin reads it, both through this module.
//!
//! It is kept in three settings, as JSON in a string, which is how Obsidian's Academic Notes keeps
//! it too. Entries that make no sense are left out rather than refused.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The setting with the callout types people added: [`customs`].
pub const CUSTOM: &str = "customEnvironments";
/// The setting with their names and reference formats: [`changes`].
pub const CHANGES: &str = "referenceOverrides";
/// The setting with their colours: [`appearance`].
pub const APPEARANCE: &str = "paletteAppearance";

/// How many types can be added.
pub const MAX_CUSTOM: usize = 64;
const MAX_NAME: usize = 100;
const MAX_FORMAT: usize = 500;

/// An environment, as the settings pages show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Environment {
    /// Names it in the settings.
    pub key: String,
    pub name: String,
    /// The short name, for references.
    pub abbr: String,
    /// What a reference shows, see [`fill`].
    pub format: String,
    pub numbered: bool,
    /// Its colours can be changed.
    pub colored: bool,
}

/// A callout type someone added.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Custom {
    pub name: String,
    pub abbr: String,
    /// The key of the environment it looks like.
    pub style: String,
    pub numbered: bool,
    /// Not offered by Obsidian's menu of environments.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
}

/// What differs from an environment's defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abbr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

pub type Customs = BTreeMap<String, Custom>;
pub type Changes = BTreeMap<String, Change>;
/// By palette and environment: `light` and `dark` colours, and values only Obsidian uses.
pub type Appearance = BTreeMap<String, BTreeMap<String, Map<String, Value>>>;

/// The environments a type can look like.
pub const STYLES: [&str; 8] = ["thm", "def", "lem", "prop", "cor", "claim", "example", "remark"];

/// Whether `key` can be a callout type of its own: `observation`, `open-problem`.
pub fn valid_key(key: &str) -> bool {
    key.len() <= 40
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !["constructor", "prototype"].contains(&key)
}

/// `#rrggbb`.
pub fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
}

/// A setting's object, written out or as a string.
fn object(value: Option<&Value>) -> Map<String, Value> {
    match value {
        Some(Value::Object(m)) => m.clone(),
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_default(),
        _ => Map::new(),
    }
}

/// Trimmed and cut to `max` UTF-16 units, JavaScript's measure. None: nothing is left.
fn clip(value: Option<&Value>, max: usize) -> Option<String> {
    let mut room = max;
    let text: String = value?
        .as_str()?
        .trim()
        .chars()
        .take_while(|c| {
            let fits = c.len_utf16() <= room;
            room = room.saturating_sub(c.len_utf16());
            fits
        })
        .collect();
    Some(text.trim_end().to_string()).filter(|t| !t.is_empty())
}

/// The types added in `settings`. `taken`: the plugin has a type of this name itself.
pub fn customs(settings: &Map<String, Value>, taken: impl Fn(&str) -> bool) -> Customs {
    let read = |(key, v): (String, Value)| {
        let v = v.as_object().filter(|_| valid_key(&key) && !taken(&key))?;
        let color = |mode: &str| v.get(mode).and_then(Value::as_str).filter(|c| is_color(c)).map(String::from);
        let style = v.get("style").and_then(Value::as_str).filter(|s| STYLES.contains(s)).unwrap_or(STYLES[0]);
        let custom = Custom {
            name: clip(v.get("name"), MAX_NAME)?,
            abbr: clip(v.get("abbr"), MAX_NAME).unwrap_or_else(|| key.clone()),
            style: style.into(),
            numbered: v.get("numbered") != Some(&Value::Bool(false)),
            retired: v.get("retired") == Some(&Value::Bool(true)),
            light: color("light"),
            dark: color("dark"),
        };
        Some((key, custom))
    };
    object(settings.get(CUSTOM)).into_iter().filter_map(read).take(MAX_CUSTOM).collect()
}

pub fn changes(settings: &Map<String, Value>) -> Changes {
    let read = |(key, v): (String, Value)| {
        let v = v.as_object()?;
        let change = Change { name: clip(v.get("name"), MAX_NAME), abbr: clip(v.get("abbr"), MAX_NAME), format: clip(v.get("format"), MAX_FORMAT) };
        (change != Change::default()).then_some((key, change))
    };
    object(settings.get(CHANGES)).into_iter().filter_map(read).collect()
}

pub fn appearance(settings: &Map<String, Value>) -> Appearance {
    let entry = |(key, v): (String, Value)| {
        let mut v = v.as_object()?.clone();
        v.retain(|field, v| match field.as_str() {
            "light" | "dark" | "motifLight" | "motifDark" => v.as_str().is_some_and(is_color),
            "motif" => v.is_string(),
            _ => false,
        });
        (!v.is_empty()).then_some((key, v))
    };
    let palette = |(key, v): (String, Value)| {
        let entries: BTreeMap<_, _> = v.as_object()?.clone().into_iter().filter_map(entry).collect();
        (!entries.is_empty()).then_some((key, entries))
    };
    object(settings.get(APPEARANCE)).into_iter().filter_map(palette).collect()
}

/// `format` with each `{word}` that `value` knows replaced. The others stay.
///
/// A plugin fills in `{type}`, `{name}`, `{abbr}` and `{number}`. `{title}` and `{file}` are left
/// to the app, because a plugin doesn't see the text of a note.
pub fn fill<'a>(format: &str, value: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut out = String::new();
    let mut rest = format;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match rest.find('}').and_then(|end| Some((end, value(&rest[1..end])?))) {
            Some((end, v)) => {
                out.push_str(v);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(key: &str, value: Value) -> Map<String, Value> {
        [(key.to_string(), Value::from(value.to_string()))].into_iter().collect()
    }

    #[test]
    fn added_types_are_read_and_bad_ones_left_out() {
        let s = settings(CUSTOM, json!({
            "observation": {"name": " Observation ", "abbr": "obs", "style": "lem", "numbered": false, "light": "#102030", "dark": "red"},
            "plain": {"name": "Plain", "style": "nonsense"},
            "thm": {"name": "Taken"}, "Bad Key": {"name": "x"}, "9a": {"name": "x"}, "unnamed": {"name": " "}, "list": []
        }));
        let c = customs(&s, |k| k == "thm");
        assert_eq!(c.keys().collect::<Vec<_>>(), ["observation", "plain"]);
        assert_eq!(c["observation"], Custom { name: "Observation".into(), abbr: "obs".into(), style: "lem".into(), numbered: false, retired: false, light: Some("#102030".into()), dark: None });
        assert_eq!((c["plain"].abbr.as_str(), c["plain"].style.as_str(), c["plain"].numbered), ("plain", "thm", true));
        let many: Map<String, Value> = (0..100).map(|i| (format!("e{i}"), json!({"name": "E"}))).collect();
        assert_eq!(customs(&settings(CUSTOM, many.into()), |_| false).len(), MAX_CUSTOM);
        for bad in [json!(3), json!("{"), json!("[]")] {
            assert!(customs(&[(CUSTOM.to_string(), bad)].into_iter().collect(), |_| false).is_empty());
        }
    }

    #[test]
    fn changes_and_colours_are_read() {
        let c = changes(&settings(CHANGES, json!({"thm": {"name": "Satz", "abbr": "", "format": 3}, "lem": {}})));
        assert_eq!(c, [("thm".to_string(), Change { name: Some("Satz".into()), ..Default::default() })].into());
        let a = appearance(&settings(APPEARANCE, json!({"forest": {"thm": {"light": "#112233", "dark": "x", "motif": "knot", "css": "y"}, "lem": {}}, "sky": 1})));
        assert_eq!(json!(a), json!({"forest": {"thm": {"light": "#112233", "motif": "knot"}}}));
        assert_eq!(clip(Some(&json!("a😀b")), 3), Some("a😀".into()));
        assert_eq!(clip(Some(&json!("a😀b")), 2), Some("a".into()));
    }

    #[test]
    fn formats_are_filled_once() {
        let v = |k: &str| match k {
            "name" => Some("{number}"),
            "number" => Some("1.2"),
            _ => None,
        };
        assert_eq!(fill("{name} {number}: {title} {", v), "{number} 1.2: {title} {");
    }
}
