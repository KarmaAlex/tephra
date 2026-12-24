//! Takes out of a diagram's code what can only be shown as plain text.

/// HTML tags that only style text. `<br>` stays: it breaks lines.
const TAGS: [&str; 17] = ["b", "big", "center", "code", "div", "em", "font", "i", "p", "s", "small", "span", "strong", "sub", "sup", "u", "a"];

/// The code without styling tags, icon codes and the signs around formulas.
pub fn plain(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        let skip = match c {
            '<' => tag(rest),
            '$' if rest.starts_with("$$") => 2,
            'f' if !out.ends_with(|c: char| c.is_alphanumeric() || c == '-') => icon(rest),
            _ => 0,
        };
        if skip == 0 {
            out.push(c);
        }
        rest = &rest[skip.max(if skip == 0 { c.len_utf8() } else { 0 })..];
    }
    out
}

/// The length of the styling tag that `s` starts with, or 0.
fn tag(s: &str) -> usize {
    let name = s[1..].trim_start_matches('/');
    let len = name.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(name.len());
    let known = TAGS.iter().any(|t| name[..len].eq_ignore_ascii_case(t)) && name[len..].starts_with(['>', ' ', '/']);
    s.find(['>', '\n']).filter(|end| known && s[*end..].starts_with('>')).map_or(0, |end| end + 1)
}

/// The length of what to leave out of an icon code like `fa:fa-car`. An icon with no text beside
/// it leaves its name.
fn icon(s: &str) -> usize {
    let Some(colon) = s.find(':').filter(|n| (2..=3).contains(n) && s.starts_with("fa") && s[n + 1..].starts_with("fa-")) else { return 0 };
    let name = colon + 4;
    let end = s[name..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).map_or(s.len(), |n| name + n);
    let after = s[end..].trim_start_matches(' ');
    if after.starts_with(|c: char| c.is_alphanumeric()) {
        s.len() - after.len()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn only_styling_goes() {
        for (code, expected) in [
            ("A[\"<b>Bold</b> text<br/>more\"]", "A[\"Bold text<br/>more\"]"),
            ("A[<span style='color:red'>x</span>]", "A[x]"),
            ("A <--> B <|-- C\n<<interface>>\nx <b", "A <--> B <|-- C\n<<interface>>\nx <b"),
            ("A[fa:fa-car Car] --> B[fab:fa-github]", "A[Car] --> B[github]"),
            ("alfa:fa-x fa: b", "alfa:fa-x fa: b"),
            ("A[\"$$x^2$$\"] é", "A[\"x^2\"] é"),
        ] {
            assert_eq!(plain(code), expected);
        }
    }
}
