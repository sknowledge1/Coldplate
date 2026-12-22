use std::ffi::CStr;
use std::fs;
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Interface {
    pub(super) address: Ipv4Addr,
    pub(super) netmask: Ipv4Addr,
    pub(super) ethernet: bool,
    pub(super) loopback: bool,
}

struct Listed {
    name: String,
    address: Ipv4Addr,
    netmask: Ipv4Addr,
    flags: u32,
}

fn listed() -> Vec<Listed> {
    let mut found = Vec::new();
    let mut first = MaybeUninit::<*mut libc::ifaddrs>::uninit();
    // SAFETY: getifaddrs fills `first` with a list that stays valid until freeifaddrs; each node,
    // name and address is read only while it does, and a sockaddr of family AF_INET is a sockaddr_in.
    unsafe {
        if libc::getifaddrs(first.as_mut_ptr()) != 0 {
            return found;
        }
        let first = first.assume_init();
        let mut at = first;
        while !at.is_null() {
            let entry = &*at;
            at = entry.ifa_next;
            if entry.ifa_addr.is_null()
                || entry.ifa_netmask.is_null()
                || entry.ifa_name.is_null()
                || i32::from((*entry.ifa_addr).sa_family) != libc::AF_INET
            {
                continue;
            }
            let address = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
            let netmask = entry
                .ifa_netmask
                .cast::<libc::sockaddr_in>()
                .read_unaligned();
            found.push(Listed {
                name: CStr::from_ptr(entry.ifa_name)
                    .to_string_lossy()
                    .into_owned(),
                address: Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)),
                netmask: Ipv4Addr::from(u32::from_be(netmask.sin_addr.s_addr)),
                flags: entry.ifa_flags,
            });
        }
        libc::freeifaddrs(first);
    }
    found
}

fn ethernet_type(name: &str) -> bool {
    let device = name.split(':').next().unwrap_or(name);
    if device.is_empty() || device.contains('/') || device.starts_with('.') {
        return false;
    }
    fs::read_to_string(format!("/sys/class/net/{device}/type")).is_ok_and(|kind| kind.trim() == "1")
}

pub(super) fn interfaces() -> Vec<Interface> {
    let flag = |flags: u32, flag: libc::c_int| flags & flag.cast_unsigned() != 0;
    listed()
        .into_iter()
        .map(|listed| {
            let loopback = flag(listed.flags, libc::IFF_LOOPBACK) || listed.address.is_loopback();
            let ethernet = flag(listed.flags, libc::IFF_UP)
                && !loopback
                && !flag(listed.flags, libc::IFF_POINTOPOINT)
                && !flag(listed.flags, libc::IFF_NOARP)
                && ethernet_type(&listed.name);
            Interface {
                address: listed.address,
                netmask: listed.netmask,
                ethernet,
                loopback,
            }
        })
        .collect()
}

fn v4(peer: IpAddr) -> Option<Ipv4Addr> {
    match peer {
        IpAddr::V4(peer) => Some(peer),
        IpAddr::V6(peer) => peer.to_ipv4_mapped(),
    }
}

fn private(address: Ipv4Addr) -> bool {
    address.is_private() || address.is_link_local()
}

pub(super) fn api_near(peer: IpAddr, other_networks: bool, own: &[Interface]) -> bool {
    if peer.is_loopback() || v4(peer).is_some_and(|peer| peer.is_loopback()) {
        return true;
    }
    if other_networks {
        return super::near(peer);
    }
    let Some(peer) = v4(peer) else {
        return false;
    };
    let mask = |address: Ipv4Addr, netmask: Ipv4Addr| address.to_bits() & netmask.to_bits();
    private(peer)
        && own
            .iter()
            .any(|own| own.ethernet && mask(peer, own.netmask) == mask(own.address, own.netmask))
}

pub(super) fn own_addresses(own: &[Interface], lan: &[String]) -> Vec<String> {
    let mut addresses: Vec<String> = Vec::new();
    for own in own {
        let text = own.address.to_string();
        if own.ethernet
            && own.address.is_private()
            && !own.address.is_link_local()
            && !addresses.contains(&text)
        {
            addresses.push(text);
        }
    }
    if let Some(first) = lan.first()
        && let Some(at) = addresses.iter().position(|address| address == first)
    {
        let first = addresses.remove(at);
        addresses.insert(0, first);
    }
    addresses
}

pub(super) fn public(own: &[Interface]) -> bool {
    let shared = |address: Ipv4Addr| address.octets()[0] == 100 && address.octets()[1] & 0xC0 == 64;
    own.iter().any(|own| {
        !own.loopback
            && !own.address.is_unspecified()
            && !private(own.address)
            && !own.address.is_loopback()
            && !shared(own.address)
    })
}
