//! What obsidian-desmos hashes to name a graph's file in its cache:
//! `JSON.stringify({equations, settings})` of the parsed block.

use super::syntax::{GraphSpec, LineStyle, PointStyle, SettingValue, Style};

/// A number as JavaScript prints it.
fn js_num(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.fract() == 0.0 && v.abs() < 1e21 {
        return format!("{}", v as i128);
    }
    if v.abs() < 1e-6 {
        return format!("{v:e}");
    }
    format!("{v}")
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// The text upstream hashes, key for key and in the same order.
pub fn cache_key(spec: &GraphSpec) -> String {
    let eqs: Vec<String> = spec
        .equations
        .iter()
        .map(|e| {
            let mut fields = vec![format!("\"equation\":{}", js_str(&e.source))];
            for k in &e.order {
                let v = match *k {
                    "hidden" => "true".to_string(),
                    "line" => "false".to_string(),
                    "style" => js_str(match e.style {
                        Some(Style::Line(LineStyle::Solid)) => "SOLID",
                        Some(Style::Line(LineStyle::Dashed)) => "DASHED",
                        Some(Style::Line(LineStyle::Dotted)) => "DOTTED",
                        Some(Style::Point(PointStyle::Point)) => "POINT",
                        Some(Style::Point(PointStyle::Open)) => "OPEN",
                        Some(Style::Point(PointStyle::Cross)) => "CROSS",
                        None => "",
                    }),
                    "color" => js_str(e.color.as_deref().unwrap_or_default()),
                    "label" => js_str(e.label.as_deref().unwrap_or_default()),
                    _ => format!("[{}]", e.restrictions.iter().map(|r| js_str(r)).collect::<Vec<_>>().join(",")),
                };
                fields.push(format!("\"{k}\":{v}"));
            }
            format!("{{{}}}", fields.join(","))
        })
        .collect();
    let settings: Vec<String> = spec
        .settings
        .raw
        .iter()
        .map(|(k, v)| {
            let v = match v {
                SettingValue::Number(n) => js_num(*n),
                SettingValue::Bool(b) => b.to_string(),
                SettingValue::Text(t) => js_str(t),
            };
            format!("{}:{v}", js_str(k))
        })
        .collect();
    format!("{{\"equations\":[{}],\"settings\":{{{}}}}}", eqs.join(","), settings.join(","))
}

#[cfg(test)]
mod tests {
    use super::super::syntax;
    use super::*;

    #[test]
    fn key_matches_upstreams_json() {
        let s = syntax::parse("left=-2; right=2;\ntop=2; bottom=-0.5;\n---\ny=0|x<0|red\ny=2x|dashed|x\\geq 0|label:f\n").unwrap();
        assert_eq!(
            cache_key(&s),
            r##"{"equations":[{"equation":"y=0","restrictions":["x<0"],"color":"#ff0000"},{"equation":"y=2x","style":"DASHED","restrictions":["x\\geq 0"],"label":"f"}],"settings":{"left":-2,"right":2,"top":2,"bottom":-0.5}}"##
        );
        assert_eq!(cache_key(&syntax::parse("y=x").unwrap()), r#"{"equations":[{"equation":"y=x"}],"settings":{}}"#);
    }
}
