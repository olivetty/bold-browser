//! The program looks for `libcef.so` next to itself, where tools/install.sh puts it.
fn main() {
    println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
}
