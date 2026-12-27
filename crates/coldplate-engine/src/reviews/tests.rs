use coldplate_proto::highflow::{Status, USB_PRODUCT_ID};

use super::*;

fn found(serial: &str) -> Found {
    Found {
        serial: serial.into(),
        product_id: USB_PRODUCT_ID,
        node: Some(format!("node-{serial}").into()),
        hid: format!("hid-{serial}").into(),
        driver: String::new(),
        name: String::new(),
        usb_interface: String::new(),
    }
}

type Reply = Result<u8, &'static str>;
type Pending = Option<Reply>;
type Settings = Devices<u8, Pending>;

fn request<'a>(
    settings: &'a mut Settings,
    serial: &str,
    client: u64,
    query: u32,
    operation: Operation,
) -> Result<Option<Request<'a, u8, Pending>>, String> {
    settings.request(client, found(serial), query, operation, || "busy".into())
}

fn read(settings: &mut Settings, serial: &str, client: u64, query: u32, answer: u8) -> Weak<()> {
    let mut token = Weak::new();
    request(settings, serial, client, query, Operation::Read)
        .unwrap()
        .unwrap()
        .start(|_, connection| {
            token = connection;
            Ok(Some(Ok(answer)))
        })
        .unwrap();
    token
}

fn answers(settings: &mut Settings) -> Vec<(u64, u32, Reply)> {
    let mut answers = Vec::new();
    settings.poll(
        |worker, _| worker.take(),
        |writing| if writing { "unconfirmed" } else { "changed" },
        |_, client, query, result| {
            answers.push((client, query, *result));
            result.ok()
        },
    );
    answers
}

fn review(settings: &mut Settings, serial: &str, client: u64, read: u32) -> Option<u8> {
    request(settings, serial, client, 100, Operation::Write)
        .unwrap()
        .unwrap()
        .review(read)
        .map(|(_, value)| value)
}

#[test]
fn reads_share_one_worker_per_device_and_keep_the_clients_own_queries() {
    let mut settings = Settings::default();
    read(&mut settings, "one", 1, 10, 42);
    assert!(
        request(&mut settings, "one", 2, 20, Operation::Read)
            .unwrap()
            .is_none()
    );
    assert!(
        request(&mut settings, "one", 3, 30, Operation::Read)
            .unwrap()
            .is_none()
    );
    assert!(request(&mut settings, "one", 1, 11, Operation::ReadWithNames).is_err());
    assert!(request(&mut settings, "one", 2, 21, Operation::Write).is_err());
    settings.left(3);
    read(&mut settings, "two", 1, 12, 82);
    assert_eq!(
        answers(&mut settings),
        [(1, 10, Ok(42)), (2, 20, Ok(42)), (1, 12, Ok(82))]
    );
    assert_eq!(review(&mut settings, "one", 3, 30), None);
    assert_eq!(review(&mut settings, "two", 2, 12), None);
    assert_eq!(review(&mut settings, "two", 1, 12), Some(82));
    assert_eq!(review(&mut settings, "one", 1, 10), Some(42));
    assert_eq!(review(&mut settings, "one", 1, 10), None);
    assert_eq!(review(&mut settings, "one", 2, 20), Some(42));
}

#[test]
fn a_write_excludes_and_expires_reviews_only_for_its_device() {
    let mut settings = Settings::default();
    read(&mut settings, "one", 1, 1, 41);
    assert!(
        request(&mut settings, "one", 2, 2, Operation::Read)
            .unwrap()
            .is_none()
    );
    read(&mut settings, "two", 2, 3, 51);
    answers(&mut settings);
    let mut write = request(&mut settings, "one", 1, 4, Operation::Write)
        .unwrap()
        .unwrap();
    assert_eq!(write.review(1), Some((1, 41)));
    write.start(|_, _| Ok(Some(Ok(42)))).unwrap();
    assert!(request(&mut settings, "one", 2, 5, Operation::Read).is_err());
    assert_eq!(review(&mut settings, "two", 2, 3), Some(51));
    assert_eq!(answers(&mut settings), [(1, 4, Ok(42))]);
    assert_eq!(review(&mut settings, "one", 1, 4), Some(42));
    assert_eq!(review(&mut settings, "one", 2, 2), None);
}

#[test]
fn removing_one_connection_rejects_its_late_success_even_after_it_returns() {
    let mut settings = Settings::default();
    let first = read(&mut settings, "one", 1, 1, 20);
    let second = read(&mut settings, "two", 1, 2, 30);
    settings.look::<Status>(&[found("two")]);
    settings.look::<Status>(&[found("one"), found("two")]);
    assert!(first.upgrade().is_none());
    assert!(second.upgrade().is_some());
    assert!(request(&mut settings, "one", 2, 3, Operation::Read).is_err());
    assert_eq!(
        answers(&mut settings),
        [(1, 1, Err("changed")), (1, 2, Ok(30))]
    );
    assert_eq!(review(&mut settings, "one", 1, 1), None);
    assert_eq!(review(&mut settings, "two", 1, 2), Some(30));
}

#[test]
fn duplicate_or_replaced_interfaces_revoke_even_completed_reviews() {
    let mut settings = Settings::default();
    read(&mut settings, "one", 1, 1, 20);
    read(&mut settings, "two", 1, 2, 30);
    answers(&mut settings);
    let mut replacement = found("two");
    replacement.hid = "replacement".into();
    settings.look::<Status>(&[found("one"), found("one"), replacement]);
    assert_eq!(review(&mut settings, "one", 1, 1), None);
    assert_eq!(review(&mut settings, "two", 1, 2), None);
}

#[test]
fn sleep_refuses_late_reads_and_marks_successful_writes_unconfirmed() {
    let mut settings = Settings::default();
    read(&mut settings, "one", 1, 10, 42);
    let read_token = read(&mut settings, "two", 1, 11, 82);
    answers(&mut settings);
    read(&mut settings, "one", 1, 12, 44);
    let mut write = request(&mut settings, "two", 1, 13, Operation::Write)
        .unwrap()
        .unwrap();
    assert_eq!(write.review(11), Some((11, 82)));
    write.start(|_, _| Ok(Some(Ok(83)))).unwrap();
    settings.invalidate();
    assert!(read_token.upgrade().is_none());
    assert_eq!(
        answers(&mut settings),
        [(1, 12, Err("changed")), (1, 13, Err("unconfirmed"))]
    );
    assert_eq!(review(&mut settings, "one", 1, 12), None);
    assert_eq!(review(&mut settings, "two", 1, 13), None);
}

#[test]
fn one_slow_device_does_not_hold_up_another_and_a_departed_clients_write_goes_on() {
    let mut settings = Settings::default();
    let old = read(&mut settings, "one", 1, 1, 10);
    answers(&mut settings);
    let mut write = request(&mut settings, "one", 1, 2, Operation::Write)
        .unwrap()
        .unwrap();
    assert_eq!(write.review(1), Some((1, 10)));
    write.start(|_, _| Ok(None)).unwrap();
    read(&mut settings, "two", 2, 3, 20);
    assert_eq!(answers(&mut settings), [(2, 3, Ok(20))]);
    assert!(settings.writing("one"));
    settings.left(1);
    assert!(old.upgrade().is_some());
    settings.jobs.get_mut("one").unwrap().worker = Some(Ok(11));
    assert_eq!(answers(&mut settings), [(NOBODY, 0, Ok(11))]);
    assert_eq!(review(&mut settings, "one", NOBODY, 0), None);
    assert_eq!(review(&mut settings, "one", 1, 2), None);
    assert_eq!(review(&mut settings, "two", 2, 3), Some(20));
}

#[test]
fn unplugging_or_sleep_still_ends_a_departed_clients_write() {
    for asleep in [true, false] {
        let mut settings = Settings::default();
        let old = read(&mut settings, "one", 1, 1, 10);
        answers(&mut settings);
        let mut write = request(&mut settings, "one", 1, 2, Operation::Write)
            .unwrap()
            .unwrap();
        assert_eq!(write.review(1), Some((1, 10)));
        write.start(|_, _| Ok(None)).unwrap();
        settings.left(1);
        assert!(old.upgrade().is_some());
        if asleep {
            settings.invalidate();
        } else {
            settings.look::<Status>(&[]);
        }
        assert!(old.upgrade().is_none());
        settings.jobs.get_mut("one").unwrap().worker = Some(Ok(11));
        assert_eq!(answers(&mut settings), [(NOBODY, 0, Err("unconfirmed"))]);
    }
}

#[test]
fn an_unconfirmed_write_revokes_the_worker_before_the_next_review() {
    let mut settings = Settings::default();
    let old = read(&mut settings, "one", 1, 1, 10);
    answers(&mut settings);
    let mut write = request(&mut settings, "one", 1, 2, Operation::Write)
        .unwrap()
        .unwrap();
    assert_eq!(write.review(1), Some((1, 10)));
    write.start(|_, _| Ok(Some(Err("timeout")))).unwrap();
    assert_eq!(answers(&mut settings), [(1, 2, Err("timeout"))]);
    assert!(old.upgrade().is_none());
    let next = read(&mut settings, "one", 1, 3, 11);
    assert!(!old.ptr_eq(&next));
    assert_eq!(answers(&mut settings), [(1, 3, Ok(11))]);
}

#[test]
fn an_old_query_cannot_approve_the_more_recent_read() {
    let mut settings = Settings::default();
    read(&mut settings, "one", 1, 10, 42);
    answers(&mut settings);
    read(&mut settings, "one", 1, 11, 43);
    answers(&mut settings);
    assert_eq!(review(&mut settings, "one", 1, 10), None);
    assert_eq!(review(&mut settings, "one", 1, 11), None);
}

#[test]
fn a_checked_write_is_told_once_to_who_is_still_there_and_stays_busy_until_the_answer() {
    enum Then {
        Stays,
        Leaves,
        Unplugs,
    }
    let told = |settings: &mut Requests<u8>| {
        let mut answers = Vec::new();
        settings.answers(
            &mut answers,
            |serial, query, result| Event::Failed {
                message: format!("{serial} {query} {result:?}"),
            },
            || "changed".into(),
            || "unconfirmed".into(),
        );
        answers
    };
    let failed = |message: &str| Event::Failed {
        message: message.into(),
    };
    for then in [Then::Stays, Then::Leaves, Then::Unplugs] {
        let mut settings = Requests::<u8>::default();
        let request = settings
            .request(1, found("one"), 7, Operation::Write, String::new)
            .unwrap()
            .unwrap();
        let written = Arc::clone(&request.written);
        let (finish, finished) = std::sync::mpsc::channel();
        request
            .spawn(move |_, _| {
                finished.recv().unwrap();
                Ok(5)
            })
            .unwrap();
        assert!(told(&mut settings).is_empty());
        written.store(true, Ordering::Relaxed);
        let last = match then {
            Then::Stays => {
                let serial = "one".into();
                let early = Event::SettingsWritten { serial, query: 7 };
                assert_eq!(told(&mut settings), [(1, early)]);
                (1, failed("one 7 Ok(5)"))
            }
            Then::Leaves => {
                settings.left(1);
                (NOBODY, failed("one 0 Ok(5)"))
            }
            Then::Unplugs => {
                settings.look::<Status>(&[]);
                (1, failed("one 7 Err(\"unconfirmed\")"))
            }
        };
        assert!(told(&mut settings).is_empty());
        for operation in [Operation::Read, Operation::Write] {
            let next = settings.request(1, found("one"), 8, operation, || "busy".into());
            assert_eq!(next.err().as_deref(), Some("busy"));
        }
        finish.send(()).unwrap();
        while !settings.jobs["one"].worker.as_ref().unwrap().is_finished() {
            std::thread::yield_now();
        }
        assert_eq!(told(&mut settings), [last]);
    }
}
