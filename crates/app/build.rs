// Embeds the Windows resources (icon) into tephra.exe; a no-op for every other target.
// Uses rc.exe (MSVC) or windres (GNU).
fn main() {
    println!("cargo:rerun-if-changed=tephra.rc");
    println!("cargo:rerun-if-changed=assets/tephra.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("tephra.rc", embed_resource::NONE).manifest_required().unwrap();
    }
}
