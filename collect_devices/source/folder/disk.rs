use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::json;

use super::write::status_lines;
use super::{reactions, today};
use crate::families;
use crate::record::{Package, Recording};

fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(data)
}

#[cfg(unix)]
fn builder(private: bool) -> DirBuilder {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = DirBuilder::new();
    builder.mode(if private { 0o700 } else { 0o777 });
    builder
}

#[cfg(not(unix))]
fn builder(_private: bool) -> DirBuilder {
    DirBuilder::new()
}

fn fresh(parent: &Path, name: &str, private: bool) -> io::Result<PathBuf> {
    let builder = builder(private);
    let mut folder = parent.join(name);
    for number in 2..1000 {
        match builder.create(&folder) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                folder = parent.join(format!("{name}-{number}"));
            }
            created => return created.map(|()| folder),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub(crate) fn save(package: &Package, parent: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let folder = fresh(parent, &format!("coldplate-copy-{}", today()), false)?;
    for (path, data) in &package.files {
        let path = folder.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_new(&path, data)?;
    }
    Ok(folder)
}

#[cfg(test)]
fn state() -> Option<PathBuf> {
    crate::send::tests::packages()
}

#[cfg(not(test))]
fn state() -> Option<PathBuf> {
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    folder("XDG_STATE_HOME")
        .or_else(|| folder("LOCALAPPDATA"))
        .or_else(|| Some(folder("HOME")?.join(".local/state")))
}

pub(crate) fn keep(recordings: &[Recording]) -> io::Result<PathBuf> {
    let parent = state()
        .ok_or(io::ErrorKind::NotFound)?
        .join("coldplate-collect");
    fs::create_dir_all(parent.parent().unwrap_or(&parent))?;
    match builder(true).create(&parent) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let folder = fresh(&parent, &today(), true)?;
    for recording in recordings {
        let name = format!("{}-{:04x}", recording.place, recording.product);
        let own = fresh(&folder, &name, true)?;
        for (name, data) in &recording.files {
            write_new(&own.join(name), data)?;
        }
        let family = families::of(recording);
        let lines: Vec<_> = recording
            .stream
            .iter()
            .filter_map(|(at, r)| Some((*at, *r.first()?, r.clone())))
            .collect();
        let status = family.status.map_or(1, |(_, id)| id);
        write_new(
            &own.join("status.jsonl"),
            status_lines(&lines, status).as_bytes(),
        )?;
        if !recording.reactions.is_empty() {
            let text = reactions::lines(&recording.reactions, &recording.files, &today());
            write_new(&own.join(reactions::FILE), text.as_bytes())?;
        }
        if let Some(pages) = &recording.pages {
            let lines: String = pages.iter().map(|line| format!("{line}\n")).collect();
            write_new(&own.join("pages.jsonl"), lines.as_bytes())?;
        }
        let missing = recording.missing.iter().map(|m| json!([m.what, m.why]));
        let about = json!({
            "name": recording.product_name,
            "product": recording.product,
            "interface": recording.interface,
            "missing": missing.collect::<Vec<_>>(),
        });
        write_new(&own.join("read.json"), format!("{about:#}\n").as_bytes())?;
    }
    Ok(folder)
}
