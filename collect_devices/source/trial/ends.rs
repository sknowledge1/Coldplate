use std::time::Duration;

use coldplate_i18n::tr;
use coldplate_proto::octo::{self, OVERRIDE_CHANNELS, Override};

use super::super::LEAKSHIELD;
use super::super::keep::{self, Baseline, How, Keep, Login, Restored, serial_in, standing, stem};
use super::super::plan::plan;
use super::super::safety::{RESTORING, Stop, Watch, together};
use super::{EACH, Go, Halt, Repeat, Runner, millis};
use crate::record::{Fault, Link};

struct Released;

impl Link for Released {
    fn feature(&mut self, _: u8, _: usize) -> Result<Vec<u8>, Fault> {
        Err(Fault::Gone)
    }
    fn set_feature(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Gone)
    }
    fn output(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Gone)
    }
    fn bulk(&mut self, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Gone)
    }
    fn input(&mut self, _: Duration) -> Result<Option<Vec<u8>>, Fault> {
        Ok(None)
    }
}

impl Runner<'_> {
    fn own_serial(&self, i: usize) -> bool {
        let unit = &self.cells[i].unit;
        let name = stem(unit.product, &unit.serial);
        let same = |c: &&super::Cell| stem(c.unit.product, &c.unit.serial) == name;
        !unit.serial.is_empty()
            && self.cells.iter().filter(same).count() == 1
            && serial_in(unit.product, &self.cells[i].facts.status)
                .is_none_or(|serial| serial == unit.serial)
    }

    pub(super) fn open(&mut self, i: usize, keep: &Keep, login: &Login) -> Go {
        let unit = |why: String| Halt::Unit(why);
        self.wait(Duration::ZERO)?;
        let settings = self.read(i, false)?;
        let names = self.read(i, true)?;
        if self.read(i, false)? != settings {
            return Err(unit(tr("Another program is changing the settings.")));
        }
        let cell = &mut self.cells[i];
        if cell.watch.is_none() {
            return Err(unit(tr("The device sends no readings.")));
        }
        cell.settings.clone_from(&settings);
        cell.names.clone_from(&names);
        cell.facts.settings = settings;
        cell.facts.names = names;
        if !cell.unit.agreed || !cell.unit.claimed {
            return Ok(());
        }
        if let Some(why) = cell.facts.unknown() {
            return Err(unit(why));
        }
        if cell.unit.product != LEAKSHIELD && plan(&cell.facts).is_empty() {
            return Ok(());
        }
        if !self.own_serial(i) {
            return Err(unit(tr(
                "This device has no serial number of its own, so its settings could not be put back after a crash. It is not tested.",
            )));
        }
        let cell = &self.cells[i];
        let overrides = cell
            .facts
            .overrides
            .map(|all| octo::override_packet(&all).to_vec());
        let start = &cell.facts.start;
        let baseline = Baseline {
            product: cell.unit.product,
            serial: cell.unit.serial.clone(),
            firmware: start.firmware,
            starts: start.starts,
            settings: cell.facts.settings.clone(),
            names: cell.facts.names.clone(),
            overrides: overrides.unwrap_or_default(),
            safe: cell.facts.safe(),
            pumps: self.turning(i),
            save_by_feature: cell.unit.save_by_feature,
        };
        login.add(keep).map_err(unit)?;
        let log = keep.begin(&baseline).map_err(unit)?;
        self.cells[i].log = Some(log);
        self.freeze(i)
    }

    fn turning(&self, i: usize) -> Vec<usize> {
        let cell = &self.cells[i];
        let ours = cell.facts.board().is_some();
        let pumps = cell.pumps().into_iter().filter(|_| ours);
        pumps.map(|(n, _)| n).collect()
    }

    pub(super) fn freeze(&mut self, i: usize) -> Go {
        if self.cells[i].feeds() {
            self.repeat(i, "drives", Repeat::Lanes(None))?;
        }
        let facts = &self.cells[i].facts;
        if !facts.freezes() {
            return Ok(());
        }
        let (frozen, neutral) = (facts.frozen(), facts.overridden());
        self.cells[i].frozen = true;
        let first = plan(&self.cells[i].facts)
            .first()
            .map_or("steps", |t| t.name);
        self.settings(i, first, frozen, &[], false)?;
        if neutral {
            self.overrides(i, first, [Override::NONE; OVERRIDE_CHANNELS])?;
        }
        self.wait(2 * EACH)
    }

    pub(super) fn calm(&mut self) {
        self.halting = true;
        for i in 0..self.cells.len() {
            let cell = &self.cells[i];
            if cell.log.is_none() || !cell.frozen {
                continue;
            }
            let safe = cell.facts.safe();
            if cell.settings != safe {
                _ = self.settings(i, RESTORING, safe, &[], false);
            }
        }
    }

    pub(super) fn put_back(&mut self, i: usize, keep: &Keep) {
        if self.cells[i].log.take().is_some() {
            let restored = self.restore(i, keep);
            self.cells[i].restored = Some(restored);
        }
    }

    fn restore(&mut self, i: usize, keep: &Keep) -> Result<(), String> {
        let pumps = self.turning(i);
        let cell = &mut self.cells[i];
        let mut kept = keep
            .find(cell.unit.product, &cell.unit.serial)
            .ok_or_else(|| tr("The way back is missing."))?;
        kept.baseline.pumps = pumps;
        let since = millis(self.time.now().saturating_sub(self.began));
        let how = How {
            held: true,
            ..How::default()
        };
        let (end, steps) = keep::restore(&kept, cell.unit.link.as_mut(), self.time, how)?;
        cell.steps.extend(steps.into_iter().map(|mut step| {
            step.at += since;
            step
        }));
        if end == Restored::Standing {
            self.stop = self.stop.or(Some(Stop::PumpStopped));
            self.danger = Some(standing());
            self.warn();
            return Err(standing());
        }
        keep.settle(cell.unit.product, &cell.unit.serial)
    }

    pub(super) fn leave(&mut self, i: usize, keep: &Keep) {
        self.put_back(i, keep);
        let cell = &mut self.cells[i];
        let back = !matches!(cell.restored, Some(Err(_)));
        if cell.unit.claimed && cell.feeds() {
            cell.repeat = None;
            if back {
                cell.watch = None;
                cell.unit.link = Box::new(Released);
            }
        }
    }

    pub(super) fn rest(&mut self, i: usize) -> Go {
        let cell = &mut self.cells[i];
        if !cell.frozen {
            return Ok(());
        }
        let safe = cell.facts.safe();
        match self.settings(i, RESTORING, safe, &[], false) {
            Err(Halt::Unit(_)) => {
                self.stop = self.stop.or(Some(Stop::Silent));
                Err(Halt::All)
            }
            other => other,
        }
    }

    pub(super) fn alarms(&mut self) {
        let mut all: Vec<_> = self.cells.iter_mut().map(|c| &mut c.facts).collect();
        together(&mut all);
        let now = self.time.now();
        for cell in &mut self.cells {
            if cell.watch.is_some() {
                let first = cell.facts.start.clone();
                cell.watch = Some(Watch::new(
                    cell.unit.product,
                    &cell.facts.settings,
                    first,
                    now,
                ));
            }
        }
    }
}
