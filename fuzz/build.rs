// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Writes lector's plain Rattle files (src/*.rt) for rustc: the same text without its contract lines (`#[total]`,
//! `#[derive(Drop)]`, `requires`, `ensures`), which only Rattle reads, and with its `//!` lines as plain comments,
//! since `include!` takes no inner ones. So the fuzzer runs the code that the proved build proves, with rustc's own
//! checks.

fn main() {
    for name in ["huf4", "tokenizer", "html_tables", "tree", "tree_tables"] {
        let from = format!("../src/{name}.rt");
        println!("cargo:rerun-if-changed={from}");
        let text = std::fs::read_to_string(&from).expect("a .rt file of src/");
        let mut out = String::new();
        for line in text.lines() {
            let t = line.trim_start();
            if t == "#[total]" || t == "#[derive(Drop)]" || t.starts_with("requires ") || t.starts_with("ensures ") {
                continue;
            }
            // `include!` takes items only, so the module's own doc lines become plain comments.
            match line.strip_prefix("//!") {
                Some(rest) => {
                    out.push_str("//");
                    out.push_str(rest);
                }
                None => out.push_str(line),
            }
            out.push('\n');
        }
        let dir = std::env::var("OUT_DIR").expect("OUT_DIR");
        std::fs::write(format!("{dir}/{name}.rs"), out).expect("write a .rs file");
    }
}
