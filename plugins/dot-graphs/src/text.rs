//! Labels: escapes, simple formulas, and how much room text takes.

/// The lines of a label. `id` stands for `\N`.
pub fn lines(label: &str, id: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    // every other piece is a formula, if the dollar signs are in pairs
    let pieces: Vec<&str> = if label.matches('$').count() % 2 == 0 { label.split('$').collect() } else { vec![label] };
    for (k, piece) in pieces.iter().enumerate() {
        let last = out.len() - 1;
        if k % 2 == 1 {
            out[last].push_str(&scripts(&commands(piece), true));
            continue;
        }
        let mut parts = vec![String::new()];
        let mut chars = piece.chars();
        while let Some(c) = chars.next() {
            let end = parts.len() - 1;
            match c {
                '\\' => match chars.next() {
                    Some('n' | 'l' | 'r') => parts.push(String::new()),
                    Some('N') => parts[end].push_str(id),
                    Some(c) => parts[end].push(c),
                    None => {}
                },
                '\n' => parts.push(String::new()),
                c => parts[end].push(c),
            }
        }
        for (j, part) in parts.iter().enumerate() {
            if j > 0 {
                out.push(String::new());
            }
            out.last_mut().expect("never empty").push_str(&scripts(part, false));
        }
    }
    while out.len() > 1 && out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out
}

const COMMANDS: &str = "alpha α beta β gamma γ delta δ epsilon ε varepsilon ε zeta ζ eta η theta θ iota ι kappa κ lambda λ mu μ nu ν xi ξ pi π rho ρ \
sigma σ tau τ upsilon υ phi φ varphi φ chi χ psi ψ omega ω Gamma Γ Delta Δ Theta Θ Lambda Λ Xi Ξ Pi Π Sigma Σ Phi Φ Psi Ψ Omega Ω infty ∞ le ≤ leq ≤ \
ge ≥ geq ≥ ne ≠ neq ≠ cdot · times × pm ± dots … ldots … cdots ⋯ vdots ⋮ in ∈ emptyset ∅ cup ∪ cap ∩ to → rightarrow → leftarrow ← ell ℓ prime ′";

/// Replaces `\alpha` and the like by the character. Other commands lose their backslash.
fn commands(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (name, after) = rest.split_at(len);
        let mut words = COMMANDS.split_whitespace();
        let found = std::iter::from_fn(|| Some((words.next()?, words.next()?))).find(|(n, _)| *n == name);
        match (found, name) {
            (Some((_, c)), _) => {
                out.push_str(c);
                rest = after.strip_prefix(' ').unwrap_or(after);
            }
            (None, "text" | "mathrm" | "mathbf" | "mathit" | "mathcal") => rest = after,
            _ => {
                out.push_str(name);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn script(c: char, sub: bool) -> Option<char> {
    let (from, to) = if sub { ("0123456789+-=()aehijklmnoprstuvx", "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ") } else { ("0123456789+-=()abcdefghijklmnoprstuvwxyz*'", "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻ*′") };
    from.chars().zip(to.chars()).find(|(f, _)| *f == c).map(|(_, t)| t)
}

/// `x_1`, `x_{12}` and `x^2` with real subscripts and superscripts. Outside formulas only after a
/// single letter, so that `some_name` stays as it is.
fn scripts(s: &str, formula: bool) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let mark = matches!(c[i], '_' | '^') && i > 0;
        let single = mark && c[i - 1].is_alphabetic() && (i < 2 || !(c[i - 2].is_alphanumeric() || c[i - 2] == '_'));
        let braces = mark && c.get(i + 1) == Some(&'{');
        if mark && (formula || single || braces) {
            let end = if braces {
                c[i..].iter().position(|x| *x == '}').map(|n| i + n)
            } else if formula {
                Some(i + 2)
            } else {
                Some(i + 1 + c[i + 1..].iter().take_while(|x| x.is_alphanumeric()).count())
            };
            if let Some(end) = end.filter(|e| *e <= c.len() && *e > i + 1) {
                let inner = &c[i + 1 + braces as usize..end];
                let small: Option<String> = inner.iter().filter(|x| **x != ' ').map(|x| script(*x, c[i] == '_')).collect();
                if let Some(small) = small.filter(|t| !t.is_empty() && (formula || braces || inner.len() == 1 || inner.iter().all(char::is_ascii_digit))) {
                    out.push_str(&small);
                } else {
                    out.push(c[i]);
                    out.extend(inner);
                }
                i = end + braces as usize;
                continue;
            }
        }
        if !(formula && matches!(c[i], '{' | '}')) {
            out.push(c[i]);
        }
        i += 1;
    }
    out
}

/// About how wide `text` is: a plugin has no access to the font.
pub fn width(text: &str, size: f32) -> f32 {
    let em: f32 = text
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | '\'' | '.' | ',' | ':' | ';' | '|' | '!' | ' ' | '⋮' => 0.28,
            'f' | 'r' | 't' | '(' | ')' | '[' | ']' | '/' | '-' | '₁' | '¹' => 0.38,
            'm' | 'w' | 'M' | 'W' | '…' => 0.88,
            '₀'..='₎' | '⁰'..='ⁿ' | '²' | '³' | 'ₐ'..='ₜ' | 'ᵢ'..='ᵥ' => 0.4,
            'A'..='Z' | '=' | '+' | '<' | '>' => 0.68,
            c if (c as u32) >= 0x2e80 => 1.0,
            _ => 0.57,
        })
        .sum();
    em * size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_formulas() {
        let one = |s: &str| lines(s, "id").join("|");
        assert_eq!(one("a\\nb\\l"), "a|b");
        assert_eq!(one("\\N: 1"), "id: 1");
        assert_eq!((one("X_1"), one("p_{12}"), one("some_name_1")), ("X₁".into(), "p₁₂".into(), "some_name_1".into()));
        assert_eq!((one("$x^2 \\le \\lambda_i$"), one("cost: $\\alpha$ now")), ("x² ≤λᵢ".into(), "cost: α now".into()));
        assert_eq!((one("5$"), one("a^"), one("_x"), one("$")), ("5$".into(), "a^".into(), "_x".into(), "$".into()));
        assert_eq!((one("X_A"), one("x_{Q")), ("X_A".into(), "x_{Q".into()));
        assert_eq!(one(""), "");
        for (sub, n) in [(true, 32), (false, 42)] {
            assert_eq!("0123456789+-=()abcdefghijklmnopqrstuvwxyz*'".chars().filter(|c| script(*c, sub).is_some()).count(), n);
        }
    }
}
