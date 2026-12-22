#![forbid(unsafe_code)]

#[cfg(feature = "desktop")]
fn main() -> std::io::Result<()> {
    use std::{env, fs, path::PathBuf};

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let lang = out.join("lang");
    println!("cargo::rerun-if-changed=../../lang/LINGUAS");
    if lang.try_exists()? {
        fs::remove_dir_all(&lang)?;
    }
    fs::create_dir(&lang)?;
    let mut translated = false;
    for entry in fs::read_dir("../../lang")? {
        let entry = entry?;
        let source = entry.path().join("LC_MESSAGES/coldplate-ui.po");
        if source.is_file() {
            println!("cargo::rerun-if-changed={}", source.display());
            let dest = lang.join(entry.file_name()).join("LC_MESSAGES");
            fs::create_dir_all(&dest)?;
            fs::copy(source, dest.join("coldplate-collect.po"))?;
            translated = true;
        }
    }

    let mut config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 18))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_style("fluent".into());
    if translated {
        config = config.with_bundled_translations(&lang);
    }
    let input = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("collector.slint");
    let generated = out.join("collector.rs");
    let sources = slint_build::compile_with_output_path(input, &generated, config)
        .expect("the collector window compiles");
    for path in sources.into_iter().filter(|path| !path.starts_with(&lang)) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    for name in [
        "SLINT_STYLE",
        "SLINT_FONT_SIZES",
        "SLINT_SCALE_FACTOR",
        "SLINT_ASSET_SECTION",
        "SLINT_EMBED_RESOURCES",
        "SLINT_EMIT_DEBUG_INFO",
        "SLINT_LIVE_PREVIEW",
        "SLINT_BUNDLE_TRANSLATIONS",
        "SLINT_COMPILER_DENY_WARNINGS",
    ] {
        println!("cargo::rerun-if-env-changed={name}");
    }
    println!(
        "cargo::rustc-env=SLINT_INCLUDE_GENERATED={}",
        generated.display()
    );
    Ok(())
}

#[cfg(not(feature = "desktop"))]
fn main() {}
