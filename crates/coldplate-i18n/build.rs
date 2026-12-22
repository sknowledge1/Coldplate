#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let lang = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"))
        .join("../../lang")
        .canonicalize()
        .expect("the repository has a lang folder");
    println!("cargo::rerun-if-changed={}", lang.join("LINGUAS").display());

    let mut catalogues: Vec<(String, PathBuf)> = fs::read_dir(&lang)
        .expect("the lang folder can be read")
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file = entry.path().join("LC_MESSAGES").join("coldplate-ui.po");
            let code = entry.file_name().into_string().ok()?;
            file.is_file().then_some((code, file))
        })
        .collect();
    catalogues.sort();

    let mut list = String::from("&[\n");
    for (code, file) in catalogues {
        println!("cargo::rerun-if-changed={}", file.display());
        list.push_str(&format!("    ({code:?}, include_str!({file:?})),\n"));
    }
    list.push_str("]\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo")).join("catalogues.rs");
    fs::write(out, list).expect("the list of catalogues can be written");
}
