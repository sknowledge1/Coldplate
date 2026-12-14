#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=src/messages");
    let mut files = fs::read_dir("src/messages")?
        .map(|entry| entry.map(|file| file.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();
    let mut output = String::new();
    let mut requests = String::new();
    let mut events = String::new();
    for path in files {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let input = fs::read_to_string(&path)?;
        let mut lines = input.lines();
        while let Some(line) = lines.next() {
            let variants = match line {
                "enum Request {" => &mut requests,
                "enum Event {" => &mut events,
                "" => continue,
                _ if line.starts_with("pub const ") => {
                    output.push_str(line);
                    output.push('\n');
                    continue;
                }
                _ => panic!("{}: unexpected declaration {line}", path.display()),
            };
            loop {
                match lines.next() {
                    Some("}") => break,
                    Some(field) => {
                        variants.push_str(field);
                        variants.push('\n');
                    }
                    None => panic!("{}: unfinished {line}", path.display()),
                }
            }
        }
    }
    for (name, variants) in [("Request", requests), ("Event", events)] {
        output.push_str(&format!(
            r#"#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "kebab-case")]
pub enum {name} {{
{variants}}}
"#
        ));
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("messages.rs"), output)
}
