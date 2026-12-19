//! The game's state machine: screens, menus, the match in progress, input,
//! the computer opponent and the network session. Drawing lives in
//! `draw.rs`; this file decides what happens.
use super::canvas::Canvas;
use super::palette::{self, Palette, ThemeWatch};
use super::timefmt;
use crate::audio::{Audio, Sfx};
use crate::config::{self, Config};
use crate::engine::{self, Engine, SearchRequest};
use crate::game::{self, Game, Outcome};
use crate::net::{self, ColorChoice, Discovery, HostConfig, NetCommand, NetEvent, NetSession};
use cozy_chess::{Color, Move, Piece, Rank, Square};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Escape,
    Backspace,
    Delete,
    Tab,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F11,
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key(Key),
    MouseMove(i32, i32),
    MouseDown(i32, i32),
    MouseUp(i32, i32),
    RightClick(i32, i32),
    Wheel(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    ToggleFullscreen,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Title,
    Main,
    SetupCpu,
    SetupHotseat,
    Network,
    SetupHost,
    Hosting,
    Join,
    Connecting,
    Settings,
    Load,
    Help,
    Play,
    Pause,
    ConfirmResign,
}

/// Who plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Cpu { human: Color, level: u8 },
    Hotseat,
    Net { me: Color },
}

/// A piece in flight between two squares.
#[derive(Clone, Debug)]
pub struct Anim {
    pub pieces: Vec<(Piece, Color, Square, Square)>,
    /// A captured piece that stays visible until the mover arrives.
    pub captured: Option<(Piece, Color, Square)>,
    pub start: f64,
    pub dur: f64,
}

#[derive(Clone, Debug)]
pub struct Clock {
    pub left: [f64; 2],
    pub inc: f64,
    pub base: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NetState {
    Live,
    Reconnecting,
    Gone,
}

/// A game being played or reviewed.
pub struct Match {
    pub game: Game,
    pub mode: Mode,
    pub names: [String; 2],
    pub clock: Option<Clock>,
    pub flipped: bool,
    pub selected: Option<Square>,
    pub cursor: Square,
    pub drag: Option<(Square, i32, i32)>,
    pub anim: Option<Anim>,
    pub promo: Option<(Move, usize)>,
    /// Reviewing the position before this ply (None = the live position).
    pub view: Option<usize>,
    pub thinking: Option<(u64, f64)>,
    pub cpu_result: Option<(Move, f64)>,
    pub peer_draw_offer: bool,
    pub my_draw_offer: bool,
    pub peer_rematch: bool,
    pub my_rematch: bool,
    pub net: Option<NetState>,
    pub over_at: Option<f64>,
    pub scroll: usize,
    pub started: f64,
    pub saved_as: Option<String>,
}

impl Match {
    pub fn new(
        game: Game,
        mode: Mode,
        names: [String; 2],
        clock: Option<(u32, u32)>,
        now: f64,
    ) -> Self {
        let flipped = match mode {
            Mode::Cpu { human, .. } => human == Color::Black,
            Mode::Net { me } => me == Color::Black,
            Mode::Hotseat => false,
        };
        let cursor = if flipped { Square::E7 } else { Square::E2 };
        Match {
            game,
            mode,
            names,
            clock: clock.map(|(b, i)| Clock {
                left: [b as f64, b as f64],
                inc: i as f64,
                base: b as f64,
            }),
            flipped,
            selected: None,
            cursor,
            drag: None,
            anim: None,
            promo: None,
            view: None,
            thinking: None,
            cpu_result: None,
            peer_draw_offer: false,
            my_draw_offer: false,
            peer_rematch: false,
            my_rematch: false,
            net: matches!(mode, Mode::Net { .. }).then_some(NetState::Live),
            over_at: None,
            scroll: 0,
            started: now,
            saved_as: None,
        }
    }

    /// True when a human may move the side to move now.
    pub fn human_to_move(&self) -> bool {
        if self.game.is_over() || self.view.is_some() {
            return false;
        }
        let stm = self.game.side_to_move();
        match self.mode {
            Mode::Cpu { human, .. } => stm == human,
            Mode::Hotseat => true,
            Mode::Net { me } => stm == me && self.net == Some(NetState::Live),
        }
    }

    pub fn cpu_color(&self) -> Option<Color> {
        match self.mode {
            Mode::Cpu { human, .. } => Some(!human),
            _ => None,
        }
    }

    /// The board shown: the live one or the reviewed one.
    pub fn shown(&self) -> &cozy_chess::Board {
        match self.view {
            Some(i) => self.game.board_at(i),
            None => self.game.board(),
        }
    }
}

/// The text being edited, and what it is for.
#[derive(Clone, Debug, PartialEq)]
pub enum EditField {
    Name,
    Address,
}

#[derive(Clone, Debug)]
pub struct Edit {
    pub field: EditField,
    pub buf: String,
}

/// One row of a menu.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub value: Option<String>,
    pub act: Act,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Goto(Screen),
    Back,
    Quit,
    Continue,
    StartCpu,
    StartHotseat,
    StartHost,
    CancelHost,
    Color,
    Level,
    Clock,
    HotseatFlip,
    Palette,
    Crt,
    Sound,
    Volume,
    Coords,
    ShowMoves,
    Animation,
    Name,
    Fullscreen,
    Join(String),
    TypeAddress,
    Rescan,
    Resume,
    Undo,
    FlipBoard,
    OfferDraw,
    Resign,
    ConfirmResign,
    SaveGame,
    NewGame,
    ToMain,
    LoadFile(PathBuf),
    Nothing,
}

fn item(label: &str, act: Act) -> Item {
    Item {
        label: label.into(),
        value: None,
        act,
        enabled: true,
    }
}

fn val(label: &str, value: String, act: Act) -> Item {
    Item {
        label: label.into(),
        value: Some(value),
        act,
        enabled: true,
    }
}

/// A saved game in the load list.
#[derive(Clone, Debug)]
pub struct SavedGame {
    pub path: PathBuf,
    pub title: String,
    pub detail: String,
}

/// A Tailscale peer in the join list.
#[derive(Clone, Debug)]
pub struct Peer {
    pub label: String,
    pub target: String,
    pub detail: String,
}

pub struct Options {
    pub audio: bool,
    pub theme: ThemeWatch,
    pub wake: Wake,
    /// Write config and autosaves (off for screenshots and tests).
    pub persist: bool,
}

pub struct App {
    pub cfg: Config,
    pub screen: Screen,
    pub back_stack: Vec<Screen>,
    pub sel: usize,
    pub hover: Option<usize>,
    pub pal: Palette,
    pub theme: ThemeWatch,
    pub audio: Audio,
    pub now: f64,
    pub t0: Instant,
    pub m: Option<Match>,
    pub edit: Option<Edit>,
    pub toast: Option<(String, f64)>,
    pub error: Option<String>,
    pub mouse: (i32, i32),
    pub requests: Vec<Request>,
    pub quit: bool,
    pub engine: Option<Engine>,
    pub net: Option<NetSession>,
    pub discovery: Option<Discovery>,
    pub ts_peers: Arc<Mutex<Option<Vec<Peer>>>>,
    pub join_target: String,
    pub saved: Vec<SavedGame>,
    pub wake: Wake,
    pub persist: bool,
    pub pending_sfx: Vec<(f64, Sfx)>,
    pub last_theme_poll: f64,
    pub dirty: bool,
    pub seed: u64,
    pub host_addresses: Vec<String>,
    pub fixed_time: Option<f64>,
    pub peer_name: Option<String>,
    /// Announce hosted games on the LAN (off in tests).
    pub announce: bool,
    /// The keyboard was used last on the board (show the cursor).
    pub kbd: bool,
}

const ANIM_NORMAL: f64 = 0.20;
const ANIM_FAST: f64 = 0.10;

impl App {
    pub fn new(cfg: Config, opts: Options) -> Self {
        let pal = palette::resolve(&cfg.palette, &opts.theme);
        let audio = if opts.audio {
            Audio::open(cfg.volume, !cfg.sound)
        } else {
            Audio::silent()
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        App {
            cfg,
            screen: Screen::Title,
            back_stack: Vec::new(),
            sel: 0,
            hover: None,
            pal,
            theme: opts.theme,
            audio,
            now: 0.0,
            t0: Instant::now(),
            m: None,
            edit: None,
            toast: None,
            error: None,
            mouse: (-1, -1),
            requests: Vec::new(),
            quit: false,
            engine: None,
            net: None,
            discovery: None,
            ts_peers: Arc::new(Mutex::new(None)),
            join_target: String::new(),
            saved: Vec::new(),
            wake: opts.wake,
            persist: opts.persist,
            pending_sfx: Vec::new(),
            last_theme_poll: 0.0,
            dirty: true,
            seed,
            host_addresses: Vec::new(),
            fixed_time: None,
            peer_name: None,
            announce: true,
            kbd: false,
        }
    }

    fn rand(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    pub fn sfx(&self, s: Sfx) {
        self.audio.play(s);
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.now + 2.6));
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn wants_quit(&self) -> bool {
        self.quit
    }

    fn save_config(&self) {
        if self.persist {
            if let Err(e) = self.cfg.save() {
                eprintln!("niruchess: could not save settings: {e}");
            }
        }
    }

    pub fn apply_palette(&mut self) {
        self.pal = palette::resolve(&self.cfg.palette, &self.theme);
        self.dirty = true;
    }

    fn anim_dur(&self) -> f64 {
        match self.cfg.animation.as_str() {
            "off" => 0.0,
            "fast" => ANIM_FAST,
            _ => ANIM_NORMAL,
        }
    }

    // ── Screens ─────────────────────────────────────────────────────────

    pub fn goto(&mut self, s: Screen) {
        if s != self.screen {
            self.back_stack.push(self.screen);
        }
        self.enter(s);
    }

    fn enter(&mut self, s: Screen) {
        self.screen = s;
        self.sel = 0;
        self.hover = None;
        self.error = if s == Screen::Join || s == Screen::Connecting {
            self.error.take()
        } else {
            None
        };
        self.dirty = true;
        match s {
            Screen::Join => self.start_join_screen(),
            Screen::Load => self.scan_saved(),
            Screen::Main => {
                self.back_stack.clear();
                self.discovery = None;
            }
            _ => {}
        }
        // Skip disabled first rows.
        let items = self.items();
        if let Some(i) = items.iter().position(|i| i.enabled) {
            self.sel = i;
        }
    }

    fn back(&mut self) {
        match self.screen {
            Screen::Hosting | Screen::Connecting => {
                self.net = None;
            }
            Screen::Join => {
                self.discovery = None;
            }
            _ => {}
        }
        let prev = self.back_stack.pop().unwrap_or(Screen::Main);
        let prev = if matches!(prev, Screen::Hosting | Screen::Connecting) {
            Screen::Network
        } else {
            prev
        };
        self.enter(prev);
        self.sfx(Sfx::Blip);
    }

    /// The menu rows of the current screen.
    pub fn items(&self) -> Vec<Item> {
        let c = &self.cfg;
        let onoff = |b: bool| {
            if b {
                "ON".to_string()
            } else {
                "OFF".to_string()
            }
        };
        match self.screen {
            Screen::Main => {
                let mut v = Vec::new();
                if self.continue_available() {
                    v.push(item("CONTINUE GAME", Act::Continue));
                }
                v.push(item("PLAY THE COMPUTER", Act::Goto(Screen::SetupCpu)));
                v.push(item(
                    "TWO PLAYERS, ONE COMPUTER",
                    Act::Goto(Screen::SetupHotseat),
                ));
                v.push(item("NETWORK GAME", Act::Goto(Screen::Network)));
                v.push(item("LOAD GAME", Act::Goto(Screen::Load)));
                v.push(item("SETTINGS", Act::Goto(Screen::Settings)));
                v.push(item("HELP", Act::Goto(Screen::Help)));
                v.push(item("QUIT", Act::Quit));
                v
            }
            Screen::SetupCpu => vec![
                val("YOUR COLOUR", c.color.to_uppercase(), Act::Color),
                val(
                    "LEVEL",
                    format!(
                        "{} {}",
                        c.level,
                        engine::LEVEL_NAMES[(c.level.clamp(1, 5) - 1) as usize]
                    ),
                    Act::Level,
                ),
                val("CLOCK", clock_label(&c.clock), Act::Clock),
                item("START GAME", Act::StartCpu),
                item("BACK", Act::Back),
            ],
            Screen::SetupHotseat => vec![
                val("CLOCK", clock_label(&c.clock), Act::Clock),
                val(
                    "TURN BOARD EACH MOVE",
                    onoff(c.hotseat_flip),
                    Act::HotseatFlip,
                ),
                item("START GAME", Act::StartHotseat),
                item("BACK", Act::Back),
            ],
            Screen::Network => vec![
                item("HOST A GAME", Act::Goto(Screen::SetupHost)),
                item("JOIN A GAME", Act::Goto(Screen::Join)),
                val(
                    "YOUR NAME",
                    self.edit_or(EditField::Name, &c.player_name),
                    Act::Name,
                ),
                item("BACK", Act::Back),
            ],
            Screen::SetupHost => vec![
                val("YOUR COLOUR", c.color.to_uppercase(), Act::Color),
                val("CLOCK", clock_label(&c.clock), Act::Clock),
                val(
                    "YOUR NAME",
                    self.edit_or(EditField::Name, &c.player_name),
                    Act::Name,
                ),
                item("START HOSTING", Act::StartHost),
                item("BACK", Act::Back),
            ],
            Screen::Hosting => vec![item("CANCEL", Act::CancelHost)],
            Screen::Connecting => vec![item("CANCEL", Act::Back)],
            Screen::Join => {
                let mut v = Vec::new();
                if let Some(d) = &self.discovery {
                    for h in d.hosts() {
                        v.push(Item {
                            label: format!("LAN  {}", font_safe(&h.name, 16)),
                            value: Some(h.addr.ip().to_string()),
                            act: Act::Join(h.addr.to_string()),
                            enabled: true,
                        });
                    }
                }
                if let Ok(g) = self.ts_peers.lock() {
                    if let Some(peers) = g.as_ref() {
                        for p in peers {
                            v.push(Item {
                                label: format!("NET  {}", font_safe(&p.label, 16)),
                                value: Some(p.detail.clone()),
                                act: Act::Join(p.target.clone()),
                                enabled: true,
                            });
                        }
                    }
                }
                v.push(val(
                    "ADDRESS",
                    self.edit_or(
                        EditField::Address,
                        if c.last_address.is_empty() {
                            "TYPE IT"
                        } else {
                            &c.last_address
                        },
                    ),
                    Act::TypeAddress,
                ));
                v.push(item("REFRESH", Act::Rescan));
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Settings => {
                let mut v = vec![
                    val(
                        "PALETTE",
                        palette_value(&c.palette, &self.theme),
                        Act::Palette,
                    ),
                    val("CRT EFFECT", onoff(c.crt), Act::Crt),
                    val("SOUND", onoff(c.sound), Act::Sound),
                    val("VOLUME", format!("{}", c.volume), Act::Volume),
                    val("COORDINATES", onoff(c.coordinates), Act::Coords),
                    val("SHOW LEGAL MOVES", onoff(c.show_moves), Act::ShowMoves),
                    val("ANIMATION", c.animation.to_uppercase(), Act::Animation),
                    val(
                        "YOUR NAME",
                        self.edit_or(EditField::Name, &c.player_name),
                        Act::Name,
                    ),
                    val("FULLSCREEN", onoff(c.fullscreen), Act::Fullscreen),
                    item("BACK", Act::Back),
                ];
                if self.audio.tried && !self.audio.available() {
                    v[2].value = Some(format!("{} (NO DEVICE)", onoff(c.sound)));
                }
                v
            }
            Screen::Load => {
                let mut v: Vec<Item> = self
                    .saved
                    .iter()
                    .map(|s| Item {
                        label: s.title.clone(),
                        value: Some(s.detail.clone()),
                        act: Act::LoadFile(s.path.clone()),
                        enabled: true,
                    })
                    .collect();
                if v.is_empty() {
                    v.push(Item {
                        label: "NO SAVED GAMES YET".into(),
                        value: None,
                        act: Act::Nothing,
                        enabled: false,
                    });
                }
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Help => vec![item("BACK", Act::Back)],
            Screen::Pause => {
                let m = self.m.as_ref();
                let net = matches!(m.map(|m| m.mode), Some(Mode::Net { .. }));
                let over = m.map(|m| m.game.is_over()).unwrap_or(true);
                let mut v = vec![item("RESUME", Act::Resume)];
                if !net {
                    v.push(Item {
                        enabled: m.map(|m| !m.game.is_empty()).unwrap_or(false),
                        ..item("TAKE BACK MOVE", Act::Undo)
                    });
                }
                v.push(item("TURN BOARD", Act::FlipBoard));
                if !over {
                    if net || matches!(m.map(|m| m.mode), Some(Mode::Hotseat)) {
                        v.push(item("OFFER DRAW", Act::OfferDraw));
                    }
                    v.push(item("RESIGN", Act::Resign));
                }
                v.push(item("SAVE GAME (PGN)", Act::SaveGame));
                v.push(item("NEW GAME", Act::NewGame));
                v.push(item("SETTINGS", Act::Goto(Screen::Settings)));
                v.push(item("MAIN MENU", Act::ToMain));
                v
            }
            Screen::ConfirmResign => vec![
                item("YES, RESIGN", Act::ConfirmResign),
                item("NO", Act::Back),
            ],
            Screen::Title | Screen::Play => Vec::new(),
        }
    }

    fn edit_or(&self, f: EditField, current: &str) -> String {
        match &self.edit {
            Some(e) if e.field == f => {
                let cursor = if ((self.now * 2.0) as i64) % 2 == 0 {
                    "_"
                } else {
                    " "
                };
                format!("{}{}", e.buf, cursor)
            }
            _ => current.to_string(),
        }
    }

    pub fn continue_available(&self) -> bool {
        self.persist && config::Config::current_game_path().is_some_and(|p| p.is_file())
    }

    pub fn menu_title(&self) -> &'static str {
        match self.screen {
            Screen::Main => "MAIN MENU",
            Screen::SetupCpu => "PLAY THE COMPUTER",
            Screen::SetupHotseat => "TWO PLAYERS",
            Screen::Network => "NETWORK GAME",
            Screen::SetupHost => "HOST A GAME",
            Screen::Hosting => "HOSTING",
            Screen::Join => "JOIN A GAME",
            Screen::Connecting => "CONNECTING",
            Screen::Settings => "SETTINGS",
            Screen::Load => "LOAD GAME",
            Screen::Help => "HELP",
            Screen::Pause => "PAUSED",
            Screen::ConfirmResign => "RESIGN THIS GAME?",
            Screen::Title | Screen::Play => "",
        }
    }

    // ── Input ───────────────────────────────────────────────────────────

    pub fn input(&mut self, ev: Input) {
        self.dirty = true;
        // Global keys.
        if let Input::Key(k) = ev {
            if self.edit.is_some() {
                self.edit_key(k);
                return;
            }
            match k {
                Key::F11 => {
                    self.cfg.fullscreen = !self.cfg.fullscreen;
                    self.requests.push(Request::ToggleFullscreen);
                    self.save_config();
                    return;
                }
                Key::Char('m') | Key::Char('M') => {
                    self.toggle_sound();
                    return;
                }
                Key::Char('c') | Key::Char('C') if self.screen != Screen::Join => {
                    self.cfg.crt = !self.cfg.crt;
                    self.toast(if self.cfg.crt {
                        "CRT EFFECT ON"
                    } else {
                        "CRT EFFECT OFF"
                    });
                    self.save_config();
                    return;
                }
                Key::Char('p') | Key::Char('P') => {
                    self.cycle_palette(1);
                    return;
                }
                _ => {}
            }
        }
        match self.screen {
            Screen::Title => match ev {
                Input::Key(Key::Escape) => self.quit = true,
                Input::Key(_) | Input::MouseDown(..) => {
                    self.sfx(Sfx::Select);
                    self.goto(Screen::Main);
                }
                _ => {}
            },
            Screen::Play => self.play_input(ev),
            _ => self.menu_input(ev),
        }
    }

    fn toggle_sound(&mut self) {
        self.cfg.sound = !self.cfg.sound;
        self.audio.muted = !self.cfg.sound;
        self.toast(if self.cfg.sound {
            "SOUND ON"
        } else {
            "SOUND OFF"
        });
        if self.cfg.sound {
            self.sfx(Sfx::Blip);
        }
        self.save_config();
    }

    fn cycle_palette(&mut self, dir: i32) {
        let mut names: Vec<&str> = vec!["auto"];
        names.extend(palette::choices(&self.theme));
        if !self.theme.available() {
            names.retain(|n| *n != "auto");
        } else {
            names.retain(|n| *n != "nirux");
        }
        let i = names
            .iter()
            .position(|n| *n == self.cfg.palette)
            .unwrap_or(0) as i32;
        let n = names.len() as i32;
        self.cfg.palette = names[((i + dir).rem_euclid(n)) as usize].to_string();
        self.apply_palette();
        let label = palette_value(&self.cfg.palette, &self.theme);
        self.toast(format!("PALETTE: {label}"));
        self.save_config();
    }

    fn edit_key(&mut self, k: Key) {
        let Some(e) = self.edit.as_mut() else { return };
        match k {
            Key::Enter => {
                let e = self.edit.take().expect("editing");
                match e.field {
                    EditField::Name => {
                        self.cfg.player_name = config::sanitize_name(&e.buf);
                        self.save_config();
                    }
                    EditField::Address => {
                        let t = e.buf.trim().to_string();
                        if !t.is_empty() {
                            self.cfg.last_address = t.clone();
                            self.save_config();
                            self.connect(t);
                        }
                    }
                }
                self.sfx(Sfx::Select);
            }
            Key::Escape => {
                self.edit = None;
            }
            Key::Backspace | Key::Delete => {
                e.buf.pop();
            }
            Key::Char(c) => {
                let max = if e.field == EditField::Name { 16 } else { 64 };
                let ok = match e.field {
                    EditField::Name => c.is_ascii_graphic() || c == ' ',
                    EditField::Address => c.is_ascii_alphanumeric() || ".:-[]%_".contains(c),
                };
                if ok && e.buf.chars().count() < max {
                    e.buf.push(c);
                }
            }
            Key::Space if e.field == EditField::Name && e.buf.len() < 16 => {
                e.buf.push(' ');
            }
            _ => {}
        }
    }

    fn menu_input(&mut self, ev: Input) {
        let items = self.items();
        let n = items.len();
        match ev {
            Input::Key(Key::Up) | Input::Key(Key::Char('k')) => self.move_sel(&items, -1),
            Input::Key(Key::Down) | Input::Key(Key::Char('j')) | Input::Key(Key::Tab) => {
                self.move_sel(&items, 1)
            }
            Input::Key(Key::Home) => self.sel = 0,
            Input::Key(Key::End) => self.sel = n.saturating_sub(1),
            Input::Key(Key::Left) => self.activate(&items, -1),
            Input::Key(Key::Right) => self.activate(&items, 1),
            Input::Key(Key::Enter) | Input::Key(Key::Space) => self.activate(&items, 0),
            Input::Key(Key::Escape) | Input::Key(Key::Backspace) => {
                if self.screen == Screen::Main {
                    self.enter(Screen::Title);
                } else if self.screen == Screen::Pause {
                    self.resume();
                } else {
                    self.back();
                }
            }
            Input::Key(Key::Char('r')) | Input::Key(Key::Char('R'))
                if self.screen == Screen::Join =>
            {
                self.rescan();
            }
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                let h = super::draw::menu_hit(self, x, y);
                if let Some(i) = h {
                    if items.get(i).is_some_and(|it| it.enabled) && self.sel != i {
                        self.sel = i;
                    }
                }
                self.hover = h;
            }
            Input::MouseDown(x, y) => {
                if let Some(i) = super::draw::menu_hit(self, x, y) {
                    if items.get(i).is_some_and(|it| it.enabled) {
                        self.sel = i;
                        self.activate(&items, 0);
                    }
                }
            }
            Input::RightClick(..) => {
                if self.screen == Screen::Pause {
                    self.resume();
                } else if self.screen != Screen::Main {
                    self.back();
                }
            }
            Input::Wheel(d) => self.move_sel(&items, -d.signum()),
            _ => {}
        }
    }

    fn move_sel(&mut self, items: &[Item], dir: i32) {
        if items.is_empty() {
            return;
        }
        let n = items.len() as i32;
        let mut i = self.sel as i32;
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            if items[i as usize].enabled {
                break;
            }
        }
        if i as usize != self.sel {
            self.sel = i as usize;
            self.sfx(Sfx::Blip);
        }
    }

    /// Activate the selected row. `dir` is -1/+1 for left/right on a
    /// value row, 0 for Enter or a click.
    fn activate(&mut self, items: &[Item], dir: i32) {
        let Some(it) = items.get(self.sel) else {
            return;
        };
        if !it.enabled {
            return;
        }
        let step = if dir == 0 { 1 } else { dir };
        let is_value = it.value.is_some();
        if dir != 0 && !is_value {
            return;
        }
        match it.act.clone() {
            Act::Goto(s) => {
                self.sfx(Sfx::Select);
                self.goto(s);
            }
            Act::Back => self.back(),
            Act::Quit => self.quit = true,
            Act::Continue => self.continue_game(),
            Act::StartCpu => self.start_cpu(),
            Act::StartHotseat => self.start_hotseat(),
            Act::StartHost => self.start_host(),
            Act::CancelHost => {
                self.net = None;
                self.back();
            }
            Act::Color => {
                let v = ["white", "black", "random"];
                self.cfg.color = cycle(&v, &self.cfg.color, step);
                self.changed();
            }
            Act::Level => {
                self.cfg.level = ((self.cfg.level as i32 - 1 + step).rem_euclid(5) + 1) as u8;
                self.changed();
            }
            Act::Clock => {
                let v: Vec<&str> = config::CLOCKS.iter().map(|c| c.0).collect();
                self.cfg.clock = cycle(&v, &self.cfg.clock, step);
                self.changed();
            }
            Act::HotseatFlip => {
                self.cfg.hotseat_flip = !self.cfg.hotseat_flip;
                self.changed();
            }
            Act::Palette => {
                self.cycle_palette(step);
                self.sfx(Sfx::Blip);
            }
            Act::Crt => {
                self.cfg.crt = !self.cfg.crt;
                self.changed();
            }
            Act::Sound => self.toggle_sound(),
            Act::Volume => {
                self.cfg.volume =
                    (self.cfg.volume as i32 + if dir == 0 { 1 } else { dir }).rem_euclid(11) as u8;
                self.audio.set_volume(self.cfg.volume);
                self.changed();
            }
            Act::Coords => {
                self.cfg.coordinates = !self.cfg.coordinates;
                self.changed();
            }
            Act::ShowMoves => {
                self.cfg.show_moves = !self.cfg.show_moves;
                self.changed();
            }
            Act::Animation => {
                let v = ["off", "fast", "normal"];
                self.cfg.animation = cycle(&v, &self.cfg.animation, step);
                self.changed();
            }
            Act::Name => {
                if dir == 0 {
                    self.edit = Some(Edit {
                        field: EditField::Name,
                        buf: self.cfg.player_name.clone(),
                    });
                }
            }
            Act::Fullscreen => {
                self.cfg.fullscreen = !self.cfg.fullscreen;
                self.requests.push(Request::ToggleFullscreen);
                self.changed();
            }
            Act::Join(target) => {
                if dir == 0 {
                    self.connect(target);
                }
            }
            Act::TypeAddress => {
                if dir == 0 {
                    self.edit = Some(Edit {
                        field: EditField::Address,
                        buf: self.cfg.last_address.clone(),
                    });
                }
            }
            Act::Rescan => self.rescan(),
            Act::Resume => self.resume(),
            Act::Undo => {
                self.undo();
                self.resume();
            }
            Act::FlipBoard => {
                if let Some(m) = self.m.as_mut() {
                    m.flipped = !m.flipped;
                }
                self.resume();
            }
            Act::OfferDraw => {
                self.offer_draw();
                self.resume();
            }
            Act::Resign => self.goto(Screen::ConfirmResign),
            Act::ConfirmResign => {
                self.resign();
                self.screen = Screen::Play;
                self.back_stack.clear();
            }
            Act::SaveGame => {
                self.save_game();
                self.resume();
            }
            Act::NewGame => self.new_game_same_mode(),
            Act::ToMain => self.go_main(),
            Act::LoadFile(p) => self.load_file(&p),
            Act::Nothing => {}
        }
    }

    fn changed(&mut self) {
        self.sfx(Sfx::Blip);
        self.save_config();
    }

    fn resume(&mut self) {
        if self.m.is_some() {
            self.screen = Screen::Play;
            self.back_stack.clear();
            self.dirty = true;
            self.sfx(Sfx::Blip);
        } else {
            self.enter(Screen::Main);
        }
    }

    fn go_main(&mut self) {
        self.autosave();
        self.leave_match();
        self.enter(Screen::Main);
        self.sfx(Sfx::Blip);
    }

    fn leave_match(&mut self) {
        if let Some(e) = &self.engine {
            e.stop();
        }
        if let Some(n) = self.net.take() {
            n.send(NetCommand::Leave);
        }
        self.m = None;
    }

    pub fn on_exit(&mut self) {
        self.autosave();
        self.leave_match();
        self.save_config();
    }

    // ── Starting games ──────────────────────────────────────────────────

    fn pick_color(&mut self) -> Color {
        match self.cfg.color.as_str() {
            "black" => Color::Black,
            "random" => {
                if self.rand() & 1 == 0 {
                    Color::White
                } else {
                    Color::Black
                }
            }
            _ => Color::White,
        }
    }

    pub fn start_cpu(&mut self) {
        let human = self.pick_color();
        let level = self.cfg.level;
        self.begin_cpu(Game::new(), human, level);
    }

    fn begin_cpu(&mut self, game: Game, human: Color, level: u8) {
        self.leave_match();
        let cpu_name = format!(
            "CPU {}",
            engine::LEVEL_NAMES[(level.clamp(1, 5) - 1) as usize]
        );
        let me = self.cfg.player_name.clone();
        let names = if human == Color::White {
            [me, cpu_name]
        } else {
            [cpu_name, me]
        };
        let clock = config::clock_of(&self.cfg.clock);
        let m = Match::new(game, Mode::Cpu { human, level }, names, clock, self.now);
        self.begin(m);
        if let Some(e) = &self.engine {
            e.new_game();
        }
    }

    pub fn start_hotseat(&mut self) {
        self.leave_match();
        let clock = config::clock_of(&self.cfg.clock);
        let m = Match::new(
            Game::new(),
            Mode::Hotseat,
            ["WHITE".into(), "BLACK".into()],
            clock,
            self.now,
        );
        self.begin(m);
    }

    fn begin(&mut self, m: Match) {
        self.m = Some(m);
        self.screen = Screen::Play;
        self.back_stack.clear();
        self.dirty = true;
        self.sfx(Sfx::Jingle);
        self.autosave();
    }

    fn new_game_same_mode(&mut self) {
        let mode = self.m.as_ref().map(|m| m.mode);
        match mode {
            Some(Mode::Cpu { human, level }) => {
                let human = if self.cfg.color == "random" {
                    self.pick_color()
                } else {
                    human
                };
                self.remove_autosave();
                self.begin_cpu(Game::new(), human, level);
            }
            Some(Mode::Hotseat) => {
                self.remove_autosave();
                self.start_hotseat();
            }
            Some(Mode::Net { .. }) => self.offer_rematch(),
            None => self.enter(Screen::Main),
        }
    }

    fn continue_game(&mut self) {
        let Some(p) = Config::current_game_path() else {
            return;
        };
        self.load_file(&p);
    }

    // ── Saving and loading ──────────────────────────────────────────────

    fn pgn_tags(&self, m: &Match) -> Vec<(&'static str, String)> {
        let mut tags = vec![
            (
                "Event",
                match m.mode {
                    Mode::Cpu { .. } => "NIRUCHESS vs computer".to_string(),
                    Mode::Hotseat => "NIRUCHESS two players".to_string(),
                    Mode::Net { .. } => "NIRUCHESS network game".to_string(),
                },
            ),
            ("Site", "NIRUCHESS".to_string()),
            ("Date", timefmt::pgn_date()),
            ("Round", "-".to_string()),
            ("White", m.names[0].clone()),
            ("Black", m.names[1].clone()),
        ];
        match m.mode {
            Mode::Cpu { human, level } => {
                tags.push(("NiruchessMode", "cpu".into()));
                tags.push(("NiruchessLevel", level.to_string()));
                tags.push((
                    "NiruchessHuman",
                    if human == Color::White {
                        "w".into()
                    } else {
                        "b".into()
                    },
                ));
            }
            Mode::Hotseat => tags.push(("NiruchessMode", "hotseat".into())),
            Mode::Net { .. } => tags.push(("NiruchessMode", "network".into())),
        }
        if let Some(c) = &m.clock {
            tags.push(("TimeControl", format!("{}+{}", c.base as u32, c.inc as u32)));
        }
        tags
    }

    fn autosave(&mut self) {
        if !self.persist {
            return;
        }
        let Some(m) = self.m.as_ref() else { return };
        if matches!(m.mode, Mode::Net { .. }) {
            return;
        }
        let Some(p) = Config::current_game_path() else {
            return;
        };
        if m.game.is_over() || m.game.is_empty() {
            let _ = std::fs::remove_file(&p);
            return;
        }
        let text = m.game.to_pgn(&self.pgn_tags(m));
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, text);
    }

    fn remove_autosave(&self) {
        if self.persist {
            if let Some(p) = Config::current_game_path() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn save_game(&mut self) {
        let Some(m) = self.m.as_ref() else { return };
        let Some(dir) = Config::games_dir() else {
            self.toast("NO PLACE TO SAVE GAMES");
            return;
        };
        if !self.persist {
            self.toast("SAVED");
            return;
        }
        let text = m.game.to_pgn(&self.pgn_tags(m));
        let name = format!("niruchess-{}.pgn", timefmt::stamp());
        let path = dir.join(&name);
        let res = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, text));
        match res {
            Ok(()) => {
                if let Some(m) = self.m.as_mut() {
                    m.saved_as = Some(name.clone());
                }
                self.toast(format!("SAVED {name}"));
                self.sfx(Sfx::Select);
            }
            Err(e) => {
                self.toast(format!("SAVE FAILED: {e}"));
                self.sfx(Sfx::Illegal);
            }
        }
    }

    fn scan_saved(&mut self) {
        self.saved.clear();
        let Some(dir) = Config::games_dir() else {
            return;
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("pgn"))
            })
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        for (_, p) in files.into_iter().take(40) {
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let (title, detail) = match game::from_pgn(&text) {
                Ok(g) => (
                    format!(
                        "{} - {}",
                        font_safe(g.tag("White").unwrap_or("?"), 10),
                        font_safe(g.tag("Black").unwrap_or("?"), 10)
                    ),
                    format!("{} {}", g.tag("Date").unwrap_or(""), g.result),
                ),
                Err(_) => (
                    font_safe(&p.file_name().unwrap_or_default().to_string_lossy(), 24),
                    "UNREADABLE".into(),
                ),
            };
            self.saved.push(SavedGame {
                path: p,
                title,
                detail,
            });
        }
    }

    fn load_file(&mut self, p: &std::path::Path) {
        let text = match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                self.toast(format!("CANNOT READ: {e}"));
                self.sfx(Sfx::Illegal);
                return;
            }
        };
        let pg = match game::from_pgn(&text) {
            Ok(g) => g,
            Err(e) => {
                self.toast(format!("BAD PGN: {}", font_safe(&e, 40)));
                self.sfx(Sfx::Illegal);
                return;
            }
        };
        let names = [
            pg.tag("White").unwrap_or("WHITE").to_string(),
            pg.tag("Black").unwrap_or("BLACK").to_string(),
        ];
        let mode = match (pg.tag("NiruchessMode"), pg.game.is_over()) {
            (Some("cpu"), false) => {
                let level = pg
                    .tag("NiruchessLevel")
                    .and_then(|l| l.parse().ok())
                    .unwrap_or(2u8)
                    .clamp(1, 5);
                let human = if pg.tag("NiruchessHuman") == Some("b") {
                    Color::Black
                } else {
                    Color::White
                };
                Mode::Cpu { human, level }
            }
            _ => Mode::Hotseat,
        };
        let clock = pg.tag("TimeControl").and_then(|t| {
            let (b, i) = t.split_once('+')?;
            Some((b.parse().ok()?, i.parse().ok()?))
        });
        self.leave_match();
        let mut m = Match::new(pg.game, mode, names, clock, self.now);
        if m.game.is_over() {
            m.over_at = Some(self.now - 10.0);
        }
        m.scroll = usize::MAX;
        self.m = Some(m);
        self.screen = Screen::Play;
        self.back_stack.clear();
        self.sfx(Sfx::Select);
        self.toast("GAME LOADED");
    }

    // ── Network ─────────────────────────────────────────────────────────

    fn start_host(&mut self) {
        let color = match self.cfg.color.as_str() {
            "black" => ColorChoice::Black,
            "random" => ColorChoice::Random,
            _ => ColorChoice::White,
        };
        let cfg = HostConfig {
            port: self.cfg.port,
            name: self.cfg.player_name.clone(),
            color,
            clock: config::clock_of(&self.cfg.clock),
            discovery_port: net::DISCOVERY_PORT,
            announce: self.announce,
        };
        match NetSession::host(cfg, self.wake.clone()) {
            Ok(s) => {
                self.net = Some(s);
                self.host_addresses = net::local_addresses()
                    .into_iter()
                    .filter(|ip| !ip.is_loopback())
                    .map(|ip| ip.to_string())
                    .take(4)
                    .collect();
                self.goto(Screen::Hosting);
                self.sfx(Sfx::Select);
            }
            Err(e) => {
                self.toast(format!("CANNOT HOST: {e}"));
                self.sfx(Sfx::Illegal);
            }
        }
    }

    fn start_join_screen(&mut self) {
        if self.discovery.is_none() {
            match Discovery::start(net::DISCOVERY_PORT, self.wake.clone()) {
                Ok(d) => self.discovery = Some(d),
                Err(e) => self.error = Some(format!("LAN SEARCH UNAVAILABLE: {e}")),
            }
        }
        self.fetch_tailscale();
    }

    fn rescan(&mut self) {
        self.discovery = None;
        self.start_join_screen();
        self.sfx(Sfx::Blip);
        self.toast("SEARCHING...");
    }

    fn fetch_tailscale(&mut self) {
        let slot = self.ts_peers.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let peers: Vec<Peer> = net::tailscale_peers()
                .into_iter()
                .filter(|p| p.online)
                .map(|p| Peer {
                    label: p.name.clone(),
                    target: p.ip.to_string(),
                    detail: format!("{} {}", p.ip, p.os.to_uppercase()),
                })
                .collect();
            if let Ok(mut g) = slot.lock() {
                *g = Some(peers);
            }
            wake();
        });
    }

    fn connect(&mut self, target: String) {
        self.join_target = target.clone();
        match NetSession::join(&target, self.cfg.player_name.clone(), self.wake.clone()) {
            Ok(s) => {
                self.net = Some(s);
                self.error = None;
                self.goto(Screen::Connecting);
            }
            Err(e) => {
                self.error = Some(format!("{e}").to_uppercase());
                self.sfx(Sfx::Illegal);
            }
        }
    }

    fn poll_net(&mut self) {
        while let Some(ev) = self.net.as_ref().and_then(|n| n.poll()) {
            self.dirty = true;
            self.net_event(ev);
        }
    }

    fn net_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Listening { .. } => {}
            NetEvent::PeerConnected { name, .. } => {
                self.sfx(Sfx::Connect);
                self.toast(format!("{} CONNECTED", font_safe(&name, 16)));
                if let Some(m) = self.m.as_mut() {
                    m.names_peer(&name);
                }
                self.peer_name = Some(name);
            }
            NetEvent::Start {
                my_color, clock, ..
            } => {
                let peer = self.peer_name.clone().unwrap_or_else(|| "OPPONENT".into());
                let me = self.cfg.player_name.clone();
                let names = if my_color == Color::White {
                    [me, peer]
                } else {
                    [peer, me]
                };
                let m = Match::new(
                    Game::new(),
                    Mode::Net { me: my_color },
                    names,
                    clock,
                    self.now,
                );
                self.m = Some(m);
                self.screen = Screen::Play;
                self.back_stack.clear();
                self.discovery = None;
                self.sfx(Sfx::Jingle);
            }
            NetEvent::Move { uci, clock_ms, .. } => {
                let Some(m) = self.m.as_ref() else { return };
                let Some(mv) = game::parse_uci(m.game.board(), &uci) else {
                    self.toast("OPPONENT SENT AN ILLEGAL MOVE");
                    if let Some(n) = self.net.take() {
                        n.send(NetCommand::Leave);
                    }
                    if let Some(m) = self.m.as_mut() {
                        m.net = Some(NetState::Gone);
                    }
                    return;
                };
                let mover = m.game.side_to_move();
                self.make_move(mv);
                if let (Some(ms), Some(m)) = (clock_ms, self.m.as_mut()) {
                    if let Some(c) = m.clock.as_mut() {
                        c.left[mover as usize] = ms as f64 / 1000.0;
                    }
                }
            }
            NetEvent::DrawOffered => {
                if let Some(m) = self.m.as_mut() {
                    m.peer_draw_offer = true;
                }
                self.sfx(Sfx::Select);
            }
            NetEvent::DrawAccepted => {
                if let Some(m) = self.m.as_mut() {
                    m.game.finish(Outcome::Agreed);
                }
                self.game_ended();
            }
            NetEvent::DrawDeclined => {
                if let Some(m) = self.m.as_mut() {
                    m.my_draw_offer = false;
                }
                self.toast("DRAW DECLINED");
            }
            NetEvent::Resigned => {
                if let Some(m) = self.m.as_mut() {
                    if let Mode::Net { me } = m.mode {
                        m.game.finish(Outcome::Resigned { winner: me });
                    }
                }
                self.game_ended();
            }
            NetEvent::Flagged => {
                if let Some(m) = self.m.as_mut() {
                    if let Mode::Net { me } = m.mode {
                        m.game.flag(!me);
                    }
                }
                self.game_ended();
            }
            NetEvent::RematchOffered => {
                if let Some(m) = self.m.as_mut() {
                    m.peer_rematch = true;
                }
                self.sfx(Sfx::Select);
                self.toast("OPPONENT WANTS A REMATCH");
            }
            NetEvent::RematchDeclined => {
                if let Some(m) = self.m.as_mut() {
                    m.my_rematch = false;
                }
                self.toast("REMATCH DECLINED");
            }
            NetEvent::Disconnected { retrying } => {
                if let Some(m) = self.m.as_mut() {
                    m.net = Some(if retrying {
                        NetState::Reconnecting
                    } else {
                        NetState::Gone
                    });
                    m.drag = None;
                    m.selected = None;
                }
                if self.screen == Screen::Connecting || self.screen == Screen::Hosting {
                    if !retrying {
                        self.error = Some("CONNECTION CLOSED".into());
                        self.net = None;
                        self.enter(Screen::Join);
                    }
                } else {
                    self.toast(if retrying {
                        "CONNECTION LOST. RECONNECTING..."
                    } else {
                        "CONNECTION LOST"
                    });
                }
            }
            NetEvent::Resumed { moves } => {
                self.toast("RECONNECTED");
                self.sfx(Sfx::Connect);
                if let Some(m) = self.m.as_mut() {
                    m.net = Some(NetState::Live);
                    if m.game.uci_moves() != moves {
                        let mut g = Game::new();
                        for u in &moves {
                            if g.play_uci(u).is_err() {
                                break;
                            }
                        }
                        m.game = g;
                        m.anim = None;
                        m.view = None;
                    }
                }
            }
            NetEvent::PeerLeft => {
                let mut ended = false;
                if let Some(m) = self.m.as_mut() {
                    m.net = Some(NetState::Gone);
                    if !m.game.is_over() {
                        if let Mode::Net { me } = m.mode {
                            m.game.finish(Outcome::Abandoned { winner: me });
                            ended = true;
                        }
                    }
                }
                self.toast("OPPONENT LEFT");
                if ended {
                    self.game_ended();
                }
                if self.screen != Screen::Play {
                    self.net = None;
                }
            }
            NetEvent::Error(e) => {
                let msg = format!("NETWORK: {}", font_safe(&e.to_uppercase(), 40));
                match self.screen {
                    Screen::Connecting | Screen::Hosting | Screen::Join => {
                        self.net = None;
                        self.error = Some(msg);
                        if self.screen == Screen::Connecting {
                            self.enter(Screen::Join);
                        }
                        self.sfx(Sfx::Illegal);
                    }
                    _ => {
                        if let Some(m) = self.m.as_mut() {
                            m.net = Some(NetState::Gone);
                        }
                        self.toast(msg);
                    }
                }
            }
        }
    }

    fn net_send(&self, cmd: NetCommand) {
        if let Some(n) = &self.net {
            n.send(cmd);
        }
    }

    fn offer_draw(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        if m.game.is_over() {
            return;
        }
        match m.mode {
            Mode::Net { .. } => {
                if m.peer_draw_offer {
                    m.game.finish(Outcome::Agreed);
                    self.net_send(NetCommand::AcceptDraw);
                    self.game_ended();
                } else {
                    m.my_draw_offer = true;
                    self.net_send(NetCommand::OfferDraw);
                    self.toast("DRAW OFFERED");
                }
            }
            Mode::Hotseat => {
                m.game.finish(Outcome::Agreed);
                self.game_ended();
            }
            Mode::Cpu { .. } => {}
        }
    }

    fn answer_draw(&mut self, accept: bool) {
        let Some(m) = self.m.as_mut() else { return };
        if !m.peer_draw_offer {
            return;
        }
        m.peer_draw_offer = false;
        if accept {
            m.game.finish(Outcome::Agreed);
            self.net_send(NetCommand::AcceptDraw);
            self.game_ended();
        } else {
            self.net_send(NetCommand::DeclineDraw);
        }
    }

    fn resign(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        if m.game.is_over() {
            return;
        }
        let loser = match m.mode {
            Mode::Cpu { human, .. } => human,
            Mode::Net { me } => me,
            Mode::Hotseat => m.game.side_to_move(),
        };
        m.game.finish(Outcome::Resigned { winner: !loser });
        if matches!(m.mode, Mode::Net { .. }) {
            self.net_send(NetCommand::Resign);
        }
        if let Some(e) = &self.engine {
            e.stop();
        }
        self.game_ended();
    }

    fn offer_rematch(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        if m.net != Some(NetState::Live) {
            self.toast("OPPONENT IS NOT CONNECTED");
            return;
        }
        if m.peer_rematch {
            self.net_send(NetCommand::AcceptRematch);
        } else if !m.my_rematch {
            m.my_rematch = true;
            self.net_send(NetCommand::OfferRematch);
            self.toast("REMATCH OFFERED");
        }
    }

    // ── Playing ─────────────────────────────────────────────────────────

    fn play_input(&mut self, ev: Input) {
        if self.m.is_none() {
            self.enter(Screen::Main);
            return;
        }
        // Prompts first.
        let peer_draw = self.m.as_ref().is_some_and(|m| m.peer_draw_offer);
        if peer_draw {
            match ev {
                Input::Key(Key::Char('y')) | Input::Key(Key::Char('Y')) => {
                    return self.answer_draw(true)
                }
                Input::Key(Key::Char('n')) | Input::Key(Key::Char('N')) => {
                    return self.answer_draw(false)
                }
                _ => {}
            }
        }
        if self.m.as_ref().is_some_and(|m| m.promo.is_some()) {
            self.promo_input(ev);
            return;
        }
        let over = self.m.as_ref().is_some_and(|m| m.game.is_over());
        match ev {
            Input::Key(Key::Escape) => {
                if let Some(m) = self.m.as_mut() {
                    if m.selected.is_some() || m.drag.is_some() {
                        m.selected = None;
                        m.drag = None;
                        return;
                    }
                    if m.view.is_some() && !m.game.is_over() {
                        m.view = None;
                        return;
                    }
                }
                self.sfx(Sfx::Blip);
                self.goto(Screen::Pause);
            }
            Input::Key(Key::Char('f')) | Input::Key(Key::Char('F')) => {
                if let Some(m) = self.m.as_mut() {
                    m.flipped = !m.flipped;
                }
            }
            Input::Key(Key::Char('u')) | Input::Key(Key::Char('U')) => self.undo(),
            Input::Key(Key::Char('s')) | Input::Key(Key::Char('S')) => self.save_game(),
            Input::Key(Key::Char('n')) | Input::Key(Key::Char('N')) if over => {
                self.new_game_same_mode()
            }
            Input::Key(Key::Char('r')) | Input::Key(Key::Char('R')) if over => self.offer_rematch(),
            Input::Key(Key::Char('d')) | Input::Key(Key::Char('D')) if !over => {
                if self
                    .m
                    .as_ref()
                    .is_some_and(|m| matches!(m.mode, Mode::Net { .. }))
                {
                    self.offer_draw();
                }
            }
            Input::Key(Key::PageUp) | Input::Key(Key::Home) => {
                self.review(if matches!(ev, Input::Key(Key::Home)) {
                    -1000
                } else {
                    -1
                })
            }
            Input::Key(Key::PageDown) | Input::Key(Key::End) => {
                self.review(if matches!(ev, Input::Key(Key::End)) {
                    1000
                } else {
                    1
                })
            }
            Input::Key(Key::Left) if over => self.review(-1),
            Input::Key(Key::Right) if over => self.review(1),
            Input::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) => {
                self.kbd = true;
                self.move_cursor(k);
            }
            Input::Key(Key::Enter) | Input::Key(Key::Space) => {
                self.kbd = true;
                let sq = self.m.as_ref().map(|m| m.cursor);
                if let Some(sq) = sq {
                    self.square_pressed(sq, false);
                }
            }
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                self.kbd = false;
                if let Some(m) = self.m.as_mut() {
                    if let Some(d) = m.drag.as_mut() {
                        d.1 = x;
                        d.2 = y;
                    }
                }
            }
            Input::MouseDown(x, y) => {
                self.mouse = (x, y);
                if let Some(sq) = super::draw::board_hit(self, x, y) {
                    if let Some(m) = self.m.as_mut() {
                        m.cursor = sq;
                    }
                    self.square_pressed(sq, true);
                } else if let Some(ply) = super::draw::movelist_hit(self, x, y) {
                    self.view_ply(ply);
                } else if let Some(m) = self.m.as_mut() {
                    m.selected = None;
                }
            }
            Input::MouseUp(x, y) => {
                let drag = self.m.as_mut().and_then(|m| m.drag.take());
                if let Some((from, ..)) = drag {
                    match super::draw::board_hit(self, x, y) {
                        Some(to) if to != from => self.try_move(from, to),
                        _ => {}
                    }
                }
            }
            Input::RightClick(..) => {
                if let Some(m) = self.m.as_mut() {
                    m.selected = None;
                    m.drag = None;
                }
            }
            Input::Wheel(d) => {
                if let Some(m) = self.m.as_mut() {
                    if d > 0 {
                        m.scroll = m.scroll.saturating_sub(1).min(m.game.len() / 2);
                    } else {
                        m.scroll = m.scroll.saturating_add(1);
                    }
                }
            }
            _ => {}
        }
    }

    fn move_cursor(&mut self, k: Key) {
        let Some(m) = self.m.as_mut() else { return };
        let (mut f, mut r) = (m.cursor.file() as i32, m.cursor.rank() as i32);
        let s = if m.flipped { -1 } else { 1 };
        match k {
            Key::Up => r += s,
            Key::Down => r -= s,
            Key::Left => f -= s,
            Key::Right => f += s,
            _ => {}
        }
        m.cursor = Square::new(
            cozy_chess::File::index(f.clamp(0, 7) as usize),
            Rank::index(r.clamp(0, 7) as usize),
        );
    }

    fn review(&mut self, d: i32) {
        let Some(m) = self.m.as_mut() else { return };
        if m.game.is_empty() {
            return;
        }
        let len = m.game.len() as i32;
        let cur = m.view.map(|v| v as i32).unwrap_or(len);
        let next = (cur + d).clamp(0, len);
        m.view = if next == len {
            None
        } else {
            Some(next as usize)
        };
        m.selected = None;
        m.anim = None;
        self.sfx(Sfx::Blip);
    }

    fn view_ply(&mut self, ply: usize) {
        let Some(m) = self.m.as_mut() else { return };
        let target = ply + 1;
        m.view = if target >= m.game.len() {
            None
        } else {
            Some(target)
        };
        m.anim = None;
        m.selected = None;
        self.sfx(Sfx::Blip);
    }

    fn square_pressed(&mut self, sq: Square, mouse: bool) {
        let Some(m) = self.m.as_mut() else { return };
        if m.view.is_some() {
            if m.game.is_over() {
                return;
            }
            m.view = None;
        }
        if !m.human_to_move() || m.anim.is_some() {
            if m.game.is_over() {
                return;
            }
            // Let the player pick up a piece while the computer thinks? No:
            // clicks wait for their turn.
            return;
        }
        let board = m.game.board().clone();
        let stm = board.side_to_move();
        if let Some(from) = m.selected {
            if from == sq {
                if mouse {
                    m.drag = Some((sq, self.mouse.0, self.mouse.1));
                } else {
                    m.selected = None;
                }
                return;
            }
            if board.color_on(sq) == Some(stm) && !is_castle_target(&board, from, sq) {
                m.selected = Some(sq);
                if mouse {
                    m.drag = Some((sq, self.mouse.0, self.mouse.1));
                }
                self.sfx(Sfx::Blip);
                return;
            }
            self.try_move(from, sq);
            return;
        }
        if board.color_on(sq) == Some(stm) {
            m.selected = Some(sq);
            if mouse {
                m.drag = Some((sq, self.mouse.0, self.mouse.1));
            }
            self.sfx(Sfx::Blip);
        } else if board.piece_on(sq).is_some() {
            self.sfx(Sfx::Illegal);
        }
    }

    /// The legal moves from `from` (cozy-chess encoding).
    pub fn moves_from(board: &cozy_chess::Board, from: Square) -> Vec<Move> {
        game::legal_moves(board)
            .into_iter()
            .filter(|m| m.from == from)
            .collect()
    }

    fn try_move(&mut self, from: Square, to: Square) {
        let Some(m) = self.m.as_mut() else { return };
        if !m.human_to_move() {
            return;
        }
        let board = m.game.board().clone();
        let cands: Vec<Move> = Self::moves_from(&board, from)
            .into_iter()
            .filter(|mv| mv.to == to || game::display_to(&board, *mv) == to)
            .collect();
        if cands.is_empty() {
            m.selected = None;
            self.sfx(Sfx::Illegal);
            self.toast("ILLEGAL MOVE");
            return;
        }
        if cands.iter().any(|c| c.promotion.is_some()) {
            let q = cands
                .iter()
                .find(|c| c.promotion == Some(Piece::Queen))
                .copied()
                .unwrap_or(cands[0]);
            m.promo = Some((q, 0));
            m.selected = None;
            return;
        }
        // Prefer the castling move when the king steps two files.
        let mv = cands
            .iter()
            .copied()
            .find(|c| game::is_castle(&board, *c))
            .unwrap_or(cands[0]);
        m.selected = None;
        self.human_move(mv);
    }

    fn promo_input(&mut self, ev: Input) {
        let Some(m) = self.m.as_mut() else { return };
        let Some((mv, sel)) = m.promo else { return };
        let pieces = [Piece::Queen, Piece::Rook, Piece::Bishop, Piece::Knight];
        let choose = |p: Piece| Move {
            promotion: Some(p),
            ..mv
        };
        let pick = match ev {
            Input::Key(Key::Char(c)) => match c.to_ascii_lowercase() {
                'q' => Some(Piece::Queen),
                'r' => Some(Piece::Rook),
                'b' => Some(Piece::Bishop),
                'n' | 'k' => Some(Piece::Knight),
                _ => None,
            },
            Input::Key(Key::Up) | Input::Key(Key::Left) => {
                m.promo = Some((mv, (sel + 3) % 4));
                None
            }
            Input::Key(Key::Down) | Input::Key(Key::Right) | Input::Key(Key::Tab) => {
                m.promo = Some((mv, (sel + 1) % 4));
                None
            }
            Input::Key(Key::Enter) | Input::Key(Key::Space) => Some(pieces[sel]),
            Input::Key(Key::Escape) | Input::RightClick(..) => {
                m.promo = None;
                return;
            }
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                if let Some(i) = super::draw::promo_hit(self, x, y) {
                    if let Some(m) = self.m.as_mut() {
                        m.promo = Some((mv, i));
                    }
                }
                None
            }
            Input::MouseDown(x, y) => match super::draw::promo_hit(self, x, y) {
                Some(i) => Some(pieces[i]),
                None => {
                    if let Some(m) = self.m.as_mut() {
                        m.promo = None;
                    }
                    return;
                }
            },
            _ => None,
        };
        if let Some(p) = pick {
            if let Some(m) = self.m.as_mut() {
                m.promo = None;
            }
            self.human_move(choose(p));
        }
    }

    fn human_move(&mut self, mv: Move) {
        let net = self
            .m
            .as_ref()
            .is_some_and(|m| matches!(m.mode, Mode::Net { .. }));
        let uci = self
            .m
            .as_ref()
            .map(|m| game::to_uci(m.game.board(), mv))
            .unwrap_or_default();
        let mover = self
            .m
            .as_ref()
            .map(|m| m.game.side_to_move())
            .unwrap_or(Color::White);
        if !self.make_move(mv) {
            return;
        }
        if net {
            let clock_ms = self
                .m
                .as_ref()
                .and_then(|m| m.clock.as_ref())
                .map(|c| (c.left[mover as usize].max(0.0) * 1000.0) as u64);
            self.net_send(NetCommand::Move { uci, clock_ms });
            if self.m.as_ref().is_some_and(|m| m.game.is_over()) {
                self.net_send(NetCommand::GameOver);
            }
        }
    }

    /// Play a legal move on the live game with animation and sound.
    fn make_move(&mut self, mv: Move) -> bool {
        let dur = self.anim_dur();
        let now = self.now;
        let Some(m) = self.m.as_mut() else {
            return false;
        };
        let board = m.game.board().clone();
        let Some(piece) = board.piece_on(mv.from) else {
            return false;
        };
        let color = board.side_to_move();
        let castle = game::is_castle(&board, mv);
        let mut pieces = vec![(piece, color, mv.from, game::display_to(&board, mv))];
        if castle {
            let rook_to = if mv.to.file() > mv.from.file() {
                cozy_chess::File::F
            } else {
                cozy_chess::File::D
            };
            pieces.push((
                Piece::Rook,
                color,
                mv.to,
                Square::new(rook_to, mv.from.rank()),
            ));
        }
        let captured = if castle {
            None
        } else if let Some(p) = board.piece_on(mv.to) {
            Some((p, !color, mv.to))
        } else if piece == Piece::Pawn && mv.from.file() != mv.to.file() {
            Some((
                Piece::Pawn,
                !color,
                Square::new(mv.to.file(), mv.from.rank()),
            ))
        } else {
            None
        };
        if m.game.play(mv).is_err() {
            return false;
        }
        m.view = None;
        m.my_draw_offer = false;
        m.peer_draw_offer = false;
        m.scroll = usize::MAX;
        if let Some(c) = m.clock.as_mut() {
            c.left[color as usize] += c.inc;
        }
        m.anim = (dur > 0.0).then_some(Anim {
            pieces,
            captured,
            start: now,
            dur,
        });
        let ply = m.game.last().cloned();
        let over = m.game.is_over();
        let in_check = m.game.in_check();
        let flip = m.mode == Mode::Hotseat && self.cfg.hotseat_flip && !over;
        if flip {
            m.flipped = m.game.side_to_move() == Color::Black;
        }
        if let Some(p) = ply {
            let s = if over && matches!(m.game.outcome, Some(Outcome::Checkmate { .. })) {
                Sfx::Mate
            } else if in_check {
                Sfx::Check
            } else if p.mv.promotion.is_some() {
                Sfx::Promote
            } else if p.castle {
                Sfx::Castle
            } else if p.captured.is_some() {
                Sfx::Capture
            } else {
                Sfx::Move
            };
            self.sfx(s);
        }
        if over {
            self.game_ended();
        } else {
            self.autosave();
        }
        true
    }

    fn game_ended(&mut self) {
        let now = self.now;
        let Some(m) = self.m.as_mut() else { return };
        if m.over_at.is_some() {
            return;
        }
        m.over_at = Some(now);
        m.thinking = None;
        m.cpu_result = None;
        let outcome = m.game.outcome;
        let me = match m.mode {
            Mode::Cpu { human, .. } => Some(human),
            Mode::Net { me } => Some(me),
            Mode::Hotseat => None,
        };
        if let Some(e) = &self.engine {
            e.stop();
        }
        let s = match (outcome.and_then(|o| o.winner()), me) {
            (None, _) => Sfx::Draw,
            (Some(w), Some(me)) if w != me => Sfx::Lose,
            _ => Sfx::Win,
        };
        let delay = if matches!(outcome, Some(Outcome::Checkmate { .. })) {
            1.1
        } else {
            0.3
        };
        self.pending_sfx.push((now + delay, s));
        if matches!(m.mode, Mode::Net { .. }) {
            self.net_send(NetCommand::GameOver);
        }
        self.remove_autosave();
    }

    fn undo(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        match m.mode {
            Mode::Net { .. } => {
                self.toast("NO TAKEBACKS IN NETWORK GAMES");
                return;
            }
            Mode::Cpu { human, .. } => {
                if let Some(e) = &self.engine {
                    e.stop();
                }
                m.thinking = None;
                m.cpu_result = None;
                m.anim = None;
                if m.game.is_empty() {
                    return;
                }
                m.game.undo();
                if m.game.side_to_move() != human {
                    if m.game.is_empty() {
                        // The computer opened as White; let it move again.
                    } else {
                        m.game.undo();
                    }
                }
            }
            Mode::Hotseat => {
                m.anim = None;
                if m.game.undo().is_none() {
                    return;
                }
                if self.cfg.hotseat_flip {
                    m.flipped = m.game.side_to_move() == Color::Black;
                }
            }
        }
        m.over_at = None;
        m.view = None;
        m.selected = None;
        m.scroll = usize::MAX;
        self.sfx(Sfx::Blip);
        self.toast("MOVE TAKEN BACK");
        self.autosave();
    }

    // ── Time ────────────────────────────────────────────────────────────

    /// Advance timers, the computer and the network. Returns the time in
    /// seconds until the next frame is due, or None when nothing moves.
    pub fn update(&mut self) -> Option<f64> {
        let now = self
            .fixed_time
            .unwrap_or_else(|| self.t0.elapsed().as_secs_f64());
        let dt = (now - self.now).clamp(0.0, 0.25);
        self.now = now;
        // Scheduled sounds.
        let due: Vec<Sfx> = self
            .pending_sfx
            .iter()
            .filter(|(t, _)| *t <= now)
            .map(|(_, s)| *s)
            .collect();
        self.pending_sfx.retain(|(t, _)| *t > now);
        for s in due {
            self.sfx(s);
        }
        if let Some((_, until)) = &self.toast {
            if *until < now {
                self.toast = None;
                self.dirty = true;
            }
        }
        if now - self.last_theme_poll > 1.0 {
            self.last_theme_poll = now;
            if self.theme.poll() {
                self.apply_palette();
            }
        }
        self.poll_net();
        self.tick_match(dt);
        // How soon the screen needs a new frame: smooth for movement,
        // slower for blinking and clocks, and not at all when still.
        let fast: f64 = 1.0 / 60.0;
        let mid: f64 = 1.0 / 30.0;
        let slow: f64 = 0.1;
        let want = match self.screen {
            Screen::Play => self.m.as_ref().and_then(|m| {
                if m.anim.is_some() || m.drag.is_some() {
                    Some(fast)
                } else if m.thinking.is_some()
                    || m.cpu_result.is_some()
                    || m.game.in_check()
                    || m.over_at.is_some_and(|t| now - t < 3.0)
                    || m.net == Some(NetState::Reconnecting)
                {
                    Some(mid)
                } else if m.clock.is_some() || self.kbd || m.game.is_over() {
                    Some(slow)
                } else {
                    None
                }
            }),
            Screen::Pause | Screen::ConfirmResign => Some(0.25),
            _ => Some(mid),
        };
        let extra = (self.toast.is_some() || !self.pending_sfx.is_empty()).then_some(slow);
        match (want, extra) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn tick_match(&mut self, dt: f64) {
        let now = self.now;
        let paused = self.screen != Screen::Play;
        let Some(m) = self.m.as_mut() else { return };
        if let Some(a) = &m.anim {
            if now - a.start >= a.dur {
                m.anim = None;
                self.dirty = true;
            }
        }
        // Clocks: the side to move loses time, except while a local game
        // is paused.
        let net = matches!(m.mode, Mode::Net { .. });
        let mut flag: Option<Color> = None;
        if !m.game.is_over() && !m.game.is_empty() && (!paused || net) {
            let stm = m.game.side_to_move();
            if let Some(c) = m.clock.as_mut() {
                if !(net && m.net == Some(NetState::Reconnecting)) {
                    c.left[stm as usize] -= dt;
                }
                if c.left[stm as usize] <= 0.0 {
                    c.left[stm as usize] = 0.0;
                    // In a network game each side calls its own flag.
                    let mine = match m.mode {
                        Mode::Net { me } => stm == me,
                        _ => true,
                    };
                    if mine {
                        flag = Some(stm);
                    }
                }
            }
        }
        if let Some(loser) = flag {
            m.game.flag(loser);
            if net {
                self.net_send(NetCommand::Flag);
            }
            self.game_ended();
            return;
        }
        if paused && !net {
            return;
        }
        self.drive_cpu();
    }

    fn drive_cpu(&mut self) {
        let now = self.now;
        let Some(m) = self.m.as_mut() else { return };
        let Some(cpu) = m.cpu_color() else { return };
        if m.game.is_over() || m.game.side_to_move() != cpu || m.view.is_some() {
            return;
        }
        // A result waits until the "thinking" has been visible a moment.
        if let Some((mv, at)) = m.cpu_result {
            if now >= at && m.anim.is_none() {
                m.cpu_result = None;
                m.thinking = None;
                self.make_move(mv);
            }
            return;
        }
        if m.anim.is_some() {
            return;
        }
        if m.thinking.is_none() {
            let Mode::Cpu { level, .. } = m.mode else {
                return;
            };
            let req = SearchRequest {
                board: m.game.board().clone(),
                history: m.game.history_hashes(),
                level,
                seed: now.to_bits() ^ 0x9e37_79b9_7f4a_7c15,
                time_cap_ms: m.clock.as_ref().map(|c| {
                    let left = c.left[cpu as usize].max(0.0);
                    ((left / 30.0 + c.inc * 0.8) * 1000.0).clamp(50.0, 60_000.0) as u64
                }),
            };
            let wake = self.wake.clone();
            let engine = self
                .engine
                .get_or_insert_with(|| Engine::new(move || wake()));
            let id = engine.start(req);
            if let Some(m) = self.m.as_mut() {
                m.thinking = Some((id, now));
            }
            return;
        }
        let Some((id, started)) = m.thinking else {
            return;
        };
        if let Some(e) = &self.engine {
            while let Some((rid, res)) = e.poll() {
                if rid == id {
                    let at = (started + 0.7).max(now);
                    if let Some(m) = self.m.as_mut() {
                        m.cpu_result = Some((res.best, at));
                    }
                }
            }
        }
    }

    /// Draw the current screen.
    pub fn draw(&mut self, c: &mut Canvas) {
        super::draw::draw(self, c);
        self.dirty = false;
    }
}

trait PeerNames {
    fn names_peer(&mut self, name: &str);
}

impl PeerNames for Match {
    fn names_peer(&mut self, name: &str) {
        if let Mode::Net { me } = self.mode {
            self.names[(!me) as usize] = name.to_string();
        }
    }
}

fn is_castle_target(board: &cozy_chess::Board, from: Square, to: Square) -> bool {
    board.piece_on(from) == Some(Piece::King)
        && board.color_on(to) == board.color_on(from)
        && board.piece_on(to) == Some(Piece::Rook)
        && App::moves_from(board, from).iter().any(|m| m.to == to)
}

fn cycle(values: &[&str], cur: &str, dir: i32) -> String {
    let i = values.iter().position(|v| *v == cur).unwrap_or(0) as i32;
    values[((i + dir).rem_euclid(values.len() as i32)) as usize].to_string()
}

fn clock_label(c: &str) -> String {
    if c == "off" {
        "OFF".into()
    } else {
        format!("{c} MIN")
    }
}

fn palette_value(name: &str, theme: &ThemeWatch) -> String {
    match name {
        "auto" if theme.available() => "NIRUX THEME".into(),
        "auto" => "C64".into(),
        n => palette::label(n).into(),
    }
}

/// Text the pixel font can show, cut to `max` characters.
pub fn font_safe(s: &str, max: usize) -> String {
    super::font::clip(&super::font::plain(s), max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn app() -> App {
        let cfg = Config {
            player_name: "TEST".into(),
            port: 0,
            animation: "off".into(),
            ..Config::default()
        };
        let mut a = App::new(
            cfg,
            Options {
                audio: false,
                theme: ThemeWatch::fixed(None),
                wake: Arc::new(|| {}),
                persist: false,
            },
        );
        a.announce = false;
        a
    }

    fn pump(apps: &mut [&mut App], secs: f64, done: impl Fn(&[&mut App]) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            for a in apps.iter_mut() {
                a.update();
            }
            if done(apps) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn computer_answers_and_undo_takes_both_moves_back() {
        let mut a = app();
        a.cfg.level = 1;
        a.cfg.color = "white".into();
        a.start_cpu();
        a.try_move(Square::E2, Square::E4);
        assert_eq!(a.m.as_ref().unwrap().game.len(), 1);
        assert!(pump(&mut [&mut a], 10.0, |x| x[0]
            .m
            .as_ref()
            .unwrap()
            .game
            .len()
            == 2));
        a.undo();
        assert_eq!(a.m.as_ref().unwrap().game.len(), 0);
        // An illegal move changes nothing.
        a.try_move(Square::E2, Square::E5);
        assert_eq!(a.m.as_ref().unwrap().game.len(), 0);
    }

    #[test]
    fn promotion_picker_and_keys() {
        let mut a = app();
        a.start_hotseat();
        let g = Game::from_fen("8/1P3k2/8/8/8/8/5K2/8 w - - 0 1").unwrap();
        a.m = Some(Match::new(
            g,
            Mode::Hotseat,
            ["A".into(), "B".into()],
            None,
            0.0,
        ));
        a.try_move(Square::B7, Square::B8);
        assert!(a.m.as_ref().unwrap().promo.is_some());
        a.input(Input::Key(Key::Char('n')));
        let m = a.m.as_ref().unwrap();
        assert!(m.promo.is_none());
        assert_eq!(m.game.last().unwrap().san, "b8=N");
    }

    #[test]
    fn keyboard_menus_reach_a_game() {
        let mut a = app();
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Main);
        a.input(Input::Key(Key::Down));
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::SetupHotseat);
        a.input(Input::Key(Key::Down));
        a.input(Input::Key(Key::Down));
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Play);
        // e2-e4 with the cursor.
        for k in [Key::Enter, Key::Up, Key::Up, Key::Enter] {
            a.input(Input::Key(k));
        }
        assert_eq!(a.m.as_ref().unwrap().game.uci_moves(), vec!["e2e4"]);
        a.input(Input::Key(Key::Escape));
        assert_eq!(a.screen, Screen::Pause);
        a.input(Input::Key(Key::Escape));
        assert_eq!(a.screen, Screen::Play);
    }

    #[test]
    fn network_game_between_two_apps() {
        let mut host = app();
        host.cfg.color = "white".into();
        host.start_host();
        let port = host
            .net
            .as_ref()
            .and_then(|n| n.local_port())
            .expect("listening");
        let mut guest = app();
        guest.cfg.player_name = "GUEST".into();
        guest.connect(format!("127.0.0.1:{port}"));
        assert!(pump(&mut [&mut host, &mut guest], 8.0, |x| x
            .iter()
            .all(|a| a.screen == Screen::Play)));
        assert_eq!(
            host.m.as_ref().unwrap().mode,
            Mode::Net { me: Color::White }
        );
        assert_eq!(
            guest.m.as_ref().unwrap().mode,
            Mode::Net { me: Color::Black }
        );
        assert_eq!(host.m.as_ref().unwrap().names[1], "GUEST");
        // The guest may not move for White.
        guest.try_move(Square::E2, Square::E4);
        assert_eq!(guest.m.as_ref().unwrap().game.len(), 0);
        host.try_move(Square::E2, Square::E4);
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[1]
            .m
            .as_ref()
            .unwrap()
            .game
            .len()
            == 1));
        guest.try_move(Square::E7, Square::E5);
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[0]
            .m
            .as_ref()
            .unwrap()
            .game
            .len()
            == 2));
        assert_eq!(
            host.m.as_ref().unwrap().game.uci_moves(),
            guest.m.as_ref().unwrap().game.uci_moves()
        );
        // A draw offer declined, then a resignation.
        guest.offer_draw();
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[0]
            .m
            .as_ref()
            .unwrap()
            .peer_draw_offer));
        host.input(Input::Key(Key::Char('n')));
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| !x[1]
            .m
            .as_ref()
            .unwrap()
            .my_draw_offer));
        guest.resign();
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[0]
            .m
            .as_ref()
            .unwrap()
            .game
            .is_over()));
        assert_eq!(
            host.m.as_ref().unwrap().game.outcome,
            Some(Outcome::Resigned {
                winner: Color::White
            })
        );
        // Rematch: colours swap.
        host.offer_rematch();
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[1]
            .m
            .as_ref()
            .unwrap()
            .peer_rematch));
        guest.offer_rematch();
        assert!(pump(&mut [&mut host, &mut guest], 8.0, |x| {
            x[0].m
                .as_ref()
                .is_some_and(|m| m.mode == Mode::Net { me: Color::Black } && m.game.is_empty())
        }));
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| {
            x[1].m
                .as_ref()
                .is_some_and(|m| m.mode == Mode::Net { me: Color::White })
        }));
    }
}
