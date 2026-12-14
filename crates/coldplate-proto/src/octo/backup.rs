use std::fmt;

use coldplate_i18n::{tr, trf};

use super::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
};

use crate::catalogue::octo::BACKUP_FORMAT as DEVICE_TYPE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub serial: String,
    pub firmware: u16,
    pub time: String,
    pub title: String,
    pub comment: String,
    pub made_with: String,
    pub settings: Settings,
    pub names: Option<Names>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupError {
    NotABackup,
    OtherDevice(String),
    Damaged(BackupPart),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupPart {
    Settings,
    Names,
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotABackup => f.write_str(&tr("this file is not a device backup")),
            // i18n: {0} is the kind of device the file names, in quotes
            Self::OtherDevice(kind) => f.write_str(&trf(
                "this is a backup of a {0}, not of an OCTO",
                &[&format!("{kind:?}")],
            )),
            Self::Damaged(BackupPart::Settings) => {
                f.write_str(&tr("the backup's settings are missing or damaged"))
            }
            Self::Damaged(BackupPart::Names) => {
                f.write_str(&tr("the backup's names are missing or damaged"))
            }
        }
    }
}

impl std::error::Error for BackupError {}

impl Backup {
    pub fn from_xml(text: &str) -> Result<Self, BackupError> {
        let text = text.trim_start_matches('\u{feff}');
        if !text.contains("<DeviceBackup") {
            return Err(BackupError::NotABackup);
        }
        let kind = element(text, "DeviceType").unwrap_or_default();
        if kind != DEVICE_TYPE {
            return Err(BackupError::OtherDevice(kind));
        }

        let mut settings = None;
        let mut names = None;
        for item in text.split("<DeviceDataItem>").skip(1) {
            let data = element(item, "Data").and_then(|data| base64::decode(&data));
            match element(item, "Name").as_deref() {
                Some("settings") => {
                    let mut report = data.ok_or(BackupError::Damaged(BackupPart::Settings))?;
                    if let Some(first) = report.first_mut() {
                        *first = SETTINGS_REPORT_ID;
                    }
                    report.truncate(SETTINGS_REPORT_LEN);
                    settings = Some(
                        Settings::from_report(&report)
                            .map_err(|_| BackupError::Damaged(BackupPart::Settings))?,
                    );
                }
                Some("flash") => {
                    let mut report = data.ok_or(BackupError::Damaged(BackupPart::Names))?;
                    if let Some(first) = report.first_mut() {
                        *first = NAMES_REPORT_ID;
                    }
                    report.truncate(NAMES_REPORT_LEN);
                    names = Some(
                        Names::from_report(&report)
                            .map_err(|_| BackupError::Damaged(BackupPart::Names))?,
                    );
                }
                _ => {}
            }
        }

        Ok(Self {
            serial: element(text, "DeviceSerial").unwrap_or_default(),
            firmware: element(text, "Software")
                .and_then(|software| software.parse().ok())
                .unwrap_or_default(),
            time: element(text, "Time").unwrap_or_default(),
            title: element(text, "Title").unwrap_or_default(),
            comment: element(text, "Comment").unwrap_or_default(),
            made_with: element(text, "AquasuiteVersion").unwrap_or_default(),
            settings: settings.ok_or(BackupError::Damaged(BackupPart::Settings))?,
            names,
        })
    }

    pub fn made_with_text(&self) -> String {
        let mut parts = self.made_with.split(';').map(str::trim);
        let program = parts.next().unwrap_or_default();
        let version: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
        if version.is_empty() {
            program.to_string()
        } else {
            format!("{program} {}", version.join("."))
        }
    }

    pub fn to_xml(&self) -> String {
        let mut settings = self.settings.as_report().to_vec();
        settings[0] = 0;
        let mut items = format!(
            "    <DeviceDataItem>\r\n      <Name>settings</Name>\r\n      <Data>{}</Data>\r\n    </DeviceDataItem>\r\n",
            base64::encode(&settings)
        );
        if let Some(names) = &self.names {
            let mut flash = names.as_report().to_vec();
            flash.resize(SETTINGS_REPORT_LEN, 0);
            items.push_str(&format!(
                "    <DeviceDataItem>\r\n      <Name>flash</Name>\r\n      <Data>{}</Data>\r\n    </DeviceDataItem>\r\n",
                base64::encode(&flash)
            ));
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
             <DeviceBackup xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\r\n\
             \x20 <DeviceSerial>{}</DeviceSerial>\r\n\
             \x20 <DeviceType>{DEVICE_TYPE}</DeviceType>\r\n\
             \x20 <Software>{}</Software>\r\n\
             \x20 <DataVersion>2</DataVersion>\r\n\
             \x20 <Time>{}</Time>\r\n\
             \x20 <Title>{}</Title>\r\n\
             \x20 {}\r\n\
             \x20 <AquasuiteVersion>{}</AquasuiteVersion>\r\n\
             \x20 <Hash />\r\n\
             \x20 <Data>\r\n{items}  </Data>\r\n\
             </DeviceBackup>\r\n",
            escape(&self.serial),
            self.firmware,
            escape(&self.time),
            escape(&self.title),
            if self.comment.is_empty() {
                "<Comment />".to_string()
            } else {
                format!("<Comment>{}</Comment>", escape(&self.comment))
            },
            escape(&self.made_with),
        )
    }
}

fn element(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    match text.find(&open) {
        Some(start) => {
            let rest = &text[start + open.len()..];
            let end = rest.find(&format!("</{name}>"))?;
            Some(unescape(rest[..end].trim()))
        }
        None => text.contains(&format!("<{name} />")).then(String::new),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

mod base64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let group = u32::from(chunk[0]) << 16
                | u32::from(*chunk.get(1).unwrap_or(&0)) << 8
                | u32::from(*chunk.get(2).unwrap_or(&0));
            for position in 0..4 {
                if position <= chunk.len() {
                    let index = (group >> (18 - 6 * position)) & 0x3F;
                    text.push(ALPHABET[index as usize] as char);
                } else {
                    text.push('=');
                }
            }
        }
        text
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
        let mut group = 0u32;
        let mut count = 0;
        let mut padding = 0;
        for character in text.bytes() {
            if character.is_ascii_whitespace() {
                continue;
            }
            let value = match character {
                b'=' => {
                    padding += 1;
                    0
                }
                _ if padding > 0 => return None,
                _ => ALPHABET.iter().position(|&letter| letter == character)? as u32,
            };
            group = group << 6 | value;
            count += 1;
            if count == 4 {
                bytes.extend_from_slice(&group.to_be_bytes()[1..]);
                group = 0;
                count = 0;
            }
        }
        if count != 0 || padding > 2 {
            return None;
        }
        bytes.truncate(bytes.len() - padding);
        Some(bytes)
    }
}
