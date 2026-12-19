//! Tailscale peers from `tailscale status --json`, for the join screen.
use serde_json::Value;
use std::io::Read;
use std::net::IpAddr;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// A device on the user's tailnet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TsPeer {
    pub name: String,
    pub dns: String,
    pub ip: IpAddr,
    pub online: bool,
    pub os: String,
}

/// The peers of `tailscale status --json` (an empty list when Tailscale is
/// missing, stopped or slower than 3 seconds). Online peers first.
pub fn tailscale_peers() -> Vec<TsPeer> {
    for exe in candidates() {
        if let Some(out) = run(&exe) {
            return parse_status(&out);
        }
    }
    Vec::new()
}

fn candidates() -> Vec<String> {
    let mut v = vec!["tailscale".to_string()];
    if cfg!(windows) {
        v.push(r"C:\Program Files\Tailscale\tailscale.exe".to_string());
    }
    v
}

fn run(exe: &str) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(16 * 1024 * 1024).read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let buf = reader.join().ok()?;
    String::from_utf8(buf).ok()
}

/// Parse the JSON of `tailscale status --json`.
pub fn parse_status(json: &str) -> Vec<TsPeer> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(peers) = v.get("Peer").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out: Vec<TsPeer> = peers
        .values()
        .filter_map(|p| {
            let ips: Vec<IpAddr> = p
                .get("TailscaleIPs")?
                .as_array()?
                .iter()
                .filter_map(|i| i.as_str()?.parse().ok())
                .collect();
            let ip = ips
                .iter()
                .find(|i| i.is_ipv4())
                .or_else(|| ips.first())
                .copied()?;
            let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let dns = s("DNSName").trim_end_matches('.').to_string();
            let mut name = s("HostName");
            if name.is_empty() {
                name = dns.split('.').next().unwrap_or("").to_string();
            }
            if name.is_empty() {
                name = ip.to_string();
            }
            Some(TsPeer {
                name: name.chars().take(40).collect(),
                dns,
                ip,
                online: p.get("Online").and_then(Value::as_bool).unwrap_or(false),
                os: s("OS"),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "Version": "1.80.0",
      "Self": {"HostName": "yggdrasil", "TailscaleIPs": ["100.117.102.84"]},
      "Peer": {
        "nodekey:aa": {"HostName": "othala", "DNSName": "othala.tail1234.ts.net.",
                       "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.70.1.2"], "Online": true, "OS": "linux"},
        "nodekey:bb": {"HostName": "Win-Box", "DNSName": "win-box.tail1234.ts.net.",
                       "TailscaleIPs": ["100.80.3.4"], "Online": false, "OS": "windows"},
        "nodekey:cc": {"HostName": "", "DNSName": "phone.tail1234.ts.net.",
                       "TailscaleIPs": ["fd7a:115c:a1e0::9"], "Online": true, "OS": "android"},
        "nodekey:dd": {"HostName": "broken", "TailscaleIPs": "nope"}
      }
    }"#;

    #[test]
    fn parses_fixture() {
        let p = parse_status(FIXTURE);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].name, "othala");
        assert_eq!(p[0].ip, "100.70.1.2".parse::<IpAddr>().unwrap());
        assert_eq!(p[0].dns, "othala.tail1234.ts.net");
        assert!(p[0].online);
        assert_eq!(p[1].name, "phone");
        assert_eq!(p[1].ip, "fd7a:115c:a1e0::9".parse::<IpAddr>().unwrap());
        assert_eq!(p[2].name, "Win-Box");
        assert!(!p[2].online);
        assert!(parse_status("not json").is_empty());
        assert!(parse_status("{}").is_empty());
    }
}
