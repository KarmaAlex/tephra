//! Colours by their X11 names, as hex codes, or as hue, saturation and value.

use tephra_plugin_api::{Colors, Rgba};

const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 blanchedalmond ffebcd \
blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed \
cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkkhaki bdb76b \
darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b \
darkslategray 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dodgerblue 1e90ff firebrick b22222 \
floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 gray c0c0c0 green 00ff00 \
greenyellow adff2f honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 \
lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrod eedd82 lightgoldenrodyellow fafad2 \
lightgray d3d3d3 lightgreen 90ee90 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslateblue 8470ff \
lightslategray 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon b03060 \
mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee \
mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 \
navajowhite ffdead navy 000080 navyblue 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 \
palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb \
plum dda0dd powderblue b0e0e6 purple a020f0 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 \
sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 snow fffafa \
springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee violetred d02090 \
wheat f5deb3 whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

/// A colour as written in a block. Black and white stand for the theme's text and background, so that
/// a graph stays readable in a dark theme. `Ok(None)` is transparent.
pub fn parse(text: &str, theme: &Colors) -> Result<Option<Rgba>, String> {
    // of a list of colours, the first
    let name = text.split([':', ';']).next().unwrap_or("").trim().to_lowercase();
    let unknown = || format!("Unknown colour \"{text}\"");
    if matches!(name.as_str(), "transparent" | "none" | "invis") {
        return Ok(None);
    }
    let color = if name.starts_with('#') {
        hex(&name).ok_or_else(unknown)?
    } else if name.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        hsv(&name).ok_or_else(unknown)?
    } else {
        named(&name.replace("grey", "gray")).ok_or_else(unknown)?
    };
    Ok(Some(match color {
        Rgba(0, 0, 0, a) => theme.text.alpha(theme.text.3 * a),
        Rgba(255, 255, 255, a) => theme.background.alpha(theme.background.3 * a),
        c => c,
    }))
}

fn hex(s: &str) -> Option<Rgba> {
    match s.len() {
        9 if s.is_ascii() => {
            let a = u8::from_str_radix(&s[7..], 16).ok()?;
            Some(Rgba::from_hex(&s[..7])?.alpha(a as f32 / 255.0))
        }
        _ => Rgba::from_hex(s),
    }
}

fn hsv(s: &str) -> Option<Rgba> {
    let v: Vec<f32> = s.split([' ', ',']).filter(|x| !x.is_empty()).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [h, s, v] = v[..] else { return None };
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let channel = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    Some(Rgba(channel(5.0), channel(3.0), channel(1.0), 1.0))
}

fn named(name: &str) -> Option<Rgba> {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number: Option<u32> = name[base.len()..].parse().ok();
    match (base, number) {
        ("black", _) => return Some(Rgba(0, 0, 0, 1.0)),
        ("white", _) => return Some(Rgba(255, 255, 255, 1.0)),
        ("gray", Some(n)) if n <= 100 => {
            let v = (n as f32 * 2.55).round() as u8;
            return Some(Rgba(v, v, v, 1.0));
        }
        _ => {}
    }
    let mut words = NAMES.split_whitespace();
    let code = loop {
        let (n, code) = (words.next()?, words.next()?);
        if n == base {
            break code;
        }
    };
    let Rgba(r, g, b, _) = Rgba::from_hex(&format!("#{code}"))?;
    // red1 to red4 get darker
    let shade = match number {
        None | Some(1) => 1.0,
        Some(2) => 0.932,
        Some(3) => 0.804,
        Some(4) => 0.545,
        _ => return None,
    };
    let dim = |c: u8| (c as f32 * shade).round() as u8;
    Some(Rgba(dim(r), dim(g), dim(b), 1.0))
}

fn luminance(c: Rgba) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
}

fn over(c: Rgba, back: Rgba) -> Rgba {
    let mix = |a: u8, b: u8| (a as f32 * c.3 + b as f32 * (1.0 - c.3)).round() as u8;
    Rgba(mix(c.0, back.0), mix(c.1, back.1), mix(c.2, back.2), 1.0)
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The theme's text or background colour, whichever is easier to read on `fill`.
pub fn readable_on(fill: Rgba, theme: &Colors) -> Rgba {
    let (fill, text, back) = (over(fill, theme.background), theme.text, theme.background.alpha(1.0));
    let (light, dark) = if luminance(text) > luminance(back) { (text, back) } else { (back, text) };
    // the ratio underrates light text on a strong colour
    if contrast(light, fill) * 1.5 >= contrast(dark, fill) { light } else { dark }
}

/// `fill` as the ground for lines and text in the theme's colours: a fill they would be hard to see
/// on becomes a tint of the background.
pub fn ground(fill: Rgba, theme: &Colors) -> Rgba {
    let solid = over(fill, theme.background);
    if contrast(theme.text, solid) >= 7.0 { solid } else { over(fill.alpha(fill.3 * 0.2), theme.background) }
}

/// The colour of a label on `fill`. On a colour, black and white are themselves; on black, white or
/// no fill they follow the theme.
pub fn label_on(fill: Option<Rgba>, wanted: Rgba, theme: &Colors) -> Rgba {
    match fill {
        Some(f) if f != theme.text && f != theme.background => {
            let is = |c: Rgba| wanted == c;
            if is(theme.text) { Rgba(0, 0, 0, 1.0) } else if is(theme.background) { Rgba(255, 255, 255, 1.0) } else { wanted }
        }
        _ => wanted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Colors = Colors { text: Rgba(220, 220, 220, 1.0), muted: Rgba(150, 150, 150, 1.0), line: Rgba(60, 60, 60, 1.0), background: Rgba(30, 30, 30, 1.0) };

    #[test]
    fn names_codes_and_hues() {
        let c = |s: &str| parse(s, &DARK).unwrap();
        assert_eq!(c("red"), Some(Rgba(255, 0, 0, 1.0)));
        assert_eq!(c("Green"), Some(Rgba(0, 255, 0, 1.0)));
        assert_eq!(c("green3"), Some(Rgba(0, 205, 0, 1.0)));
        assert_eq!((c("lightgrey"), c("gray50")), (Some(Rgba(211, 211, 211, 1.0)), Some(Rgba(128, 128, 128, 1.0))));
        assert_eq!((c("#90EE90"), c("#f00"), c("red:blue")), (Some(Rgba(0x90, 0xee, 0x90, 1.0)), c("red"), c("red")));
        assert_eq!((c("0.333 1.0 1.0"), c("0.0,1.0,0.5")), (Some(Rgba(1, 255, 0, 1.0)), Some(Rgba(128, 0, 0, 1.0))));
        assert_eq!(c("#ff000080").unwrap().3, 128.0 / 255.0);
        assert_eq!(c("transparent"), None);
        for bad in ["nocolour", "red9", "#12", "#ééé", "1 2", ""] {
            assert!(parse(bad, &DARK).is_err(), "{bad}");
        }
        assert!(NAMES.split_whitespace().skip(1).step_by(2).all(|h| h.len() == 6 && Rgba::from_hex(&format!("#{h}")).is_some()));
    }

    #[test]
    fn black_and_white_follow_the_theme() {
        assert_eq!((parse("black", &DARK), parse("#ffffff", &DARK)), (Ok(Some(DARK.text)), Ok(Some(DARK.background))));
        assert_eq!(readable_on(DARK.text, &DARK), DARK.background);
        assert_eq!(readable_on(Rgba(0, 0, 139, 1.0), &DARK), DARK.text);
        assert_eq!(readable_on(Rgba(144, 238, 144, 1.0), &DARK), DARK.background);
        assert_eq!(readable_on(Rgba(0, 139, 0, 1.0), &DARK), DARK.text);
        let red = Rgba(255, 0, 0, 1.0);
        assert_eq!(label_on(Some(red), DARK.background, &DARK), Rgba(255, 255, 255, 1.0));
        assert_eq!(label_on(Some(DARK.text), DARK.background, &DARK), DARK.background);
        let grey = ground(Rgba(211, 211, 211, 1.0), &DARK);
        assert!(contrast(grey, DARK.text) > 5.0 && grey != DARK.background, "{grey:?}");
    }
}
