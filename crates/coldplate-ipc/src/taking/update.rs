use std::path::PathBuf;
use std::{fs, io};

use super::SETTINGS;
use crate::folders::Folders;
use crate::settings::Locked;

type File = (PathBuf, Option<Vec<u8>>);

pub struct Kept(Vec<Vec<File>>);

impl Kept {
    pub fn now(folders: &Folders) -> io::Result<Self> {
        let mut all = vec![folders.clone()];
        if let Some(octos) = present(fs::read_dir(folders.root.join("octos")))? {
            for octo in octos {
                all.push(Folders::under(&octo?.path()));
            }
        }
        let mut kept = Vec::new();
        for folders in all {
            let settings = SETTINGS.map(|name| folders.settings.join(name));
            for files in [settings.to_vec(), vec![folders.state]] {
                let read = |file: PathBuf| present(fs::read(&file)).map(|bytes| (file, bytes));
                kept.push(files.into_iter().map(read).collect::<io::Result<_>>()?);
            }
        }
        Ok(Self(kept))
    }

    pub fn put_back(&self) -> io::Result<()> {
        let put = |files: &Vec<File>| match files.first().and_then(|(file, _)| file.parent()) {
            Some(folder) if folder.is_dir() => {
                let mut locked = Locked::open(folder)?;
                let mut parts = files.chunks(3);
                parts.try_for_each(|files| locked.publish(false, files))
            }
            _ => Ok(()),
        };
        self.0.iter().map(put).fold(Ok(()), io::Result::and)
    }
}

fn present<T>(found: io::Result<T>) -> io::Result<Option<T>> {
    match found {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        found => found.map(Some),
    }
}
