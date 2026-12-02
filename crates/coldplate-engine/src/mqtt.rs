use std::fmt::Write as _;
use std::io::{self, Read, Write};

use coldplate_ipc::MqttAccount;
use coldplate_ipc::i18n::{tr, trf};

use crate::net::{self, Connection};

const KEEP_ALIVE: u16 = 15;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub topic: String,
    pub payload: String,
    pub retain: bool,
}

fn length(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value % 128) as u8;
        value /= 128;
        if value > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn text(text: &str, out: &mut Vec<u8>) {
    let bytes = &text.as_bytes()[..text.len().min(usize::from(u16::MAX))];
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut packet = vec![kind];
    length(body.len(), &mut packet);
    packet.extend_from_slice(body);
    packet
}

fn hello(client: &str, user: &str, password: &str) -> Vec<u8> {
    let mut body = Vec::new();
    text("MQTT", &mut body);
    body.push(4);
    let mut flags = 0x02;
    if !user.is_empty() {
        flags |= 0x80;
        if !password.is_empty() {
            flags |= 0x40;
        }
    }
    body.push(flags);
    body.extend_from_slice(&KEEP_ALIVE.to_be_bytes());
    text(client, &mut body);
    if !user.is_empty() {
        text(user, &mut body);
        if !password.is_empty() {
            text(password, &mut body);
        }
    }
    packet(0x10, &body)
}

fn publication(message: &Message) -> Vec<u8> {
    let mut body = Vec::new();
    text(&message.topic, &mut body);
    body.extend_from_slice(message.payload.as_bytes());
    packet(0x30 | u8::from(message.retain), &body)
}

pub fn client_id() -> String {
    let number = net::random_number();
    format!(
        "coldplate_client_{:05}_{:05}",
        number % 100_000,
        number / 100_000 % 100_000
    )
}

pub fn talk(
    stream: &mut (impl Read + Write),
    client: &str,
    account: &MqttAccount,
    message: &Message,
) -> Result<(), String> {
    let io = |error: io::Error| error.to_string();
    stream
        .write_all(&hello(client, &account.user, &account.password))
        .map_err(io)?;
    stream.flush().map_err(io)?;
    let mut answer = [0u8; 4];
    stream.read_exact(&mut answer).map_err(io)?;
    if answer[0] != 0x20 || answer[1] != 2 {
        // i18n: what went wrong with publishing an MQTT message
        return Err(tr("the server did not answer like an MQTT server"));
    }
    match answer[3] {
        0 => {}
        // i18n: what went wrong with publishing an MQTT message
        4 | 5 => return Err(tr("the server refused the user name or password")),
        code => {
            // i18n: what went wrong with publishing an MQTT message; {0} is the number the server gave
            return Err(trf(
                "the server refused the connection (code {0})",
                &[&code],
            ));
        }
    }
    stream.write_all(&publication(message)).map_err(io)?;
    stream.write_all(&[0xE0, 0x00]).map_err(io)?;
    stream.flush().map_err(io)
}

pub fn port_of(account: &MqttAccount) -> u16 {
    match account.port {
        0 if account.tls => 8883,
        0 => 1883,
        port => port,
    }
}

pub fn publish(account: &MqttAccount, message: &Message) -> Result<(), String> {
    if message.topic.is_empty() || message.topic.contains(['#', '+']) {
        // i18n: what went wrong with publishing an MQTT message; # and + are signs a topic cannot hold
        return Err(tr("a message needs a topic without # or +"));
    }
    if account.server.trim().is_empty() {
        // i18n: what went wrong with publishing an MQTT message
        return Err(tr("the account has no server"));
    }
    let server = account.server.trim();
    let mut connection =
        Connection::open(server, port_of(account)).map_err(|error| error.to_string())?;
    if account.tls {
        connection = connection
            .protect(server)
            .map_err(|error| error.to_string())?;
    }
    talk(&mut connection, &client_id(), account, message)
}

fn json_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04X}");
                }
            }
        }
    }
    out.push('"');
}

#[derive(Debug, Clone, PartialEq)]
pub struct Datum {
    pub name: String,
    pub id: String,
    pub unit: String,
    pub value: Option<f64>,
}

pub fn json_payload(id: &str, topic: &str, title: &str, message: &str, data: &[Datum]) -> String {
    let mut out = String::from("{\"Id\":");
    json_text(id, &mut out);
    out.push_str(",\"Topic\":");
    json_text(topic, &mut out);
    out.push_str(",\"Title\":");
    json_text(title, &mut out);
    out.push_str(",\"Message\":");
    json_text(message, &mut out);
    out.push_str(",\"Data\":[");
    for (place, datum) in data.iter().enumerate() {
        if place > 0 {
            out.push(',');
        }
        out.push_str("{\"Name\":");
        json_text(&datum.name, &mut out);
        out.push_str(",\"Id\":");
        json_text(&datum.id, &mut out);
        out.push_str(",\"Unit\":");
        json_text(&datum.unit, &mut out);
        out.push_str(",\"Value\":");
        match datum.value.filter(|value| value.is_finite()) {
            Some(value) => {
                let _ = write!(out, "{}", (value * 100.0).round() / 100.0);
            }
            None => out.push_str("\"NaN\""),
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}
