use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use aws_lc_rs::digest::{Context, SHA256};
use coldplate_ipc::collector::hexadecimal;
use coldplate_ipc::i18n::{tr, trf};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;

pub(crate) const RELEASE_KEY: &str = include_str!("../../../../packaging/release-key.pub");

#[derive(Deserialize)]
pub(crate) struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

impl Release {
    pub fn version(&self) -> Option<Version> {
        Version::parse(self.tag_name.trim_start_matches('v')).ok()
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

pub(crate) struct GitHub {
    api: ureq::Agent,
    files: ureq::Agent,
}

impl GitHub {
    pub fn new(encrypted: bool) -> Self {
        let agent = |longest| {
            ureq::Agent::config_builder()
                .https_only(encrypted)
                .timeout_global(Some(longest))
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(30)))
                .user_agent(format!("Coldplate/{}", env!("CARGO_PKG_VERSION")))
                .build()
                .into()
        };
        Self {
            api: agent(Duration::from_secs(30)),
            files: agent(Duration::from_secs(30 * 60)),
        }
    }

    pub fn releases(&self, address: &str) -> Result<Vec<Release>, String> {
        let text = self
            .api
            .get(address)
            .header("Accept", "application/vnd.github+json")
            .call()
            .and_then(|mut response| response.body_mut().read_to_string())
            .map_err(|error| problem_of(&error))?;
        serde_json::from_str(&text).map_err(|error| error.to_string())
    }

    pub fn small(&self, address: &str) -> Result<Vec<u8>, String> {
        self.api
            .get(address)
            .call()
            .and_then(|mut response| response.body_mut().read_to_vec())
            .map_err(|error| problem_of(&error))
    }

    pub fn save(
        &self,
        (address, size): (&str, u64),
        expected: &str,
        (part, program): (&Path, bool),
        cannot_save: impl FnOnce(&Path, &std::io::Error) -> String,
        mut progress: impl FnMut(u8),
    ) -> Result<(), String> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(part)
            .map_err(|error| cannot_save(part.parent().unwrap_or(part), &error))?;
        let response = self
            .files
            .get(address)
            .call()
            .map_err(|error| problem_of(&error))?;
        let total = response.body().content_length().unwrap_or(size).max(1);
        let mut reader = response.into_body().into_reader();
        let mut digest = Context::new(&SHA256);
        let mut buffer = vec![0; 64 * 1024];
        let mut received: u64 = 0;
        let mut shown = 0;
        loop {
            let count = reader
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
            file.write_all(&buffer[..count])
                .map_err(|error| error.to_string())?;
            received += count as u64;
            let percent = (received * 100 / total).min(100) as u8;
            if percent != shown {
                shown = percent;
                progress(percent);
            }
        }
        if hexadecimal(digest.finish().as_ref()) != expected {
            return Err(tr(
                "The download does not match its checksum and was thrown away.",
            ));
        }
        if program {
            file.set_permissions(fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
        file.sync_all().map_err(|error| error.to_string())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    NotSigned,
    OtherVersion,
}

pub(crate) fn signed(
    key: &str,
    sums: &[u8],
    signature: &str,
    comment: &str,
) -> Result<(), Refused> {
    let key = PublicKey::decode(key).map_err(|_| Refused::NotSigned)?;
    let signature = Signature::decode(signature).map_err(|_| Refused::NotSigned)?;
    key.verify(sums, &signature, false)
        .map_err(|_| Refused::NotSigned)?;
    if signature.trusted_comment() == comment {
        Ok(())
    } else {
        Err(Refused::OtherVersion)
    }
}

fn problem_of(error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(403 | 429) => {
            tr("GitHub turns away too many questions in a row right now; try again in an hour.")
        }
        // i18n: {0} is an HTTP status number, such as 404
        ureq::Error::StatusCode(code) => trf("GitHub answered with status {0}.", &[code]),
        other => other.to_string(),
    }
}
