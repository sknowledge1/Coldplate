use coldplate_ipc::hex;
use coldplate_proto::octo::Status;

pub(super) const HISTORY_LEN: usize = 900;

pub(super) struct Moment {
    pub(super) time: u64,
    pub(super) status: Option<Status>,
    pub(super) host: Vec<Option<i64>>,
}

impl super::Controller {
    pub(super) fn remember(&mut self, moment: Moment) {
        let last = self.history.back().map_or(moment.time, |last| last.time);
        self.history.extend(missed_seconds(last, moment.time));
        self.history.push_back(moment);
    }
}

fn missed_seconds(last: u64, now: u64) -> impl Iterator<Item = Moment> {
    let timer_skipped_a_second = now.saturating_sub(last) <= 2;
    let first = if timer_skipped_a_second {
        now
    } else {
        (last + 1).max(now.saturating_sub(HISTORY_LEN as u64))
    };
    (first..now).map(|time| Moment {
        time,
        status: None,
        host: Vec::new(),
    })
}

pub(super) fn moment(sample: coldplate_ipc::Sample) -> Moment {
    Moment {
        time: sample.time,
        status: sample
            .report
            .and_then(|report| Status::parse(&hex::decode(&report)?).ok()),
        host: sample.host,
    }
}
