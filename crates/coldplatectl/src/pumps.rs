use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;

use coldplate_device::octo::Octo;
use coldplate_ipc::folders::{self, Folders};
use coldplate_ipc::is_pump;
use coldplate_ipc::pumps::chain;
#[cfg(feature = "bench")]
use coldplate_proto::octo::SoftwareSensorValue;
use coldplate_proto::octo::{Fan, NameSlot, Names, Settings};
use serde::Deserialize;

use crate::{APP_ID, CommandResult};

#[derive(Default, Deserialize)]
struct EngineFile {
    #[serde(default)]
    pump_outputs: BTreeMap<String, BTreeMap<String, bool>>,
}

#[derive(Debug, Default)]
pub(crate) struct Pumps(Vec<BTreeMap<String, BTreeMap<Fan, bool>>>);

pub(crate) fn named(fan: Fan, names: &Names) -> String {
    match names.get(NameSlot::Fan(fan)) {
        name if name.is_empty() => format!("fan{}", fan.number()),
        name => format!("fan{} ({name:?})", fan.number()),
    }
}

fn loses_pump_name(fan: Fan, mark: Option<bool>, before: &Names, after: &Names) -> bool {
    let slot = NameSlot::Fan(fan);
    is_pump(mark, &before.get(slot)) && !is_pump(mark, &after.get(slot))
}

#[cfg(feature = "bench")]
fn fed(settings: &Settings, values: &[Option<SoftwareSensorValue>]) -> Vec<Fan> {
    Fan::all()
        .filter(|&fan| {
            settings
                .fed_by(fan)
                .and_then(|sensor| values.get(sensor.index()))
                .is_some_and(Option::is_some)
        })
        .collect()
}

#[cfg(feature = "bench")]
pub(crate) fn check_feed(
    pumps: Option<&Pumps>,
    serial: &str,
    values: &[Option<SoftwareSensorValue>],
    read: impl FnOnce() -> Result<(Settings, Names), Box<dyn Error>>,
) -> CommandResult {
    let Some(pumps) = pumps else {
        return Ok(());
    };
    let (settings, names) = read().map_err(|error| {
        format!(
            "cannot read the OCTO's settings to learn which fans the values reach: {error}. \
             Nothing was sent. Add --force to go on without"
        )
    })?;
    match pumps.reached(serial, &settings, &names, &fed(&settings, values)) {
        Some(why) => Err(format!(
            "a supplied value reaches a pump's controller: {why}; nothing was sent. \
             Add --force to send the values anyway"
        )
        .into()),
        None => Ok(()),
    }
}

pub(crate) fn engine_files(skip: bool) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if skip {
        return Ok(Vec::new());
    }
    let flatpak = env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".var/app")
            .join(APP_ID)
            .join("config/coldplate/engine.toml")
    });
    marks_files(
        folders::named().map(|folder| Folders::under(&folder)),
        Folders::own(),
        Folders::shared(),
        flatpak,
    )
}

fn marks_files(
    named: Option<Folders>,
    own: Option<Folders>,
    shared: Option<Folders>,
    flatpak: Option<PathBuf>,
) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if let (None, Some(own), Some(shared)) = (&named, &own, &shared) {
        marks_reachable(own, shared)?;
    }
    let mut files = Vec::new();
    for file in [named, shared, own]
        .into_iter()
        .flatten()
        .map(|folders| folders.engine_file())
        .chain(flatpak)
    {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(files)
}

fn marks_reachable(own: &Folders, shared: &Folders) -> Result<(), Box<dyn Error>> {
    if shared.missing(own) {
        return Err(format!(
            "the settings folder {} is missing, so which fans are pumps is not known. \
             Add --force to go on without",
            shared.root.display()
        )
        .into());
    }
    Ok(())
}

impl Pumps {
    pub(crate) fn read_holding<D>(
        open: impl FnOnce() -> Result<D, Box<dyn Error>>,
        skip: bool,
        files: impl FnOnce(bool) -> Result<Vec<PathBuf>, Box<dyn Error>>,
    ) -> Result<(D, Option<Self>), Box<dyn Error>> {
        let held = open()?;
        let pumps = Self::read(skip, &files(skip)?)?;
        Ok((held, pumps))
    }

    pub(crate) fn read(skip: bool, files: &[PathBuf]) -> Result<Option<Self>, Box<dyn Error>> {
        let mut pumps = Self::default();
        if skip {
            return Ok(None);
        }
        let mut guards = Vec::new();
        let mut missing = Vec::new();
        for file in files {
            let folder = coldplate_ipc::settings::parent(file);
            match coldplate_ipc::settings::read(folder).map_err(|error| {
                format!("cannot check pump marks in {}: {error}", file.display())
            })? {
                Some(guard) => guards.push(guard),
                None => {
                    missing.push(folder);
                    continue;
                }
            }
            let text = match fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot read {} to learn which fans are pumps: {error}. \
                         Add --force to go on without",
                        file.display()
                    )
                    .into());
                }
            };
            pumps.add(&text).map_err(|error| {
                format!(
                    "cannot learn from {} which fans are pumps: {}. Add --force to go on without",
                    file.display(),
                    error.message()
                )
            })?;
        }
        for folder in missing {
            if folder.try_exists()? {
                return Err(format!(
                    "{} appeared while checking pump marks. Try again",
                    folder.display()
                )
                .into());
            }
        }
        Ok(Some(pumps))
    }

    fn add(&mut self, text: &str) -> Result<(), toml::de::Error> {
        let file: EngineFile = toml::from_str(text)?;
        let mut serials = BTreeMap::new();
        for (serial, marks) in file.pump_outputs {
            let fans: &mut BTreeMap<Fan, bool> = serials.entry(serial).or_default();
            for (key, pump) in marks {
                let fan = key
                    .strip_prefix("fan")
                    .and_then(|number| number.parse().ok())
                    .and_then(Fan::from_number);
                if let Some(fan) = fan {
                    *fans.entry(fan).or_insert(pump) |= pump;
                }
            }
        }
        self.0.push(serials);
        Ok(())
    }

    fn marks(&self, serial: &str, fan: Fan) -> Vec<Option<bool>> {
        if self.0.is_empty() {
            return vec![None];
        }
        self.0
            .iter()
            .map(|file| file.get(serial).and_then(|marks| marks.get(&fan).copied()))
            .collect()
    }

    pub(crate) fn check_names(&self, serial: &str, before: &Names, after: &Names) -> CommandResult {
        if !Fan::all().any(|fan| loses_pump_name(fan, None, before, after)) {
            return Ok(());
        }
        for fan in Fan::all() {
            let marks = self.marks(serial, fan);
            if marks
                .into_iter()
                .any(|mark| loses_pump_name(fan, mark, before, after))
            {
                return Err(format!(
                    "{} is a pump by its name in Coldplate, and the new name would make it a fan; \
                     nothing was changed. Add --force to rename it anyway",
                    named(fan, before)
                )
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn check_on(
        &self,
        device: &Octo,
        serial: &str,
        settings: &Settings,
        touched: &[Fan],
    ) -> CommandResult {
        if touched.is_empty() {
            return Ok(());
        }
        self.check(serial, settings, &device.read_names()?, touched)
    }

    pub(crate) fn check(
        &self,
        serial: &str,
        settings: &Settings,
        names: &Names,
        touched: &[Fan],
    ) -> CommandResult {
        match self.reached(serial, settings, names, touched) {
            Some(why) => {
                Err(format!("{why}; nothing was changed. Add --force to change it anyway").into())
            }
            None => Ok(()),
        }
    }

    pub(crate) fn protects(
        &self,
        serial: &str,
        settings: &Settings,
        names: &Names,
        fan: Fan,
    ) -> bool {
        self.reached(serial, settings, names, &[fan]).is_some()
    }

    fn reached(
        &self,
        serial: &str,
        settings: &Settings,
        names: &Names,
        touched: &[Fan],
    ) -> Option<String> {
        let named = |fan: Fan| named(fan, names);
        let pumps = Fan::all().filter(|&fan| {
            let name = names.get(NameSlot::Fan(fan));
            self.marks(serial, fan)
                .into_iter()
                .any(|mark| is_pump(mark, &name))
        });
        for pump in pumps {
            for (place, fan) in chain(settings, pump).into_iter().enumerate() {
                if !touched.contains(&fan) {
                    continue;
                }
                return Some(if place > 0 {
                    format!(
                        "{} gives its settings to the pump {}",
                        named(fan),
                        named(pump)
                    )
                } else if self.marks(serial, pump).contains(&Some(true)) {
                    format!("{} is marked as a pump in Coldplate", named(pump))
                } else {
                    format!("{} is a pump by its name in Coldplate", named(pump))
                });
            }
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use coldplate_proto::checksum::seal_report;
    #[cfg(feature = "bench")]
    use coldplate_proto::octo::Setting;
    use coldplate_proto::octo::{
        FanMode, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };

    use super::*;

    pub(crate) fn pumps_from(files: &[&str]) -> Pumps {
        let mut pumps = Pumps::default();
        for file in files {
            pumps.add(file).unwrap();
        }
        pumps
    }

    pub(crate) fn blank_names() -> Names {
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        Names::from_report(&names).unwrap()
    }

    pub(crate) fn blank_settings() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn a_fan_marked_as_a_pump_and_the_fan_it_follows_are_left_alone_without_force() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut settings = Settings::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        settings.set_mode(fan(7), FanMode::Follows(fan(3))).unwrap();
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let mut names = Names::from_report(&names).unwrap();
        names.set(NameSlot::Fan(fan(7)), "Pump").unwrap();
        names.set(NameSlot::Fan(fan(2)), "Old pump").unwrap();
        let mut pumps = Pumps::default();
        pumps
            .add(
                "[service]\nstart-delay = 5\n\n[pump_outputs.\"12345-00042\"]\n\
                 fan7 = true\nfan2 = false\n\n[pump_outputs.\"12345-00043\"]\nfan1 = true\n",
            )
            .unwrap();
        let check = |fans: &[usize]| {
            let fans: Vec<Fan> = fans.iter().map(|number| fan(*number)).collect();
            pumps
                .check("12345-00042", &settings, &names, &fans)
                .map_err(|error| error.to_string())
        };

        let refused = check(&[1, 7]).unwrap_err();
        assert!(
            refused.contains("fan7 (\"Pump\") is marked as a pump"),
            "{refused}"
        );
        let refused = check(&[3]).unwrap_err();
        assert!(
            refused.contains("fan3 gives its settings to the pump fan7"),
            "{refused}"
        );
        check(&[1, 2, 8]).unwrap();
        let unmarked = Pumps::default()
            .check("12345-00042", &settings, &names, &[fan(7)])
            .unwrap_err()
            .to_string();
        assert!(
            unmarked.contains("fan7 (\"Pump\") is a pump by its name"),
            "{unmarked}"
        );
    }

    #[test]
    fn a_fan_is_a_pump_when_either_engine_file_makes_it_one() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        let mut names = blank_names();
        names.set(NameSlot::Fan(fan(2)), "Old pump").unwrap();
        let freed = "[pump_outputs.\"12345-00042\"]\nfan2 = false\nfan7 = false\n";
        let marked = "[pump_outputs.\"12345-00042\"]\nfan7 = true\n";
        let check = |pumps: &Pumps, number| {
            pumps
                .check("12345-00042", &settings, &names, &[fan(number)])
                .map_err(|error| error.to_string())
        };

        check(&pumps_from(&[freed]), 2).unwrap();
        check(&pumps_from(&[freed]), 7).unwrap();
        let both = pumps_from(&[freed, marked]);
        check(&both, 2).unwrap_err();
        check(&both, 7).unwrap_err();
        check(&pumps_from(&[marked, freed]), 2).unwrap_err();
        let twice = "[pump_outputs.\"12345-00042\"]\nfan02 = true\nfan2 = false\n";
        check(&pumps_from(&[twice]), 2).unwrap_err();
    }

    #[test]
    fn pump_marks_are_never_read_halfway_through_a_settings_change() {
        let folder = env::temp_dir().join(format!("coldplate-marks-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let files = [folder.join("engine.toml")];
        fs::write(&files[0], "[pump_outputs.\"12345-00042\"]\nfan2 = true\n").unwrap();
        let held = coldplate_ipc::settings::Locked::open(&folder).unwrap();
        assert!(Pumps::read(false, &files).is_err());
        drop(held);
        assert!(Pumps::read(false, &files).unwrap().is_some());
        fs::create_dir(folder.join(".coldplate-pending")).unwrap();
        assert!(Pumps::read(false, &files).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_direct_writer_reads_pump_marks_only_once_it_holds_the_device() {
        let folder = env::temp_dir().join(format!("coldplate-holding-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("engine.toml");
        fs::write(&file, "").unwrap();
        let open = || {
            fs::write(&file, "[pump_outputs.\"12345-00042\"]\nfan2 = true\n")?;
            Ok(())
        };
        let ((), pumps) = Pumps::read_holding(open, false, |_| Ok(vec![file.clone()])).unwrap();
        pumps
            .unwrap()
            .check(
                "12345-00042",
                &blank_settings(),
                &blank_names(),
                &[Fan::from_number(2).unwrap()],
            )
            .unwrap_err();
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pumps_come_from_the_engine_files_and_one_that_cannot_be_read_stops_the_change() {
        let folder = env::temp_dir().join(format!("coldplate-pumps-{}", std::process::id()));
        let unreadable = folder.join("engine.toml.d");
        fs::create_dir_all(&unreadable).unwrap();
        let file = folder.join("engine.toml");
        fs::write(&file, "[pump_outputs.\"12345-00042\"]\nfan2 = true\n").unwrap();
        let files = [folder.join("missing.toml"), file.clone()];
        let fan2 = [Fan::from_number(2).unwrap()];

        let pumps = Pumps::read(false, &files).unwrap().unwrap();
        let settings = blank_settings();
        pumps
            .check("12345-00042", &settings, &blank_names(), &fan2)
            .unwrap_err();
        assert!(Pumps::read(false, &[unreadable, file]).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pump_marks_in_the_settings_folder_count_while_older_files_wait_to_be_moved() {
        let base = env::temp_dir().join(format!("coldplate-waiting-{}", std::process::id()));
        let own = Folders::apart(&base.join("config"), &base.join("data"), &base);
        let shared = Folders::under(&base.join("documents/Coldplate"));
        let marked = "[pump_outputs.\"12345-00042\"]\nfan2 = true\n";
        fs::create_dir_all(&shared.settings).unwrap();
        fs::write(shared.engine_file(), marked).unwrap();
        folders::Note::write(&own, &shared).unwrap();
        fs::write(own.engine_file(), "").unwrap();
        let files = || marks_files(None, Some(own.clone()), Some(shared.clone()), None);

        let pumps = Pumps::read(false, &files().unwrap()).unwrap().unwrap();
        let fan2 = [Fan::from_number(2).unwrap()];
        pumps
            .check("12345-00042", &blank_settings(), &blank_names(), &fan2)
            .unwrap_err();
        fs::remove_dir_all(&shared.root).unwrap();
        assert!(files().is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(feature = "bench")]
    #[test]
    fn a_feed_leaves_a_pumps_sensor_and_the_fans_it_follows_alone_without_force() {
        let fan = |number| Fan::from_number(number).unwrap();
        let mut settings = blank_settings();
        let mut source = |number, mode, soft: usize| {
            let setting = Setting::Source(fan(number));
            settings.set_mode(fan(number), mode).unwrap();
            let raw = setting.parse(&format!("soft{soft}")).unwrap();
            settings.set(setting, raw).unwrap();
        };
        source(7, FanMode::Curve, 1);
        source(3, FanMode::TargetTemperature, 16);
        source(1, FanMode::Curve, 2);
        source(4, FanMode::PowerPreset, 6);
        source(5, FanMode::Follows(fan(2)), 9);
        source(6, FanMode::TargetTemperature, 9);
        source(2, FanMode::TargetTemperature, 5);
        source(8, FanMode::Follows(fan(5)), 4);
        let pumps = pumps_from(&[
            "[pump_outputs.\"12345-00042\"]\nfan3 = true\nfan4 = true\nfan7 = true\nfan8 = true\n",
        ]);
        let feed = |pumps: Option<&Pumps>, soft: &[usize]| {
            let mut values = [None; coldplate_proto::octo::SoftwareSensor::COUNT];
            for &number in soft {
                values[number - 1] = Some(SoftwareSensorValue::Percent(5000));
            }
            check_feed(pumps, "12345-00042", &values, || {
                Ok((settings.clone(), blank_names()))
            })
            .map_err(|error| error.to_string())
        };

        let own = feed(Some(&pumps), &[1]).unwrap_err();
        assert!(own.contains("reaches a pump's controller"), "{own}");
        assert!(own.contains("fan7 is marked as a pump"), "{own}");
        assert!(own.contains("nothing was sent"), "{own}");
        assert!(own.contains("--force"), "{own}");
        let last = feed(Some(&pumps), &[16]).unwrap_err();
        assert!(last.contains("fan3 is marked as a pump"), "{last}");
        let chain = feed(Some(&pumps), &[5]).unwrap_err();
        assert!(
            chain.contains("fan2 gives its settings to the pump fan8"),
            "{chain}"
        );
        feed(Some(&pumps), &[2, 3, 4, 6, 9, 15]).unwrap();
        feed(None, &[1, 5, 16]).unwrap();
        check_feed(None, "12345-00042", &[None; 16], || {
            Err("the stand-in has no settings".into())
        })
        .unwrap();
        let unread = check_feed(Some(&pumps), "12345-00042", &[None; 16], || {
            Err("the stand-in has no settings".into())
        })
        .unwrap_err()
        .to_string();
        assert!(unread.contains("--force"), "{unread}");
    }

    #[test]
    fn a_new_name_takes_no_fan_out_of_the_pumps_without_force() {
        let fan = |number| Fan::from_number(number).unwrap();
        let mut before = blank_names();
        before.set(NameSlot::Fan(fan(3)), "Pump").unwrap();
        let rename = |text: &str| {
            let mut after = before.clone();
            after.set(NameSlot::Fan(fan(3)), text).unwrap();
            after
        };
        let check = |pumps: &Pumps, text: &str| {
            pumps
                .check_names("12345-00042", &before, &rename(text))
                .map_err(|error| error.to_string())
        };
        let freed = "[pump_outputs.\"12345-00042\"]\nfan3 = false\n";
        let other = "[pump_outputs.\"12345-00043\"]\nfan3 = true\n";

        check(&Pumps::default(), "Rear fan").unwrap_err();
        check(&pumps_from(&[other]), "Rear fan").unwrap_err();
        check(&pumps_from(&[freed, other]), "Rear fan").unwrap_err();
        check(&pumps_from(&[freed]), "Rear fan").unwrap();
    }
}
