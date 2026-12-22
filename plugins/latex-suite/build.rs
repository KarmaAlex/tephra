//! Compiles the CodeMirror bundle to QuickJS bytecode, which loads several times faster than its source.

use rquickjs::{Context, Module, Runtime};

fn main() {
    println!("cargo:rerun-if-changed=cm6-headless.js");
    let source = std::fs::read_to_string("cm6-headless.js").expect("cm6-headless.js is there after `make bundles`");
    let context = Context::full(&Runtime::new().expect("a JavaScript runtime")).expect("a JavaScript context");
    let bytecode = context.with(|ctx| Module::declare(ctx, "cm6", source).expect("the bundle compiles").write(Default::default()).expect("bytecode"));
    let out = std::path::Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("cm6.bin");
    std::fs::write(out, bytecode).expect("OUT_DIR can be written to");
}
