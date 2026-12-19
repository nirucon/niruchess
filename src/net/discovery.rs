//! LAN discovery: a waiting host announces itself by UDP broadcast once a
//! second; the join screen listens and lists what it hears.
//!
//! Packet: `NIRUCHESS-HOST 1 <tcp-port> <name>`, at most 512 bytes.
use super::addr::peer_allowed;
use super::protocol::sanitize_name;
use super::Wake;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAX_PACKET: usize = 512;
const EXPIRE: Duration = Duration::from_secs(4);

/// A host heard on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundHost {
    pub name: String,
    pub addr: SocketAddr,
    pub age_ms: u64,
}

/// The announcement packet of a host.
pub fn announcement(port: u16, name: &str) -> String {
    format!("NIRUCHESS-HOST 1 {port} {}", sanitize_name(name))
}

/// Parse an announcement into (tcp port, name).
pub fn parse_announcement(data: &[u8]) -> Option<(u16, String)> {
    if data.len() > MAX_PACKET {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?;
    let text = text.trim_end_matches(['\r', '\n']);
    let rest = text.strip_prefix("NIRUCHESS-HOST ")?;
    let (version, rest) = rest.split_once(' ')?;
    if version != "1" {
        return None;
    }
    let (port, name) = rest.split_once(' ').unwrap_or((rest, ""));
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    Some((port, sanitize_name(name)))
}

/// Where an announcement goes: the limited broadcast, every IPv4
/// interface's directed broadcast, and loopback.
fn targets(port: u16) -> Vec<SocketAddr> {
    let mut out = vec![
        SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
    ];
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v4) = &iface.addr {
            if let Some(b) = v4.broadcast {
                if !v4.ip.is_loopback() && peer_allowed(IpAddr::V4(v4.ip)) {
                    let a = SocketAddr::new(IpAddr::V4(b), port);
                    if !out.contains(&a) {
                        out.push(a);
                    }
                }
            }
        }
    }
    out
}

/// The announcer of a host session: runs until `stop`, sends while `open`.
pub(crate) fn spawn_announcer(
    tcp_port: u16,
    name: String,
    discovery_port: u16,
    open: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
            return;
        };
        let _ = sock.set_broadcast(true);
        let packet = announcement(tcp_port, &name);
        let mut list = targets(discovery_port);
        let mut refreshed = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            if open.load(Ordering::Relaxed) {
                if refreshed.elapsed() > Duration::from_secs(10) {
                    list = targets(discovery_port);
                    refreshed = Instant::now();
                }
                for t in &list {
                    let _ = sock.send_to(packet.as_bytes(), t);
                }
            }
            for _ in 0..10 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

struct Seen {
    name: String,
    at: Instant,
}

/// The listener of the join screen. Stops when dropped.
pub struct Discovery {
    hosts: Arc<Mutex<HashMap<SocketAddr, Seen>>>,
    stop: Arc<AtomicBool>,
}

impl Discovery {
    /// Listen on UDP `port` (normally [`super::DISCOVERY_PORT`]) on every
    /// IPv4 interface. Several listeners on one machine may share the port.
    pub fn start(port: u16, wake: Wake) -> io::Result<Self> {
        let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        sock.set_reuse_address(true)?;
        sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port).into())?;
        let sock: UdpSocket = sock.into();
        sock.set_read_timeout(Some(Duration::from_millis(200)))?;
        let hosts: Arc<Mutex<HashMap<SocketAddr, Seen>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (hosts.clone(), stop.clone());
        thread::spawn(move || {
            let mut buf = [0u8; MAX_PACKET + 1];
            while !s.load(Ordering::Relaxed) {
                let (n, from) = match sock.recv_from(&mut buf) {
                    Ok(r) => r,
                    Err(e) => {
                        if !matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) {
                            thread::sleep(Duration::from_millis(50));
                        }
                        continue;
                    }
                };
                if n > MAX_PACKET || !peer_allowed(from.ip()) {
                    continue;
                }
                let Some((port, name)) = parse_announcement(&buf[..n]) else {
                    continue;
                };
                let addr = SocketAddr::new(from.ip(), port);
                if let Ok(mut map) = h.lock() {
                    if map.len() > 256 && !map.contains_key(&addr) {
                        map.retain(|_, v| v.at.elapsed() < EXPIRE);
                        if map.len() > 256 {
                            continue;
                        }
                    }
                    map.insert(
                        addr,
                        Seen {
                            name,
                            at: Instant::now(),
                        },
                    );
                }
                wake();
            }
        });
        Ok(Discovery { hosts, stop })
    }

    /// The hosts heard in the last 4 seconds, by name. A host heard both
    /// over loopback and over the network is listed once.
    pub fn hosts(&self) -> Vec<FoundHost> {
        let Ok(mut map) = self.hosts.lock() else {
            return Vec::new();
        };
        map.retain(|_, v| v.at.elapsed() < EXPIRE);
        let mut out: Vec<FoundHost> = map
            .iter()
            .map(|(a, v)| FoundHost {
                name: v.name.clone(),
                addr: *a,
                age_ms: v.at.elapsed().as_millis() as u64,
            })
            .collect();
        let dup = out.clone();
        out.retain(|h| {
            !h.addr.ip().is_loopback()
                || !dup.iter().any(|o| {
                    !o.addr.ip().is_loopback() && o.addr.port() == h.addr.port() && o.name == h.name
                })
        });
        out.sort_by(|a, b| a.name.cmp(&b.name).then(a.addr.cmp(&b.addr)));
        out
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn announcement_round_trip() {
        let p = announcement(7464, "othala");
        assert_eq!(
            parse_announcement(p.as_bytes()),
            Some((7464, "othala".into()))
        );
        assert_eq!(
            parse_announcement(b"NIRUCHESS-HOST 1 7464"),
            Some((7464, "PLAYER".into()))
        );
        for bad in [
            &b"NIRUCHESS-HOST 2 7464 x"[..],
            b"NIRUCHESS-HOST 1 0 x",
            b"NIRUCHESS-HOST 1 70000 x",
            b"NIRUCHESS-HOST 1 -1 x",
            b"HELLO",
            b"\xff\xff",
            b"",
        ] {
            assert_eq!(parse_announcement(bad), None);
        }
        assert_eq!(parse_announcement(&vec![b'a'; 600]), None);
    }
}
