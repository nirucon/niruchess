//! The NIRUCHESS wire protocol, version 1: one message per line, ASCII
//! keywords, space separated fields. docs/PROTOCOL.md describes it.
//!
//! [`Msg::parse`] never panics and rejects anything that is not exactly one
//! of the messages below, with every field bounded.
use cozy_chess::Color;
use std::fmt;
use std::io::{ErrorKind, Read};

/// The longest line either side accepts, without the newline.
pub const MAX_LINE: usize = 8192;
/// The most plies a game (and a SYNC) may hold.
pub const MAX_PLIES: usize = 1200;
/// Player names are cut to this many characters.
pub const MAX_NAME: usize = 24;
const MAX_ERROR: usize = 120;
/// A clock of at most 10 hours, an increment of at most 10 minutes.
pub const MAX_BASE_S: u32 = 36_000;
pub const MAX_INC_S: u32 = 600;
const MAX_CLOCK_MS: u64 = 864_000_000;

/// Offer, accept or decline (draws and rematches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Offer,
    Accept,
    Decline,
}

impl Answer {
    fn word(self) -> &'static str {
        match self {
            Answer::Offer => "offer",
            Answer::Accept => "accept",
            Answer::Decline => "decline",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "offer" => Answer::Offer,
            "accept" => Answer::Accept,
            "decline" => Answer::Decline,
            _ => return None,
        })
    }
}

/// One protocol message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Hello {
        version: u32,
        name: String,
    },
    Resume {
        game_id: u64,
    },
    Welcome {
        version: u32,
        name: String,
    },
    Start {
        game_id: u64,
        client_color: Color,
        base_s: u32,
        inc_s: u32,
    },
    Move {
        ply: u32,
        uci: String,
        clock_ms: Option<u64>,
    },
    Draw(Answer),
    Resign,
    Flag,
    Rematch(Answer),
    Ping(u64),
    Pong(u64),
    Sync {
        game_id: u64,
        moves: Vec<String>,
    },
    Bye,
    Error(String),
}

/// A player name as it goes on the wire: printable ASCII, single spaces,
/// at most [`MAX_NAME`] characters, never empty.
pub fn sanitize_name(name: &str) -> String {
    let s = clean_text(name, MAX_NAME);
    if s.is_empty() {
        "PLAYER".to_string()
    } else {
        s
    }
}

fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_ascii_graphic() { c } else { ' ' };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if out.len() >= max {
            break;
        }
        out.push(c);
    }
    out.trim_end().to_string()
}

/// A UCI move token: a1-h8 twice and an optional promotion letter.
pub fn valid_uci(s: &str) -> bool {
    let b = s.as_bytes();
    let sq = |f: u8, r: u8| (b'a'..=b'h').contains(&f) && (b'1'..=b'8').contains(&r);
    (b.len() == 4 || b.len() == 5)
        && sq(b[0], b[1])
        && sq(b[2], b[3])
        && (b.len() == 4 || matches!(b[4], b'n' | b'b' | b'r' | b'q'))
}

fn num<T: std::str::FromStr>(s: &str, max_len: usize) -> Option<T> {
    if s.is_empty() || s.len() > max_len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn game_id(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

impl Msg {
    /// Parse one line (without its newline). Errors name the problem.
    pub fn parse(line: &str) -> Result<Msg, String> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.len() > MAX_LINE {
            return Err("line too long".into());
        }
        if line.bytes().any(|b| b < 0x20 && b != b'\t') || line.bytes().any(|b| b == 0x7f) {
            return Err("control characters in a message".into());
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let toks: Vec<&str> = rest.split_ascii_whitespace().collect();
        let bad = || format!("malformed {word} message");
        let arity = |n: usize| if toks.len() == n { Ok(()) } else { Err(bad()) };
        Ok(match word {
            "HELLO" | "WELCOME" => {
                let (v, name) = rest.split_once(' ').unwrap_or((rest, ""));
                let version = num::<u32>(v, 9).ok_or_else(bad)?;
                let name = sanitize_name(name);
                if word == "HELLO" {
                    Msg::Hello { version, name }
                } else {
                    Msg::Welcome { version, name }
                }
            }
            "RESUME" => {
                arity(1)?;
                Msg::Resume {
                    game_id: game_id(toks[0]).ok_or_else(bad)?,
                }
            }
            "START" => {
                arity(4)?;
                let client_color = match toks[1] {
                    "w" => Color::White,
                    "b" => Color::Black,
                    _ => return Err(bad()),
                };
                let base_s = num::<u32>(toks[2], 6)
                    .filter(|v| *v <= MAX_BASE_S)
                    .ok_or_else(bad)?;
                let inc_s = num::<u32>(toks[3], 4)
                    .filter(|v| *v <= MAX_INC_S)
                    .ok_or_else(bad)?;
                Msg::Start {
                    game_id: game_id(toks[0]).ok_or_else(bad)?,
                    client_color,
                    base_s,
                    inc_s,
                }
            }
            "MOVE" => {
                if toks.len() != 2 && toks.len() != 3 {
                    return Err(bad());
                }
                let ply = num::<u32>(toks[0], 5)
                    .filter(|p| (*p as usize) < MAX_PLIES)
                    .ok_or_else(bad)?;
                if !valid_uci(toks[1]) {
                    return Err(bad());
                }
                let clock_ms = match toks.get(2) {
                    Some(t) => Some(
                        num::<u64>(t, 10)
                            .filter(|v| *v <= MAX_CLOCK_MS)
                            .ok_or_else(bad)?,
                    ),
                    None => None,
                };
                Msg::Move {
                    ply,
                    uci: toks[1].to_string(),
                    clock_ms,
                }
            }
            "DRAW" | "REMATCH" => {
                arity(1)?;
                let a = Answer::parse(toks[0]).ok_or_else(bad)?;
                if word == "DRAW" {
                    Msg::Draw(a)
                } else {
                    Msg::Rematch(a)
                }
            }
            "RESIGN" => {
                arity(0)?;
                Msg::Resign
            }
            "FLAG" => {
                arity(0)?;
                Msg::Flag
            }
            "BYE" => {
                arity(0)?;
                Msg::Bye
            }
            "PING" | "PONG" => {
                arity(1)?;
                let n = num::<u64>(toks[0], 20).ok_or_else(bad)?;
                if word == "PING" {
                    Msg::Ping(n)
                } else {
                    Msg::Pong(n)
                }
            }
            "SYNC" => {
                if toks.is_empty() || toks.len() > MAX_PLIES + 1 {
                    return Err(bad());
                }
                let id = game_id(toks[0]).ok_or_else(bad)?;
                let mut moves = Vec::with_capacity(toks.len() - 1);
                for t in &toks[1..] {
                    if !valid_uci(t) {
                        return Err(bad());
                    }
                    moves.push(t.to_string());
                }
                Msg::Sync { game_id: id, moves }
            }
            "ERROR" => {
                let t = clean_text(rest, MAX_ERROR);
                Msg::Error(if t.is_empty() { "error".into() } else { t })
            }
            _ => return Err("unknown message".into()),
        })
    }
}

impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Msg::Hello { version, name } => write!(f, "HELLO {version} {}", sanitize_name(name)),
            Msg::Welcome { version, name } => {
                write!(f, "WELCOME {version} {}", sanitize_name(name))
            }
            Msg::Resume { game_id } => write!(f, "RESUME {game_id:016x}"),
            Msg::Start {
                game_id,
                client_color,
                base_s,
                inc_s,
            } => {
                let c = if *client_color == Color::White {
                    "w"
                } else {
                    "b"
                };
                write!(f, "START {game_id:016x} {c} {base_s} {inc_s}")
            }
            Msg::Move { ply, uci, clock_ms } => {
                write!(f, "MOVE {ply} {uci}")?;
                if let Some(ms) = clock_ms {
                    write!(f, " {ms}")?;
                }
                Ok(())
            }
            Msg::Draw(a) => write!(f, "DRAW {}", a.word()),
            Msg::Rematch(a) => write!(f, "REMATCH {}", a.word()),
            Msg::Resign => f.write_str("RESIGN"),
            Msg::Flag => f.write_str("FLAG"),
            Msg::Bye => f.write_str("BYE"),
            Msg::Ping(n) => write!(f, "PING {n}"),
            Msg::Pong(n) => write!(f, "PONG {n}"),
            Msg::Sync { game_id, moves } => {
                write!(f, "SYNC {game_id:016x}")?;
                for m in moves {
                    write!(f, " {m}")?;
                }
                Ok(())
            }
            Msg::Error(t) => {
                let t = clean_text(t, MAX_ERROR);
                write!(f, "ERROR {}", if t.is_empty() { "error" } else { &t })
            }
        }
    }
}

/// Reads lines of at most [`MAX_LINE`] bytes from a stream. I/O errors
/// and the end of the stream are `Ok(None)`; a line that is too long or not
/// UTF-8 is an error (the connection must then be closed).
pub struct LineReader<R> {
    inner: R,
    buf: Vec<u8>,
}

impl<R: Read> LineReader<R> {
    pub fn new(inner: R) -> Self {
        LineReader {
            inner,
            buf: Vec::with_capacity(512),
        }
    }

    pub fn next_line(&mut self) -> Result<Option<String>, String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=i).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.len() > MAX_LINE {
                    return Err("line too long".into());
                }
                return String::from_utf8(line)
                    .map(Some)
                    .map_err(|_| "message is not UTF-8".into());
            }
            if self.buf.len() > MAX_LINE + 1 {
                return Err("line too long".into());
            }
            let mut chunk = [0u8; 2048];
            match self.inner.read(&mut chunk) {
                Ok(0) => return Ok(None),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let msgs = vec![
            Msg::Hello {
                version: 1,
                name: "Nicklas R".into(),
            },
            Msg::Welcome {
                version: 1,
                name: "othala".into(),
            },
            Msg::Resume {
                game_id: 0xdead_beef_0000_0001,
            },
            Msg::Start {
                game_id: 42,
                client_color: Color::Black,
                base_s: 300,
                inc_s: 2,
            },
            Msg::Start {
                game_id: u64::MAX,
                client_color: Color::White,
                base_s: 0,
                inc_s: 0,
            },
            Msg::Move {
                ply: 0,
                uci: "e2e4".into(),
                clock_ms: None,
            },
            Msg::Move {
                ply: 17,
                uci: "a7a8q".into(),
                clock_ms: Some(123_456),
            },
            Msg::Draw(Answer::Offer),
            Msg::Draw(Answer::Accept),
            Msg::Draw(Answer::Decline),
            Msg::Rematch(Answer::Offer),
            Msg::Rematch(Answer::Accept),
            Msg::Rematch(Answer::Decline),
            Msg::Resign,
            Msg::Flag,
            Msg::Bye,
            Msg::Ping(7),
            Msg::Pong(u64::MAX),
            Msg::Sync {
                game_id: 9,
                moves: vec![],
            },
            Msg::Sync {
                game_id: 9,
                moves: vec!["e2e4".into(), "e7e5".into(), "e1g1".into()],
            },
            Msg::Error("busy".into()),
        ];
        for m in msgs {
            let line = m.to_string();
            assert_eq!(Msg::parse(&line), Ok(m.clone()), "{line}");
            assert_eq!(Msg::parse(&format!("{line}\r")), Ok(m), "{line} with CR");
        }
    }

    #[test]
    fn rejects() {
        for bad in [
            "",
            "HELLO",
            "HELLO x name",
            "HELLO -1 a",
            "MOVE",
            "MOVE 1",
            "MOVE 1 e2e9",
            "MOVE 1 e2e4 x",
            "MOVE 99999999999 e2e4",
            "MOVE +1 e2e4",
            "MOVE 1 e7e8k",
            "MOVE 1 e2e4 1 2",
            "START 1 x 0 0",
            "START 1 w 99999999 0",
            "START 1 w 0 601",
            "START zz w 0 0",
            "START 11111111111111111 w 0 0",
            "DRAW maybe",
            "RESIGN now",
            "PING",
            "PING 99999999999999999999",
            "SYNC",
            "SYNC 1 e2e4 nope",
            "move 1 e2e4",
            "WHAT",
            "MOVE 1 e2e4\0",
        ] {
            assert!(Msg::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(Msg::parse(&"x".repeat(MAX_LINE + 1)).is_err());
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("  a\tb\u{1b}[31m  c  "), "a b [31m c");
        assert_eq!(sanitize_name(""), "PLAYER");
        assert_eq!(sanitize_name("åäö"), "PLAYER");
        assert_eq!(sanitize_name(&"n".repeat(100)).len(), MAX_NAME);
        match Msg::parse("HELLO 1 ").unwrap() {
            Msg::Hello { name, .. } => assert_eq!(name, "PLAYER"),
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn line_reader_bounds() {
        let data = b"HELLO 1 a\r\nPING 1\n".to_vec();
        let mut r = LineReader::new(&data[..]);
        assert_eq!(r.next_line(), Ok(Some("HELLO 1 a".into())));
        assert_eq!(r.next_line(), Ok(Some("PING 1".into())));
        assert_eq!(r.next_line(), Ok(None));
        let long = vec![b'a'; MAX_LINE * 3];
        let mut r = LineReader::new(&long[..]);
        assert!(r.next_line().is_err());
        let bad = b"\xff\xfe\n".to_vec();
        let mut r = LineReader::new(&bad[..]);
        assert!(r.next_line().is_err());
    }
}
