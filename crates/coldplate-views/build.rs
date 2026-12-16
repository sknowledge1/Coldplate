#![forbid(unsafe_code)]

use std::env;
use std::process::Command;

fn main() {
    let domain = "coldplate-ui";
    if env::var("CARGO_PKG_NAME").as_deref() != Ok(domain) {
        let status = Command::new(env::current_exe().expect("build script path"))
            .env("CARGO_PKG_NAME", domain)
            .status()
            .expect("compile the interface with its translation domain");
        assert!(status.success(), "the interface compiles");
        return;
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("../../lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("../coldplate-ui/ui/app.slint", config)
        .expect("the interface compiles");
}
