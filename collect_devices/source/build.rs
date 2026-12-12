#![forbid(unsafe_code)]

fn main() {
    #[cfg(feature = "desktop")]
    {
        use std::{env, fs, path::PathBuf};
        let lang = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("lang");
        println!("cargo::rerun-if-changed=../../lang");
        for entry in fs::read_dir("../../lang").unwrap().flatten() {
            let source = entry.path().join("LC_MESSAGES/coldplate-ui.po");
            if source.is_file() {
                let dest = lang.join(entry.file_name()).join("LC_MESSAGES");
                fs::create_dir_all(&dest).unwrap();
                fs::copy(source, dest.join("coldplate-collect.po")).unwrap();
            }
        }
        let config = slint_build::CompilerConfiguration::new()
            .with_bundled_translations(lang)
            .with_default_translation_context(slint_build::DefaultTranslationContext::None)
            .with_style("fluent".into());
        slint_build::compile_with_config("collector.slint", config)
            .expect("the collector window compiles");
    }
}
