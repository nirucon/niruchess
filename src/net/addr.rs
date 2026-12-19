//! Which addresses NIRUCHESS talks to: the local network and Tailscale,
//! never the internet.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// True for loopback, private (RFC 1918), link-local, IPv6 unique-local and
/// Tailscale addresses (100.64.0.0/10 and fd7a:115c:a1e0::/48). IPv4-mapped
/// IPv6 addresses are judged as the IPv4 address they carry.
pub fn peer_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_allowed(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4_allowed(v4);
            }
            v6_allowed(v6)
        }
    }
}

fn v4_allowed(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 169 && o[1] == 254)
        // Tailscale (carrier-grade NAT range 100.64.0.0/10).
        || (o[0] == 100 && (64..=127).contains(&o[1]))
}

fn v6_allowed(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    ip.is_loopback()
        // Link-local fe80::/10.
        || (s[0] & 0xffc0) == 0xfe80
        // Unique local fc00::/7 (this includes Tailscale's fd7a:115c:a1e0::/48).
        || (s[0] & 0xfe00) == 0xfc00
}

/// True for an address in one of Tailscale's ranges.
pub fn is_tailscale(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && (64..=127).contains(&o[1])
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_tailscale(IpAddr::V4(v4));
            }
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

/// This machine's addresses that a peer may connect to (no loopback),
/// IPv4 first, for the host screen.
pub fn local_addresses() -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.ip())
        .filter(|ip| !ip.is_loopback() && peer_allowed(*ip))
        .collect();
    out.sort_by_key(|ip| (ip.is_ipv6(), !is_tailscale(*ip), *ip));
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        let ok = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.2",
            "169.254.3.4",
            "100.64.0.1",
            "100.127.255.255",
            "::1",
            "fe80::1",
            "fd00::5",
            "fc00::1",
            "fd7a:115c:a1e0::5",
            "::ffff:192.168.1.2",
            "::ffff:100.100.1.1",
        ];
        let bad = [
            "8.8.8.8",
            "100.63.255.255",
            "100.128.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "192.169.0.1",
            "1.1.1.1",
            "0.0.0.0",
            "255.255.255.255",
            "2001:db8::",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "::",
            "fec0::1",
        ];
        for a in ok {
            assert!(peer_allowed(a.parse().unwrap()), "{a} should be allowed");
        }
        for a in bad {
            assert!(!peer_allowed(a.parse().unwrap()), "{a} should be refused");
        }
        assert!(is_tailscale("100.101.2.3".parse().unwrap()));
        assert!(is_tailscale("fd7a:115c:a1e0::1".parse().unwrap()));
        assert!(!is_tailscale("192.168.1.1".parse().unwrap()));
    }
}
