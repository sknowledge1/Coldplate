#![forbid(unsafe_code)]

fn main() {
    let source = std::env::var("DEP_COLDPLATE_VIEW_PARTS_WINDOW").expect("generated window path");
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rustc-env=SLINT_INCLUDE_GENERATED={source}");
}
