//! Settings in `~/.config/niruchess/config.toml` (on Windows
//! `%APPDATA%\niruchess\config.toml`), and the folders for saved games.
//!
//! The folders are resolved here rather than with the dirs crate, whose
//! helper dependency is MPL-licensed: XDG on Linux, `%APPDATA%` on Windows.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// auto, nirux, c64, amber, green or noir.
    pub palette: String,
    pub crt: bool,
    pub sound: bool,
    /// 0 to 10.
    pub volume: u8,
    pub coordinates: bool,
    pub show_moves: bool,
    /// off, fast or normal.
    pub animation: String,
    pub player_name: String,
    /// Computer level 1 to 5.
    pub level: u8,
    /// white, black or random (your colour against the computer or as host).
    pub color: String,
    /// off, 3+2, 5+0, 10+0, 15+10, 30+0.
    pub clock: String,
    /// Turn the board toward the side to move in two-player games.
    pub hotseat_flip: bool,
    /// The TCP port for network games.
    pub port: u16,
    /// The address typed last on the join screen.
    pub last_address: String,
    pub fullscreen: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            palette: "auto".into(),
            crt: true,
            sound: true,
            volume: 7,
            coordinates: true,
            show_moves: true,
            animation: "normal".into(),
            player_name: default_name(),
            level: 2,
            color: "white".into(),
            clock: "off".into(),
            hotseat_flip: false,
            port: 7464,
            last_address: String::new(),
            fullscreen: false,
        }
    }
}

fn default_name() -> String {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "PLAYER".into());
    sanitize_name(&raw)
}

/// Printable ASCII, at most 16 characters, never empty.
pub fn sanitize_name(s: &str) -> String {
    let n: String = s
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(16)
        .collect();
    let n = n.trim().to_string();
    if n.is_empty() {
        "PLAYER".into()
    } else {
        n
    }
}

/// The clock choices: (label, base seconds, increment seconds).
pub const CLOCKS: [(&str, u32, u32); 6] = [
    ("off", 0, 0),
    ("3+2", 180, 2),
    ("5+0", 300, 0),
    ("10+0", 600, 0),
    ("15+10", 900, 10),
    ("30+0", 1800, 0),
];

pub fn clock_of(label: &str) -> Option<(u32, u32)> {
    CLOCKS
        .iter()
        .find(|(l, ..)| *l == label)
        .and_then(|&(_, b, i)| (b > 0).then_some((b, i)))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn home() -> Option<PathBuf> {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE"))
}

/// The user's configuration folder: `$XDG_CONFIG_HOME` or `~/.config`;
/// `%APPDATA%` on Windows.
pub fn config_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else {
        env_dir("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))
    }
}

/// The user's data folder: `$XDG_DATA_HOME` or `~/.local/share`;
/// `%APPDATA%` on Windows.
pub fn data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else {
        env_dir("XDG_DATA_HOME").or_else(|| home().map(|h| h.join(".local/share")))
    }
}

impl Config {
    pub fn dir() -> Option<PathBuf> {
        config_base().map(|d| d.join("niruchess"))
    }

    pub fn path() -> Option<PathBuf> {
        Self::dir().map(|d| d.join("config.toml"))
    }

    /// Saved games: `~/.local/share/niruchess/games`
    /// (`%APPDATA%\niruchess\games` on Windows).
    pub fn games_dir() -> Option<PathBuf> {
        data_base().map(|d| d.join("niruchess").join("games"))
    }

    /// The game in progress, saved on exit.
    pub fn current_game_path() -> Option<PathBuf> {
        data_base().map(|d| d.join("niruchess").join("current.pgn"))
    }

    pub fn load() -> Config {
        let Some(p) = Self::path() else {
            return Config::default();
        };
        match std::fs::read_to_string(&p) {
            Ok(t) => Self::parse(&t),
            Err(_) => Config::default(),
        }
    }

    pub fn parse(text: &str) -> Config {
        let mut c: Config = toml::from_str(text).unwrap_or_default();
        c.normalize();
        c
    }

    /// Clamp everything to valid values.
    pub fn normalize(&mut self) {
        if !["auto", "nirux", "c64", "amber", "green", "noir"].contains(&self.palette.as_str()) {
            self.palette = "auto".into();
        }
        self.volume = self.volume.min(10);
        self.level = self.level.clamp(1, 5);
        if !["off", "fast", "normal"].contains(&self.animation.as_str()) {
            self.animation = "normal".into();
        }
        if !["white", "black", "random"].contains(&self.color.as_str()) {
            self.color = "white".into();
        }
        if !CLOCKS.iter().any(|(l, ..)| *l == self.clock) {
            self.clock = "off".into();
        }
        if self.port < 1024 {
            self.port = 7464;
        }
        self.player_name = sanitize_name(&self.player_name);
        self.last_address = self
            .last_address
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .take(64)
            .collect();
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = Self::path() else {
            return Ok(());
        };
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text = format!(
            "# NIRUCHESS settings. Written by the game; edit while it is closed.\n{}",
            toml::to_string(self).unwrap_or_default()
        );
        let tmp = p.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_normalize() {
        let c = Config::default();
        let t = toml::to_string(&c).unwrap();
        assert_eq!(Config::parse(&t), c);
        let bad = Config::parse("palette = \"pink\"\nvolume = 99\nlevel = 0\nclock = \"1+1\"\nport = 80\nplayer_name = \"\"\n");
        assert_eq!(bad.palette, "auto");
        assert_eq!(bad.volume, 10);
        assert_eq!(bad.level, 1);
        assert_eq!(bad.clock, "off");
        assert_eq!(bad.port, 7464);
        assert_eq!(bad.player_name, "PLAYER");
        assert_eq!(Config::parse("this is not toml"), Config::default());
        assert_eq!(clock_of("15+10"), Some((900, 10)));
        assert_eq!(clock_of("off"), None);
    }
}
