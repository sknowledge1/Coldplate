use std::io;
use std::mem::size_of;

const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;
const NL80211_CMD_GET_STATION: u8 = 17;
const NL80211_ATTR_IFINDEX: u16 = 3;
const NL80211_ATTR_STA_INFO: u16 = 21;
const STA_INFO_TX_BITRATE: u16 = 8;
const STA_INFO_RX_BITRATE: u16 = 14;
const RATE_INFO_BITRATE: u16 = 1;
const RATE_INFO_BITRATE32: u16 = 5;

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_DUMP: u16 = 0x300;
const NLA_TYPE_MASK: u16 = 0x3FFF;
const HEADER: usize = 16;
const GENL_HEADER: usize = 4;

fn align(length: usize) -> usize {
    (length + 3) & !3
}

fn attributes(mut bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut found = Vec::new();
    while bytes.len() >= 4 {
        let length = usize::from(u16::from_ne_bytes([bytes[0], bytes[1]]));
        let kind = u16::from_ne_bytes([bytes[2], bytes[3]]) & NLA_TYPE_MASK;
        if length < 4 || length > bytes.len() {
            break;
        }
        found.push((kind, &bytes[4..length]));
        bytes = &bytes[align(length).min(bytes.len())..];
    }
    found
}

fn attribute(bytes: &[u8], wanted: u16) -> Option<&[u8]> {
    attributes(bytes)
        .into_iter()
        .find_map(|(kind, value)| (kind == wanted).then_some(value))
}

fn bitrate(rate: &[u8]) -> Option<f64> {
    let hundreds_of_kilobits = match attribute(rate, RATE_INFO_BITRATE32) {
        Some(value) => u32::from_ne_bytes(value.get(..4)?.try_into().ok()?),
        None => u32::from(u16::from_ne_bytes(
            attribute(rate, RATE_INFO_BITRATE)?
                .get(..2)?
                .try_into()
                .ok()?,
        )),
    };
    (hundreds_of_kilobits > 0).then(|| f64::from(hundreds_of_kilobits) / 10.0)
}

pub fn station_speed(attributes_of_station: &[u8]) -> Option<f64> {
    let info = attribute(attributes_of_station, NL80211_ATTR_STA_INFO)?;
    attribute(info, STA_INFO_TX_BITRATE)
        .and_then(bitrate)
        .or_else(|| attribute(info, STA_INFO_RX_BITRATE).and_then(bitrate))
}

fn message(
    kind: u16,
    flags: u16,
    command: u8,
    version: u8,
    attributes: &[(u16, &[u8])],
) -> Vec<u8> {
    let mut body = vec![command, version, 0, 0];
    for (kind, value) in attributes {
        let length = 4 + value.len();
        body.extend_from_slice(&(length as u16).to_ne_bytes());
        body.extend_from_slice(&kind.to_ne_bytes());
        body.extend_from_slice(value);
        body.resize(align(body.len()), 0);
    }
    let mut message = Vec::with_capacity(HEADER + body.len());
    message.extend_from_slice(&((HEADER + body.len()) as u32).to_ne_bytes());
    message.extend_from_slice(&kind.to_ne_bytes());
    message.extend_from_slice(&(flags | NLM_F_REQUEST).to_ne_bytes());
    message.extend_from_slice(&1u32.to_ne_bytes());
    message.extend_from_slice(&0u32.to_ne_bytes());
    message.extend_from_slice(&body);
    message
}

fn messages(mut bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut found = Vec::new();
    while bytes.len() >= HEADER {
        let length = u32::from_ne_bytes(bytes[0..4].try_into().expect("four bytes")) as usize;
        let kind = u16::from_ne_bytes([bytes[4], bytes[5]]);
        if length < HEADER || length > bytes.len() {
            break;
        }
        found.push((kind, &bytes[HEADER..length]));
        bytes = &bytes[align(length).min(bytes.len())..];
    }
    found
}

struct Socket(libc::c_int);

impl Socket {
    fn open() -> io::Result<Self> {
        // SAFETY: plain system calls on a socket this value owns; the
        // address handed to `bind` is a valid `sockaddr_nl` for its size.
        unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                libc::NETLINK_GENERIC,
            );
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let socket = Self(fd);
            let timeout = libc::timeval {
                tv_sec: 0,
                tv_usec: 200_000,
            };
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                (&raw const timeout).cast(),
                size_of::<libc::timeval>() as libc::socklen_t,
            );
            let mut address: libc::sockaddr_nl = std::mem::zeroed();
            address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            if libc::bind(
                fd,
                (&raw const address).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(socket)
        }
    }

    fn send(&self, message: &[u8]) -> io::Result<()> {
        // SAFETY: the buffer is valid for its length.
        let sent = unsafe { libc::send(self.0, message.as_ptr().cast(), message.len(), 0) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn receive(&self, buffer: &mut [u8]) -> io::Result<usize> {
        // SAFETY: the buffer is valid for its length.
        let got = unsafe { libc::recv(self.0, buffer.as_mut_ptr().cast(), buffer.len(), 0) };
        if got < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(got as usize)
    }

    fn ask(&self, request: &[u8], dump: bool, mut each: impl FnMut(&[u8])) -> io::Result<()> {
        self.send(request)?;
        let mut buffer = vec![0u8; 32 * 1024];
        loop {
            let got = self.receive(&mut buffer)?;
            for (kind, body) in messages(&buffer[..got]) {
                match kind {
                    NLMSG_DONE => return Ok(()),
                    NLMSG_ERROR => {
                        let code = body
                            .get(..4)
                            .map_or(0, |code| i32::from_ne_bytes(code.try_into().expect("four")));
                        if code == 0 {
                            return Ok(());
                        }
                        return Err(io::Error::from_raw_os_error(-code));
                    }
                    _ => {
                        if let Some(attributes) = body.get(GENL_HEADER..) {
                            each(attributes);
                        }
                        if !dump {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the descriptor is this value's and closed once.
        unsafe { libc::close(self.0) };
    }
}

pub fn speed(interface_index: u32) -> io::Result<f64> {
    let socket = Socket::open()?;
    let mut family = None;
    socket.ask(
        &message(
            GENL_ID_CTRL,
            0,
            CTRL_CMD_GETFAMILY,
            1,
            &[(CTRL_ATTR_FAMILY_NAME, b"nl80211\0")],
        ),
        false,
        |attributes| {
            family = attribute(attributes, CTRL_ATTR_FAMILY_ID)
                .and_then(|id| Some(u16::from_ne_bytes(id.get(..2)?.try_into().ok()?)));
        },
    )?;
    let family = family.ok_or_else(|| io::Error::other("the kernel has no nl80211"))?;
    let mut speed = None;
    socket.ask(
        &message(
            family,
            NLM_F_DUMP,
            NL80211_CMD_GET_STATION,
            0,
            &[(NL80211_ATTR_IFINDEX, &interface_index.to_ne_bytes())],
        ),
        true,
        |attributes| speed = speed.or_else(|| station_speed(attributes)),
    )?;
    speed.ok_or_else(|| io::Error::other("the Wi-Fi connection is not connected"))
}
