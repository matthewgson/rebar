//! Put Info.plist inside the executable, so macOS treats Rebar as a background agent (no Dock
//! icon) and knows why it asks for permissions, even when it is run outside Rebar.app.
fn main() {
    let plist = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("config/Info.plist");
    println!("cargo:rerun-if-changed=config/Info.plist");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
}
