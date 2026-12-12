use std::io;
use std::net::{Ipv4Addr, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd};
use std::time::{Duration, Instant};

use super::{ApiWanted, near};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
const SERVICE: &str = "_coldplate._tcp.local";

fn socket(address: Ipv4Addr) -> io::Result<UdpSocket> {
    // SAFETY: socket returns a fresh descriptor on success, owned by the UdpSocket from then on.
    let fd = unsafe {
        libc::socket(
            libc::AF_INET,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is a new UDP socket and has no other owner.
    let socket = unsafe { UdpSocket::from_raw_fd(fd) };
    let option = |level, key, value: u32| -> io::Result<()> {
        // SAFETY: all options here take four bytes. setsockopt copies them during the call.
        let result = unsafe {
            libc::setsockopt(socket.as_raw_fd(), level, key, (&raw const value).cast(), 4)
        };
        if result != 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    option(libc::SOL_SOCKET, libc::SO_REUSEADDR, 1)?;
    option(libc::IPPROTO_IP, libc::IP_MULTICAST_ALL, 0)?;
    option(
        libc::IPPROTO_IP,
        libc::IP_MULTICAST_IF,
        u32::from_ne_bytes(address.octets()),
    )?;
    let local = libc::sockaddr_in {
        sin_family: libc::AF_INET as _,
        sin_port: PORT.to_be(),
        sin_addr: libc::in_addr {
            s_addr: u32::from_ne_bytes(GROUP.octets()),
        },
        sin_zero: [0; 8],
    };
    // SAFETY: local is an IPv4 address and bind reads only its stated length.
    if unsafe {
        libc::bind(
            fd,
            (&raw const local).cast(),
            size_of::<libc::sockaddr_in>() as _,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    socket.set_multicast_ttl_v4(255)?;
    socket.join_multicast_v4(&GROUP, &address)?;
    Ok(socket)
}

fn name(dns: &mut Vec<u8>, text: &str) {
    for part in text.split('.') {
        dns.push(part.len() as u8);
        dns.extend(part.as_bytes());
    }
    dns.push(0);
}

fn response(id: &str, port: u16, address: Ipv4Addr, ttl: u32) -> Vec<u8> {
    let host = format!("coldplate-{id}.local");
    let instance = format!("Coldplate-{id}.{SERVICE}");
    let mut dns = vec![0, 0, 132, 0, 0, 0, 0, 4, 0, 0, 0, 0];
    let mut record = |owner: &str, kind: u16, data: &[u8]| {
        name(&mut dns, owner);
        dns.extend(kind.to_be_bytes());
        dns.extend(if kind == 12 { [0, 1] } else { [128, 1] });
        dns.extend(ttl.to_be_bytes());
        dns.extend((data.len() as u16).to_be_bytes());
        dns.extend(data);
    };
    let mut ptr = Vec::new();
    name(&mut ptr, &instance);
    record(SERVICE, 12, &ptr);
    let mut srv = vec![0, 0, 0, 0];
    srv.extend(port.to_be_bytes());
    name(&mut srv, &host);
    record(&instance, 33, &srv);
    let text = format!("id={id}");
    let mut txt = vec![text.len() as u8];
    txt.extend(text.as_bytes());
    txt.extend(b"\x05api=1");
    record(&instance, 16, &txt);
    record(&host, 1, &address.octets());
    dns
}

fn requested(bytes: &[u8], id: &str) -> Option<bool> {
    let head = bytes.get(..12)?;
    if head[2] & 0xf8 != 0 {
        return None;
    }
    let mut at = 12;
    for _ in 0..u16::from_be_bytes([head[4], head[5]]).min(32) {
        let start = at;
        loop {
            let length = usize::from(*bytes.get(at)?);
            if length > 63 || at - start > 255 {
                return None;
            }
            at += 1 + length;
            if length == 0 {
                break;
            }
        }
        let query = bytes.get(start..at)?;
        let fields = bytes.get(at..at + 4)?;
        at += 4;
        if fields[2] & 127 != 0 || fields[3] != 1 {
            continue;
        }
        for owner in [
            SERVICE.to_string(),
            format!("Coldplate-{id}.{SERVICE}"),
            format!("coldplate-{id}.local"),
        ] {
            let mut wire = Vec::new();
            name(&mut wire, &owner);
            if wire.eq_ignore_ascii_case(query) {
                return Some(true);
            }
        }
    }
    Some(false)
}

pub(super) struct Discovery {
    socket: UdpSocket,
    address: Ipv4Addr,
    port: u16,
    id: String,
    next: Instant,
    repeat: bool,
}

fn local(address: Ipv4Addr) -> Option<near::Interface> {
    let own = near::interfaces();
    if near::public(&own)
        || !address.is_private()
        || super::lan_addresses().first()?.parse::<Ipv4Addr>().ok()? != address
    {
        return None;
    }
    own.into_iter()
        .find(|item| item.ethernet && item.address == address)
}

impl Discovery {
    pub(super) fn follow(
        slot: &mut Option<Self>,
        api: &ApiWanted,
        address: Option<Ipv4Addr>,
        port: u16,
        now: Instant,
    ) -> io::Result<()> {
        let Some(address) = address.filter(|_| {
            api.on
                && api.access.announce
                && api.key.is_some()
                && api.instance.len() == 12
                && api.instance.bytes().all(|b| b.is_ascii_hexdigit())
        }) else {
            *slot = None;
            return Ok(());
        };
        if slot
            .as_ref()
            .is_none_or(|d| d.address != address || d.port != port || d.id != api.instance)
        {
            *slot = None;
            if local(address).is_none() {
                return Ok(());
            }
            *slot = Some(Self {
                socket: socket(address)?,
                address,
                port,
                id: api.instance.clone(),
                next: now,
                repeat: true,
            });
            if let Some(d) = slot {
                d.send(now)?;
            }
        }
        if let Some(d) = slot
            && now >= d.next
        {
            let mut bytes = [0u8; 1500];
            let mut reply = d.repeat;
            for _ in 0..16 {
                let Ok((n, peer)) = d.socket.recv_from(&mut bytes) else {
                    break;
                };
                if peer.port() == PORT
                    && requested(&bytes[..n], &d.id) == Some(true)
                    && let Some(own) = local(address)
                    && near::api_near(peer.ip(), false, &[own])
                {
                    reply = true;
                    break;
                }
            }
            if reply {
                d.repeat = false;
                d.send(now)?;
            }
        }
        Ok(())
    }

    fn send(&mut self, now: Instant) -> io::Result<()> {
        self.next = now + Duration::from_secs(1);
        if local(self.address).is_some() {
            self.socket.send_to(
                &response(&self.id, self.port, self.address, 120),
                (GROUP, PORT),
            )?;
        }
        Ok(())
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if local(self.address).is_some() {
            let _ = self.socket.send_to(
                &response(&self.id, self.port, self.address, 0),
                (GROUP, PORT),
            );
        }
    }
}
