//! Desmos-style LaTeX expressions: a parser for the math Desmos accepts in its expression list
//! (`\frac 1 4`, `2x`, `\sin^2 x`, `\log_2(x)`, `\left|x\right|`, …) and a tree-walking
//! evaluator over `x` and `y`.

use std::collections::HashMap;
use std::f64::consts::{E, PI};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Sec,
    Csc,
    Cot,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Ln,
    Exp,
    Sqrt,
    Abs,
    Floor,
    Ceil,
    Round,
    Sign,
    Min,
    Max,
    Mod,
}

const FUNCS: &[(&str, Func)] = &[
    ("arcsin", Func::Asin),
    ("arccos", Func::Acos),
    ("arctan", Func::Atan),
    ("sinh", Func::Sinh),
    ("cosh", Func::Cosh),
    ("tanh", Func::Tanh),
    ("sin", Func::Sin),
    ("cos", Func::Cos),
    ("tan", Func::Tan),
    ("sec", Func::Sec),
    ("csc", Func::Csc),
    ("cot", Func::Cot),
    ("exp", Func::Exp),
    ("sqrt", Func::Sqrt),
    ("abs", Func::Abs),
    ("floor", Func::Floor),
    ("ceil", Func::Ceil),
    ("round", Func::Round),
    ("sign", Func::Sign),
    ("min", Func::Min),
    ("max", Func::Max),
    ("mod", Func::Mod),
    ("ln", Func::Ln),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ast {
    Num(f64),
    X,
    Y,
    Var(String),
    Neg(Box<Ast>),
    Bin(Op, Box<Ast>, Box<Ast>),
    Call(Func, Vec<Ast>),
    /// `\log_b(a)`; `\log` alone is base 10.
    Log(Box<Ast>, Box<Ast>),
    /// `\sqrt[n]{a}`.
    Root(Box<Ast>, Box<Ast>),
    /// `(a, b)`: only meaningful as a whole expression (a point).
    Tuple(Vec<Ast>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Rel {
    pub fn strict(self) -> bool {
        matches!(self, Rel::Lt | Rel::Gt)
    }
}

/// `a`, `a = b`, `a < b ≤ c`, …
#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    pub terms: Vec<Ast>,
    pub rels: Vec<Rel>,
}

struct Parser {
    s: Vec<char>,
    i: usize,
    abs_depth: usize,
}

/// Commands that are spacing or sizing and mean nothing to the math.
const IGNORED: &[&str] = &["", ",", ";", ":", "!", " ", "quad", "qquad", "displaystyle", "textstyle", "big", "Big", "bigl", "bigr", "Bigl", "Bigr", "limits"];

const GREEK: &[(&str, Option<f64>)] = &[
    ("pi", Some(PI)),
    ("tau", Some(2.0 * PI)),
    ("infty", Some(f64::INFINITY)),
    ("alpha", None),
    ("beta", None),
    ("gamma", None),
    ("delta", None),
    ("epsilon", None),
    ("varepsilon", None),
    ("zeta", None),
    ("eta", None),
    ("theta", None),
    ("vartheta", None),
    ("kappa", None),
    ("lambda", None),
    ("mu", None),
    ("nu", None),
    ("xi", None),
    ("rho", None),
    ("sigma", None),
    ("phi", None),
    ("varphi", None),
    ("chi", None),
    ("psi", None),
    ("omega", None),
];

impl Parser {
    fn new(s: &str) -> Self {
        Self { s: s.chars().collect(), i: 0, abs_depth: 0 }
    }

    fn at(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    /// The command at `i + k` (`\name` or `\c`), without consuming it.
    fn cmd_at(&self, k: usize) -> Option<(String, usize)> {
        if self.at(k)? != '\\' {
            return None;
        }
        let mut j = self.i + k + 1;
        let start = j;
        while j < self.s.len() && self.s[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == start && j < self.s.len() {
            j += 1;
        }
        Some((self.s[start..j].iter().collect(), j - self.i - k))
    }

    fn ws(&mut self) {
        loop {
            match self.at(0) {
                Some(c) if c.is_whitespace() => self.i += 1,
                Some('\\') => match self.cmd_at(0) {
                    Some((name, len)) if IGNORED.contains(&name.as_str()) => self.i += len,
                    _ => return,
                },
                _ => return,
            }
        }
    }

    fn peek_cmd(&mut self) -> Option<String> {
        self.ws();
        self.cmd_at(0).map(|(n, _)| n)
    }

    fn eat(&mut self, c: char) -> bool {
        self.ws();
        if self.at(0) == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn eat_cmd(&mut self, name: &str) -> bool {
        self.ws();
        match self.cmd_at(0) {
            Some((n, len)) if n == name => {
                self.i += len;
                true
            }
            _ => false,
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        let rest: String = self.s[self.i.min(self.s.len())..].iter().collect();
        if rest.is_empty() {
            Err(format!("{what} at the end"))
        } else {
            Err(format!("{what} at \"{}\"", rest.chars().take(12).collect::<String>()))
        }
    }

    /// A closing delimiter, with or without `\right`.
    fn close(&mut self, c: char) -> Result<(), String> {
        self.ws();
        let save = self.i;
        let right = self.eat_cmd("right");
        // `{…}` closes with `}`; `\left\{…\right\}` with `\}`
        let ok = if c == '}' { (!right && self.eat('}')) || self.eat_cmd("}") } else { self.eat(c) };
        if ok {
            return Ok(());
        }
        self.i = save;
        self.err(&format!("expected '{c}'"))
    }

    fn relation(&mut self) -> Result<Relation, String> {
        let mut terms = vec![self.expr()?];
        let mut rels = Vec::new();
        while let Some(r) = self.rel() {
            rels.push(r);
            terms.push(self.expr()?);
        }
        self.ws();
        if self.i < self.s.len() {
            return self.err("unexpected input");
        }
        Ok(Relation { terms, rels })
    }

    fn rel(&mut self) -> Option<Rel> {
        self.ws();
        let r = match (self.at(0)?, self.at(1)) {
            ('<', Some('=')) => (Rel::Le, 2),
            ('>', Some('=')) => (Rel::Ge, 2),
            ('<', _) => (Rel::Lt, 1),
            ('>', _) => (Rel::Gt, 1),
            ('=', _) => (Rel::Eq, 1),
            ('≤', _) => (Rel::Le, 1),
            ('≥', _) => (Rel::Ge, 1),
            ('\\', _) => {
                let (name, len) = self.cmd_at(0)?;
                let r = match name.as_str() {
                    "le" | "leq" | "leqslant" => Rel::Le,
                    "ge" | "geq" | "geqslant" => Rel::Ge,
                    "lt" => Rel::Lt,
                    "gt" => Rel::Gt,
                    _ => return None,
                };
                (r, len)
            }
            _ => return None,
        };
        self.i += r.1;
        Some(r.0)
    }

    fn expr(&mut self) -> Result<Ast, String> {
        let mut a = self.term()?;
        loop {
            if self.eat('+') {
                a = Ast::Bin(Op::Add, Box::new(a), Box::new(self.term()?));
            } else if self.eat('-') || self.eat('−') {
                a = Ast::Bin(Op::Sub, Box::new(a), Box::new(self.term()?));
            } else {
                return Ok(a);
            }
        }
    }

    fn term(&mut self) -> Result<Ast, String> {
        let mut a = self.factor()?;
        loop {
            if self.eat('*') || self.eat_cmd("cdot") || self.eat_cmd("times") || self.eat('·') {
                a = Ast::Bin(Op::Mul, Box::new(a), Box::new(self.factor()?));
            } else if self.eat('/') || self.eat_cmd("div") {
                a = Ast::Bin(Op::Div, Box::new(a), Box::new(self.factor()?));
            } else if self.starts_atom() {
                a = Ast::Bin(Op::Mul, Box::new(a), Box::new(self.power()?));
            } else {
                return Ok(a);
            }
        }
    }

    fn factor(&mut self) -> Result<Ast, String> {
        if self.eat('-') || self.eat('−') {
            return Ok(Ast::Neg(Box::new(self.factor()?)));
        }
        if self.eat('+') {
            return self.factor();
        }
        self.power()
    }

    fn power(&mut self) -> Result<Ast, String> {
        let base = self.atom(false)?;
        self.exponent(base)
    }

    fn exponent(&mut self, base: Ast) -> Result<Ast, String> {
        if self.eat('^') {
            let e = self.group_arg()?;
            return self.exponent(Ast::Bin(Op::Pow, Box::new(base), Box::new(e)));
        }
        Ok(base)
    }

    fn starts_atom(&mut self) -> bool {
        self.ws();
        match self.at(0) {
            Some(c) if c.is_ascii_alphanumeric() || matches!(c, '.' | '(' | '[' | '{' | 'π') => true,
            Some('|') => self.abs_depth == 0,
            Some('\\') => match self.cmd_at(0) {
                Some((n, _)) => !matches!(
                    n.as_str(),
                    "cdot" | "times" | "div" | "le" | "leq" | "ge" | "geq" | "lt" | "gt" | "leqslant" | "geqslant" | "right" | "}" | "pm"
                ),
                None => false,
            },
            _ => false,
        }
    }

    /// The argument of `^`, `\frac` or `\sqrt` written without braces: one digit, one letter
    /// or one command (`\frac 1 4`, `x^2`, `\frac 1 \pi`).
    fn group_arg(&mut self) -> Result<Ast, String> {
        self.ws();
        if self.eat('{') {
            let e = self.expr()?;
            self.close('}')?;
            return Ok(e);
        }
        if self.at(0) == Some('-') {
            self.i += 1;
            return Ok(Ast::Neg(Box::new(self.group_arg()?)));
        }
        self.atom(true)
    }

    fn number(&mut self, one_digit: bool) -> Result<Ast, String> {
        let start = self.i;
        if one_digit {
            self.i += 1;
        } else {
            while matches!(self.at(0), Some(c) if c.is_ascii_digit() || c == '.') {
                self.i += 1;
            }
        }
        let t: String = self.s[start..self.i].iter().collect();
        t.parse::<f64>().map(Ast::Num).map_err(|_| format!("bad number \"{t}\""))
    }

    fn func_name_at(&self) -> Option<(&'static str, Func)> {
        let rest: String = self.s[self.i..].iter().take(7).collect();
        FUNCS.iter().find(|(n, _)| rest.starts_with(n)).copied()
    }

    fn atom(&mut self, single: bool) -> Result<Ast, String> {
        self.ws();
        let Some(c) = self.at(0) else { return self.err("expected a value") };
        if c.is_ascii_digit() || c == '.' {
            return self.number(single);
        }
        if c == 'π' {
            self.i += 1;
            return Ok(Ast::Num(PI));
        }
        if c == '(' {
            self.i += 1;
            let first = self.expr()?;
            let mut items = vec![first];
            while self.eat(',') {
                items.push(self.expr()?);
            }
            self.close(')')?;
            return Ok(if items.len() == 1 { items.pop().unwrap() } else { Ast::Tuple(items) });
        }
        if c == '[' && !single {
            self.i += 1;
            let e = self.expr()?;
            self.close(']')?;
            return Ok(e);
        }
        if c == '{' {
            self.i += 1;
            let e = self.expr()?;
            self.close('}')?;
            return Ok(e);
        }
        if c == '|' {
            self.i += 1;
            self.abs_depth += 1;
            let e = self.expr()?;
            self.abs_depth -= 1;
            self.close('|')?;
            return Ok(Ast::Call(Func::Abs, vec![e]));
        }
        if c.is_ascii_alphabetic() {
            if !single {
                if let Some((name, f)) = self.func_name_at() {
                    self.i += name.len();
                    return self.call(f);
                }
                let rest: String = self.s[self.i..].iter().take(3).collect();
                if rest.starts_with("log") {
                    self.i += 3;
                    return self.log();
                }
            }
            self.i += 1;
            return Ok(match c {
                'x' | 'X' => Ast::X,
                'y' | 'Y' => Ast::Y,
                'e' => Ast::Num(E),
                _ => Ast::Var(self.subscripted(c.to_string())?),
            });
        }
        if c == '\\' {
            let (name, len) = self.cmd_at(0).unwrap_or_default();
            self.i += len;
            match name.as_str() {
                "frac" | "dfrac" | "tfrac" => {
                    let n = self.group_arg()?;
                    let d = self.group_arg()?;
                    return Ok(Ast::Bin(Op::Div, Box::new(n), Box::new(d)));
                }
                "sqrt" => {
                    self.ws();
                    if self.at(0) == Some('[') {
                        self.i += 1;
                        let n = self.expr()?;
                        self.close(']')?;
                        let a = self.group_arg()?;
                        return Ok(Ast::Root(Box::new(n), Box::new(a)));
                    }
                    return Ok(Ast::Call(Func::Sqrt, vec![self.group_arg()?]));
                }
                "left" => {
                    self.ws();
                    if self.eat_cmd("{") {
                        let e = self.expr()?;
                        self.close('}')?;
                        return Ok(e);
                    }
                    let Some(open) = self.at(0) else { return self.err("expected a delimiter") };
                    self.i += 1;
                    let close = match open {
                        '(' => ')',
                        '[' => ']',
                        '|' => '|',
                        _ => return self.err("unsupported delimiter"),
                    };
                    if open == '|' {
                        let e = self.expr()?;
                        self.close('|')?;
                        return Ok(Ast::Call(Func::Abs, vec![e]));
                    }
                    let mut items = vec![self.expr()?];
                    while self.eat(',') {
                        items.push(self.expr()?);
                    }
                    self.close(close)?;
                    return Ok(if items.len() == 1 { items.pop().unwrap() } else { Ast::Tuple(items) });
                }
                "{" => {
                    let e = self.expr()?;
                    self.close('}')?;
                    return Ok(e);
                }
                "log" => return self.log(),
                "operatorname" | "mathrm" | "text" => {
                    self.ws();
                    if !self.eat('{') {
                        return self.err("expected '{'");
                    }
                    let start = self.i;
                    while matches!(self.at(0), Some(c) if c != '}') {
                        self.i += 1;
                    }
                    let word: String = self.s[start..self.i].iter().collect();
                    self.i += 1;
                    if let Some((_, f)) = FUNCS.iter().find(|(n, _)| *n == word) {
                        return self.call(*f);
                    }
                    if word == "log" {
                        return self.log();
                    }
                    return Err(format!("unknown function \"{word}\""));
                }
                _ => {}
            }
            if let Some((_, f)) = FUNCS.iter().find(|(n, _)| *n == name) {
                return self.call(*f);
            }
            if let Some((_, v)) = GREEK.iter().find(|(n, _)| *n == name) {
                return Ok(match v {
                    Some(v) => Ast::Num(*v),
                    None => Ast::Var(self.subscripted(name)?),
                });
            }
            self.i -= len;
            return self.err("unsupported command");
        }
        self.err("unexpected character")
    }

    fn subscripted(&mut self, mut name: String) -> Result<String, String> {
        if self.at(0) == Some('_') {
            self.i += 1;
            if self.at(0) == Some('{') {
                let start = self.i + 1;
                while matches!(self.at(0), Some(c) if c != '}') {
                    self.i += 1;
                }
                name += &self.s[start..self.i].iter().collect::<String>();
                self.i += 1;
            } else if let Some(c) = self.at(0) {
                self.i += 1;
                name.push(c);
            }
        }
        Ok(name)
    }

    /// The argument of a function: parenthesised (with commas for `min`/`max`/`mod`), or
    /// written without parentheses as Desmos allows (`\sin 2x`).
    fn args(&mut self) -> Result<Vec<Ast>, String> {
        self.ws();
        let paren = self.at(0) == Some('(') || matches!(self.cmd_at(0), Some((n, _)) if n == "left");
        if paren {
            if !self.eat_cmd("left") {
                self.i += 1;
            } else if !self.eat('(') {
                return self.err("expected '('");
            }
            let mut items = vec![self.expr()?];
            while self.eat(',') {
                items.push(self.expr()?);
            }
            self.close(')')?;
            return Ok(items);
        }
        let mut a = self.power()?;
        while self.starts_atom() && !matches!(self.peek_cmd().as_deref(), Some(n) if FUNCS.iter().any(|(f, _)| *f == n)) {
            a = Ast::Bin(Op::Mul, Box::new(a), Box::new(self.power()?));
        }
        Ok(vec![a])
    }

    fn call(&mut self, f: Func) -> Result<Ast, String> {
        let pow = if self.eat('^') { Some(self.group_arg()?) } else { None };
        let args = self.args()?;
        let want = if matches!(f, Func::Min | Func::Max | Func::Mod) { 2 } else { 1 };
        if args.len() != want {
            return Err(format!("{f:?} takes {want} argument{}", if want == 1 { "" } else { "s" }).to_lowercase());
        }
        // `\sin^{-1}` is the inverse, `\sin^2 x` the square of the value
        let inverse = matches!(pow, Some(Ast::Neg(ref b)) if **b == Ast::Num(1.0));
        let f = if inverse {
            match f {
                Func::Sin => Func::Asin,
                Func::Cos => Func::Acos,
                Func::Tan => Func::Atan,
                _ => return Err("only sin, cos and tan have an inverse".into()),
            }
        } else {
            f
        };
        let call = Ast::Call(f, args);
        Ok(match pow {
            Some(p) if !inverse => Ast::Bin(Op::Pow, Box::new(call), Box::new(p)),
            _ => call,
        })
    }

    fn log(&mut self) -> Result<Ast, String> {
        let base = if self.eat('_') { self.group_arg()? } else { Ast::Num(10.0) };
        let mut args = self.args()?;
        if args.len() != 1 {
            return Err("log takes one argument".into());
        }
        Ok(Ast::Log(Box::new(base), Box::new(args.remove(0))))
    }
}

pub fn parse_relation(src: &str) -> Result<Relation, String> {
    Parser::new(src).relation()
}

/// A real `b^e`, including odd roots of negative numbers (`x^{1/3}` at `x < 0`), as Desmos does.
fn pow(b: f64, e: f64) -> f64 {
    if b >= 0.0 || e.fract() == 0.0 {
        return b.powf(e);
    }
    for q in [3.0, 5.0, 7.0, 9.0] {
        let p = e * q;
        if (p - p.round()).abs() < 1e-9 {
            let r = (-b).powf(e);
            return if (p.round() as i64) % 2 == 0 { r } else { -r };
        }
    }
    f64::NAN
}

impl Ast {
    pub fn uses_x(&self) -> bool {
        self.any(&|a| matches!(a, Ast::X))
    }

    pub fn uses_y(&self) -> bool {
        self.any(&|a| matches!(a, Ast::Y))
    }

    fn any(&self, p: &dyn Fn(&Ast) -> bool) -> bool {
        if p(self) {
            return true;
        }
        match self {
            Ast::Neg(a) => a.any(p),
            Ast::Bin(_, a, b) | Ast::Log(a, b) | Ast::Root(a, b) => a.any(p) || b.any(p),
            Ast::Call(_, v) | Ast::Tuple(v) => v.iter().any(|a| a.any(p)),
            _ => false,
        }
    }

    /// Replaces named constants by their values; names left over are an error.
    pub fn bind(&self, vars: &HashMap<String, f64>) -> Result<Ast, String> {
        let b = |a: &Ast| a.bind(vars).map(Box::new);
        Ok(match self {
            Ast::Var(n) => Ast::Num(*vars.get(n).ok_or_else(|| format!("\"{n}\" is not defined"))?),
            Ast::Neg(a) => Ast::Neg(b(a)?),
            Ast::Bin(o, l, r) => Ast::Bin(*o, b(l)?, b(r)?),
            Ast::Log(l, r) => Ast::Log(b(l)?, b(r)?),
            Ast::Root(l, r) => Ast::Root(b(l)?, b(r)?),
            Ast::Call(f, v) => Ast::Call(*f, v.iter().map(|a| a.bind(vars)).collect::<Result<_, _>>()?),
            Ast::Tuple(v) => Ast::Tuple(v.iter().map(|a| a.bind(vars)).collect::<Result<_, _>>()?),
            a => a.clone(),
        })
    }

    pub fn eval(&self, x: f64, y: f64, deg: bool) -> f64 {
        let ev = |a: &Ast| a.eval(x, y, deg);
        let ang = |v: f64| if deg { v.to_radians() } else { v };
        let inv = |v: f64| if deg { v.to_degrees() } else { v };
        match self {
            Ast::Num(n) => *n,
            Ast::X => x,
            Ast::Y => y,
            Ast::Var(_) | Ast::Tuple(_) => f64::NAN,
            Ast::Neg(a) => -ev(a),
            Ast::Bin(op, l, r) => {
                let (l, r) = (ev(l), ev(r));
                match op {
                    Op::Add => l + r,
                    Op::Sub => l - r,
                    Op::Mul => l * r,
                    Op::Div => l / r,
                    Op::Pow => pow(l, r),
                }
            }
            Ast::Log(b, a) => ev(a).ln() / ev(b).ln(),
            Ast::Root(n, a) => pow(ev(a), 1.0 / ev(n)),
            Ast::Call(f, v) => {
                let a = ev(&v[0]);
                match f {
                    Func::Sin => ang(a).sin(),
                    Func::Cos => ang(a).cos(),
                    Func::Tan => ang(a).tan(),
                    Func::Sec => 1.0 / ang(a).cos(),
                    Func::Csc => 1.0 / ang(a).sin(),
                    Func::Cot => 1.0 / ang(a).tan(),
                    Func::Asin => inv(a.asin()),
                    Func::Acos => inv(a.acos()),
                    Func::Atan => inv(a.atan()),
                    Func::Sinh => a.sinh(),
                    Func::Cosh => a.cosh(),
                    Func::Tanh => a.tanh(),
                    Func::Ln => a.ln(),
                    Func::Exp => a.exp(),
                    Func::Sqrt => a.sqrt(),
                    Func::Abs => a.abs(),
                    Func::Floor => a.floor(),
                    Func::Ceil => a.ceil(),
                    Func::Round => a.round(),
                    Func::Sign => {
                        if a == 0.0 {
                            0.0
                        } else {
                            a.signum()
                        }
                    }
                    Func::Min => a.min(ev(&v[1])),
                    Func::Max => a.max(ev(&v[1])),
                    Func::Mod => {
                        let m = ev(&v[1]);
                        a - m * (a / m).floor()
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(src: &str, x: f64) -> f64 {
        let r = parse_relation(src).unwrap();
        r.terms.last().unwrap().eval(x, 0.0, false)
    }

    #[test]
    fn the_vaults_expressions() {
        assert_eq!(val("y=2x", 3.0), 6.0);
        assert_eq!(val("y=2\\sqrt{x}", 4.0), 4.0);
        assert_eq!(val("y=\\frac {1} {\\sqrt{x}}", 4.0), 0.5);
        assert_eq!(val("y=\\frac 1 4", 0.0), 0.25);
        assert_eq!(val("y=\\frac 3 4", 0.0), 0.75);
        assert_eq!(val("y=\\frac {2}{3}*\\sqrt{x}", 9.0), 2.0);
        assert_eq!(val("y=\\frac{\\sqrt{x}+1}{3}", 4.0), 1.0);
        assert_eq!(val("y=\\frac {x(x-1)} {2}", 4.0), 6.0);
        assert!((val("y=x^{3}e^{-x}", 1.0) - (-1.0f64).exp()).abs() < 1e-12);
        assert!((val("y=xe^{-\\frac{x^2} 2}", 1.0) - (-0.5f64).exp()).abs() < 1e-12);
        assert_eq!(val("y=\\frac x 2*\\log_2(x)", 4.0), 4.0);
        assert_eq!(val("y=0.5x-1", 4.0), 1.0);
        assert_eq!(val("y=-x+1", 3.0), -2.0);
        assert_eq!(val("y=\\frac 12", 0.0), 0.5);
    }

    #[test]
    fn relations_and_chains() {
        let r = parse_relation("x\\leq \\frac 1 4").unwrap();
        assert_eq!(r.rels, vec![Rel::Le]);
        let r = parse_relation("x^2+y^2\\leq 1").unwrap();
        assert_eq!(r.terms[0].eval(0.6, 0.8, false), 1.0);
        let r = parse_relation("0<x<=1").unwrap();
        assert_eq!(r.rels, vec![Rel::Lt, Rel::Le]);
        assert_eq!(parse_relation("Y=0").unwrap().terms[0], Ast::Y);
    }

    #[test]
    fn functions_powers_and_constants() {
        assert!((val("\\sin^2 x+\\cos^2 x", 0.7) - 1.0).abs() < 1e-12);
        assert!((val("\\sin(\\pi x/2)", 1.0) - 1.0).abs() < 1e-12);
        assert_eq!(val("\\left|x-3\\right|", 1.0), 2.0);
        assert_eq!(val("|x|", -2.0), 2.0);
        assert!((val("x^{1/3}", -8.0) + 2.0).abs() < 1e-12);
        assert!((val("\\sqrt[3]{x}", 27.0) - 3.0).abs() < 1e-12);
        assert!((val("\\ln(e)", 0.0) - 1.0).abs() < 1e-12);
        assert_eq!(val("\\max(x, 2)", 1.0), 2.0);
        assert!((val("\\arctan(1)", 0.0) - PI / 4.0).abs() < 1e-12);
        let r = parse_relation("a x").unwrap();
        let mut vars = HashMap::new();
        vars.insert("a".to_string(), 3.0);
        assert_eq!(r.terms[0].bind(&vars).unwrap().eval(2.0, 0.0, false), 6.0);
        assert!(parse_relation("b").unwrap().terms[0].bind(&HashMap::new()).is_err());
        assert!(matches!(parse_relation("(1, 2)").unwrap().terms[0], Ast::Tuple(_)));
        assert!(parse_relation("y=\\foo x").is_err());
    }

    #[test]
    fn brackets_signs_and_symbols() {
        assert_eq!(val("y=-(x)", 2.0), -2.0);
        assert_eq!(val("y=-x^2", 3.0), -9.0);
        assert_eq!(val("y=2^{-1}", 0.0), 0.5);
        assert_eq!(val("y=8/2/2", 0.0), 2.0, "quotients from the left");
        assert_eq!(val("y={x+1}[x-1]", 3.0), 8.0);
        assert_eq!(val("y=\\left(x+1\\right)\\left[x\\right]", 2.0), 6.0);
        assert_eq!(val("y=x\\cdot 2\\times 3", 1.0), 6.0);
        assert_eq!(val("y=\\operatorname{max}(x, 5)", 1.0), 5.0);
        assert!((val("y=π", 0.0) - PI).abs() < 1e-12);
        assert!((val("y=\\log(100)", 0.0) - 2.0).abs() < 1e-12);
        let rels = |s: &str| parse_relation(s).unwrap().rels;
        assert_eq!(rels("1≤x≥2"), [Rel::Le, Rel::Ge]);
        assert_eq!(rels("x\\lt 1"), [Rel::Lt]);
        assert_eq!(rels("x\\gt 1"), [Rel::Gt]);
        assert_eq!(rels("x>=1"), [Rel::Ge]);
    }

    #[test]
    fn unfinished_expressions_are_errors() {
        for t in ["", "y=", "y=(x", "y=x)", "y=x+", "y=\\frac{1}", "y=\\sqrt", "y=\\left(x", "y=x^", "y=\\operatorname max", "y=\\sin", "y=1..2", "y=|x"] {
            assert!(parse_relation(t).is_err(), "{t:?}: {:?}", parse_relation(t));
        }
        assert!(val("y=1/x", 0.0).is_infinite() || val("y=1/x", 0.0).is_nan());
        assert!(val("y=\\sqrt{x}", -1.0).is_nan());
        assert!(!val("y=\\ln(x)", 0.0).is_finite());
    }
}
