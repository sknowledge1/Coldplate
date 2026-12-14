use std::collections::HashSet;

use base64::{Engine, engine::general_purpose::STANDARD};
use coldplate_proto::quadro::{
    NAMES_REPORT_ID, Names, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
};
use roxmltree::{Document, Node, ParsingOptions};

use super::Target;
use crate::folders::BACKUP_LIMIT;
use crate::i18n::{tr, trf, trn};

const STORED_PROFILE: usize = 0x3bd;

pub struct WindowsBackup {
    pub settings: Settings,
    version: Option<u16>,
}

pub fn is_windows_xml(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .trim_ascii_start()
        .starts_with(b"<")
}

fn invalid() -> String {
    tr(
        "Choose a QUADRO XML backup from the Windows software with one settings report and one names report.",
    )
}

fn fields<'a, 'input>(node: Node<'a, 'input>) -> Result<Vec<Node<'a, 'input>>, String> {
    let mut fields = Vec::new();
    for child in node.children() {
        if child.is_element() && child.tag_name().namespace().is_none() {
            fields.push(child);
        } else if !(child.is_comment()
            || child.is_text() && child.text().is_some_and(|s| s.trim().is_empty()))
        {
            return Err(invalid());
        }
    }
    Ok(fields)
}

fn scalar<'a>(node: Node<'a, '_>) -> Result<&'a str, String> {
    let mut parts = node.children();
    let part = parts.next().ok_or_else(invalid)?;
    if !part.is_text() || parts.next().is_some() {
        return Err(invalid());
    }
    Ok(part.text().unwrap_or_default().trim())
}

fn number(node: Node<'_, '_>) -> Result<u16, String> {
    let value = scalar(node)?;
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    value.parse().map_err(|_| invalid())
}

fn with_id(mut bytes: Vec<u8>, id: u8) -> Vec<u8> {
    if let Some(first) = bytes.first_mut().filter(|first| **first == 0) {
        *first = id;
    }
    bytes
}

fn reports(data: Node<'_, '_>) -> Result<Settings, String> {
    let mut settings = None;
    let mut names = None;
    for item in fields(data)? {
        if !item.has_tag_name("DeviceDataItem") {
            return Err(invalid());
        }
        let mut name = None;
        let mut payload = None;
        for field in fields(item)? {
            match field.tag_name().name() {
                "Name" if name.is_none() => name = Some(scalar(field)?),
                "Data" if payload.is_none() => payload = Some(scalar(field)?),
                _ => return Err(invalid()),
            }
        }
        let encoded: String = payload
            .ok_or_else(invalid)?
            .split_ascii_whitespace()
            .collect();
        let bytes = STANDARD.decode(encoded).map_err(|_| invalid())?;
        match name {
            Some("settings") if settings.is_none() => settings = Some(bytes),
            Some("flash") if names.is_none() => names = Some(bytes),
            _ => return Err(invalid()),
        }
    }
    let bytes = with_id(settings.ok_or_else(invalid)?, SETTINGS_REPORT_ID);
    if bytes.len() != 1013 || bytes[SETTINGS_REPORT_LEN..].iter().any(|&b| b != 0) {
        return Err(tr(
            "The QUADRO settings report needs 961 bytes followed by 52 zero bytes.",
        ));
    }
    Names::from_report(&with_id(names.ok_or_else(invalid)?, NAMES_REPORT_ID))
        .map_err(|_| tr("The QUADRO names report has an invalid layout or checksum."))?;
    Settings::from_report(&bytes[..SETTINGS_REPORT_LEN])
        .map_err(|_| tr("The QUADRO settings report has an invalid layout or checksum."))
}

impl Target {
    pub fn windows_backup(&self, bytes: &[u8]) -> Result<WindowsBackup, String> {
        if bytes.len() as u64 > BACKUP_LIMIT {
            return Err(invalid());
        }
        let text = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map_err(|_| invalid())?
            .trim_ascii_start();
        if let Some((declaration, _)) = text.strip_prefix("<?xml").and_then(|s| s.split_once("?>"))
            && let Some((_, rest)) = declaration.split_once("encoding")
            && !rest
                .split(['\'', '"'])
                .nth(1)
                .is_some_and(|encoding| encoding.eq_ignore_ascii_case("utf-8"))
        {
            return Err(tr("Choose a QUADRO XML backup encoded as UTF-8."));
        }
        let doc = Document::parse_with_options(
            text,
            ParsingOptions {
                nodes_limit: 256,
                ..Default::default()
            },
        )
        .map_err(|_| invalid())?;
        let root = doc.root_element();
        if !root.has_tag_name("DeviceBackup") || root.tag_name().namespace().is_some() {
            return Err(invalid());
        }
        let mut seen = HashSet::new();
        let mut device = None;
        let mut serial = None;
        let mut firmware = None;
        let mut version = None;
        let mut data = None;
        for field in fields(root)? {
            let name = field.tag_name().name();
            if !seen.insert(name) {
                return Err(invalid());
            }
            match name {
                "DeviceType" => device = Some(scalar(field)?),
                "DeviceSerial" => serial = Some(scalar(field)?),
                "Software" => firmware = Some(number(field)?),
                "DataVersion" => version = Some(number(field)?),
                "Data" => data = Some(field),
                _ if field.children().any(|n| n.is_element()) => return Err(invalid()),
                _ => (),
            }
        }
        if device != Some("quadro") {
            return Err(invalid());
        }
        if self.serial.is_empty() || serial.ok_or_else(invalid)? != self.serial {
            return Err(tr(
                "This backup belongs to another QUADRO. Select that controller and try again.",
            ));
        }
        let firmware = firmware.ok_or_else(invalid)?;
        if firmware != self.firmware {
            return Err(trf(
                "The backup is for firmware {0}. This QUADRO reports firmware {1}.",
                &[&firmware, &self.firmware],
            ));
        }
        Ok(WindowsBackup {
            settings: reports(data.ok_or_else(invalid)?)?,
            version,
        })
    }
}

impl WindowsBackup {
    pub fn summary(&self, current: &Settings) -> Result<String, String> {
        let changes = super::changes(current, &self.settings);
        super::preview(current, &changes).map_err(|_| {
            tr("The backup contains settings outside the supported ranges or combinations.")
        })?;
        let version = match self.version {
            Some(n) => trf("Backup data version {0}.", &[&n]),
            None => tr("No backup data version given."),
        };
        let mut lines = vec![
            version,
            tr("Both report checksums match. The backup version and file hash are unverified."),
            tr("Names are not compared. Nothing will be written."),
        ];
        let profile = |settings: &Settings| settings.as_report()[STORED_PROFILE];
        let (now, stored) = (profile(current), profile(&self.settings));
        lines.push(if now == stored {
            tr("The stored profile byte matches this QUADRO. Its meaning is unverified.")
        } else {
            // i18n: {0} and {1} are raw byte values from the QUADRO settings, not profile numbers
            trf(
                "The stored profile byte differs: {0} on this QUADRO, {1} in the backup. The backup may come from another profile. Its meaning is unverified.",
                &[&now, &stored],
            )
        });
        if current.aquabus_address() != self.settings.aquabus_address() {
            lines.push(trf(
                "Aquabus address: {0} → {1}",
                &[&current.aquabus_address(), &self.settings.aquabus_address()],
            ));
        } else if changes.is_empty() {
            lines.push(tr("All comparable settings match."));
        }
        let skipped = current
            .unexplained_differences(&self.settings)
            .into_iter()
            .filter(|&offset| offset != STORED_PROFILE)
            .count();
        if skipped > 0 {
            lines.push(trn(
                "Coldplate cannot compare {n} differing settings byte.",
                "Coldplate cannot compare {n} differing settings bytes.",
                skipped,
                &[],
            ));
        }
        Ok(lines.join("\n"))
    }
}
