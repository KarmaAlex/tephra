//! Where the caret is (Latex Suite's `Context`): text / inline math / display math / code, the
//! equation bounds, the text-environment state (`\text{…}`) and the enclosing environments.

use tephra_plugin_api::{Bounds, Place, Typed};

use super::tex::{stack_at, Frame};

/// A macro argument list entry: `name` with the 0-based argument indices it applies to
/// (None = every argument).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroArgs {
    pub name: String,
    pub args: Option<Vec<usize>>,
    /// Restricted (snippetless) rather than text.
    pub restricted: bool,
}

/// Latex Suite's built-in text macros and restricted macros.
pub fn default_mathless_macros() -> Vec<MacroArgs> {
    let t = |n: &str, a: usize| MacroArgs { name: n.into(), args: Some(vec![a]), restricted: false };
    let r = |n: &str, a: &[usize]| MacroArgs { name: n.into(), args: Some(a.to_vec()), restricted: true };
    let mut v: Vec<MacroArgs> = ["text", "textrm", "textup", "textit", "textbf", "textsf", "texttt", "textnormal", "clap", "textllap", "textrlap", "textclap", "hbox", "mbox", "fbox", "framebox"]
        .iter()
        .map(|n| t(n, 0))
        .collect();
    v.push(t("colorbox", 1));
    v.push(t("fcolorbox", 2));
    v.extend([
        r("tag", &[0]),
        r("begin", &[0]),
        r("end", &[0]),
        r("mmlToken", &[0, 1]),
        r("unicode", &[0]),
        r("textcolor", &[0]),
        r("color", &[0]),
        r("colorbox", &[0]),
        r("fcolorbox", &[0, 1]),
        r("style", &[0]),
    ]);
    v
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub text: bool,
    pub inline_math: bool,
    pub block_math: bool,
    /// A code block whose language forces math (`math`).
    pub code_math: bool,
    /// Inside a fenced code block: its language (possibly empty).
    pub code_block: Option<String>,
    /// Inline code.
    pub code: bool,
    pub text_env: bool,
    pub snippetless_env: bool,
}

impl Mode {
    pub fn in_math(&self) -> bool {
        self.inline_math || self.block_math || self.code_math
    }
    pub fn strictly_in_math(&self) -> bool {
        self.in_math() && !self.text_env
    }
}

/// An enclosing environment or command argument, innermost first (Latex Suite's `getEnvNames`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvName {
    Environment { name: String, bounds: Bounds },
    Command { name: String, arg: usize },
    Math,
}

pub struct Ctx {
    pub pos: usize,
    pub mode: Mode,
    pub bounds: Option<Bounds>,
    /// Innermost first; ends with `Math` when in math.
    pub envs: Vec<EnvName>,
}

impl Ctx {
    /// The caret's surroundings. `force_math_languages` are languages of code blocks that hold math.
    pub fn new(t: &Typed, force_math_languages: &[String], mathless: &[MacroArgs]) -> Self {
        let (text, pos) = (t.text.as_str(), t.anchor.max(t.head));
        let mut mode = Mode::default();
        let mut bounds = t.bounds;
        match &t.place {
            Place::Text => mode.text = true,
            Place::InlineCode => {
                mode.text = true;
                mode.code = true;
            }
            Place::InlineFormula => mode.inline_math = true,
            Place::DisplayFormula => mode.block_math = true,
            Place::CodeBlock(lang) => {
                let lang = lang.clone().unwrap_or_default();
                if force_math_languages.iter().any(|l| l.eq_ignore_ascii_case(&lang)) {
                    mode.code_math = true;
                } else {
                    mode.code_block = Some(lang);
                    bounds = None;
                }
            }
        }
        let mut envs = Vec::new();
        if let Some(bd) = bounds {
            let tex = &text[bd.inner_start..bd.inner_end];
            let rel = pos - bd.inner_start;
            for f in stack_at(tex, rel).into_iter().rev() {
                match f {
                    Frame::Env { name, start } => {
                        let end = env_end(tex, start, &name).unwrap_or(tex.len());
                        let b = Bounds { inner_start: bd.inner_start + start, inner_end: bd.inner_start + end, outer_start: bd.inner_start + start, outer_end: bd.inner_start + end };
                        envs.push(EnvName::Environment { name, bounds: b });
                    }
                    Frame::Cmd { name, arg, .. } => envs.push(EnvName::Command { name, arg }),
                    Frame::Group { .. } => {}
                }
            }
            envs.push(EnvName::Math);
            match within_macros(&envs, mathless) {
                Some(true) => mode.snippetless_env = true,
                Some(false) => mode.text_env = true,
                None => {}
            }
        }
        Ctx { pos, mode, bounds, envs }
    }

    /// The innermost environment / command / math (matrix shortcuts look at this).
    pub fn innermost(&self) -> Option<&EnvName> {
        self.envs.first()
    }

    /// Latex Suite's `isWithinEnvironment` for `(open, close)` delimiters like `("^{", "}")`.
    pub fn is_within(&self, text: &str, open: &str, close: &str) -> bool {
        let Some(b) = self.bounds.filter(|_| self.mode.in_math()) else { return false };
        let tex = &text[b.inner_start..b.inner_end];
        let pos = self.pos - b.inner_start;
        let open_bracket = open.chars().last().unwrap_or(' ');
        let (offset, search_open) = if matches!(open_bracket, '{' | '[' | '(') { (open.len() - 1, open_bracket.to_string()) } else { (0, open.to_string()) };
        let mut search_to = pos;
        while let Some(left) = tex[..search_to.min(tex.len())].rfind(open) {
            let Some(right) = super::tex::find_matching_bracket(tex, left + offset, &search_open, close, false) else { return false };
            if right >= pos && pos >= left + open.len() {
                return true;
            }
            if left == 0 {
                return false;
            }
            search_to = left + open.len() - 1;
        }
        false
    }
}

/// End (after `\end{name}`) of the environment whose `\begin` is at `start`, if closed.
fn env_end(tex: &str, start: usize, name: &str) -> Option<usize> {
    let begin = format!("\\begin{{{name}}}");
    let end = format!("\\end{{{name}}}");
    let mut depth = 0;
    let mut i = start;
    while i < tex.len() {
        if tex[i..].starts_with(&begin) {
            depth += 1;
            i += begin.len();
        } else if tex[i..].starts_with(&end) {
            depth -= 1;
            i += end.len();
            if depth == 0 {
                return Some(i);
            }
        } else {
            i += tex[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// Some(restricted) when the caret is inside a text/restricted macro argument (environments
/// are looked through, math ends the search).
fn within_macros(envs: &[EnvName], macros: &[MacroArgs]) -> Option<bool> {
    for e in envs {
        match e {
            EnvName::Environment { .. } => continue,
            EnvName::Math => return None,
            EnvName::Command { name, arg } => {
                let cands: Vec<&MacroArgs> = macros.iter().filter(|m| m.name == *name).collect();
                if let Some(m) = cands.iter().find(|m| m.args.as_ref().is_none_or(|a| a.contains(arg))) {
                    return Some(m.restricted);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the caret, in a formula between `$` or `$$`.
    fn ctx(marked: &str) -> Ctx {
        let pos = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let n = if text.starts_with("$$") { 2 } else { 1 };
        let bounds = Bounds { inner_start: n, inner_end: text.len() - n, outer_start: 0, outer_end: text.len() };
        let place = if n == 2 { Place::DisplayFormula } else { Place::InlineFormula };
        let t = Typed { place, bounds: Some(bounds), ..crate::tests::typed(&text, pos) };
        Ctx::new(&t, &["math".to_string()], &default_mathless_macros())
    }

    #[test]
    fn text_inside_formulas() {
        assert!(ctx("$x|$").mode.strictly_in_math());
        let c = ctx(r"$\text{hi |} x$");
        assert!(c.mode.text_env && !c.mode.strictly_in_math());
        assert!(ctx(r"$\color{re|d} x$").mode.snippetless_env);
    }

    #[test]
    fn environments_and_within() {
        let t = "$$\n\\begin{pmatrix}\na & b|\n\\end{pmatrix}\n$$";
        let c = ctx(t);
        assert!(matches!(c.innermost(), Some(EnvName::Environment { name, .. }) if name == "pmatrix"));
        let c = ctx(r"$x^{a|}$");
        let text = r"$x^{a}$";
        assert!(c.is_within(text, "^{", "}"));
        assert!(!c.is_within(text, "\\pu{", "}"));
    }
}
