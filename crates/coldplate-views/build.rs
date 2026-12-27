#![forbid(unsafe_code)]

use std::env;
use std::process::{Command, Stdio};

const LANG: &str = "../../lang";

fn main() {
    let domain = "coldplate-ui";
    if env::var("CARGO_PKG_NAME").as_deref() != Ok(domain) {
        let run = Command::new(env::current_exe().expect("build script path"))
            .env("CARGO_PKG_NAME", domain)
            .stderr(Stdio::inherit())
            .output()
            .expect("compile the interface with its translation domain");
        assert!(run.status.success(), "the interface compiles");
        for line in String::from_utf8(run.stdout)
            .expect("Cargo instructions")
            .lines()
        {
            let watches_whole_folder =
                line.starts_with("cargo:rerun-if-changed=") && line.ends_with(LANG);
            if !watches_whole_folder {
                println!("{line}");
            }
        }
        println!("cargo:rerun-if-changed={LANG}/LINGUAS");
        return;
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 18))
        .with_bundled_translations(LANG)
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_debug_info(env::var("PROFILE").as_deref() == Ok("debug"));
    slint_build::compile_with_config("../coldplate-ui/ui/app.slint", config)
        .expect("the interface compiles");
}
