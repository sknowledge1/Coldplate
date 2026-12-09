use std::io::{Read, Write};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::play::split_address;
use coldplate_ipc::{MailAccount, Security};

use crate::net::{self, Connection};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mail {
    pub to: String,
    pub to_name: String,
    pub subject: String,
    pub text: String,
}

fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = u32::from(chunk[0]) << 16
            | u32::from(chunk.get(1).copied().unwrap_or(0)) << 8
            | u32::from(chunk.get(2).copied().unwrap_or(0));
        for position in 0..4 {
            if position <= chunk.len() {
                text.push(ALPHABET[(group >> (18 - 6 * position) & 0x3F) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

const MOST_ANSWER: usize = 64 * 1024;

fn answer(stream: &mut impl Read) -> Result<(u16, Vec<String>), String> {
    let mut lines = Vec::new();
    let mut read = 0;
    loop {
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            read += 1;
            match stream.read(&mut byte) {
                // i18n: what went wrong with sending an e-mail
                Ok(0) => return Err(tr("the server hung up")),
                Ok(_) if byte[0] == b'\n' => break,
                Ok(_) => line.push(byte[0]),
                Err(error) => return Err(error.to_string()),
            }
            if line.len() > 2000 || read > MOST_ANSWER {
                // i18n: what went wrong with sending an e-mail; SMTP is the language of mail servers
                return Err(tr("the server does not speak SMTP"));
            }
        }
        let line = String::from_utf8_lossy(&line).trim_end().to_string();
        let code: u16 = line
            .get(..3)
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| tr("the server does not speak SMTP"))?;
        let more = line.as_bytes().get(3) == Some(&b'-');
        lines.push(line.get(4..).unwrap_or("").to_string());
        if !more {
            return Ok((code, lines));
        }
    }
}

fn refusal(code: u16, lines: &[String]) -> String {
    // i18n: what went wrong with sending an e-mail; {0} is the server's own answer, a number and words in its language
    trf(
        "the server said: {0}",
        &[&format!("{code} {}", lines.join(" ")).trim_end()],
    )
}

fn asked(
    stream: &mut (impl Read + Write),
    line: &str,
    expected: u16,
    holds_secret: bool,
) -> Result<Vec<String>, String> {
    stream
        .write_all(format!("{line}\r\n").as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|error| error.to_string())?;
    let (code, lines) = answer(stream)?;
    if code / 100 == expected {
        Ok(lines)
    } else if holds_secret {
        Err(refusal(code, &[]))
    } else {
        Err(refusal(code, &lines))
    }
}

fn command(
    stream: &mut (impl Read + Write),
    line: &str,
    expected: u16,
) -> Result<Vec<String>, String> {
    asked(stream, line, expected, false)
}

fn secret_command(
    stream: &mut (impl Read + Write),
    line: &str,
    expected: u16,
) -> Result<Vec<String>, String> {
    asked(stream, line, expected, true)
}

fn offers(abilities: &[String], ability: &str) -> bool {
    abilities.iter().any(|line| {
        line.split(' ')
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case(ability))
    })
}

fn encoded_words(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let mut parts: Vec<String> = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    let flush = |run: &mut Vec<&str>, parts: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        let joined = run.join(" ");
        let mut piece = String::new();
        for c in joined.chars() {
            if piece.len() + c.len_utf8() > 45 {
                parts.push(format!("=?utf-8?b?{}?=", base64(piece.as_bytes())));
                piece.clear();
            }
            piece.push(c);
        }
        parts.push(format!("=?utf-8?b?{}?=", base64(piece.as_bytes())));
        run.clear();
    };
    for word in words {
        if word.is_ascii() {
            flush(&mut run, &mut parts);
            parts.push(word.to_string());
        } else {
            run.push(word);
        }
    }
    flush(&mut run, &mut parts);
    parts.join(" ")
}

fn mailbox(name: &str, address: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    if name.is_empty() {
        return format!("{} <{address}>", quoted(address));
    }
    let special = name.contains(|c: char| "()<>[]:;@\\,.\"".contains(c));
    let name = match (name.is_ascii(), special) {
        (true, false) => name.to_string(),
        (true, true) => quoted(name),
        (false, true) => format!("=?utf-8?b?{}?=", base64(name.as_bytes())),
        (false, false) => encoded_words(name),
    };
    format!("{name} <{address}>")
}

fn header(name: &str, value: &str) -> String {
    let mut out = String::new();
    let mut line = format!("{name}:");
    for word in value.split(' ').filter(|word| !word.is_empty()) {
        if line.len() + 1 + word.len() > 76 && line.contains(' ') {
            out.push_str(&line);
            out.push_str("\r\n");
            line = String::new();
        }
        line.push(' ');
        line.push_str(word);
    }
    out.push_str(&line);
    out.push_str("\r\n");
    out
}

fn sound_address(address: &str) -> bool {
    address.contains('@')
        && !address.contains(|c: char| c.is_whitespace() || c.is_control() || "<>\"".contains(c))
}

pub fn recipients(mail: &Mail) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = mail
        .to
        .split([',', ';'])
        .map(split_address)
        .filter(|(_, address)| sound_address(address))
        .map(|(name, address)| (name.to_string(), address.to_string()))
        .collect();
    if let [(name, _)] = found.as_mut_slice()
        && name.is_empty()
    {
        *name = mail.to_name.trim().to_string();
    }
    found
}

fn random_text(length: usize) -> String {
    const SIGNS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut number = net::random_number();
    (0..length)
        .map(|place| {
            if place % 12 == 11 {
                number = net::random_number();
            }
            let sign = SIGNS[(number % 36) as usize] as char;
            number /= 36;
            sign
        })
        .collect()
}

pub fn message_id(host: &str) -> String {
    format!(
        "<{}.{}@{}>",
        random_text(12),
        random_text(13),
        host.to_ascii_lowercase()
    )
}

pub fn message(
    account: &MailAccount,
    mail: &Mail,
    date: &str,
    id: &str,
    eight_bit: bool,
) -> String {
    let from = mailbox(account.name_shown(), account.address());
    let to: Vec<String> = recipients(mail)
        .iter()
        .map(|(name, address)| mailbox(name, address))
        .collect();
    let mut body = String::new();
    for line in mail.text.lines() {
        body.push_str(line);
        body.push_str("\r\n");
    }
    let mut message = String::new();
    message.push_str(&header("From", &from));
    message.push_str(&header("Date", date));
    message.push_str(&header("Subject", &encoded_words(&mail.subject)));
    message.push_str(&header("Message-Id", id));
    message.push_str(&header("To", &to.join(", ")));
    message.push_str(&header("Sender", &from));
    message.push_str("MIME-Version: 1.0\r\n");
    message.push_str("Content-Type: text/plain; charset=utf-8\r\n");
    if body.is_ascii() {
        message.push_str("\r\n");
        message.push_str(&body);
    } else if eight_bit {
        message.push_str("Content-Transfer-Encoding: 8bit\r\n\r\n");
        message.push_str(&body);
    } else {
        message.push_str("Content-Transfer-Encoding: base64\r\n\r\n");
        let encoded = base64(body.as_bytes());
        for line in encoded.as_bytes().chunks(76) {
            message.push_str(&String::from_utf8_lossy(line));
            message.push_str("\r\n");
        }
    }
    message
}

pub fn host_name() -> String {
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name = name.trim();
    let usable = !name.is_empty()
        && name.len() <= 253
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    if usable {
        name.to_string()
    } else {
        "localhost".to_string()
    }
}

pub fn greet(stream: &mut (impl Read + Write), host: &str) -> Result<Vec<String>, String> {
    command(stream, &format!("EHLO {host}"), 2)
}

fn on_this_computer(server: &str) -> bool {
    let server = server.trim().trim_start_matches('[').trim_end_matches(']');
    server.eq_ignore_ascii_case("localhost") || server == "127.0.0.1" || server == "::1"
}

pub struct Line<'a> {
    pub protected: bool,
    pub host: &'a str,
}

pub fn deliver(
    stream: &mut (impl Read + Write),
    abilities: &[String],
    line: &Line,
    account: &MailAccount,
    mail: &Mail,
) -> Result<(), String> {
    let to = recipients(mail);
    if to.is_empty() {
        // i18n: what went wrong with sending an e-mail
        return Err(tr("there is no address to send to"));
    }
    let from = account.address();
    if !sound_address(from) {
        // i18n: what went wrong with sending an e-mail
        return Err(tr("the account has no sender address"));
    }
    if !account.user.is_empty() {
        if !line.protected
            && account.security == Security::Automatic
            && !on_this_computer(&account.server)
        {
            // i18n: what went wrong with sending an e-mail; "Not protected" is one of the choices of the account's Connection
            return Err(tr(
                "the server offers no protection; choose Not protected to send the password in the clear",
            ));
        }
        let methods = abilities
            .iter()
            .find_map(|ability| {
                let (word, methods) = ability.split_once(' ')?;
                word.eq_ignore_ascii_case("AUTH").then_some(methods)
            })
            .unwrap_or("PLAIN");
        if methods
            .split(' ')
            .any(|method| method.eq_ignore_ascii_case("PLAIN"))
        {
            let secret = format!("\0{}\0{}", account.user, account.password);
            secret_command(
                stream,
                &format!("AUTH PLAIN {}", base64(secret.as_bytes())),
                2,
            )
        } else {
            command(stream, "AUTH LOGIN", 3)?;
            secret_command(stream, &base64(account.user.as_bytes()), 3)?;
            secret_command(stream, &base64(account.password.as_bytes()), 2)
        }
        // i18n: what went wrong with sending an e-mail; {0} says why
        .map_err(|error| trf("logging in failed; {0}", &[&error]))?;
    }
    let date = chrono::Local::now().to_rfc2822();
    let eight_bit = offers(abilities, "8BITMIME");
    let message = message(account, mail, &date, &message_id(line.host), eight_bit);
    let envelope = if eight_bit && !message.is_ascii() {
        format!("MAIL FROM:<{from}> BODY=8BITMIME")
    } else {
        format!("MAIL FROM:<{from}>")
    };
    command(stream, &envelope, 2)?;
    for (_, address) in &to {
        command(stream, &format!("RCPT TO:<{address}>"), 2)?;
    }
    command(stream, "DATA", 3)?;
    let mut data = String::with_capacity(message.len() + 8);
    for line in message.split_inclusive("\r\n") {
        if line.starts_with('.') {
            data.push('.');
        }
        data.push_str(line);
    }
    command(stream, &format!("{data}."), 2)?;
    let _ = command(stream, "QUIT", 2);
    Ok(())
}

pub fn port_of(account: &MailAccount) -> u16 {
    match (account.port, account.security) {
        (0, Security::Automatic | Security::Tls) => 465,
        (0, Security::StartTls) => 587,
        (0, Security::None) => 25,
        (port, _) => port,
    }
}

pub fn send(account: &MailAccount, mail: &Mail) -> Result<(), String> {
    if account.server.trim().is_empty() {
        // i18n: what went wrong with sending an e-mail
        return Err(tr("the account has no server"));
    }
    let port = port_of(account);
    let first_byte = match account.security {
        Security::Tls => true,
        Security::Automatic => port == 465,
        Security::StartTls | Security::None => false,
    };
    let io = |error: std::io::Error| error.to_string();
    let server = account.server.trim();
    let mut connection = Connection::open(server, port).map_err(io)?;
    if first_byte {
        connection = connection.protect(server).map_err(io)?;
    }
    let (code, lines) = answer(&mut connection)?;
    if code / 100 != 2 {
        return Err(refusal(code, &lines));
    }
    let host = host_name();
    let mut abilities = greet(&mut connection, &host)?;
    let agree = match account.security {
        Security::StartTls => true,
        Security::Automatic => !first_byte && offers(&abilities, "STARTTLS"),
        Security::Tls | Security::None => false,
    };
    if agree {
        command(&mut connection, "STARTTLS", 2)?;
        connection = connection.protect(server).map_err(io)?;
        abilities = greet(&mut connection, &host)?;
    }
    let line = Line {
        protected: first_byte || agree,
        host: &host,
    };
    deliver(&mut connection, &abilities, &line, account, mail)
}
