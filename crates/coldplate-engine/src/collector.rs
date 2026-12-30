use std::io;
use std::{env, fs};

use coldplate_ipc::collector::{self, Program, Shelf, program_name, sums_name};
use coldplate_ipc::folders::write_synced;
use coldplate_ipc::i18n::{tr, trf};
use semver::Version;

use crate::update::release::{Asset, GitHub, RELEASE_KEY, Refused, Release, signed};

const RELEASES: &str =
    "https://api.github.com/repos/sknowledge1/Coldplate_collector/releases?per_page=20";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Download,
    NoProgram,
}

pub fn offer() -> Offer {
    if env::consts::ARCH == "x86_64" {
        Offer::Download
    } else {
        Offer::NoProgram
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Looking,
    Waiting,
    Downloading(Version, u8),
    Checking,
}

#[derive(Debug)]
pub struct Ready {
    pub program: Program,
    pub version: Option<Version>,
    pub problem: Option<String>,
}

pub struct Update {
    version: Version,
    program: Asset,
    sums: Asset,
    signature: Asset,
}

fn newest(releases: &[Release]) -> Option<Update> {
    releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = release.version().filter(|version| version.pre.is_empty())?;
            let sums = sums_name(&version);
            Some(Update {
                program: release.asset(&program_name(&version))?.clone(),
                sums: release.asset(&sums)?.clone(),
                signature: release.asset(&format!("{sums}.minisig"))?.clone(),
                version,
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version))
}

pub struct Collector {
    shelf: Shelf,
    github: GitHub,
    releases: String,
    key: String,
}

fn no_folder() -> String {
    tr("Coldplate finds no folder for the collector.")
}

impl Collector {
    pub fn own() -> Result<Self, String> {
        let shelf = Shelf::own().ok_or_else(no_folder)?;
        Ok(Self::new(shelf, RELEASES, RELEASE_KEY))
    }

    pub fn new(shelf: Shelf, releases: &str, key: &str) -> Self {
        Self {
            shelf,
            github: GitHub::new(releases.starts_with("https://")),
            releases: releases.into(),
            key: key.into(),
        }
    }

    pub fn get(&self, mut step: impl FnMut(Step)) -> Result<Ready, String> {
        step(Step::Looking);
        let problem = self
            .latest()
            .and_then(|found| self.install(&found, &mut step))
            .err();
        self.ready(problem, step)
    }

    /// Check release metadata only. Opening the page must never install anything.
    pub fn available(&self) -> Result<Option<Update>, String> {
        let found = self.latest()?;
        Ok(self
            .shelf
            .newest()
            .is_some_and(|kept| kept < found.version)
            .then_some(found))
    }

    pub fn update(&self, found: &Update, mut step: impl FnMut(Step)) -> Result<Ready, String> {
        self.install(found, &mut step)?;
        self.ready(None, step)
    }

    fn ready(&self, problem: Option<String>, mut step: impl FnMut(Step)) -> Result<Ready, String> {
        let Some(version) = self.shelf.newest() else {
            return Err(problem.unwrap_or_else(|| tr("There is no collector to download yet.")));
        };
        step(Step::Checking);
        let program = self
            .shelf
            .open(&version)
            .map_err(|damaged| match &problem {
                Some(problem) => format!("{damaged} {problem}"),
                None => damaged,
            })?;
        self.tidy(&program, &version);
        Ok(Ready {
            program,
            version: Some(version),
            problem,
        })
    }

    fn latest(&self) -> Result<Update, String> {
        let releases = self
            .github
            .releases(&self.releases)
            // i18n: {0} is what went wrong
            .map_err(|error| trf("Could not ask GitHub for the collector: {0}", &[&error]))?;
        newest(&releases).ok_or_else(|| tr("There is no collector to download yet."))
    }

    fn install(&self, found: &Update, step: &mut impl FnMut(Step)) -> Result<(), String> {
        let installed = || {
            self.shelf.newest().is_some_and(|kept| kept > found.version)
                || self.shelf.open(&found.version).is_ok()
        };
        if installed() {
            return Ok(());
        }
        step(Step::Waiting);
        let _turn = self
            .shelf
            .turn()
            .map_err(|error| self.cannot_save(&error))?;
        if installed() {
            return Ok(());
        }
        self.download(found, step)
    }

    fn cannot_save(&self, error: &io::Error) -> String {
        // i18n: {0} is a folder, {1} what the system said went wrong
        trf(
            "Coldplate cannot save the collector in {0}: {1}",
            &[&self.shelf.file("").display(), error],
        )
    }

    fn download(&self, found: &Update, step: &mut impl FnMut(Step)) -> Result<(), String> {
        let version = &found.version;
        step(Step::Downloading(version.clone(), 0));
        let failed = |error: String| {
            // i18n: {0} is what went wrong
            trf("Could not download the collector: {0}", &[&error])
        };
        let small = |asset: &Asset| {
            self.github
                .small(&asset.browser_download_url)
                .map_err(failed)
        };
        let sums = small(&found.sums)?;
        let signature = small(&found.signature)?;
        signed(
            &self.key,
            &sums,
            &String::from_utf8_lossy(&signature),
            &format!("Coldplate Collector {version}"),
        )
        .map_err(|refused| match refused {
            // i18n: {0} is a file name
            Refused::NotSigned => trf(
                "{0} is not signed with Coldplate's release key. The download was refused.",
                &[&found.sums.name],
            ),
            // i18n: {0} is a file name, {1} a version number
            Refused::OtherVersion => trf(
                "{0} is signed for something other than collector {1}. The download was refused.",
                &[&found.sums.name, version],
            ),
        })?;
        let name = &found.program.name;
        let expected = collector::expected_sum(&String::from_utf8_lossy(&sums), name).ok_or_else(
            // i18n: {0} and {1} are file names
            || trf("{0} does not list {1}.", &[&found.sums.name, name]),
        )?;
        self.shelf.clear_parts();
        let part = self.shelf.file(&format!(".{name}.download"));
        let saved = self
            .github
            .save(
                (&found.program.browser_download_url, found.program.size),
                &expected,
                (&part, true),
                |_, error| self.cannot_save(error),
                |percent| step(Step::Downloading(version.clone(), percent)),
            )
            .and_then(|()| {
                write_synced(&self.shelf.file(&found.sums.name), &sums)
                    .and_then(|()| fs::rename(&part, self.shelf.file(name)))
                    .map_err(|error| self.cannot_save(&error))
            })
            .map_err(failed);
        let _ = fs::remove_file(part);
        saved
    }

    fn tidy(&self, newest: &Program, version: &Version) {
        let older: Vec<Version> = self
            .shelf
            .versions()
            .into_iter()
            .filter(|kept| kept < version)
            .collect();
        if (older.is_empty() && !self.shelf.waits()) || newest.unfinished() != Some(false) {
            return;
        }
        self.shelf.set_waits(false);
        if let Ok(_turn) = self.shelf.turn() {
            for old in older {
                let _ = self.shelf.remove(&old);
            }
        }
    }
}

pub fn unfinished(shelf: &Shelf) -> Option<bool> {
    let Some(version) = shelf.newest() else {
        return Some(shelf.waits());
    };
    let told = shelf.open(&version).ok()?.unfinished();
    if told == Some(false) {
        shelf.set_waits(false);
    }
    told
}

pub fn remove(shelf: &Shelf) -> Result<(), String> {
    let _turn = shelf.turn().map_err(|error| error.to_string())?;
    match unfinished(shelf) {
        Some(false) => {}
        Some(true) => {
            return Err(tr(
                "A collector test did not finish. Open the collector to put your settings back.",
            ));
        }
        None => {
            return Err(tr(
                "The collector did not say whether a test is unfinished, so its download stays. Open the collector first.",
            ));
        }
    }
    for version in shelf.versions() {
        match shelf.remove(&version) {
            Ok(true) => {}
            Ok(false) => {
                return Err(tr(
                    "The collector or a program it opened is still running. Close it before you remove the download.",
                ));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}
