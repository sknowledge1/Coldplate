use coldplate_ipc::{MOST_EVENT_LINE, write_message};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting, Settings};

use super::*;

fn answer(power: Result<i32, &str>) -> Event {
    Event::QuadroSettings {
        serial: "11111-11111".to_owned(),
        query: 0,
        report: power.map_err(str::to_owned).map(|power| {
            let mut report = vec![0; SETTINGS_REPORT_LEN];
            report[0] = SETTINGS_REPORT_ID;
            report[2] = 3;
            seal_report(&mut report);
            let mut settings = Settings::from_report(&report).unwrap();
            let fan = coldplate_proto::quadro::Fan::from_number(1).unwrap();
            settings.set(Setting::PowerPreset(fan), power).unwrap();
            coldplate_ipc::hex::encode(settings.as_report())
        }),
        previous: None,
    }
}

fn empty_hub() -> Hub {
    Hub {
        clients: HashMap::new(),
        web: Web::none(),
        web_link: None,
    }
}

fn long_answer() -> Event {
    Event::Failed {
        message: "x".repeat(8 << 20),
    }
}

fn client_that_left_while_its_answer_was_being_sent() -> UnixStream {
    let (window, socket) = UnixStream::pair().unwrap();
    window
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (commands, inbox) = channel();
    serve_client(1, socket, commands).unwrap();
    let next = || inbox.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut hub = empty_hub();
    write_message(&window, &Request::Subscribe).unwrap();
    let Command::Joined {
        client,
        connected,
        resume,
        sender,
        stream,
    } = next()
    else {
        panic!()
    };
    hub.join(client, connected, sender, stream, resume);
    assert!(matches!(next(), Command::Request { client: 1, .. }));
    hub.reply(1, &[long_answer()]);
    let another = Request::OpenOcto {
        serial: "10000-00002".into(),
        safe_mode: false,
    };
    write_message(&window, &another).unwrap();
    assert!(matches!(next(), Command::Left { client: 1 }));
    hub.leave(1);
    window
}

#[test]
fn a_client_that_leaves_still_gets_every_answer_queued_for_it() {
    let mut window = BufReader::new(client_that_left_while_its_answer_was_being_sent());
    let mut next = || read_message::<Event>(&mut window, MOST_EVENT_LINE).unwrap();
    assert!(next() == Some(long_answer()));
    let message = tr("Open a new connection to use another OCTO.");
    assert_eq!(next(), Some(Event::Failed { message }));
    assert_eq!(next(), None);
}

#[test]
fn a_client_that_leaves_and_reads_nothing_is_closed_after_a_while() {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    let window = client_that_left_while_its_answer_was_being_sent();
    let mut closed = [PollFd::new(&window, PollFlags::RDHUP)];
    let most = Timespec {
        tv_sec: 10,
        tv_nsec: 0,
    };
    assert_eq!(poll(&mut closed, Some(&most)), Ok(1));
}

#[test]
fn an_open_web_page_sees_a_write_whose_window_closed_and_only_its_failure_is_logged() {
    let device = serde_json::from_value(serde_json::json!({
        "product": coldplate_proto::quadro::USB_PRODUCT_ID,
        "name": "QUADRO",
        "serial": "11111-11111",
        "supported": true,
    }));
    let mut hub = empty_hub();
    let devices = vec![device.unwrap()];
    hub.web.start(0, &[Event::Devices { devices }]);
    let mut shown = hub.web.shows("devices");
    for (client, power) in [(1, 4100), (NOBODY, 5200)] {
        assert_eq!(hub.write_answered(client, &answer(Ok(power))), None);
        let now = hub.web.shows("devices");
        assert_ne!(now, shown);
        assert!(now.contains(&power.to_string()), "{now}");
        shown = now;
    }
    let failed = answer(Err("not saved"));
    assert_eq!(hub.write_answered(1, &failed), None);
    assert_eq!(hub.write_answered(NOBODY, &failed), Some("not saved"));
}
