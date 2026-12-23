//! On Linux the program looks for `libcef.so` next to itself, where tools/install.sh puts it. On a Mac it loads Chromium
//! by hand (`src/mac.rs`).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
}
