//! Network tests: the protocol parser under fuzzing, and real sessions over
//! localhost (handshake, moves both ways, rule checks, draw, resign,
//! rematch, a dropped connection that resumes, hostile raw clients, LAN
//! discovery).
use cozy_chess::Color;
use niruchess::net::protocol::{LineReader, Msg, MAX_LINE};
use niruchess::net::{ColorChoice, Discovery, HostConfig, NetCommand, NetEvent, NetSession, Wake};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn wake() -> Wake {
    Arc::new(|| {})
}

/// A discovery port no other test uses.
fn test_port(salt: u64) -> u16 {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos() as u64;
    40_000 + ((n ^ (std::process::id() as u64 * 7919) ^ (salt * 104_729)) % 20_000) as u16
}

fn host_cfg(color: ColorChoice, clock: Option<(u32, u32)>, dport: u16) -> HostConfig {
    HostConfig {
        port: 0,
        name: "HOST".into(),
        color,
        clock,
        discovery_port: dport,
        announce: true,
    }
}

/// Wait for an event matching `want`; events before it are returned too.
fn wait_for(s: &NetSession, what: &str, want: impl Fn(&NetEvent) -> bool) -> Vec<NetEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        while let Some(e) = s.poll() {
            let hit = want(&e);
            seen.push(e);
            if hit {
                return seen;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}; saw {seen:?}");
}

fn start_color(events: &[NetEvent]) -> Color {
    events
        .iter()
        .find_map(|e| match e {
            NetEvent::Start { my_color, .. } => Some(*my_color),
            _ => None,
        })
        .expect("a Start event")
}

fn mv(uci: &str) -> NetCommand {
    NetCommand::Move {
        uci: uci.into(),
        clock_ms: Some(1000),
    }
}

fn is_move(uci: &'static str) -> impl Fn(&NetEvent) -> bool {
    move |e| matches!(e, NetEvent::Move { uci: u, .. } if u == uci)
}

#[test]
fn fuzz_parser_never_panics() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let words = [
        "HELLO",
        "WELCOME",
        "RESUME",
        "START",
        "MOVE",
        "DRAW",
        "RESIGN",
        "FLAG",
        "REMATCH",
        "PING",
        "PONG",
        "SYNC",
        "BYE",
        "ERROR",
        "offer",
        "accept",
        "e2e4",
        "e7e8q",
        "w",
        "b",
        "0",
        "1",
        "18446744073709551615",
        "99999999999999999999999",
        "-1",
        "ffffffffffffffff",
        "ä",
        "🙂",
        "\t",
        "",
        " ",
        "\u{0}",
        "\r",
    ];
    for i in 0..200_000 {
        let line: String = match i % 4 {
            0 => {
                let n = r.below(8);
                (0..n)
                    .map(|_| words[r.below(words.len())])
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            1 => {
                let n = r.below(64);
                let bytes: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
                String::from_utf8_lossy(&bytes).into_owned()
            }
            2 => format!(
                "{} {} {}",
                words[r.below(14)],
                r.next(),
                "x".repeat(r.below(40))
            ),
            _ => {
                if r.below(100) == 0 {
                    "SYNC 1 ".to_string() + &"e2e4 ".repeat(r.below(3000))
                } else {
                    format!("MOVE {} {}", r.below(2000), words[r.below(words.len())])
                }
            }
        };
        if let Ok(m) = Msg::parse(&line) {
            // Whatever parses must survive a round trip.
            assert_eq!(Msg::parse(&m.to_string()), Ok(m), "{line:?}");
        }
    }
    // The line reader on random byte streams.
    for _ in 0..2_000 {
        let n = r.below(MAX_LINE * 2);
        let bytes: Vec<u8> = (0..n)
            .map(|_| {
                if r.below(50) == 0 {
                    b'\n'
                } else {
                    r.next() as u8
                }
            })
            .collect();
        let mut lr = LineReader::new(&bytes[..]);
        for _ in 0..200 {
            match lr.next_line() {
                Ok(Some(l)) => {
                    let _ = Msg::parse(&l);
                }
                _ => break,
            }
        }
    }
}

#[test]
fn full_game_over_localhost() {
    let dport = test_port(1);
    let disc = Discovery::start(dport, wake()).expect("discovery");
    let host =
        NetSession::host(host_cfg(ColorChoice::White, Some((300, 2)), dport), wake()).unwrap();
    let port = host.local_port().unwrap();
    wait_for(&host, "listening", |e| {
        matches!(e, NetEvent::Listening { .. })
    });

    // Discovery hears the waiting host.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if disc
            .hosts()
            .iter()
            .any(|h| h.addr.port() == port && h.name == "HOST")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "discovery did not see the host: {:?}",
            disc.hosts()
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let guest = NetSession::join(&format!("127.0.0.1:{port}"), "GUEST".into(), wake()).unwrap();
    let he = wait_for(&host, "host start", |e| matches!(e, NetEvent::Start { .. }));
    assert!(he
        .iter()
        .any(|e| matches!(e, NetEvent::PeerConnected { name, .. } if name == "GUEST")));
    assert_eq!(start_color(&he), Color::White);
    let ge = wait_for(&guest, "guest start", |e| {
        matches!(e, NetEvent::Start { .. })
    });
    assert!(ge
        .iter()
        .any(|e| matches!(e, NetEvent::PeerConnected { name, .. } if name == "HOST")));
    assert!(ge.iter().any(|e| matches!(
        e,
        NetEvent::Start {
            my_color: Color::Black,
            clock: Some((300, 2)),
            ..
        }
    )));

    // The guest may not move first: rejected locally, nothing is sent.
    guest.send(mv("e7e5"));
    wait_for(&guest, "local rejection", |e| {
        matches!(e, NetEvent::Error(_))
    });

    host.send(mv("e2e4"));
    let g = wait_for(&guest, "e2e4", is_move("e2e4"));
    assert!(matches!(
        g.last(),
        Some(NetEvent::Move {
            ply: 0,
            clock_ms: Some(1000),
            ..
        })
    ));
    guest.send(mv("e7e5"));
    wait_for(&host, "e7e5", is_move("e7e5"));
    host.send(mv("g1f3"));
    wait_for(&guest, "g1f3", is_move("g1f3"));
    guest.send(mv("b8c6"));
    wait_for(&host, "b8c6", is_move("b8c6"));

    // Draw offered and declined.
    guest.send(NetCommand::OfferDraw);
    wait_for(&host, "draw offer", |e| *e == NetEvent::DrawOffered);
    host.send(NetCommand::DeclineDraw);
    wait_for(&guest, "draw declined", |e| *e == NetEvent::DrawDeclined);

    // The guest resigns.
    guest.send(NetCommand::Resign);
    wait_for(&host, "resigned", |e| *e == NetEvent::Resigned);

    // Rematch: colours swap.
    host.send(NetCommand::OfferRematch);
    wait_for(&guest, "rematch offer", |e| *e == NetEvent::RematchOffered);
    guest.send(NetCommand::AcceptRematch);
    let he = wait_for(&host, "rematch start", |e| {
        matches!(e, NetEvent::Start { .. })
    });
    assert_eq!(start_color(&he), Color::Black);
    let ge = wait_for(&guest, "rematch start guest", |e| {
        matches!(e, NetEvent::Start { .. })
    });
    assert_eq!(start_color(&ge), Color::White);
    guest.send(mv("d2d4"));
    wait_for(&host, "d2d4", is_move("d2d4"));

    // Leaving tells the other side.
    drop(guest);
    wait_for(&host, "peer left", |e| *e == NetEvent::PeerLeft);
}

#[test]
fn resume_after_dropped_connection() {
    let dport = test_port(2);
    let host = NetSession::host(host_cfg(ColorChoice::White, None, dport), wake()).unwrap();
    let port = host.local_port().unwrap();
    let guest = NetSession::join(&format!("localhost:{port}"), "GUEST".into(), wake()).unwrap();
    wait_for(&host, "start", |e| matches!(e, NetEvent::Start { .. }));
    wait_for(&guest, "start", |e| {
        matches!(e, NetEvent::Start { clock: None, .. })
    });
    host.send(mv("e2e4"));
    wait_for(&guest, "e2e4", is_move("e2e4"));
    guest.send(mv("e7e5"));
    wait_for(&host, "e7e5", is_move("e7e5"));

    guest.debug_drop_connection();
    wait_for(&host, "host sees the drop", |e| {
        *e == NetEvent::Disconnected { retrying: true }
    });
    // A move made while the line is down.
    host.send(mv("g1f3"));
    let want = vec!["e2e4".to_string(), "e7e5".into(), "g1f3".into()];
    let w = want.clone();
    let ge = wait_for(&guest, "guest resumed", move |e| {
        *e == NetEvent::Resumed { moves: w.clone() }
    });
    assert!(ge.contains(&NetEvent::Disconnected { retrying: true }));
    let w = want.clone();
    wait_for(&host, "host resumed", move |e| {
        *e == NetEvent::Resumed { moves: w.clone() }
    });

    // Play continues with the right ply numbers.
    guest.send(mv("b8c6"));
    let he = wait_for(&host, "b8c6", is_move("b8c6"));
    assert!(matches!(he.last(), Some(NetEvent::Move { ply: 3, .. })));

    // A guest move made during a second drop reaches the host too.
    host.send(mv("f1c4"));
    wait_for(&guest, "f1c4", is_move("f1c4"));
    guest.debug_drop_connection();
    guest.send(mv("g8f6"));
    let w = vec!["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "g8f6"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    let w2 = w.clone();
    wait_for(&host, "host resumed 2", move |e| {
        *e == NetEvent::Resumed { moves: w2.clone() }
    });
    wait_for(&guest, "guest resumed 2", move |e| {
        *e == NetEvent::Resumed { moves: w.clone() }
    });
    host.send(mv("f3g5"));
    wait_for(&guest, "f3g5", is_move("f3g5"));
}

/// A raw client speaking the protocol by hand.
struct Raw {
    w: TcpStream,
    r: BufReader<TcpStream>,
}

impl Raw {
    fn connect(port: u16) -> Raw {
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Raw {
            w: s.try_clone().unwrap(),
            r: BufReader::new(s),
        }
    }
    fn send(&mut self, line: &str) {
        let _ = self.w.write_all(format!("{line}\n").as_bytes());
    }
    fn line(&mut self) -> String {
        let mut s = String::new();
        let _ = self.r.read_line(&mut s);
        s.trim_end().to_string()
    }
    /// Read until the host closes the connection; the lines seen.
    fn until_closed(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let mut s = String::new();
            match self.r.read_line(&mut s) {
                Ok(0) | Err(_) => return out,
                Ok(_) => out.push(s.trim_end().to_string()),
            }
        }
    }
}

#[test]
fn host_rejects_bad_peers_and_keeps_listening() {
    let dport = test_port(3);
    // The host plays Black, so the raw client is White.
    let host = NetSession::host(host_cfg(ColorChoice::Black, None, dport), wake()).unwrap();
    let port = host.local_port().unwrap();

    // Wrong version.
    let mut c = Raw::connect(port);
    c.send("HELLO 2 future");
    assert_eq!(c.until_closed(), vec!["ERROR version"]);

    // Garbage: an overlong line without a newline, then invalid UTF-8.
    let mut c = Raw::connect(port);
    let _ = c.w.write_all(&vec![b'A'; MAX_LINE * 3]);
    // Closed (with ERROR, or reset because unread bytes were left).
    c.until_closed();
    let mut c = Raw::connect(port);
    let _ = c.w.write_all(b"\xff\xfe\xfd\n");
    c.until_closed();
    let mut c = Raw::connect(port);
    c.send("MOVE 0 e2e4");
    assert_eq!(c.until_closed(), vec!["ERROR expected HELLO"]);

    // A real client that plays an illegal move.
    let mut c = Raw::connect(port);
    c.send("HELLO 1 raw");
    assert_eq!(c.line(), "WELCOME 1 HOST");
    assert!(c.line().starts_with("START "));
    wait_for(&host, "start", |e| {
        matches!(
            e,
            NetEvent::Start {
                my_color: Color::Black,
                ..
            }
        )
    });
    // A second opponent meanwhile is refused as busy.
    let mut busy = Raw::connect(port);
    busy.send("HELLO 1 intruder");
    assert_eq!(busy.until_closed(), vec!["ERROR busy"]);
    c.send("MOVE 0 e2e5");
    let lines = c.until_closed();
    assert!(
        lines.iter().any(|l| l.contains("illegal move e2e5")),
        "{lines:?}"
    );
    wait_for(&host, "error", |e| matches!(e, NetEvent::Error(_)));

    // Still listening: out of turn (Black's move from White) is refused.
    let mut c = Raw::connect(port);
    c.send("HELLO 1 raw2");
    assert_eq!(c.line(), "WELCOME 1 HOST");
    let start = c.line();
    let my = start.split(' ').nth(2).unwrap().to_string();
    assert_eq!(my, "w");
    c.send("MOVE 0 e2e4");
    wait_for(&host, "e2e4", is_move("e2e4"));
    c.send("MOVE 1 d2d4");
    let lines = c.until_closed();
    assert!(lines.iter().any(|l| l.contains("out of turn")), "{lines:?}");

    // A flood is cut off.
    let mut c = Raw::connect(port);
    c.send("HELLO 1 flood");
    assert_eq!(c.line(), "WELCOME 1 HOST");
    let flood = "PING 1\n".repeat(200);
    let _ = c.w.write_all(flood.as_bytes());
    c.until_closed();
    wait_for(
        &host,
        "flood error",
        |e| matches!(e, NetEvent::Error(t) if t.contains("too many messages")),
    );

    // And a normal guest can still join afterwards.
    let guest = NetSession::join(&format!("127.0.0.1:{port}"), "late".into(), wake()).unwrap();
    wait_for(&guest, "start", |e| matches!(e, NetEvent::Start { .. }));
}

#[test]
fn join_refuses_internet_addresses() {
    let s = NetSession::join("8.8.8.8:7464", "x".into(), wake()).unwrap();
    let ev = wait_for(&s, "refusal", |e| matches!(e, NetEvent::Error(_)));
    match ev.last() {
        Some(NetEvent::Error(t)) => assert!(t.contains("not on the local network"), "{t}"),
        e => panic!("{e:?}"),
    }
    let s = NetSession::join("", "x".into(), wake()).unwrap();
    wait_for(&s, "empty", |e| matches!(e, NetEvent::Error(_)));
}

#[test]
fn guest_rejects_illegal_moves_from_a_host() {
    // A fake host that sends an illegal move.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let t = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut w = s;
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.starts_with("HELLO 1 "));
        w.write_all(b"WELCOME 1 fake\nSTART 00000000000000ff b 0 0\nMOVE 0 e1e8\n")
            .unwrap();
        let mut rest = String::new();
        let _ = r.read_to_string(&mut rest);
        rest
    });
    let s = NetSession::join(&format!("127.0.0.1:{port}"), "me".into(), wake()).unwrap();
    let ev = wait_for(&s, "error", |e| matches!(e, NetEvent::Error(_)));
    assert!(ev.iter().any(|e| matches!(
        e,
        NetEvent::Start {
            my_color: Color::Black,
            ..
        }
    )));
    let rest = t.join().unwrap();
    assert!(rest.contains("ERROR illegal move e1e8"), "{rest:?}");
}
