use coldplate_ipc::i18n::{tr, tr_static, trf};
use coldplate_ipc::play::{MAIL_PORT, MQTT_PORT, MQTT_TEST_TOPIC};
use coldplate_ipc::{AccountKind, MailAccount, MqttAccount, Request, Security};

use super::super::play::Tested;
use super::super::props::{
    button_row, buttons_row, heading_row, note_row, number_row, picker_row, refusing, switch_row,
    text_row, with_help,
};
use super::super::{Awaiting, Controller, sync_props};
use crate::PropRow;

impl Controller {
    pub(in crate::controller) fn refresh_accounts(&mut self) {
        let accounts = &self.play.accounts;
        let mut rows = Vec::new();
        let tested = |rows: &mut Vec<PropRow>, kind: AccountKind, name: &str| {
            if let Some(outcome) = self.play.account_tests.get(&(kind, name.to_string())) {
                rows.push(note_row(&outcome.text()));
            }
        };
        let port_row = |key: &str, port: u16| {
            with_help(
                refusing(number_row(
                    key,
                    &tr("Port"),
                    f64::from(port),
                    1,
                    0,
                    (0.0, 65_535.0),
                )),
                &tr("0 uses the usual port."),
            )
        };
        let password_rows = |rows: &mut Vec<PropRow>, key: &str, user: &str, forgotten: bool| {
            rows.push(text_row(key, &tr("New password"), ""));
            rows.push(note_row(&match (forgotten, user.is_empty()) {
                (false, _) => tr("Leave empty to keep the saved password."),
                (true, false) => tr(
                    "The saved password was removed because the server or the user name changed. Enter it again. \
                     Until then, messages through this account can fail.",
                ),
                (true, true) => tr(
                    "The saved password was removed because the server or the user name changed. If the server \
                     asks for one, enter the user name and the password.",
                ),
            }));
        };
        for (index, account) in accounts.mail.iter().enumerate() {
            let key = |what: &str| format!("mail{index}-{what}");
            // i18n: {0} is the name the user gave the account
            rows.push(heading_row(&trf("E-Mail Account: {0}", &[&account.name])));
            rows.push(text_row(&key("name"), &tr("Name"), &account.name));
            rows.push(text_row(&key("server"), &tr("Server"), &account.server));
            rows.push(port_row(&key("port"), account.port));
            let connections = Security::ALL.map(|security| match security {
                // i18n: how the connection to a mail server is protected: as the port and the server allow
                Security::Automatic => tr_static("Automatic"),
                Security::Tls => tr_static("Protected (TLS)"),
                Security::StartTls => tr_static("Protected once agreed (STARTTLS)"),
                Security::None => tr_static("Not protected"),
            });
            rows.push(picker_row(
                &key("security"),
                &tr("Connection"),
                &connections,
                Security::ALL
                    .iter()
                    .position(|known| *known == account.security)
                    .unwrap_or(0),
            ));
            if account.security == Security::Automatic {
                rows.push(note_row(&tr(
                    "Uses TLS when the server offers it. Without TLS, the password is sent only to a server \
                     on this computer.",
                )));
            }
            rows.push(text_row(&key("user"), &tr("User name"), &account.user));
            password_rows(
                &mut rows,
                &key("password"),
                &account.user,
                account.password_forgotten,
            );
            rows.push(text_row(
                &key("sender-name"),
                // i18n: the name e-mails are sent under, beside the sender address
                &tr("Sender name"),
                account.name_shown(),
            ));
            rows.push(text_row(
                &key("from"),
                &tr("Sender address"),
                account.address(),
            ));
            rows.push(buttons_row(
                &key("act"),
                // i18n: a button; the e-mail goes to the account's own sender address
                &[&tr("Send a Test E-Mail"), &tr("Remove This Account")],
            ));
            tested(&mut rows, AccountKind::Mail, &account.name);
        }
        rows.push(heading_row(""));
        rows.push(button_row("mail-add", &tr("Add an E-Mail Account")));
        for (index, account) in accounts.mqtt.iter().enumerate() {
            let key = |what: &str| format!("mqtt{index}-{what}");
            // i18n: {0} is the name the user gave the account
            rows.push(heading_row(&trf("MQTT Account: {0}", &[&account.name])));
            rows.push(text_row(&key("name"), &tr("Name"), &account.name));
            rows.push(text_row(&key("server"), &tr("Server"), &account.server));
            rows.push(port_row(&key("port"), account.port));
            rows.push(switch_row(
                &key("tls"),
                &tr("Protected connection (TLS)"),
                account.tls,
            ));
            rows.push(text_row(&key("user"), &tr("User name"), &account.user));
            password_rows(
                &mut rows,
                &key("password"),
                &account.user,
                account.password_forgotten,
            );
            // i18n: a button; {0} is the topic the test message is published under
            let test = trf(
                "Send a Test Message to \u{201c}{0}\u{201d}",
                &[&MQTT_TEST_TOPIC],
            );
            rows.push(buttons_row(
                &key("act"),
                &[&test, &tr("Remove This Account")],
            ));
            tested(&mut rows, AccountKind::Mqtt, &account.name);
        }
        rows.push(heading_row(""));
        rows.push(button_row("mqtt-add", &tr("Add an MQTT Account")));
        sync_props(&self.play.account_settings, rows);
    }

    fn test_account(&mut self, kind: AccountKind, name: String) {
        self.play
            .account_tests
            .insert((kind, name.clone()), Tested::Sending);
        self.send(
            Request::TestAccount {
                kind,
                name: name.clone(),
            },
            Awaiting::AccountTest(kind, name),
        );
        self.refresh_accounts();
    }

    pub(in crate::controller) fn account_test_refused(
        &mut self,
        kind: AccountKind,
        name: String,
        message: String,
    ) {
        let key = (kind, name);
        if self.play.account_tests.get(&key) == Some(&Tested::Sending) {
            self.play.account_tests.insert(key, Tested::Failed(message));
            self.refresh_accounts();
        }
    }

    pub(in crate::controller) fn account_tested(
        &mut self,
        kind: AccountKind,
        name: String,
        problem: Option<String>,
    ) {
        let outcome = match problem {
            None => Tested::Sent,
            Some(problem) => Tested::Failed(problem),
        };
        self.play.account_tests.insert((kind, name), outcome);
        self.refresh_accounts();
    }

    pub(in crate::controller) fn set_account_setting(&mut self, key: &str, text: &str) {
        let test = |prefix: &str, names: Vec<&String>| {
            let index: usize = key
                .strip_prefix(prefix)?
                .strip_suffix("-act")
                .filter(|_| text == "0")?
                .parse()
                .ok()?;
            names.get(index).map(|name| (*name).clone())
        };
        let accounts = &self.play.accounts;
        if let Some(name) = test("mail", accounts.mail.iter().map(|a| &a.name).collect()) {
            self.test_account(AccountKind::Mail, name);
            return;
        }
        if let Some(name) = test("mqtt", accounts.mqtt.iter().map(|a| &a.name).collect()) {
            self.test_account(AccountKind::Mqtt, name);
            return;
        }
        let accounts = &mut self.play.accounts;
        let line = |text: &str| text.trim().chars().take(200).collect::<String>();
        let named = |text: &str, taken: Vec<&str>| {
            let name: String = text.trim().chars().take(40).collect();
            (!name.is_empty() && !taken.contains(&name.as_str())).then_some(name)
        };
        if key == "mail-add" {
            let name = accounts.unused_name(AccountKind::Mail, &self.play.actions);
            accounts.mail.push(MailAccount {
                name,
                port: MAIL_PORT,
                security: Security::Automatic,
                ..MailAccount::default()
            });
        } else if key == "mqtt-add" {
            let name = accounts.unused_name(AccountKind::Mqtt, &self.play.actions);
            accounts.mqtt.push(MqttAccount {
                name,
                port: MQTT_PORT,
                ..MqttAccount::default()
            });
        } else if let Some((index, what)) = key
            .strip_prefix("mail")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        {
            if index >= accounts.mail.len() {
                return;
            }
            if what == "act" {
                accounts.mail.remove(index);
            } else {
                let taken: Vec<&str> = accounts
                    .mail
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, account)| account.name.as_str())
                    .collect();
                let new_name = named(text, taken);
                let account = &mut accounts.mail[index];
                match what {
                    "name" => match new_name {
                        Some(name) => account.name = name,
                        None => return,
                    },
                    "server" => account.server = line(text),
                    "port" => {
                        account.port = text
                            .parse::<f64>()
                            .map_or(account.port, |port| port.clamp(0.0, 65_535.0) as u16)
                    }
                    "security" => {
                        match text
                            .parse::<usize>()
                            .ok()
                            .and_then(|at| Security::ALL.get(at))
                        {
                            Some(security) => account.security = *security,
                            None => return,
                        }
                    }
                    "user" => account.user = line(text),
                    "password" => {
                        if text.is_empty() {
                            return;
                        }
                        account.password = text.chars().take(200).collect();
                    }
                    "sender-name" => {
                        account.from = account.address().to_string();
                        account.sender_name = line(text);
                    }
                    "from" => {
                        if account.sender_name.is_empty() {
                            account.sender_name = account.name_shown().to_string();
                        }
                        account.from = line(text);
                    }
                    _ => return,
                }
            }
        } else if let Some((index, what)) = key
            .strip_prefix("mqtt")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(index, what)| Some((index.parse::<usize>().ok()?, what)))
        {
            if index >= accounts.mqtt.len() {
                return;
            }
            if what == "act" {
                accounts.mqtt.remove(index);
            } else {
                let taken: Vec<&str> = accounts
                    .mqtt
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, account)| account.name.as_str())
                    .collect();
                let new_name = named(text, taken);
                let account = &mut accounts.mqtt[index];
                match what {
                    "name" => match new_name {
                        Some(name) => account.name = name,
                        None => return,
                    },
                    "server" => account.server = line(text),
                    "port" => {
                        account.port = text
                            .parse::<f64>()
                            .map_or(account.port, |port| port.clamp(0.0, 65_535.0) as u16)
                    }
                    "tls" => account.tls = text == "1",
                    "user" => account.user = line(text),
                    "password" => {
                        if text.is_empty() {
                            return;
                        }
                        account.password = text.chars().take(200).collect();
                    }
                    _ => return,
                }
            }
        } else {
            return;
        }
        let accounts = self.play.accounts.clone();
        self.send(Request::SetAccounts { accounts }, Awaiting::Play);
        self.play.accounts = self.play.accounts.without_passwords();
        self.refresh_accounts();
    }
}
