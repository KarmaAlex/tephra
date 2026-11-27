//! Pseudocode in `[!algorithm]` callouts. The grammar and the layout are ports of the Academic
//! Notes plugin for Obsidian: it parses with the `pseudocode.js` Lexer/Parser it vendors
//! (LaTeX `algorithmic` commands, strict about their braces: `\IF{…}`, `\PROCEDURE{Name}{args}`,
//! `\COMMENT{…}` all require them) and renders bold keywords, small-caps procedure/call names,
//! `// …` comments appended to the previous line, `if … then … else if … end if` blocks and
//! unnumbered Input/Output/Require/Ensure lines. Parse failures are reported like its
//! "Algorithm syntax error: …" block.

// ---- parse tree (mirrors pseudocode.js ParseNode / the plugin's AlgorithmNode) --------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomKind {
    Ordinary,
    Math,
    Special,
    CondSymbol,
    QuoteSymbol,
    TextSymbol,
    SizingDclr,
    FontDclr,
    FontCmd,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Root(Vec<Node>),
    Algorithm(Vec<Node>),
    Algorithmic(Vec<Node>),
    Block(Vec<Node>),
    Caption(Vec<Node>),
    /// `\STATE`/`\PRINT`/`\RETURN` (+ the IO statements `\INPUT`/`\OUTPUT`/`\REQUIRE`/`\ENSURE`).
    Statement { name: String, ws: bool, text: Vec<Node> },
    /// `\BREAK` / `\CONTINUE`.
    Command { name: String, ws: bool },
    /// `\COMMENT{…}`.
    Comment { ws: bool, text: Vec<Node> },
    /// `\FUNCTION{Name}{args}…\ENDFUNCTION` / `\PROCEDURE{…}`.
    Function { ty: String, name: String, ws: bool, args: Vec<Node>, body: Vec<Node> },
    /// `\FOR{…}…\ENDFOR`, `\FORALL`, `\WHILE` (name lowercased).
    Loop { name: String, ws: bool, cond: Vec<Node>, body: Vec<Node> },
    /// `\REPEAT … \UNTIL{…}`.
    Repeat { ws: bool, body: Vec<Node>, cond: Vec<Node> },
    /// `\UPON{…}…\ENDUPON`.
    Upon { ws: bool, cond: Vec<Node>, body: Vec<Node> },
    /// `\IF{…} (\ELIF{…})* (\ELSE)? \ENDIF`; arms[0] is the `if` arm.
    If { ws: bool, arms: Vec<(Vec<Node>, Vec<Node>)>, else_body: Option<Vec<Node>> },
    /// `\CALL{Name}{args}`.
    Call { ws: bool, name: String, args: Vec<Node> },
    /// `open-text` / `close-text`.
    Text { ws: bool, children: Vec<Node> },
    Atom { kind: AtomKind, value: String, ws: bool },
}

impl Node {
    fn ws(&self) -> bool {
        match self {
            Node::Statement { ws, .. }
            | Node::Command { ws, .. }
            | Node::Comment { ws, .. }
            | Node::Function { ws, .. }
            | Node::Loop { ws, .. }
            | Node::Repeat { ws, .. }
            | Node::Upon { ws, .. }
            | Node::If { ws, .. }
            | Node::Call { ws, .. }
            | Node::Text { ws, .. }
            | Node::Atom { ws, .. } => *ws,
            _ => false,
        }
    }
}

// ---- lexer (port of pseudocode.js src/Lexer.js) ----------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LexTy {
    Special,
    Math,
    Func,
    Open,
    Close,
    Quote,
    Ordinary,
    Eof,
}

impl LexTy {
    fn name(self) -> &'static str {
        match self {
            LexTy::Special => "special",
            LexTy::Math => "math",
            LexTy::Func => "func",
            LexTy::Open => "open",
            LexTy::Close => "close",
            LexTy::Quote => "quote",
            LexTy::Ordinary => "ordinary",
            LexTy::Eof => "EOF",
        }
    }
}

#[derive(Clone, Debug)]
struct Atom {
    ty: LexTy,
    text: String,
    whitespace: bool,
}

struct Lexer<'a> {
    remain: &'a str,
    pos: usize,
    next: Atom,
    cur: Atom,
}

/// `$…$` / `\(…\)`; returns (full match length, inner TeX) or None when another atom matches.
/// Mirrors the JS mathPattern, including its "not closed" error.
fn math_match(remain: &str) -> Result<Option<(usize, String)>, String> {
    let (start, end) = if remain.starts_with('$') { ("$", "$") } else if remain.starts_with("\\(") { ("\\(", "\\)") } else { return Ok(None) };
    if remain.len() == start.len() {
        return Ok(None); // a lone `$` falls through to "unrecognizable atom"
    }
    let mut from = start.len();
    loop {
        let hay = &remain[from..];
        let Some(rel) = hay.find(end) else {
            return Err("Math environment is not closed".to_string());
        };
        if rel > 0 && hay.as_bytes()[rel - 1] == b'\\' {
            from += rel + end.len();
            continue;
        }
        let inner = remain[start.len()..from + rel].to_string();
        return Ok(Some((from + rel + end.len(), inner)));
    }
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        let mut lx = Lexer { remain: input, pos: 0, next: Atom { ty: LexTy::Eof, text: String::new(), whitespace: false }, cur: Atom { ty: LexTy::Eof, text: String::new(), whitespace: false } };
        lx.next = lx.lex_one().unwrap_or_else(|e| Atom { ty: LexTy::Eof, text: e, whitespace: false });
        lx
    }

    /// One atom after skipping whitespace and `%`-comments; Err = ParseError message.
    fn lex_one(&mut self) -> Result<Atom, String> {
        let mut any_ws = false;
        loop {
            let ws_len = self.remain.chars().take_while(|c| c.is_whitespace()).map(char::len_utf8).sum::<usize>();
            if ws_len > 0 {
                any_ws = true;
                self.pos += ws_len;
                self.remain = &self.remain[ws_len..];
            }
            // comment: `%` to end of line
            if self.remain.starts_with('%') {
                let eol = self.remain.find('\n').unwrap_or(self.remain.len());
                self.pos += eol;
                self.remain = &self.remain[eol..];
                continue;
            }
            break;
        }
        if self.remain.is_empty() {
            return Ok(Atom { ty: LexTy::Eof, text: String::new(), whitespace: false });
        }
        // special: \\ \{ \} \$ \& \# \% \_
        if self.remain.starts_with('\\') {
            let two = &self.remain[..self.remain.len().min(2)];
            if matches!(two, "\\\\" | "\\{" | "\\}" | "\\$" | "\\&" | "\\#" | "\\%" | "\\_") {
                let atom = Atom { ty: LexTy::Special, text: two.to_string(), whitespace: any_ws };
                self.pos += 2;
                self.remain = &self.remain[2..];
                return Ok(atom);
            }
        }
        if let Some((len, inner)) = math_match(self.remain)? {
            let atom = Atom { ty: LexTy::Math, text: inner, whitespace: any_ws };
            self.pos += len;
            self.remain = &self.remain[len..];
            return Ok(atom);
        }
        if let Some(rest) = self.remain.strip_prefix('\\') {
            let letters: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if !letters.is_empty() {
                let atom = Atom { ty: LexTy::Func, text: letters, whitespace: any_ws };
                let len = 1 + atom.text.len();
                self.pos += len;
                self.remain = &self.remain[len..];
                return Ok(atom);
            }
        }
        if let Some(rest) = self.remain.strip_prefix('{') {
            self.pos += 1;
            self.remain = rest;
            return Ok(Atom { ty: LexTy::Open, text: "{".into(), whitespace: any_ws });
        }
        if let Some(rest) = self.remain.strip_prefix('}') {
            self.pos += 1;
            self.remain = rest;
            return Ok(Atom { ty: LexTy::Close, text: "}".into(), whitespace: any_ws });
        }
        if self.remain.starts_with('`') || self.remain.starts_with('\'') {
            let c = self.remain.chars().next().unwrap();
            let atom = Atom { ty: LexTy::Quote, text: c.to_string(), whitespace: any_ws };
            self.pos += 1;
            self.remain = &self.remain[1..];
            return Ok(atom);
        }
        let ord_len = self.remain.chars().take_while(|c| !matches!(c, '\\' | '{' | '}' | '$' | '&' | '#' | '%' | '_') && !c.is_whitespace()).map(char::len_utf8).sum::<usize>();
        if ord_len > 0 {
            let atom = Atom { ty: LexTy::Ordinary, text: self.remain[..ord_len].to_string(), whitespace: any_ws };
            self.pos += ord_len;
            self.remain = &self.remain[ord_len..];
            return Ok(atom);
        }
        Err("Unrecoganizable atom".to_string())
    }

    fn advance(&mut self) -> Result<(), String> {
        let next = self.lex_one()?;
        self.cur = std::mem::replace(&mut self.next, next);
        Ok(())
    }

    fn get(&self) -> &Atom {
        &self.cur
    }

    fn match_text(&self, text: Option<&[&str]>) -> bool {
        let Some(texts) = text else { return true };
        let t = &self.next.text;
        texts.iter().any(|x| x.eq_ignore_ascii_case(t))
    }

    fn accept(&mut self, ty: LexTy, text: Option<&[&str]>) -> Result<Option<String>, String> {
        if self.next.ty == ty && self.match_text(text) {
            let t = self.next.text.clone();
            self.advance()?;
            return Ok(Some(t));
        }
        Ok(None)
    }

    fn expect(&mut self, ty: LexTy, text: Option<&str>) -> Result<String, String> {
        if self.next.ty != ty {
            return Err(format!("Expected an atom of {} but received {}", ty.name(), self.next.ty.name()));
        }
        if let Some(text) = text {
            if !text.eq_ignore_ascii_case(&self.next.text) {
                return Err(format!("Expected `{text}` but received `{}`", self.next.text));
            }
        }
        let t = self.next.text.clone();
        self.advance()?;
        Ok(t)
    }
}

// ---- parser (port of pseudocode.js src/Parser.js) --------------------------------------------

const COND_SYMBOLS: &[&str] = &["and", "or", "not", "true", "false", "to", "downto"];
const SIZING: &[&str] = &["tiny", "scriptsize", "footnotesize", "small", "normalsize", "large", "Large", "LARGE", "huge", "Huge"];
const FONT_DCLR: &[&str] = &["normalfont", "rmfamily", "sffamily", "ttfamily", "upshape", "itshape", "slshape", "scshape", "bfseries", "mdseries", "lfseries"];
const FONT_CMD: &[&str] = &["textnormal", "textrm", "textsf", "texttt", "textup", "textit", "textsl", "textsc", "uppercase", "lowercase", "textbf", "textmd", "textlf"];
const IO_STATEMENTS: &[&str] = &["ensure", "require", "input", "output"];
const STATEMENTS: &[&str] = &["state", "print", "return"];
const COMMANDS: &[&str] = &["break", "continue"];

struct Parser<'a, 'b> {
    lx: &'a mut Lexer<'b>,
}

impl<'a, 'b> Parser<'a, 'b> {
    fn parse(&mut self) -> Result<Node, String> {
        let mut root = Vec::new();
        while let Some(env) = self.accept_environment()? {
            let node = match env.as_str() {
                "algorithm" => self.parse_algorithm_inner()?,
                "algorithmic" => self.parse_algorithmic_inner()?,
                _ => return Err(format!("Unexpected environment {env}")),
            };
            self.close_environment(Some(&env))?;
            root.push(node);
        }
        self.lx.expect(LexTy::Eof, None)?;
        Ok(Node::Root(root))
    }

    /// `\begin{X}`; the environment name is any ordinary atom.
    fn accept_environment(&mut self) -> Result<Option<String>, String> {
        if self.lx.accept(LexTy::Func, Some(&["begin"]))?.is_none() {
            return Ok(None);
        }
        self.lx.expect(LexTy::Open, None)?;
        let env = self.lx.expect(LexTy::Ordinary, None)?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(Some(env))
    }

    fn close_environment(&mut self, env: Option<&str>) -> Result<(), String> {
        self.lx.expect(LexTy::Func, Some("end"))?;
        self.lx.expect(LexTy::Open, None)?;
        self.lx.expect(LexTy::Ordinary, env)?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(())
    }

    fn parse_algorithm_inner(&mut self) -> Result<Node, String> {
        let mut children = Vec::new();
        loop {
            if let Some(env) = self.accept_environment()? {
                if env != "algorithmic" {
                    return Err(format!("Unexpected environment {env}"));
                }
                children.push(self.parse_algorithmic_inner()?);
                self.close_environment(None)?;
                continue;
            }
            if let Some(cap) = self.parse_caption()? {
                children.push(cap);
                continue;
            }
            break;
        }
        Ok(Node::Algorithm(children))
    }

    fn parse_caption(&mut self) -> Result<Option<Node>, String> {
        if self.lx.accept(LexTy::Func, Some(&["caption"]))?.is_none() {
            return Ok(None);
        }
        self.lx.expect(LexTy::Open, None)?;
        let text = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(Some(Node::Caption(vec![text])))
    }

    fn parse_algorithmic_inner(&mut self) -> Result<Node, String> {
        let mut children = Vec::new();
        loop {
            if let Some(s) = self.parse_statement(IO_STATEMENTS)? {
                children.push(s);
                continue;
            }
            let block = self.parse_block()?;
            if let Node::Block(b) = &block {
                if !b.is_empty() {
                    children.push(block);
                    continue;
                }
            }
            break;
        }
        Ok(Node::Algorithmic(children))
    }

    fn parse_block(&mut self) -> Result<Node, String> {
        let mut children = Vec::new();
        loop {
            if let Some(c) = self.parse_control()? {
                children.push(c);
                continue;
            }
            if let Some(f) = self.parse_function()? {
                children.push(f);
                continue;
            }
            if let Some(s) = self.parse_statement(STATEMENTS)? {
                children.push(s);
                continue;
            }
            if let Some(c) = self.parse_command()? {
                children.push(c);
                continue;
            }
            if let Some(c) = self.parse_comment()? {
                children.push(c);
                continue;
            }
            break;
        }
        Ok(Node::Block(children))
    }

    fn parse_control(&mut self) -> Result<Option<Node>, String> {
        if let Some(n) = self.parse_if()? {
            return Ok(Some(n));
        }
        if let Some(n) = self.parse_loop()? {
            return Ok(Some(n));
        }
        if let Some(n) = self.parse_repeat()? {
            return Ok(Some(n));
        }
        self.parse_upon()
    }

    fn parse_if(&mut self) -> Result<Option<Node>, String> {
        let Some(_) = self.lx.accept(LexTy::Func, Some(&["if"]))? else { return Ok(None) };
        let ws = self.lx.get().whitespace;
        self.lx.expect(LexTy::Open, None)?;
        let cond = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        let block = self.parse_block()?;
        let mut arms = vec![(vec![cond], match block { Node::Block(b) => b, _ => vec![] })];
        while self.lx.accept(LexTy::Func, Some(&["elif", "elsif", "elseif"]))?.is_some() {
            self.lx.expect(LexTy::Open, None)?;
            let cond = self.parse_text()?;
            self.lx.expect(LexTy::Close, None)?;
            let block = self.parse_block()?;
            arms.push((vec![cond], match block { Node::Block(b) => b, _ => vec![] }));
        }
        let else_body = if self.lx.accept(LexTy::Func, Some(&["else"]))?.is_some() {
            match self.parse_block()? {
                Node::Block(b) => Some(b),
                _ => None,
            }
        } else {
            None
        };
        self.lx.expect(LexTy::Func, Some("endif"))?;
        Ok(Some(Node::If { ws, arms, else_body }))
    }

    fn parse_loop(&mut self) -> Result<Option<Node>, String> {
        let Some(tok) = self.lx.accept(LexTy::Func, Some(&["for", "forall", "while"]))? else { return Ok(None) };
        let ws = self.lx.get().whitespace;
        let name = tok.to_lowercase();
        self.lx.expect(LexTy::Open, None)?;
        let cond = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        let body = match self.parse_block()? {
            Node::Block(b) => b,
            _ => vec![],
        };
        let end = if name != "forall" { format!("end{name}") } else { "endfor".to_string() };
        self.lx.expect(LexTy::Func, Some(&end))?;
        Ok(Some(Node::Loop { name, ws, cond: vec![cond], body }))
    }

    fn parse_repeat(&mut self) -> Result<Option<Node>, String> {
        if self.lx.accept(LexTy::Func, Some(&["repeat"]))?.is_none() {
            return Ok(None);
        }
        let ws = self.lx.get().whitespace;
        let body = match self.parse_block()? {
            Node::Block(b) => b,
            _ => vec![],
        };
        self.lx.expect(LexTy::Func, Some("until"))?;
        self.lx.expect(LexTy::Open, None)?;
        let cond = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(Some(Node::Repeat { ws, body, cond: vec![cond] }))
    }

    fn parse_upon(&mut self) -> Result<Option<Node>, String> {
        if self.lx.accept(LexTy::Func, Some(&["upon"]))?.is_none() {
            return Ok(None);
        }
        let ws = self.lx.get().whitespace;
        self.lx.expect(LexTy::Open, None)?;
        let cond = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        let body = match self.parse_block()? {
            Node::Block(b) => b,
            _ => vec![],
        };
        self.lx.expect(LexTy::Func, Some("endupon"))?;
        Ok(Some(Node::Upon { ws, cond: vec![cond], body }))
    }

    fn parse_function(&mut self) -> Result<Option<Node>, String> {
        let Some(ty) = self.lx.accept(LexTy::Func, Some(&["function", "procedure"]))? else { return Ok(None) };
        let ws = self.lx.get().whitespace;
        // \FUNCTION{name}{args}: the name must be a single ordinary atom (strict, as upstream)
        self.lx.expect(LexTy::Open, None)?;
        let name = self.lx.expect(LexTy::Ordinary, None)?;
        self.lx.expect(LexTy::Close, None)?;
        self.lx.expect(LexTy::Open, None)?;
        let args = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        let body = match self.parse_block()? {
            Node::Block(b) => b,
            _ => vec![],
        };
        let end = format!("end{}", ty.to_lowercase());
        self.lx.expect(LexTy::Func, Some(&end))?;
        Ok(Some(Node::Function { ty, name, ws, args: vec![args], body }))
    }

    fn parse_statement(&mut self, accept: &[&str]) -> Result<Option<Node>, String> {
        let Some(tok) = self.lx.accept(LexTy::Func, Some(accept))? else { return Ok(None) };
        let ws = self.lx.get().whitespace;
        let name = tok.to_lowercase();
        let text = self.parse_text()?;
        Ok(Some(Node::Statement { name, ws, text: match text { Node::Text { children, .. } => children, _ => vec![text] } }))
    }

    fn parse_command(&mut self) -> Result<Option<Node>, String> {
        let Some(tok) = self.lx.accept(LexTy::Func, Some(COMMANDS))? else { return Ok(None) };
        let ws = self.lx.get().whitespace;
        Ok(Some(Node::Command { name: tok.to_lowercase(), ws }))
    }

    fn parse_comment(&mut self) -> Result<Option<Node>, String> {
        if self.lx.accept(LexTy::Func, Some(&["comment"]))?.is_none() {
            return Ok(None);
        }
        let ws = self.lx.get().whitespace;
        self.lx.expect(LexTy::Open, None)?;
        let text = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(Some(Node::Comment { ws, text: match text { Node::Text { children, .. } => children, _ => vec![text] } }))
    }

    fn parse_call(&mut self) -> Result<Option<Node>, String> {
        if self.lx.accept(LexTy::Func, Some(&["call"]))?.is_none() {
            return Ok(None);
        }
        let ws = self.lx.get().whitespace;
        self.lx.expect(LexTy::Open, None)?;
        let name = self.lx.expect(LexTy::Ordinary, None)?;
        self.lx.expect(LexTy::Close, None)?;
        self.lx.expect(LexTy::Open, None)?;
        let args = self.parse_text()?;
        self.lx.expect(LexTy::Close, None)?;
        Ok(Some(Node::Call { ws, name, args: match args { Node::Text { children, .. } => children, _ => vec![args] } }))
    }

    fn parse_text(&mut self) -> Result<Node, String> {
        let mut children = Vec::new();
        let mut any_ws = false;
        loop {
            if let Some(atom) = self.parse_atom()? {
                let mut atom = atom;
                if any_ws {
                    set_ws(&mut atom, true);
                }
                children.push(atom);
                continue;
            }
            if let Some(call) = self.parse_call()? {
                let mut call = call;
                if any_ws {
                    set_ws(&mut call, true);
                }
                children.push(call);
                continue;
            }
            if self.lx.accept(LexTy::Open, None)?.is_some() {
                let mut sub = self.parse_text()?;
                any_ws = self.lx.get().whitespace;
                set_ws(&mut sub, any_ws);
                children.push(sub);
                self.lx.expect(LexTy::Close, None)?;
                any_ws = self.lx.get().whitespace;
                continue;
            }
            break;
        }
        Ok(Node::Text { ws: false, children })
    }

    fn parse_atom(&mut self) -> Result<Option<Node>, String> {
        let cases: &[(AtomKind, LexTy, Option<&[&str]>)] = &[
            (AtomKind::Ordinary, LexTy::Ordinary, None),
            (AtomKind::Math, LexTy::Math, None),
            (AtomKind::Special, LexTy::Special, None),
            (AtomKind::CondSymbol, LexTy::Func, Some(COND_SYMBOLS)),
            (AtomKind::QuoteSymbol, LexTy::Quote, None),
            (AtomKind::SizingDclr, LexTy::Func, Some(SIZING)),
            (AtomKind::FontDclr, LexTy::Func, Some(FONT_DCLR)),
            (AtomKind::FontCmd, LexTy::Func, Some(FONT_CMD)),
            (AtomKind::TextSymbol, LexTy::Func, Some(&["textbackslash"])),
        ];
        for (kind, ty, values) in cases {
            if let Some(text) = self.lx.accept(*ty, *values)? {
                let ws = self.lx.get().whitespace;
                let value = match kind {
                    AtomKind::Ordinary | AtomKind::Math => text,
                    _ => text.to_lowercase(),
                };
                return Ok(Some(Node::Atom { kind: *kind, value, ws }));
            }
        }
        Ok(None)
    }
}

fn set_ws(node: &mut Node, ws: bool) {
    match node {
        Node::Statement { ws: w, .. }
        | Node::Command { ws: w, .. }
        | Node::Comment { ws: w, .. }
        | Node::Function { ws: w, .. }
        | Node::Loop { ws: w, .. }
        | Node::Repeat { ws: w, .. }
        | Node::Upon { ws: w, .. }
        | Node::If { ws: w, .. }
        | Node::Call { ws: w, .. }
        | Node::Text { ws: w, .. }
        | Node::Atom { ws: w, .. } => *w = ws,
        _ => {}
    }
}

// ---- parseAlgorithm (port of the plugin's src/algorithms/model.ts) ---------------------------

/// Keywords the nesting guard watches (`\if`, `\end…`, `\until`, …), longest first.
const NEST_CMDS: &[&str] = &[
    "endfunction", "endprocedure", "endwhile", "endupon", "endfor", "endif", "forall", "function", "procedure", "repeat", "while", "until", "for", "if", "upon",
];

/// The nesting guard of model.ts: unescaped braces and the control commands, case-insensitive.
fn nesting_error(source: &str) -> Result<(), String> {
    let b = source.as_bytes();
    let mut nesting = 0i32;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if (c == b'{' || c == b'}') && (i == 0 || b[i - 1] != b'\\') {
            nesting = (nesting + if c == b'}' { -1 } else { 1 }).max(0);
            if nesting > 80 {
                return Err("Algorithm nesting exceeds 80 levels.".to_string());
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            let rest = &source[i + 1..];
            let mut matched = false;
            for kw in NEST_CMDS {
                if rest.len() >= kw.len() && rest[..kw.len()].eq_ignore_ascii_case(kw) {
                    let after = rest.as_bytes().get(kw.len()).copied();
                    if after.is_none_or(|a| !(a.is_ascii_alphanumeric() || a == b'_')) {
                        let closing = kw.starts_with("end") || *kw == "until";
                        nesting = (nesting + if closing { -1 } else { 1 }).max(0);
                        if nesting > 80 {
                            return Err("Algorithm nesting exceeds 80 levels.".to_string());
                        }
                        i += 1 + kw.len();
                        matched = true;
                        break;
                    }
                }
            }
            if !matched {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    Ok(())
}

/// One parsed algorithm block: its laid-out lines, plus `\begin{algorithmic}[0|1]` if present.
#[derive(Debug)]
pub struct Algorithm {
    pub lines: Vec<Line>,
    pub line_numbers: Option<bool>,
}

/// Parses the body of an algorithm callout (quote prefixes already removed). The source need not
/// wrap itself in `\begin{algorithmic}`; it is added, as model.ts does.
pub fn parse(source: &str) -> Result<Algorithm, String> {
    if source.len() > 30000 {
        return Err("Algorithm source exceeds 30,000 characters.".to_string());
    }
    nesting_error(source)?;
    let mut line_numbers = None;
    let mut src = source.trim().to_string();
    // \begin{algorithmic}[0|1] sets line numbers; the flag is removed from the source
    let mut out = String::with_capacity(src.len());
    let mut rest = src.as_str();
    while let Some(i) = rest.find("\\begin{algorithmic}[") {
        let after = &rest[i + "\\begin{algorithmic}[".len()..];
        if let Some(d) = after.strip_prefix('0').or_else(|| after.strip_prefix('1')) {
            if d.starts_with(']') {
                out.push_str(&rest[..i]);
                out.push_str("\\begin{algorithmic}");
                line_numbers = Some(d == "1");
                rest = &d[1..];
                continue;
            }
        }
        out.push_str(&rest[..i + 1]);
        rest = &rest[i + 1..];
    }
    out.push_str(rest);
    src = out;
    if !(src.starts_with("\\begin{algorithm}") || src.starts_with("\\begin{algorithmic}")) {
        src = format!("\\begin{{algorithmic}}\n{src}\n\\end{{algorithmic}}");
    }
    let mut lx = Lexer::new(&src);
    let root = Parser { lx: &mut lx }.parse()?;
    let Node::Root(children) = root else { unreachable!() };
    if children.len() != 1 {
        return Err("Use one algorithm per block.".to_string());
    }
    let tree = children.into_iter().next().unwrap();
    let mut captions = 0;
    let bodies: Vec<Node> = match &tree {
        Node::Algorithm(cs) => {
            let mut bodies = Vec::new();
            for c in cs {
                match c {
                    Node::Caption(_) => captions += 1,
                    Node::Algorithmic(_) => bodies.push(c.clone()),
                    _ => {}
                }
            }
            bodies
        }
        Node::Algorithmic(_) => vec![tree.clone()],
        _ => vec![tree.clone()],
    };
    if bodies.len() != 1 || captions > 1 {
        return Err("Use one algorithmic environment and at most one caption.".to_string());
    }
    let tree = bodies.into_iter().next().unwrap();
    let mut lines = Vec::new();
    let mut current = None;
    walk(&tree, 0, &mut lines, &mut current);
    Ok(Algorithm { lines, line_numbers })
}

// ---- layout (port of the plugin's renderAlgorithm walk in src/algorithms/render.ts) ---------

/// A styled run of a pseudocode line, as its CSS classes do.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// Plain text (never Markdown — user strings stay literal).
    Text { ws: bool, s: String },
    /// `$…$` / `\(…\)` TeX, typeset by the math renderer.
    Math { ws: bool, tex: String },
    /// `.an-algorithm-keyword`: bold (`if`, `end for`, `Require:`, cond symbols…).
    Keyword { ws: bool, s: String },
    /// `.an-algorithm-function`: small-caps (procedure/call names).
    Function { ws: bool, name: String },
    /// `.an-algorithm-comment`: muted italic ` // …`, appended to the previous line.
    Comment { children: Vec<Part> },
    /// `\\` inside a line.
    Break,
    /// A `\text…`/sizing/font span wrapping the rest (or the next group).
    Span { ws: bool, style: Style, children: Vec<Part> },
    /// Whitespace before the previous part (the lexer's `whitespace` flag).
    Space,
}

/// `	ext…` / font / sizing commands, as render.ts's styleText applies them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// em factor (`\large` → 1.17 …)
    pub size: Option<f32>,
    pub bold: bool,
    pub light: bool,
    pub italic: bool,
    pub smallcaps: bool,
    pub uppercase: bool,
    pub lowercase: bool,
    /// `\ttfamily`
    pub mono: bool,
    /// `\textsf` (the interface font)
    pub interface: bool,
    /// `.an-algorithm-comment` (muted italic)
    pub comment: bool,
}

/// One rendered pseudocode line. `numbered`: Input/Output/Require/Ensure and comments are not.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub depth: usize,
    pub numbered: bool,
    pub parts: Vec<Part>,
}

const SIZES: &[(&str, f32)] = &[
    ("tiny", 0.68),
    ("scriptsize", 0.8),
    ("footnotesize", 0.85),
    ("small", 0.92),
    ("normalsize", 1.0),
    ("large", 1.17),
    ("Large", 1.41),
    ("LARGE", 1.58),
    ("huge", 1.9),
    ("Huge", 2.28),
];

/// styleText: map a `\text…`/font/sizing command to its style. The parser lowercased the name.
fn style_text(command: &str) -> Style {
    let name = command.strip_prefix("text").unwrap_or(command);
    let mut st = Style::default();
    if let Some((_, f)) = SIZES.iter().find(|(k, _)| *k == name) {
        st.size = Some(*f);
    }
    if name.contains("bf") {
        st.bold = true;
    } else if name.contains("lf") {
        st.light = true;
    }
    if name.contains("it") || name.contains("sl") {
        st.italic = true;
    }
    if name == "sc" || name == "scshape" {
        st.smallcaps = true;
    }
    if name == "uppercase" {
        st.uppercase = true;
    } else if name == "lowercase" {
        st.lowercase = true;
    }
    if name.starts_with("sf") {
        st.interface = true;
    } else if name.starts_with("tt") {
        st.mono = true;
    }
    st
}

/// The inline renderer: nodes → parts (text stays text, math becomes math).
fn inline(parts: &mut Vec<Part>, nodes: &[Node]) {
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        let ws = node.ws();
        if ws {
            parts.push(Part::Space);
        }
        match node {
            Node::Atom { kind: AtomKind::Math, value, .. } => parts.push(Part::Math { ws: false, tex: value.clone() }),
            Node::Atom { kind: AtomKind::CondSymbol, value, .. } => parts.push(Part::Keyword { ws: false, s: value.clone() }),
            Node::Call { name, args, .. } => {
                parts.push(Part::Function { ws: false, name: name.clone() });
                parts.push(Part::Text { ws: false, s: "(".into() });
                inline(parts, args);
                parts.push(Part::Text { ws: false, s: ")".into() });
            }
            Node::Atom { kind: AtomKind::FontCmd, value, .. } => {
                let st = style_text(value);
                if let Some(Node::Text { children, .. }) = nodes.get(i + 1) {
                    let mut inner = Vec::new();
                    inline(&mut inner, children);
                    parts.push(Part::Span { ws: false, style: st, children: inner });
                    i += 1;
                }
                // otherwise the empty span is dropped, as in the reference
            }
            Node::Atom { kind: AtomKind::FontDclr | AtomKind::SizingDclr, value, .. } => {
                let st = style_text(value);
                let mut inner = Vec::new();
                inline(&mut inner, &nodes[i + 1..]);
                parts.push(Part::Span { ws: false, style: st, children: inner });
                return;
            }
            Node::Text { children, .. } => inline(parts, children),
            Node::Atom { kind: AtomKind::Special, value, .. } => {
                if value == "\\\\" {
                    parts.push(Part::Break);
                } else {
                    parts.push(Part::Text { ws: false, s: value[1..].to_string() });
                }
            }
            Node::Atom { kind: AtomKind::TextSymbol, .. } => parts.push(Part::Text { ws: false, s: "\\".into() }),
            Node::Atom { kind: AtomKind::QuoteSymbol, value, .. } => {
                let mapped = match value.as_str() {
                    "`" => "‘",
                    "``" => "“",
                    "'" => "’",
                    "''" => "”",
                    _ => value.as_str(),
                };
                parts.push(Part::Text { ws: false, s: mapped.to_string() });
            }
            Node::Atom { value, .. } => parts.push(Part::Text { ws: false, s: value.clone() }),
            _ => {}
        }
        i += 1;
    }
}

/// One output line: the keyword, the inline text, the ending keyword.
fn line(lines: &mut Vec<Line>, current: &mut Option<usize>, depth: usize, numbered: bool, keyword: &str, text: Option<&[Node]>, ending: &str) {
    let mut parts = Vec::new();
    if !keyword.is_empty() {
        parts.push(Part::Keyword { ws: false, s: keyword.to_string() });
    }
    if let Some(text) = text {
        inline(&mut parts, text);
    }
    if !ending.is_empty() {
        parts.push(Part::Keyword { ws: false, s: ending.to_string() });
    }
    lines.push(Line { depth, numbered, parts });
    *current = Some(lines.len() - 1);
}

fn walk(node: &Node, depth: usize, lines: &mut Vec<Line>, current: &mut Option<usize>) {
    match node {
        Node::Algorithmic(children) | Node::Block(children) => {
            for c in children {
                walk(c, depth, lines, current);
            }
        }
        Node::Statement { name, text, .. } => {
            let keyword = match name.as_str() {
                "state" => "",
                "input" => "Input: ",
                "output" => "Output: ",
                "require" => "Require: ",
                "ensure" => "Ensure: ",
                "return" => "return ",
                "print" => "print ",
                _ => "",
            };
            let numbered = !matches!(name.as_str(), "input" | "output" | "require" | "ensure");
            line(lines, current, depth, numbered, keyword, Some(text), "");
        }
        Node::Command { name, .. } => line(lines, current, depth, true, name, None, ""),
        Node::Comment { text, .. } => {
            if current.is_none() {
                line(lines, current, depth, false, "", None, "");
            }
            if let Some(i) = *current {
                let mut inner = Vec::new();
                inline(&mut inner, text);
                lines[i].parts.push(Part::Comment { children: inner });
            }
        }
        Node::Function { ty, name, args, body, .. } => {
            let kw = format!("{} ", ty.to_lowercase());
            let mut parts = vec![Part::Keyword { ws: false, s: kw }];
            parts.push(Part::Function { ws: false, name: name.clone() });
            parts.push(Part::Text { ws: false, s: "(".into() });
            inline(&mut parts, args);
            parts.push(Part::Text { ws: false, s: ")".into() });
            lines.push(Line { depth, numbered: true, parts });
            *current = Some(lines.len() - 1);
            for c in body {
                walk(c, depth + 1, lines, current);
            }
            line(lines, current, depth, true, &format!("end {}", ty.to_lowercase()), None, "");
        }
        Node::Loop { name, cond, body, .. } => {
            let kw = if name == "forall" { "for all ".to_string() } else { format!("{name} ") };
            line(lines, current, depth, true, &kw, Some(cond), " do");
            for c in body {
                walk(c, depth + 1, lines, current);
            }
            let end = if name == "forall" { "for" } else { name.as_str() };
            line(lines, current, depth, true, &format!("end {end}"), None, "");
        }
        Node::Upon { cond, body, .. } => {
            line(lines, current, depth, true, "upon ", Some(cond), "");
            for c in body {
                walk(c, depth + 1, lines, current);
            }
            line(lines, current, depth, true, "end upon", None, "");
        }
        Node::Repeat { body, cond, .. } => {
            line(lines, current, depth, true, "repeat", None, "");
            for c in body {
                walk(c, depth + 1, lines, current);
            }
            line(lines, current, depth, true, "until ", Some(cond), "");
        }
        Node::If { arms, else_body, .. } => {
            for (i, (cond, body)) in arms.iter().enumerate() {
                let kw = if i == 0 { "if " } else { "else if " };
                line(lines, current, depth, true, kw, Some(cond), " then");
                for c in body {
                    walk(c, depth + 1, lines, current);
                }
            }
            if let Some(body) = else_body {
                line(lines, current, depth, true, "else", None, "");
                for c in body {
                    walk(c, depth + 1, lines, current);
                }
            }
            line(lines, current, depth, true, "end if", None, "");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders lines back to text the way the reference DOM reads: keyword in *…*, small-caps
    /// names in <…>, comments after " // ", math as $…$, depth as indentation.
    fn show(lines: &[Line]) -> Vec<String> {
        fn parts(ps: &[Part], out: &mut String) {
            for p in ps {
                match p {
                    Part::Space => out.push(' '),
                    Part::Text { s, .. } => out.push_str(s),
                    Part::Math { tex, .. } => {
                        out.push('$');
                        out.push_str(tex);
                        out.push('$');
                    }
                    Part::Keyword { s, .. } => {
                        out.push('*');
                        out.push_str(s);
                        out.push('*');
                    }
                    Part::Function { name, .. } => {
                        out.push('<');
                        out.push_str(name);
                        out.push('>');
                    }
                    Part::Comment { children } => {
                        out.push_str(" // ");
                        parts(children, out);
                    }
                    Part::Break => out.push_str("\\\\"),
                    Part::Span { children, .. } => parts(children, out),
                }
            }
        }
        lines
            .iter()
            .map(|l| {
                let mut s = "  ".repeat(l.depth);
                if !l.numbered {
                    s.push_str("~ ");
                }
                parts(&l.parts, &mut s);
                s
            })
            .collect()
    }

    #[test]
    fn euclid_example_from_the_plugin() {
        let src = "\\INPUT $a,b\\in\\mathbb{N}$\n\\WHILE{$b\\ne 0$}\n  \\STATE $(a,b)\\gets(b,a\\bmod b)$\n\\ENDWHILE\n\\RETURN $a$";
        let alg = parse(src).unwrap();
        assert_eq!(alg.line_numbers, None);
        assert_eq!(
            show(&alg.lines),
            vec![
                "~ *Input: * $a,b\\in\\mathbb{N}$",
                "*while *$b\\ne 0$* do*",
                "   $(a,b)\\gets(b,a\\bmod b)$",
                "*end while*",
                "*return * $a$",
            ]
        );
    }

    #[test]
    fn if_elif_else_and_procedure() {
        let src = "\\PROCEDURE{Node}{v: integer}\n\\IF{$W[0]=1$}\n\\STATE a\n\\ELSIF{$x>0$}\n\\STATE b\n\\ELSE\n\\STATE c\n\\ENDIF\n\\ENDPROCEDURE";
        let alg = parse(src).unwrap();
        assert_eq!(
            show(&alg.lines),
            vec![
                "*procedure *<Node>(v: integer)",
                "  *if *$W[0]=1$* then*",
                "     a",
                "  *else if *$x>0$* then*",
                "     b",
                "  *else*",
                "     c",
                "  *end if*",
                "*end procedure*",
            ]
        );
    }

    #[test]
    fn comments_join_the_previous_line_and_are_unnumbered() {
        let src = "\\STATE set $x$\n\\COMMENT{initialise}\n\\RETURN $x$ \\COMMENT{done}";
        let alg = parse(src).unwrap();
        assert_eq!(show(&alg.lines), vec![" set $x$ // initialise", "*return * $x$ // done"]);
        assert_eq!(alg.lines.iter().map(|l| l.numbered).collect::<Vec<_>>(), vec![true, true]);
    }

    #[test]
    fn call_and_cond_symbols_and_break() {
        let src = "\\STATE \\CALL{Sort}{$A$} if $n$ \\AND m \\TO k\n\\STATE a \\\\ b";
        let alg = parse(src).unwrap();
        assert_eq!(
            show(&alg.lines),
            vec![" <Sort>($A$) if $n$ *and* m *to* k", " a \\\\ b"]
        );
    }

    #[test]
    fn repeat_forall_and_fonts() {
        let src = "\\REPEAT\n\\STATE x\n\\UNTIL{$x>0$}\n\\FORALL{$i$}\n\\STATE y\n\\ENDFOR\n\\STATE \\textbf{bold} \\texttt{mono} \\textsc{sc} \\large{big}";
        let alg = parse(src).unwrap();
        let s = show(&alg.lines);
        assert_eq!(
            s,
            vec![
                "*repeat*",
                "   x",
                "*until *$x>0$",
                "*for all *$i$* do*",
                "   y",
                "*end for*",
                " bold mono sc big",
            ]
        );
        // the font commands are spans, not plain text
        let last = alg.lines.last().unwrap();
        assert!(last.parts.iter().any(|p| matches!(p, Part::Span { style, .. } if style.bold)));
        assert!(last.parts.iter().any(|p| matches!(p, Part::Span { style, .. } if style.mono)));
        assert!(last.parts.iter().any(|p| matches!(p, Part::Span { style, .. } if style.smallcaps)));
        assert!(last.parts.iter().any(|p| matches!(p, Part::Span { style, .. } if style.size == Some(1.17))));
    }

    #[test]
    fn strict_arguments_are_parse_errors() {
        // \IF without braces: the grammar expects `{`
        assert!(parse("\\IF x\\ENDIF").unwrap_err().contains("Expected an atom of open"));
        // \PROCEDURE with a two-word name: the name must be one ordinary atom
        assert!(parse("\\PROCEDURE{My Func}{x}\\ENDPROCEDURE").unwrap_err().contains("Expected an atom of close"));
        // missing \ENDIF (the \end{algorithmic} wrapper is where it looks)
        assert!(parse("\\IF{$x$}\\STATE y").unwrap_err().contains("`endif`"));
        // unclosed math
        assert_eq!(parse("\\STATE $x").unwrap_err(), "Math environment is not closed");
        // two environments in one block
        assert_eq!(parse("\\begin{algorithmic}\\end{algorithmic}\\begin{algorithmic}\\end{algorithmic}").unwrap_err(), "Use one algorithm per block.");
    }

    #[test]
    fn begin_algorithmic_flag_and_wrapper() {
        let alg = parse("\\begin{algorithmic}[0]\n\\STATE x\n\\end{algorithmic}").unwrap();
        assert_eq!(alg.line_numbers, Some(false));
        assert_eq!(show(&alg.lines), vec![" x"]);
        let alg = parse("\\begin{algorithm}\\caption{Euclid}\\begin{algorithmic}\\STATE x\\end{algorithmic}\\end{algorithm}").unwrap();
        assert_eq!(show(&alg.lines), vec![" x"]);
        // IO statements are only valid at the top level, as in the grammar
        assert!(parse("\\IF{$x$}\\REQUIRE y\\ENDIF").unwrap_err().contains("endif"));
    }
}
