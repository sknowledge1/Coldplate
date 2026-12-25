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

#[test]
fn an_open_web_page_sees_a_write_whose_window_closed_and_only_its_failure_is_logged() {
    let device = serde_json::from_value(serde_json::json!({
        "product": coldplate_proto::quadro::USB_PRODUCT_ID,
        "name": "QUADRO",
        "serial": "11111-11111",
        "supported": true,
    }));
    let mut hub = Hub {
        clients: HashMap::new(),
        web: Web::none(),
        web_link: None,
    };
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
