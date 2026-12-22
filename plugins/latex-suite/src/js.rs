//! QuickJS bridge: loads a Latex Suite snippets file (ESM `export default [...]`) and runs its
//! function replacements. Matching itself happens in Rust; JS is only entered when a function
//! snippet's trigger matched (or for a regex the Rust engine cannot compile).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use rquickjs::{CatchResultExt as _, Context, Function, Module, Object, Runtime, Value};
use serde_json::Value as Json;

static SHIM: &str = include_str!("shim.js");
/// Bytecode of the CodeMirror bundle (build.rs).
static CM6: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cm6.bin"));
pub static ALL_MACROS: &str = include_str!("all_macros.txt");

pub struct Js {
    _rt: Runtime,
    ctx: Context,
    cm6_loaded: Cell<bool>,
    /// Interrupts left to the function that runs.
    left: Rc<Cell<u32>>,
}

thread_local! {
    static CLOCK: Cell<f64> = const { Cell::new(0.0) };
}

/// Sets the time that JavaScript sees, in milliseconds. A module has no clock of its own.
pub fn set_clock(ms: f64) {
    CLOCK.with(|c| c.set(ms));
}

/// The clock that QuickJS asks for on this target, in microseconds.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
extern "C" fn __rquickjs_host_now_us() -> f64 {
    CLOCK.with(|c| c.get() * 1000.0)
}

/// How often QuickJS may look at a function snippet before it is stopped: every 10,000 turns of a
/// loop. Without a limit, an endless loop would only end with the whole plugin.
const MAX_INTERRUPTS: u32 = 20;

/// What a function snippet receives as its first argument.
pub enum CallArg<'a> {
    /// Regex match: groups (index 0 = whole match), match index and input (UTF-16 index).
    Regex { groups: &'a [Option<String>], index: usize, input: &'a str },
    /// String snippet: the trigger.
    Str(&'a str),
    /// Visual snippet: the selection.
    Visual(&'a str),
}

/// `export default` -> a global assignment, so the file runs as a plain script.
fn as_script(src: &str, global: &str) -> String {
    match src.find("export default") {
        Some(i) => format!("{}globalThis.{global} = {}", &src[..i], &src[i + "export default".len()..]),
        None => src.to_string(),
    }
}

impl Js {
    pub fn new() -> Result<Self, String> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(40 << 20);
        rt.set_max_stack_size(256 << 10);
        let left = Rc::new(Cell::new(u32::MAX));
        let n = left.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            n.set(n.get().saturating_sub(1));
            n.get() == 0
        })));
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        ctx.with(|ctx| -> Result<(), String> {
            ctx.eval::<(), _>(SHIM).catch(&ctx).map_err(|e| e.to_string())?;
            let macros: Vec<&str> = ALL_MACROS.lines().filter(|l| !l.is_empty()).collect();
            let ls: Object = ctx.globals().get("__ls").map_err(|e| e.to_string())?;
            ls.set("ALL_MACROS", macros).map_err(|e| e.to_string())?;
            Ok(())
        })?;
        Ok(Self { _rt: rt, ctx, cm6_loaded: Cell::new(false), left })
    }

    /// Evaluates a variables file (`export default {...}`) and returns `{"${NAME}": value}`.
    pub fn load_variables(&self, src: &str) -> Result<Vec<(String, String)>, String> {
        self.ctx.with(|ctx| {
            ctx.eval::<(), _>(as_script(src, "__lsVarsRaw")).catch(&ctx).map_err(|e| format!("snippet variables: {e}"))?;
            let set: Function = ctx.globals().get("__lsSetVariables").map_err(|e| e.to_string())?;
            let raw: Value = ctx.globals().get("__lsVarsRaw").map_err(|e| e.to_string())?;
            let json: String = set.call((raw,)).catch(&ctx).map_err(|e| format!("snippet variables: {e}"))?;
            let v: serde_json::Map<String, Json> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            Ok(v.into_iter().map(|(k, v)| (k, v.as_str().unwrap_or_default().to_string())).collect())
        })
    }

    /// Evaluates the snippets file and returns one JSON descriptor per snippet.
    pub fn load_snippets(&self, src: &str) -> Result<Vec<Json>, String> {
        self.ctx.with(|ctx| {
            ctx.eval::<(), _>(as_script(src, "__lsRaw")).catch(&ctx).map_err(|e| format!("snippets file: {e}"))?;
            let describe: Function = ctx.globals().get("__lsDescribe").map_err(|e| e.to_string())?;
            let raw: Value = ctx.globals().get("__lsRaw").map_err(|e| e.to_string())?;
            let json: String = describe.call((raw,)).catch(&ctx).map_err(|e| format!("snippets file: {e}"))?;
            match serde_json::from_str::<Json>(&json).map_err(|e| e.to_string())? {
                Json::Array(a) => Ok(a),
                _ => Err("snippets file: expected an array".into()),
            }
        })
    }

    /// Loads what `view.state` needs. Done by the first snippet that reads it, unless it is done before.
    pub fn ensure_cm6(&self) -> Result<(), String> {
        if self.cm6_loaded.get() {
            return Ok(());
        }
        self.ctx.with(|ctx| {
            // SAFETY: build.rs wrote it with the same version of QuickJS
            let module = unsafe { Module::load(ctx.clone(), CM6) };
            module.and_then(Module::eval).catch(&ctx).map(|_| ()).map_err(|e| format!("cm6 bundle: {e}"))
        })?;
        self.cm6_loaded.set(true);
        Ok(())
    }

    /// Runs function snippet `i`. `range` (the selection) and `region` (the part the syntax tree
    /// covers) are UTF-16 offsets into `doc`. Ok(None) = the function declined
    /// (returned false).
    #[allow(clippy::too_many_arguments)]
    pub fn call(&self, i: usize, arg: CallArg, range: Range<usize>, doc: Rc<String>, region: Range<usize>, needs_state: bool) -> Result<Option<String>, String> {
        if needs_state {
            self.ensure_cm6()?;
        }
        self.left.set(MAX_INTERRUPTS);
        self.ctx.with(|ctx| {
            let a = Object::new(ctx.clone()).map_err(|e| e.to_string())?;
            fn set_on<'js>(a: &Object<'js>, k: &str, v: Value<'js>) -> Result<(), String> {
                a.set(k, v).map_err(|e| e.to_string())
            }
            let set = |k: &str, v| set_on(&a, k, v);
            let s = |x: &str| rquickjs::String::from_str(ctx.clone(), x).map(|s| s.into_value()).map_err(|e| e.to_string());
            set("i", Value::new_int(ctx.clone(), i as i32))?;
            match arg {
                CallArg::Regex { groups, index, input } => {
                    set("kind", s("regex")?)?;
                    let arr = rquickjs::Array::new(ctx.clone()).map_err(|e| e.to_string())?;
                    for (k, g) in groups.iter().enumerate() {
                        let v = match g {
                            Some(g) => s(g)?,
                            None => Value::new_undefined(ctx.clone()),
                        };
                        arr.set(k, v).map_err(|e| e.to_string())?;
                    }
                    set("match", arr.into_value())?;
                    set("index", Value::new_int(ctx.clone(), index as i32))?;
                    set("input", s(input)?)?;
                }
                CallArg::Str(t) => {
                    set("kind", s("string")?)?;
                    set("match", s(t)?)?;
                }
                CallArg::Visual(t) => {
                    set("kind", s("visual")?)?;
                    set("match", s(t)?)?;
                }
            }
            set("from", Value::new_int(ctx.clone(), range.start as i32))?;
            set("to", Value::new_int(ctx.clone(), range.end as i32))?;
            set("regionFrom", Value::new_int(ctx.clone(), region.start as i32))?;
            set("regionTo", Value::new_int(ctx.clone(), region.end as i32))?;
            let doc_fn = Function::new(ctx.clone(), move || doc.as_str().to_string()).map_err(|e| e.to_string())?;
            set("doc", doc_fn.into_value())?;
            let call: Function = ctx.globals().get("__lsCall").map_err(|e| e.to_string())?;
            let r: Option<String> = call.call((a,)).catch(&ctx).map_err(|e| e.to_string())?;
            Ok(r)
        })
    }

    /// JS-semantics regex search (fallback): Some((index, groups)) where index is in UTF-16
    /// units of `s`.
    pub fn exec(&self, source: &str, flags: &str, s: &str) -> Option<(usize, Vec<Option<String>>)> {
        self.ctx.with(|ctx| {
            let f: Function = ctx.globals().get("__lsExec").ok()?;
            let r: Option<Vec<Value>> = f.call((0, source, flags, s)).ok()?;
            let r = r?;
            let index = r.first()?.as_int()? as usize;
            let groups = r[1..].iter().map(|v| v.as_string().and_then(|s| s.to_string().ok())).collect();
            Some((index, groups))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_esm_snippets_and_calls_functions() {
        let js = Js::new().unwrap();
        let vars = js.load_variables("export default { \"${GREEK}\": \"alpha|beta\", \"SYM\": \"pm\" }").unwrap();
        assert!(vars.contains(&("${GREEK}".to_string(), "alpha|beta".to_string())));
        assert!(vars.contains(&("${SYM}".to_string(), "pm".to_string())));
        let src = r#"
            const helper = (x) => x + "!";
            export default [
              {trigger: "mk", replacement: "$$0$", options: "tA"},
              {trigger: /iden(\d)/, replacement: (m) => "I_" + m[1] + helper(""), options: "mA"},
              {trigger: /\\[A-Za-z]{2,}/, replacement: (m) => require("latex-suite").ALL_MACROS.includes(m[0]) ? m[0] : false, options: "mAU", priority: 3},
              {trigger: "lin", replacement: (m, {view, range}) => view.state.doc.lineAt(range.to).text + "|" + require("latex-suite").modifiedSyntaxTree(view.state).resolveInner(range.to, -1).name, options: "tA"},
            ]"#;
        let s = js.load_snippets(src).unwrap();
        assert_eq!(s.len(), 4);
        assert_eq!(s[0]["trigger"], "mk");
        assert_eq!(s[1]["regex"], "iden(\\d)");
        assert_eq!(s[1]["fn"], true);
        let g = [Some("iden3".to_string()), Some("3".to_string())];
        let r = js.call(1, CallArg::Regex { groups: &g, index: 0, input: "iden3" }, 0..5, Rc::new(String::new()), 0..0, false).unwrap();
        assert_eq!(r.as_deref(), Some("I_3!"));
        let g = [Some("\\alph".to_string())];
        assert_eq!(js.call(2, CallArg::Regex { groups: &g, index: 0, input: "" }, 0..0, Rc::new(String::new()), 0..0, false).unwrap(), None);
        let g = [Some("\\alpha".to_string())];
        assert_eq!(js.call(2, CallArg::Regex { groups: &g, index: 0, input: "" }, 0..0, Rc::new(String::new()), 0..0, false).unwrap().as_deref(), Some("\\alpha"));
        let doc = Rc::new("# T\n\nsome text li".to_string());
        let r = js.call(3, CallArg::Str("lin"), 15..17, doc, 0..17, true).unwrap();
        assert_eq!(r.as_deref(), Some("some text li|Paragraph"));
        assert_eq!(js.exec("a(b)?", "", "xxab"), Some((2, vec![Some("ab".into()), Some("b".into())])));
    }

    #[test]
    fn syntax_tree_keeps_document_positions() {
        let js = Js::new().unwrap();
        let src = r#"export default [{trigger: "x", options: "tA", replacement: (m, {view, range}) => {
            const n = require("latex-suite").modifiedSyntaxTree(view.state).resolveInner(range.to, -1);
            return [n.name, n.from, n.to, view.state.doc.lineAt(range.to).number].join();
        }}]"#;
        js.load_snippets(src).unwrap();
        let text = "# Tè\n\nold\n\nsome text\n\nafter";
        let at = text.find("text").unwrap();
        let utf16 = |b| text[..b].encode_utf16().count();
        let r = 11..20;
        let part = js.call(0, CallArg::Str("x"), utf16(at)..utf16(at), Rc::new(text.into()), r, true).unwrap();
        let whole = js.call(0, CallArg::Str("x"), utf16(at)..utf16(at), Rc::new(text.into()), 0..utf16(text.len()), true).unwrap();
        assert_eq!(part.as_deref(), Some("Paragraph,11,20,5"));
        assert_eq!(part, whole);
    }

    /// What `view.state` answers without building CodeMirror's document is what that one says.
    #[test]
    fn the_quick_document_is_like_codemirrors() {
        let js = Js::new().unwrap();
        js.ensure_cm6().unwrap();
        let same: String = js.ctx.with(|ctx| {
            ctx.eval(
                r#"(() => {
                    for (const text of ["", "\n", "a\n\nb\u00e8\n", "one line", "\nx", "a\r\nb"]) {
                        const quick = __cm6.state(text), real = __cm6.state(text + "\r").doc.slice(0, text.replace(/\r/g, "").length);
                        if (quick.doc.length !== real.length || quick.doc.lines !== real.lines || String(quick.doc) !== String(real)) return "length of " + JSON.stringify(text);
                        for (let p = 0; p <= real.length; p++) {
                            const a = quick.doc.lineAt(p), b = real.lineAt(p);
                            for (const k of ["from", "to", "text", "length", "number"]) if (a[k] !== b[k]) return k + " at " + p + " of " + JSON.stringify(text);
                            if (quick.doc.sliceString(p) !== real.sliceString(p) || quick.sliceDoc(p) !== real.sliceString(p)) return "slice at " + p;
                        }
                    }
                    try { __cm6.state("ab").doc.lineAt(3); return "no error"; } catch (e) { return e.name; }
                })()"#,
            )
            .catch(&ctx)
            .map_err(|e| e.to_string())
            .unwrap()
        });
        assert_eq!(same, "RangeError");
    }

    #[test]
    fn an_endless_function_is_stopped_and_the_next_one_runs() {
        let js = Js::new().unwrap();
        js.load_snippets(r#"export default [{trigger: "a", replacement: () => { for (;;); }}, {trigger: "b", replacement: () => "ok"}]"#).unwrap();
        let call = |i| js.call(i, CallArg::Str("a"), 0..0, Rc::new(String::new()), 0..0, false);
        assert!(call(0).is_err());
        assert_eq!(call(1).unwrap().as_deref(), Some("ok"));
    }

    #[test]
    fn load_errors_are_reported() {
        let js = Js::new().unwrap();
        assert!(js.load_snippets("export default [ {trigger: ").unwrap_err().contains("snippets file"));
        assert!(js.load_snippets("export default {}").unwrap_err().contains("array"));
    }
}
