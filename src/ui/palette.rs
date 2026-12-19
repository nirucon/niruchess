//! Colour palettes: four built-in looks (C64, amber and green phosphor,
//! Noir) and, on NIRUX, one derived from the active desktop theme. Every
//! palette goes through [`Palette::fix_contrast`] so the pieces stay
//! readable on both square colours whatever the theme.
//!
//! The NIRUX theme is read the way NIRUX apps do (NIRUKIT's contract): the
//! `theme` in `~/.config/niruwm/config.toml`, a user theme file
//! `~/.config/niruwm/themes/NAME.toml` (top-level keys or `[colors]`) over
//! the built-in colours, then the `[colors]` of `appearance.toml`. The game
//! polls the files' modification times once a second and switches live.
use super::canvas::{blend, contrast, luminance};
use super::sprites::PieceColors;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub name: String,
    /// Background and the border around the frame.
    pub bg: u32,
    pub border: u32,
    pub light_sq: u32,
    pub dark_sq: u32,
    pub board_edge: u32,
    pub white: PieceColors,
    pub black: PieceColors,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub panel: u32,
    pub panel_light: u32,
    pub panel_dark: u32,
    pub last_move: u32,
    pub check: u32,
    pub select: u32,
    pub good: u32,
    pub bad: u32,
}

/// The palette names the settings screen cycles through.
pub const BUILTIN: [&str; 4] = ["c64", "amber", "green", "noir"];

pub fn label(name: &str) -> &'static str {
    match name {
        "nirux" => "NIRUX THEME",
        "c64" => "C64",
        "amber" => "AMBER",
        "green" => "GREEN PHOSPHOR",
        "noir" => "NOIR",
        _ => "AUTO",
    }
}

fn pc(fill: u32, light: u32, shade: u32, outline: u32) -> PieceColors {
    PieceColors {
        fill,
        light,
        shade,
        outline,
        detail: outline,
    }
}

impl Palette {
    pub fn builtin(name: &str) -> Palette {
        let mut p = match name {
            "amber" => Self::mono(
                "amber",
                [
                    0x140c02, 0x2a1a05, 0x5e3a08, 0x9a6410, 0xd99a1e, 0xffc24a, 0xffe2a0,
                ],
            ),
            "green" => Self::mono(
                "green",
                [
                    0x020d05, 0x07210f, 0x0f4a22, 0x1d7a38, 0x33b852, 0x5cf07a, 0xb8ffc4,
                ],
            ),
            "noir" => Palette {
                name: "noir".into(),
                bg: 0x0f0f10,
                border: 0x070708,
                light_sq: 0x8d8d92,
                dark_sq: 0x4a4a50,
                board_edge: 0x2a2a2d,
                white: pc(0xe8e8e8, 0xffffff, 0xb4b4b8, 0x0b0b0c),
                black: pc(0x26262a, 0x4a4a52, 0x161618, 0x050505),
                text: 0xe5e5e5,
                muted: 0x8a8a90,
                accent: 0xd6d6dc,
                panel: 0x18181a,
                panel_light: 0x34343a,
                panel_dark: 0x050506,
                last_move: 0xc9b26a,
                check: 0xd0504a,
                select: 0xf0f0f0,
                good: 0x8fbf7f,
                bad: 0xd77a7a,
            },
            _ => Palette {
                // The Commodore 64 colours (Pepto's measured palette).
                name: "c64".into(),
                bg: 0x352879,
                border: 0x6c5eb5,
                light_sq: 0x959595,
                dark_sq: 0x6c5eb5,
                board_edge: 0x000000,
                white: pc(0xffffff, 0xffffff, 0xb8c76f, 0x000000),
                black: pc(0x444444, 0x6c6c6c, 0x222222, 0x000000),
                text: 0xffffff,
                muted: 0x9a8ee0,
                accent: 0xb8c76f,
                panel: 0x2a1f66,
                panel_light: 0x6c5eb5,
                panel_dark: 0x15103d,
                last_move: 0xb8c76f,
                check: 0x9a6759,
                select: 0x9ad284,
                good: 0x9ad284,
                bad: 0xd38a7c,
            },
        };
        p.fix_contrast();
        p
    }

    /// A one-colour phosphor screen from seven shades, darkest first.
    fn mono(name: &str, s: [u32; 7]) -> Palette {
        Palette {
            name: name.into(),
            bg: s[0],
            border: blend(s[0], 0, 0.5),
            light_sq: s[3],
            dark_sq: s[2],
            board_edge: s[1],
            white: pc(s[5], s[6], s[4], s[0]),
            black: PieceColors {
                detail: s[3],
                ..pc(s[1], s[2], s[0], s[4])
            },
            text: s[5],
            muted: s[4],
            accent: s[6],
            panel: blend(s[0], s[1], 0.6),
            panel_light: s[3],
            panel_dark: blend(s[0], 0, 0.6),
            last_move: s[4],
            check: s[6],
            select: s[6],
            good: s[6],
            bad: s[6],
        }
    }

    /// A palette from the five NIRUX theme colours (background, foreground,
    /// muted, border, focus) and the success/warning/error colours.
    pub fn from_nirux(t: &NiruxTheme) -> Palette {
        let bg = t.background;
        let fg = t.foreground;
        let light = luminance(bg) > 0.35;
        // Board squares sit between background and foreground, nudged
        // toward the theme's focus colour so every theme looks its own.
        let light_sq = blend(
            blend(bg, fg, if light { 0.18 } else { 0.62 }),
            t.focus,
            0.18,
        );
        let dark_sq = blend(
            blend(bg, fg, if light { 0.42 } else { 0.30 }),
            t.focus,
            0.30,
        );
        let white_fill = if light {
            blend(0xffffff, bg, 0.15)
        } else {
            blend(fg, 0xffffff, 0.35)
        };
        let black_fill = blend(0x000000, bg, if light { 0.25 } else { 0.55 });
        let mut p = Palette {
            name: "nirux".into(),
            bg,
            border: blend(bg, 0x000000, 0.35),
            light_sq,
            dark_sq,
            board_edge: blend(bg, 0x000000, 0.45),
            white: pc(
                white_fill,
                blend(white_fill, 0xffffff, 0.6),
                blend(white_fill, dark_sq, 0.35),
                0x0a0a0a,
            ),
            black: pc(
                black_fill,
                blend(black_fill, fg, 0.28),
                blend(black_fill, 0x000000, 0.5),
                0x050505,
            ),
            text: fg,
            muted: t.muted,
            accent: t.focus,
            panel: if light {
                blend(bg, 0xffffff, 0.25)
            } else {
                blend(bg, 0x000000, 0.25)
            },
            panel_light: blend(bg, fg, 0.25),
            panel_dark: blend(bg, 0x000000, 0.5),
            last_move: blend(t.warning, t.focus, 0.3),
            check: t.error,
            select: t.focus,
            good: t.success,
            bad: t.error,
        };
        p.fix_contrast();
        p
    }

    /// Make sure pieces read on both squares, the squares differ, and text
    /// reads on the background. Colours are pushed toward black or white
    /// until the minimum contrast is met.
    pub fn fix_contrast(&mut self) {
        // The two square colours must differ.
        if contrast(self.light_sq, self.dark_sq) < 1.35 {
            self.light_sq = push(self.light_sq, self.dark_sq, 1.35, true);
        }
        // White pieces stand out from the light squares through their
        // outline; their fill must differ from the dark squares and from
        // the black pieces.
        let lum_white = luminance(self.white.fill);
        let lum_black = luminance(self.black.fill);
        if lum_white < lum_black {
            std::mem::swap(&mut self.white, &mut self.black);
        }
        if contrast(self.white.fill, self.black.fill) < 3.0 {
            self.white.fill = push(self.white.fill, self.black.fill, 3.0, true);
            self.black.fill = push(self.black.fill, self.white.fill, 3.0, false);
        }
        if contrast(self.white.fill, self.dark_sq) < 1.6 {
            self.white.fill = push(self.white.fill, self.dark_sq, 1.6, true);
        }
        // A black piece needs its outline or fill to differ from both
        // squares; the outline carries it on dark squares.
        if contrast(self.black.fill, self.light_sq) < 1.8 {
            self.black.fill = push(self.black.fill, self.light_sq, 1.8, false);
        }
        if contrast(self.black.outline, self.dark_sq) < 1.5
            && contrast(self.black.fill, self.dark_sq) < 1.5
        {
            self.black.outline = push(
                self.black.outline,
                self.dark_sq,
                2.0,
                luminance(self.dark_sq) < 0.2,
            );
        }
        if contrast(self.white.outline, self.light_sq) < 2.0 {
            self.white.outline = push(self.white.outline, self.light_sq, 2.0, false);
        }
        if contrast(self.text, self.bg) < 4.5 {
            self.text = push(self.text, self.bg, 4.5, luminance(self.bg) < 0.4);
        }
        if contrast(self.text, self.panel) < 4.5 {
            self.panel = push(self.panel, self.text, 4.5, luminance(self.text) < 0.4);
        }
        if contrast(self.muted, self.panel) < 2.6 {
            self.muted = push(self.muted, self.panel, 2.6, luminance(self.panel) < 0.4);
        }
        if contrast(self.accent, self.panel) < 3.0 {
            self.accent = push(self.accent, self.panel, 3.0, luminance(self.panel) < 0.4);
        }
        if contrast(self.select, self.dark_sq) < 2.0 {
            self.select = push(
                self.select,
                self.dark_sq,
                2.0,
                luminance(self.dark_sq) < 0.4,
            );
        }
        if contrast(self.check, self.light_sq) < 1.8 && contrast(self.check, self.dark_sq) < 1.8 {
            self.check = push(self.check, self.dark_sq, 1.8, false);
        }
        self.white.light = keep_order(self.white.light, self.white.fill, true);
        self.white.shade = keep_order(self.white.shade, self.white.fill, false);
    }
}

fn keep_order(c: u32, fill: u32, lighter: bool) -> u32 {
    if (luminance(c) >= luminance(fill)) == lighter {
        c
    } else {
        blend(fill, if lighter { 0xffffff } else { 0x000000 }, 0.25)
    }
}

/// Move `c` toward white (`up`) or black until it has `ratio` against
/// `other`. Gives up at pure white or black.
fn push(c: u32, other: u32, ratio: f32, up: bool) -> u32 {
    let target = if up { 0xffffff } else { 0x000000 };
    let mut t = 0.0;
    let mut out = c;
    while contrast(out, other) < ratio && t < 1.0 {
        t += 0.04;
        out = blend(c, target, t);
    }
    if contrast(out, other) < ratio {
        // The other direction, from the original colour.
        let alt = if up { 0x000000 } else { 0xffffff };
        let mut t = 0.0;
        let mut o2 = c;
        while contrast(o2, other) < ratio && t < 1.0 {
            t += 0.04;
            o2 = blend(c, alt, t);
        }
        if contrast(o2, other) > contrast(out, other) {
            return o2;
        }
    }
    out
}

/// The colours of the active NIRUX theme.
#[derive(Clone, Debug, PartialEq)]
pub struct NiruxTheme {
    pub name: String,
    pub background: u32,
    pub foreground: u32,
    pub muted: u32,
    pub border: u32,
    pub focus: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
}

const NIRUX_BUILTINS: &[(&str, [u32; 5])] = &[
    (
        "niru-noir",
        [0x0f0f10, 0xe5e5e5, 0xa8a8a8, 0x2a2a2d, 0x5a5a60],
    ),
    (
        "niru-nord",
        [0x2e3440, 0xeceff4, 0x9aa5b1, 0x3b4252, 0x88c0d0],
    ),
    (
        "niru-satie",
        [0x141414, 0xdedad4, 0x8f8b86, 0x2a2724, 0xb08d7d],
    ),
    (
        "niru-carl-larsson",
        [0xf3ece0, 0x3b3228, 0x7d6f5f, 0xd8cdbb, 0xa63d2f],
    ),
    (
        "niru-forest-vigil",
        [0x0b100c, 0xd8ded2, 0x96a292, 0x2b362c, 0x8aa87e],
    ),
    (
        "niru-blood-of-urdr",
        [0x120808, 0xe8d6cf, 0xb09a92, 0x3a1d1b, 0xc96050],
    ),
    (
        "niru-root-and-stone",
        [0x17100b, 0xeadfd2, 0xb5a08c, 0x3a2a1e, 0xc19768],
    ),
    (
        "niru-blue-horizon",
        [0x0b1821, 0xdce6eb, 0x93a6b2, 0x243846, 0x86aec8],
    ),
    (
        "niru-the-norns",
        [0x111110, 0xece9e4, 0xa6a19b, 0x3b3936, 0xc9c2b9],
    ),
    (
        "niru-winter-nights",
        [0x1f232b, 0xead9c3, 0xb9aa9a, 0x4e5157, 0xd8c4aa],
    ),
];

fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}

fn read_toml(path: &Path) -> Option<toml::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    if text.len() > 1 << 20 {
        return None;
    }
    text.parse::<toml::Value>().ok()
}

/// `~/.config/niruwm`, or `None` when this is not a NIRUX desktop.
pub fn niruwm_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(dirs::config_dir)?;
    let d = base.join("niruwm");
    d.join("config.toml").is_file().then_some(d)
}

/// Read the active NIRUX theme from a niruwm config directory.
pub fn load_nirux(dir: &Path) -> Option<NiruxTheme> {
    let config = read_toml(&dir.join("config.toml"))?;
    let name = config
        .get("theme")
        .and_then(|v| v.as_str())
        .unwrap_or("niru-noir")
        .to_string();
    let base = NIRUX_BUILTINS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
        .unwrap_or(NIRUX_BUILTINS[0].1);
    let light = luminance(base[0]) > 0.3;
    let mut t = NiruxTheme {
        name: name.clone(),
        background: base[0],
        foreground: base[1],
        muted: base[2],
        border: base[3],
        focus: base[4],
        success: if light { 0x2f6f41 } else { 0x8fbf7f },
        warning: if light { 0x8c5c1a } else { 0xd7b36a },
        error: if light { 0x9b3737 } else { 0xd77a7a },
    };
    let set = |t: &mut NiruxTheme, key: &str, c: u32| match key {
        "background" => t.background = c,
        "foreground" => t.foreground = c,
        "muted" => t.muted = c,
        "border" => t.border = c,
        "focus" | "accent" => t.focus = c,
        "success" => t.success = c,
        "warning" => t.warning = c,
        "error" => t.error = c,
        _ => {}
    };
    if let Some(file) = read_toml(&dir.join("themes").join(format!("{name}.toml"))) {
        let table = file.get("colors").unwrap_or(&file);
        if let Some(tab) = table.as_table() {
            for (k, v) in tab {
                if let Some(c) = v.as_str().and_then(parse_hex) {
                    set(&mut t, k, c);
                }
            }
        }
    }
    if let Some(file) = read_toml(&dir.join("appearance.toml")) {
        if let Some(tab) = file.get("colors").and_then(|v| v.as_table()) {
            for (k, v) in tab {
                if let Some(c) = v.as_str().and_then(parse_hex) {
                    set(&mut t, k, c);
                }
            }
        }
    }
    Some(t)
}

/// Watches the NIRUX theme files and reports when the theme changed.
pub struct ThemeWatch {
    dir: Option<PathBuf>,
    stamp: Vec<Option<SystemTime>>,
    pub theme: Option<NiruxTheme>,
}

impl ThemeWatch {
    pub fn new() -> Self {
        let dir = niruwm_dir();
        let mut w = ThemeWatch {
            dir,
            stamp: Vec::new(),
            theme: None,
        };
        w.poll();
        w
    }

    /// For tests and screenshots: a fixed theme.
    pub fn fixed(theme: Option<NiruxTheme>) -> Self {
        ThemeWatch {
            dir: None,
            stamp: Vec::new(),
            theme,
        }
    }

    pub fn available(&self) -> bool {
        self.theme.is_some()
    }

    fn files(&self) -> Vec<PathBuf> {
        let Some(d) = &self.dir else {
            return Vec::new();
        };
        let mut v = vec![d.join("config.toml"), d.join("appearance.toml")];
        if let Some(t) = &self.theme {
            v.push(d.join("themes").join(format!("{}.toml", t.name)));
        }
        v
    }

    /// Re-read when a file changed. True when the theme is different.
    pub fn poll(&mut self) -> bool {
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        let stamp: Vec<Option<SystemTime>> = self
            .files()
            .iter()
            .map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .collect();
        if stamp == self.stamp && self.theme.is_some() {
            return false;
        }
        self.stamp = stamp;
        let new = load_nirux(&dir);
        // The theme file list depends on the name; refresh the stamps.
        let changed = new != self.theme;
        self.theme = new;
        self.stamp = self
            .files()
            .iter()
            .map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .collect();
        changed
    }
}

impl Default for ThemeWatch {
    fn default() -> Self {
        Self::new()
    }
}

/// The palette for a configured name ("auto" picks the NIRUX theme when
/// there is one, else C64).
pub fn resolve(name: &str, watch: &ThemeWatch) -> Palette {
    match (name, &watch.theme) {
        ("nirux" | "auto", Some(t)) => Palette::from_nirux(t),
        ("nirux" | "auto", None) => Palette::builtin("c64"),
        (n, _) => Palette::builtin(n),
    }
}

/// The names the settings screen offers, in order.
pub fn choices(watch: &ThemeWatch) -> Vec<&'static str> {
    let mut v = Vec::new();
    if watch.available() {
        v.push("nirux");
    }
    v.extend(BUILTIN);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(p: &Palette) {
        assert!(contrast(p.light_sq, p.dark_sq) >= 1.3, "{} squares", p.name);
        assert!(
            contrast(p.white.fill, p.black.fill) >= 2.9,
            "{} pieces",
            p.name
        );
        assert!(
            contrast(p.white.fill, p.dark_sq) >= 1.55,
            "{} white on dark",
            p.name
        );
        assert!(
            contrast(p.black.fill, p.light_sq) >= 1.75,
            "{} black on light",
            p.name
        );
        assert!(contrast(p.text, p.bg) >= 4.4, "{} text", p.name);
    }

    #[test]
    fn builtins_are_readable() {
        for n in BUILTIN {
            check(&Palette::builtin(n));
        }
    }

    #[test]
    fn every_nirux_theme_is_readable() {
        for (name, c) in NIRUX_BUILTINS {
            let t = NiruxTheme {
                name: name.to_string(),
                background: c[0],
                foreground: c[1],
                muted: c[2],
                border: c[3],
                focus: c[4],
                success: 0x8fbf7f,
                warning: 0xd7b36a,
                error: 0xd77a7a,
            };
            check(&Palette::from_nirux(&t));
        }
        // A hostile theme: everything the same grey.
        let t = NiruxTheme {
            name: "grey".into(),
            background: 0x808080,
            foreground: 0x808080,
            muted: 0x808080,
            border: 0x808080,
            focus: 0x808080,
            success: 0x808080,
            warning: 0x808080,
            error: 0x808080,
        };
        check(&Palette::from_nirux(&t));
    }

    #[test]
    fn reads_theme_files() {
        let d = std::env::temp_dir().join(format!("niruchess-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("themes")).unwrap();
        std::fs::write(d.join("config.toml"), "theme = \"mine\"\n").unwrap();
        std::fs::write(
            d.join("themes/mine.toml"),
            "[colors]\nbackground = \"#102030\"\nfocus = \"abcdef\"\n",
        )
        .unwrap();
        std::fs::write(
            d.join("appearance.toml"),
            "[colors]\nforeground = \"#fafafa\"\n",
        )
        .unwrap();
        let t = load_nirux(&d).unwrap();
        assert_eq!(t.background, 0x102030);
        assert_eq!(t.focus, 0xabcdef);
        assert_eq!(t.foreground, 0xfafafa);
        let _ = std::fs::remove_dir_all(&d);
    }
}
