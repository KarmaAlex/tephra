//! The block syntax of obsidian-desmos (`desmos-graph`): optional settings, `---`, then one
//! expression per line with `|`-separated segments (restrictions, style, colour, label).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointStyle {
    Point,
    Open,
    Cross,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Line(LineStyle),
    Point(PointStyle),
}

/// A value as the settings block gave it: upstream hashes `{equations, settings}` with the
/// types it parsed, so the original spelling of numbers and booleans matters.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Number(f64),
    Bool(bool),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub width: f64,
    pub height: f64,
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub top: f64,
    pub grid: bool,
    pub degrees: bool,
    pub hide_axis_numbers: bool,
    pub x_label: Option<String>,
    pub y_label: Option<String>,
    pub x_log: bool,
    pub y_log: bool,
    pub default_color: Option<String>,
    /// The settings as written, in order (for the Obsidian cache key).
    pub raw: Vec<(String, SettingValue)>,
}

impl Default for Settings {
    fn default() -> Self {
        DEFAULT
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Equation {
    pub source: String,
    pub restrictions: Vec<String>,
    pub style: Option<Style>,
    pub color: Option<String>,
    /// `Some("")` = label with the expression itself.
    pub label: Option<String>,
    pub hidden: bool,
    pub noline: bool,
    /// Segment kinds in the order they were written (for the Obsidian cache key).
    pub order: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraphSpec {
    pub settings: Settings,
    pub equations: Vec<Equation>,
}

const MAX_SIZE: f64 = 99999.0;

/// The colour names the block syntax accepts, with the values obsidian-desmos gives them.
pub const COLORS: &[(&str, &str)] = &[
    ("RED", "#ff0000"),
    ("GREEN", "#00ff00"),
    ("BLUE", "#0000ff"),
    ("YELLOW", "#ffff00"),
    ("MAGENTA", "#ff00ff"),
    ("CYAN", "#00ffff"),
    ("PURPLE", "#6042a6"),
    ("ORANGE", "#ffa500"),
    ("BLACK", "#000000"),
    ("WHITE", "#ffffff"),
];

pub fn parse_color(s: &str) -> Option<String> {
    if let Some(hex) = s.strip_prefix('#') {
        return (!hex.is_empty() && hex.chars().all(|c| c.is_ascii_alphanumeric())).then(|| s.to_string());
    }
    COLORS.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)).map(|(_, hex)| hex.to_string())
}

fn parse_style(s: &str) -> Option<Style> {
    Some(match s.to_ascii_uppercase().as_str() {
        "SOLID" => Style::Line(LineStyle::Solid),
        "DASHED" => Style::Line(LineStyle::Dashed),
        "DOTTED" => Style::Line(LineStyle::Dotted),
        "POINT" => Style::Point(PointStyle::Point),
        "OPEN" => Style::Point(PointStyle::Open),
        "CROSS" => Style::Point(PointStyle::Cross),
        _ => return None,
    })
}

pub fn parse_equation(line: &str) -> Result<Equation, String> {
    let mut segs = line.split('|').map(str::trim).filter(|s| !s.is_empty());
    let mut eq = Equation { source: segs.next().unwrap_or_default().to_string(), ..Default::default() };
    for seg in segs {
        let up = seg.to_ascii_uppercase();
        if up == "HIDDEN" {
            eq.hidden = true;
            eq.order.push("hidden");
        } else if up == "NOLINE" {
            eq.noline = true;
            eq.order.push("line");
        } else if let Some(st) = parse_style(seg) {
            if eq.style.is_some() {
                return Err(format!("Duplicate style '{seg}': an equation can have only one style"));
            }
            eq.style = Some(st);
            eq.order.push("style");
        } else if let Some(c) = parse_color(seg) {
            if eq.color.is_some() {
                return Err("Duplicate colour: an equation can have only one colour".into());
            }
            eq.color = Some(c);
            eq.order.push("color");
        } else if up.starts_with("LABEL:") || up == "LABEL" {
            if eq.label.is_some() {
                return Err("Duplicate label: an equation can have only one label".into());
            }
            let text = seg.split_once(':').map(|(_, t)| t.trim().to_string()).unwrap_or_default();
            if up != "LABEL" && text.is_empty() {
                return Err("Equation label must have a value".into());
            }
            eq.label = Some(text);
            eq.order.push("label");
        } else {
            if eq.restrictions.is_empty() {
                eq.order.push("restrictions");
            }
            eq.restrictions.push(seg.to_string());
        }
    }
    Ok(eq)
}

/// A bound or size: a number or a simple expression (`pi/2`, `-2*3`).
fn number(v: &str) -> Option<f64> {
    if let Ok(n) = v.parse::<f64>() {
        return Some(n).filter(|n| n.is_finite());
    }
    let src = v.replace("pi", "\\pi ");
    let r = super::expr::parse_relation(&src).ok()?;
    let [t] = r.terms.as_slice() else { return None };
    if !r.rels.is_empty() || t.uses_x() || t.uses_y() {
        return None;
    }
    Some(t.eval(0.0, 0.0, false)).filter(|n| n.is_finite())
}

const DEFAULT: Settings = Settings {
    width: 600.0,
    height: 400.0,
    left: -10.0,
    right: 10.0,
    bottom: -7.0,
    top: 7.0,
    grid: true,
    degrees: false,
    hide_axis_numbers: false,
    x_label: None,
    y_label: None,
    x_log: false,
    y_log: false,
    default_color: None,
    raw: Vec::new(),
};

fn parse_settings(src: &str) -> Result<Settings, String> {
    let mut s = Settings::default();
    for item in src.split(['\n', ';']).map(str::trim).filter(|l| !l.is_empty()) {
        let parts: Vec<&str> = item.split('=').collect();
        if parts.len() > 2 {
            return Err("Too many '=' signs: a setting can have only one".into());
        }
        let key = parts[0].trim();
        let value = parts.get(1).map(|v| v.trim());
        if s.raw.iter().any(|(k, _)| k == key) {
            return Err(format!("Duplicate key '{key}' not allowed"));
        }
        let required = || value.ok_or_else(|| format!("Field '{key}' must have a value"));
        let raw = match key {
            "hideAxisNumbers" | "xAxisLogarithmic" | "yAxisLogarithmic" | "grid" => {
                let b = match value.filter(|v| !v.is_empty()) {
                    None => true,
                    Some(v) if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false") => v == "true",
                    Some(_) => return Err(format!("Field '{key}' must be 'true' or 'false' (without a value, it is 'true')")),
                };
                match key {
                    "grid" => s.grid = b,
                    "hideAxisNumbers" => s.hide_axis_numbers = b,
                    "xAxisLogarithmic" => s.x_log = b,
                    _ => s.y_log = b,
                }
                SettingValue::Bool(b)
            }
            "xAxisLabel" | "yAxisLabel" => {
                let v = required()?.to_string();
                if key == "xAxisLabel" {
                    s.x_label = Some(v.clone());
                } else {
                    s.y_label = Some(v.clone());
                }
                SettingValue::Text(v)
            }
            "top" | "bottom" | "left" | "right" | "width" | "height" => {
                let v = required()?;
                let n = number(v).ok_or_else(|| format!("Field '{key}' must be a number or a simple expression, got '{v}'"))?;
                match key {
                    "width" => s.width = n,
                    "height" => s.height = n,
                    "left" => s.left = n,
                    "right" => s.right = n,
                    "top" => s.top = n,
                    _ => s.bottom = n,
                }
                SettingValue::Number(n)
            }
            "degreeMode" => {
                let v = required()?;
                s.degrees = match v.to_ascii_uppercase().as_str() {
                    "DEGREES" => true,
                    "RADIANS" => false,
                    _ => return Err("Field 'degreeMode' must be either 'radians' or 'degrees'".into()),
                };
                SettingValue::Text(if s.degrees { "DEGREES" } else { "RADIANS" }.into())
            }
            "defaultColor" => {
                let v = required()?;
                let c = parse_color(v).ok_or_else(|| format!("Field 'defaultColor' must be either a valid hex code or one of: {}", COLORS.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(", ")))?;
                s.default_color = Some(c.clone());
                SettingValue::Text(c)
            }
            _ => return Err(format!("Unrecognised field: {key}")),
        };
        s.raw.push((key.to_string(), raw));
    }
    // a bound given on one side only, beyond the default other side, shifts that side by the
    // default span (and is recorded, as upstream hashes it)
    let has = |s: &Settings, k: &str| s.raw.iter().any(|(n, _)| n == k);
    let (dw, dh) = (DEFAULT.right - DEFAULT.left, DEFAULT.top - DEFAULT.bottom);
    if has(&s, "left") && !has(&s, "right") && s.left >= DEFAULT.right {
        s.right = s.left + dw;
        s.raw.push(("right".into(), SettingValue::Number(s.right)));
    }
    if !has(&s, "left") && has(&s, "right") && s.right <= DEFAULT.left {
        s.left = s.right - dw;
        s.raw.push(("left".into(), SettingValue::Number(s.left)));
    }
    if has(&s, "bottom") && !has(&s, "top") && s.bottom >= DEFAULT.top {
        s.top = s.bottom + dh;
        s.raw.push(("top".into(), SettingValue::Number(s.top)));
    }
    if !has(&s, "bottom") && has(&s, "top") && s.top <= DEFAULT.bottom {
        s.bottom = s.top - dh;
        s.raw.push(("bottom".into(), SettingValue::Number(s.bottom)));
    }
    if s.width > MAX_SIZE || s.height > MAX_SIZE || s.width <= 0.0 || s.height <= 0.0 {
        return Err(format!("Graph size outside of accepted bounds (must be <{MAX_SIZE}x{MAX_SIZE})"));
    }
    if s.left >= s.right {
        return Err(format!("Right boundary ({}) must be greater than left boundary ({})", s.right, s.left));
    }
    if s.bottom >= s.top {
        return Err(format!("Top boundary ({}) must be greater than bottom boundary ({})", s.top, s.bottom));
    }
    Ok(s)
}

pub fn parse(src: &str) -> Result<GraphSpec, String> {
    let parts: Vec<&str> = src.split("---").collect();
    if parts.len() > 2 {
        return Err("Too many '---' lines: a graph can have only one".into());
    }
    let settings = if parts.len() == 2 { parse_settings(parts[0])? } else { Settings::default() };
    let equations = parts[parts.len() - 1].lines().filter(|l| !l.trim().is_empty()).map(parse_equation).collect::<Result<Vec<_>, _>>()?;
    Ok(GraphSpec { settings, equations })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_segments() {
        let g = parse("left=-2; right=2;\ntop=2; bottom=-2;\n---\ny=0|x<0|red\ny=2x|x\\geq 0|dashed|label:f\n(1,2)|label|open|hidden\n").unwrap();
        assert_eq!((g.settings.left, g.settings.right, g.settings.top, g.settings.bottom), (-2.0, 2.0, 2.0, -2.0));
        assert_eq!(g.equations.len(), 3);
        assert_eq!(g.equations[0].color.as_deref(), Some("#ff0000"));
        assert_eq!(g.equations[0].restrictions, vec!["x<0"]);
        assert_eq!(g.equations[1].style, Some(Style::Line(LineStyle::Dashed)));
        assert_eq!(g.equations[1].label.as_deref(), Some("f"));
        assert_eq!(g.equations[2].label.as_deref(), Some(""));
        assert!(g.equations[2].hidden);
        assert_eq!(g.equations[1].order, vec!["restrictions", "style", "label"]);
    }

    #[test]
    fn spaced_settings_and_no_settings() {
        let g = parse("left= 0; right= 5\ntop= 4; bottom= -4\n---\ny=x\n").unwrap();
        assert_eq!((g.settings.left, g.settings.bottom), (0.0, -4.0));
        let d = parse("y=x^2").unwrap();
        assert_eq!(d.settings.right, 10.0);
    }

    #[test]
    fn errors_match_upstream() {
        assert!(parse("a\n---\nb\n---\nc").unwrap_err().contains("Too many"));
        assert!(parse("left=2;right=1\n---\ny=x").unwrap_err().contains("Right boundary"));
        assert!(parse("y=x|red|blue").unwrap_err().contains("Duplicate colour"));
        assert!(parse("y=x|dashed|dotted").unwrap_err().contains("Duplicate style"));
    }

    #[test]
    fn every_setting() {
        let s = |t: &str| parse(&format!("{t}\n---\ny=x")).map(|g| g.settings);
        let g = s("grid=false; hideAxisNumbers; xAxisLogarithmic=true; yAxisLogarithmic=\nxAxisLabel=time (s); yAxisLabel=v; degreeMode=degrees; defaultColor=Purple; width=300; height=2*100").unwrap();
        assert_eq!((g.grid, g.hide_axis_numbers, g.x_log, g.y_log, g.degrees), (false, true, true, true, true));
        assert_eq!((g.x_label.as_deref(), g.y_label.as_deref(), g.default_color.as_deref()), (Some("time (s)"), Some("v"), Some("#6042a6")));
        assert_eq!((g.width, g.height), (300.0, 200.0));
        assert!(!s("degreeMode=RADIANS").unwrap().degrees);
        let g = s("left=-pi; right=2pi").unwrap();
        assert!((g.left + std::f64::consts::PI).abs() < 1e-12 && (g.right - std::f64::consts::TAU).abs() < 1e-12);
    }

    #[test]
    fn one_bound_past_the_other_side_moves_it() {
        let s = |t: &str| parse(&format!("{t}\n---\ny=x")).map(|g| (g.settings.left, g.settings.right, g.settings.bottom, g.settings.top)).unwrap();
        assert_eq!(s("left=20"), (20.0, 40.0, -7.0, 7.0));
        assert_eq!(s("right=-10"), (-30.0, -10.0, -7.0, 7.0));
        assert_eq!(s("bottom=7"), (-10.0, 10.0, 7.0, 21.0));
        assert_eq!(s("top=-8"), (-10.0, 10.0, -22.0, -8.0));
        assert_eq!(s("left=5"), (5.0, 10.0, -7.0, 7.0));
    }

    #[test]
    fn mistakes_say_what_is_wrong() {
        for (t, want) in [
            ("grid=maybe", "'grid' must be"),
            ("degreeMode=turns", "degreeMode"),
            ("defaultColor=pinkish", "defaultColor"),
            ("left=x", "'left' must be a number"),
            ("left", "'left' must have a value"),
            ("left=1/0", "'left' must be a number"),
            ("size=3", "Unrecognised field: size"),
            ("left=1;left=2", "Duplicate key 'left'"),
            ("left=1=2", "Too many '='"),
            ("width=0", "Graph size"),
            ("height=100000", "Graph size"),
            ("top=1;bottom=1", "Top boundary"),
        ] {
            let e = parse(&format!("{t}\n---\ny=x")).unwrap_err();
            assert!(e.contains(want), "{t}: {e}");
        }
        for (line, want) in [("y=x|label:a|label", "Duplicate label"), ("y=x|label:", "must have a value")] {
            let e = parse(line).unwrap_err();
            assert!(e.contains(want), "{line}: {e}");
        }
    }

    #[test]
    fn segments_in_any_case_and_colours_by_code() {
        let eq = |t: &str| parse_equation(t).unwrap();
        assert_eq!(eq("y=x | #A0b1C2 | Cross | NoLine"), Equation { source: "y=x".into(), color: Some("#A0b1C2".into()), style: Some(Style::Point(PointStyle::Cross)), noline: true, order: vec!["color", "style", "line"], ..Default::default() });
        assert_eq!(eq("y=x|LABEL: Speed: v ").label.as_deref(), Some("Speed: v"));
        assert_eq!(eq("y=x||x>0| |x<1").restrictions, ["x>0", "x<1"]);
        assert_eq!(eq("y=x|solid").style, Some(Style::Line(LineStyle::Solid)));
        assert_eq!((parse_color("#"), parse_color("#12 3")), (None, None));
        assert!(parse("\n\n").unwrap().equations.is_empty());
    }
}
