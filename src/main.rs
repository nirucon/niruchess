// NIRUCHESS: a retro pixel-art chess game. The window, the event loop and
// the command line; the game itself lives in the library.
#![cfg_attr(windows, windows_subsystem = "windows")]

use niruchess::audio::{self, Sfx};
use niruchess::config::Config;
use niruchess::ui::app::{Mode, Wake};
use niruchess::ui::canvas::{self, Canvas, Crt, H, W};
use niruchess::ui::palette::{self, NiruxTheme, ThemeWatch};
use niruchess::ui::{App, Input, Key, Options, Request, Screen};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{Fullscreen, Icon, Window, WindowId};

const USAGE: &str = "NIRUCHESS: retro chess. Play the computer, a friend at the same computer, or over the local network and Tailscale.

USAGE
  niruchess                     start the game
  niruchess --fullscreen        start in fullscreen (--windowed: in a window)
  niruchess --version           print the version
  niruchess --screenshots DIR [--scale N]
                                render every screen in every palette to PNG files
  niruchess --render-sounds DIR write every sound effect as a WAV file
  niruchess --help              this text

Keys in the game: mouse or arrows + Enter to move, Esc menu, F turn the board,
U take back, S save PGN, M sound, C CRT look, P palette, F11 fullscreen.
Settings: ~/.config/niruchess/config.toml (Windows: %APPDATA%\\niruchess\\config.toml)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut fullscreen: Option<bool> = None;
    let mut exit_after: Option<f64> = None;
    let mut dump: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                println!("niruchess {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            "--screenshots" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("niruchess: --screenshots needs a folder");
                    std::process::exit(2);
                };
                let scale = args
                    .iter()
                    .position(|a| a == "--scale")
                    .and_then(|p| args.get(p + 1))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(2u32);
                std::process::exit(match screenshots(Path::new(dir), scale) {
                    Ok(n) => {
                        println!("niruchess: wrote {n} screenshots to {dir}");
                        0
                    }
                    Err(e) => {
                        eprintln!("niruchess: {e}");
                        1
                    }
                });
            }
            "--render-sounds" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("niruchess: --render-sounds needs a folder");
                    std::process::exit(2);
                };
                let d = Path::new(dir);
                if let Err(e) = std::fs::create_dir_all(d) {
                    eprintln!("niruchess: {e}");
                    std::process::exit(1);
                }
                for s in Sfx::ALL {
                    let secs = if s == Sfx::Jingle { 3.0 } else { 1.6 };
                    let path = d.join(format!("{}.wav", s.name()));
                    if let Err(e) = std::fs::write(&path, audio::render_wav(s, 44100, secs)) {
                        eprintln!("niruchess: {}: {e}", path.display());
                        std::process::exit(1);
                    }
                }
                println!("niruchess: wrote {} sounds to {dir}", Sfx::ALL.len());
                return;
            }
            // How long one frame takes to draw and scale at 1920x1080.
            "--bench" => {
                bench();
                return;
            }
            // Packaging: the application icon as SVG and PNG.
            "--write-icons" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("niruchess: --write-icons needs a folder");
                    std::process::exit(2);
                };
                if let Err(e) = write_icons(Path::new(dir)) {
                    eprintln!("niruchess: {e}");
                    std::process::exit(1);
                }
                return;
            }
            "--fullscreen" => fullscreen = Some(true),
            "--windowed" => fullscreen = Some(false),
            // For automated tests: quit after N seconds and keep the last
            // frame as a PNG.
            "--exit-after" => {
                exit_after = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "--dump-frame" => {
                dump = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--scale" => i += 1,
            other => {
                eprintln!("niruchess: unknown option {other}\n\n{USAGE}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    if let Err(e) = run(fullscreen, exit_after, dump) {
        eprintln!("niruchess: {e}");
        std::process::exit(1);
    }
}

struct Runner {
    app: App,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    canvas: Canvas,
    crt: Crt,
    start_fullscreen: bool,
    exit_at: Option<Instant>,
    dump: Option<PathBuf>,
    last_frame: Vec<u32>,
    last_size: (u32, u32),
    next_frame: Instant,
}

fn run(
    fullscreen: Option<bool>,
    exit_after: Option<f64>,
    dump: Option<PathBuf>,
) -> Result<(), String> {
    let event_loop = EventLoop::<()>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let proxy: Arc<Mutex<EventLoopProxy<()>>> = Arc::new(Mutex::new(event_loop.create_proxy()));
    let wake: Wake = Arc::new(move || {
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(());
        }
    });
    let mut cfg = Config::load();
    if let Some(f) = fullscreen {
        cfg.fullscreen = f;
    }
    let start_fullscreen = cfg.fullscreen;
    let app = App::new(
        cfg,
        Options {
            // NIRUCHESS_NO_AUDIO=1 keeps the game silent (tests, remote
            // sessions) without touching the sound setting.
            audio: std::env::var_os("NIRUCHESS_NO_AUDIO").is_none(),
            theme: ThemeWatch::new(),
            wake,
            persist: true,
        },
    );
    let mut runner = Runner {
        app,
        window: None,
        surface: None,
        canvas: Canvas::new(W, H),
        crt: Crt::new(),
        start_fullscreen,
        exit_at: exit_after.map(|s| Instant::now() + Duration::from_secs_f64(s)),
        dump,
        last_frame: Vec::new(),
        last_size: (0, 0),
        next_frame: Instant::now(),
    };
    runner.app.sfx(Sfx::Jingle);
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())
}

impl Runner {
    fn fit(&self) -> canvas::Fit {
        let s = self
            .window
            .as_ref()
            .map(|w| w.inner_size())
            .unwrap_or(PhysicalSize::new(W as u32, H as u32));
        canvas::fit(s.width.max(1), s.height.max(1))
    }

    fn redraw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) else {
            return;
        };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        self.app.draw(&mut self.canvas);
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };
        let crt = if self.app.cfg.crt {
            Some(&mut self.crt)
        } else {
            None
        };
        canvas::present(&self.canvas, &mut buf, w, h, self.app.pal.border, crt);
        if self.dump.is_some() {
            self.last_frame = buf.to_vec();
            self.last_size = (w, h);
        }
        let _ = buf.present();
    }

    fn finish(&mut self, el: &ActiveEventLoop) {
        self.app.on_exit();
        if let Some(p) = &self.dump {
            if !self.last_frame.is_empty() {
                let png = canvas::png(self.last_size.0, self.last_size.1, &self.last_frame);
                if let Err(e) = std::fs::write(p, png) {
                    eprintln!("niruchess: {}: {e}", p.display());
                }
            }
        }
        el.exit();
    }
}

fn map_key(k: &WKey) -> Option<Key> {
    Some(match k {
        WKey::Named(n) => match n {
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Tab => Key::Tab,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F1,
            NamedKey::F11 => Key::F11,
            _ => return None,
        },
        WKey::Character(s) => {
            let mut it = s.chars();
            let c = it.next()?;
            if it.next().is_some() {
                return None;
            }
            if c == ' ' {
                Key::Space
            } else {
                Key::Char(c)
            }
        }
        _ => return None,
    })
}

impl ApplicationHandler<()> for Runner {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let icon_cols = self.app.pal.white;
        let icon = Icon::from_rgba(
            niruchess::ui::sprites::icon_rgba(&icon_cols, self.app.pal.bg, 64),
            64,
            64,
        )
        .ok();
        let mut attrs = Window::default_attributes()
            .with_title("NIRUCHESS")
            .with_inner_size(LogicalSize::new(W as f64 * 2.0, H as f64 * 2.0))
            .with_min_inner_size(PhysicalSize::new(W as u32, H as u32))
            .with_window_icon(icon);
        if self.start_fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = match el.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("niruchess: cannot open a window: {e}");
                el.exit();
                return;
            }
        };
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("niruchess: no framebuffer: {e}");
                el.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("niruchess: no framebuffer surface: {e}");
                el.exit();
                return;
            }
        };
        self.surface = Some(surface);
        self.window = Some(window.clone());
        window.request_redraw();
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _ev: ()) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.finish(el),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let Some(k) = map_key(&event.logical_key) {
                        if std::env::var_os("NIRUCHESS_DEBUG_KEYS").is_some() {
                            eprintln!("niruchess: key {k:?} on {:?}", self.app.screen);
                        }
                        self.app.input(Input::Key(k));
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = self.fit().to_logical(position.x, position.y);
                self.app.input(Input::MouseMove(x, y));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.app.mouse;
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        self.app.input(Input::MouseDown(x, y))
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        self.app.input(Input::MouseUp(x, y))
                    }
                    (MouseButton::Right, ElementState::Pressed) => {
                        self.app.input(Input::RightClick(x, y))
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y.signum() as i32,
                    MouseScrollDelta::PixelDelta(p) => p.y.signum() as i32,
                };
                if d != 0 {
                    self.app.input(Input::Wheel(d));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let animating = self.app.update();
        for r in self.app.take_requests() {
            match r {
                Request::ToggleFullscreen => {
                    if let Some(w) = &self.window {
                        w.set_fullscreen(if self.app.cfg.fullscreen {
                            Some(Fullscreen::Borderless(None))
                        } else {
                            None
                        });
                    }
                }
                Request::Quit => self.app.quit = true,
            }
        }
        if self.app.wants_quit() || self.exit_at.is_some_and(|t| Instant::now() >= t) {
            self.finish(el);
            return;
        }
        let now = Instant::now();
        if let Some(every) = animating {
            if now >= self.next_frame {
                self.next_frame = now + Duration::from_secs_f64(every);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            el.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        } else {
            if self.app.dirty {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            // Wake now and then for the theme watch and the network.
            el.set_control_flow(match self.exit_at {
                Some(t) => ControlFlow::WaitUntil(t.min(now + Duration::from_millis(500))),
                None => ControlFlow::WaitUntil(now + Duration::from_millis(1000)),
            });
        }
    }
}

// ── Screenshots ─────────────────────────────────────────────────────────

fn shot_app(palette: &str, theme: Option<NiruxTheme>) -> App {
    let cfg = Config {
        palette: palette.into(),
        player_name: "NIRU".into(),
        ..Config::default()
    };
    let mut app = App::new(
        cfg,
        Options {
            audio: false,
            theme: ThemeWatch::fixed(theme),
            wake: Arc::new(|| {}),
            persist: false,
        },
    );
    app.fixed_time = Some(1.25);
    app.update();
    app
}

fn play_moves(app: &mut App, moves: &str, mode: Mode, clock: Option<(u32, u32)>) {
    let mut g = niruchess::game::Game::new();
    for m in moves.split_whitespace() {
        let mv = niruchess::game::parse_san(g.board(), m)
            .unwrap_or_else(|| panic!("screenshot move {m}"));
        g.play(mv).expect("legal");
    }
    let names = match mode {
        Mode::Cpu {
            human: cozy_chess::Color::White,
            ..
        } => ["NIRU".to_string(), "CPU CLUB".to_string()],
        Mode::Cpu { .. } => ["CPU CLUB".to_string(), "NIRU".to_string()],
        Mode::Net { .. } => ["NIRU".to_string(), "ODIN".to_string()],
        Mode::Hotseat => ["WHITE".to_string(), "BLACK".to_string()],
    };
    let mut m = niruchess::ui::app::Match::new(g, mode, names, clock, 0.0);
    m.scroll = usize::MAX;
    app.m = Some(m);
    app.screen = Screen::Play;
}

fn screenshots(dir: &Path, scale: u32) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let nord = NiruxTheme {
        name: "niru-nord".into(),
        background: 0x2e3440,
        foreground: 0xeceff4,
        muted: 0x9aa5b1,
        border: 0x3b4252,
        focus: 0x88c0d0,
        success: 0x8fbf7f,
        warning: 0xd7b36a,
        error: 0xd77a7a,
    };
    let carl = NiruxTheme {
        name: "niru-carl-larsson".into(),
        background: 0xf3ece0,
        foreground: 0x3b3228,
        muted: 0x7d6f5f,
        border: 0xd8cdbb,
        focus: 0xa63d2f,
        success: 0x2f6f41,
        warning: 0x8c5c1a,
        error: 0x9b3737,
    };
    let real = palette::niruwm_dir().and_then(|d| palette::load_nirux(&d));
    let mut looks: Vec<(String, String, Option<NiruxTheme>)> = palette::BUILTIN
        .iter()
        .map(|n| (n.to_string(), n.to_string(), None))
        .collect();
    looks.push(("nirux-nord".into(), "nirux".into(), Some(nord)));
    looks.push(("nirux-carl-larsson".into(), "nirux".into(), Some(carl)));
    if let Some(t) = real {
        looks.push((format!("nirux-{}", t.name), "nirux".into(), Some(t)));
    }
    let ruy = "e4 e5 Nf3 Nc6 Bb5 a6 Ba4 Nf6 O-O Be7 Re1 b5 Bb3 d6 c3 O-O h3 Nb8 d4 Nbd7 Nbd2 Bb7 Bc2 Re8 Nf1 Bf8 Ng3 g6";
    let scenes: [&str; 13] = [
        "title",
        "menu",
        "setup",
        "settings",
        "play",
        "thinking",
        "check",
        "promotion",
        "gameover",
        "hosting",
        "join",
        "help",
        "pause",
    ];
    let mut n = 0;
    for (tag, pal, theme) in &looks {
        for scene in scenes {
            let mut app = shot_app(pal, theme.clone());
            match scene {
                "title" => {
                    app.fixed_time = Some(6.0);
                    app.update();
                    app.screen = Screen::Title;
                }
                "menu" => app.goto(Screen::Main),
                "setup" => app.goto(Screen::SetupCpu),
                "settings" => app.goto(Screen::Settings),
                "help" => app.goto(Screen::Help),
                "hosting" => {
                    app.host_addresses = vec!["192.168.1.23".into(), "100.101.102.103".into()];
                    app.screen = Screen::Hosting;
                }
                "join" => {
                    if let Ok(mut g) = app.ts_peers.lock() {
                        *g = Some(vec![
                            niruchess::ui::app::Peer {
                                label: "othala".into(),
                                target: "100.64.0.7".into(),
                                detail: "100.64.0.7 LINUX".into(),
                            },
                            niruchess::ui::app::Peer {
                                label: "studio".into(),
                                target: "100.64.0.9".into(),
                                detail: "100.64.0.9 WINDOWS".into(),
                            },
                        ]);
                    }
                    app.screen = Screen::Join;
                }
                "play" => {
                    play_moves(
                        &mut app,
                        ruy,
                        Mode::Cpu {
                            human: cozy_chess::Color::White,
                            level: 3,
                        },
                        Some((600, 0)),
                    );
                    if let Some(m) = app.m.as_mut() {
                        if let Some(c) = m.clock.as_mut() {
                            c.left = [431.0, 377.0];
                        }
                        m.selected = Some(cozy_chess::Square::F3);
                    }
                    app.kbd = false;
                }
                "thinking" => {
                    play_moves(
                        &mut app,
                        "d4 Nf6 c4 e6 Nc3 Bb4 Qc2 O-O a3 Bxc3+ Qxc3 b6",
                        Mode::Cpu {
                            human: cozy_chess::Color::Black,
                            level: 5,
                        },
                        None,
                    );
                    if let Some(m) = app.m.as_mut() {
                        m.thinking = Some((1, 0.8));
                        m.anim = None;
                    }
                }
                "check" => {
                    play_moves(
                        &mut app,
                        "e4 d5 exd5 Qxd5 Nc3 Qe5+",
                        Mode::Hotseat,
                        Some((300, 0)),
                    );
                    if let Some(m) = app.m.as_mut() {
                        m.anim = None;
                    }
                    app.kbd = true;
                    if let Some(m) = app.m.as_mut() {
                        m.cursor = cozy_chess::Square::F1;
                    }
                }
                "promotion" => {
                    let g = niruchess::game::Game::from_fen("8/1P3k2/8/8/4r3/8/5K2/8 w - - 0 50")
                        .expect("fen");
                    let mut m = niruchess::ui::app::Match::new(
                        g,
                        Mode::Net {
                            me: cozy_chess::Color::White,
                        },
                        ["NIRU".into(), "ODIN".into()],
                        Some((180, 2)),
                        0.0,
                    );
                    let mv = niruchess::game::parse_uci(m.game.board(), "b7b8q").expect("promo");
                    m.promo = Some((mv, 0));
                    app.m = Some(m);
                    app.screen = Screen::Play;
                }
                "gameover" => {
                    play_moves(
                        &mut app,
                        "e4 e5 Bc4 Nc6 Qh5 Nf6 Qxf7#",
                        Mode::Cpu {
                            human: cozy_chess::Color::White,
                            level: 2,
                        },
                        None,
                    );
                    if let Some(m) = app.m.as_mut() {
                        m.over_at = Some(0.0);
                        m.anim = None;
                    }
                }
                "pause" => {
                    play_moves(&mut app, ruy, Mode::Hotseat, None);
                    app.goto(Screen::Pause);
                }
                _ => {}
            }
            let mut c = Canvas::new(W, H);
            app.draw(&mut c);
            for crt in [false, true] {
                let (ww, wh) = (W as u32 * scale, H as u32 * scale);
                let mut out = vec![0u32; (ww * wh) as usize];
                let mut crt_state = Crt::new();
                canvas::present(
                    &c,
                    &mut out,
                    ww,
                    wh,
                    app.pal.border,
                    if crt { Some(&mut crt_state) } else { None },
                );
                let name = format!("{scene}-{tag}{}.png", if crt { "-crt" } else { "" });
                if crt && !matches!(scene, "title" | "play") {
                    continue;
                }
                std::fs::write(dir.join(&name), canvas::png(ww, wh, &out))
                    .map_err(|e| format!("{name}: {e}"))?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// The application icon: a white knight on two board squares, 32x32
/// pixels in the C64 palette.
fn icon_canvas() -> Canvas {
    let p = niruchess::ui::palette::Palette::builtin("c64");
    let mut c = Canvas::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            let light = ((x / 16) + (y / 16)) % 2 == 0;
            c.set(x, y, if light { p.light_sq } else { p.dark_sq });
        }
    }
    c.rect(0, 0, 32, 32, p.bg);
    niruchess::ui::sprites::draw_piece(&mut c, 5, 4, cozy_chess::Piece::Knight, &p.white, true);
    c
}

fn write_icons(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let c = icon_canvas();
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\" width=\"256\" height=\"256\" shape-rendering=\"crispEdges\">\n",
    );
    for y in 0..32 {
        let mut x = 0;
        while x < 32 {
            let col = c.get(x, y);
            let mut w = 1;
            while x + w < 32 && c.get(x + w, y) == col {
                w += 1;
            }
            svg.push_str(&format!(
                "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"1\" fill=\"#{col:06x}\"/>\n"
            ));
            x += w;
        }
    }
    svg.push_str("</svg>\n");
    std::fs::write(dir.join("niruchess.svg"), svg).map_err(|e| e.to_string())?;
    for size in [48u32, 256] {
        let k = (size / 32) as i32;
        let mut big = Canvas::new(32 * k, 32 * k);
        for y in 0..32 {
            for x in 0..32 {
                big.fill(x * k, y * k, k, k, c.get(x, y));
            }
        }
        let name = format!("niruchess-{size}.png");
        std::fs::write(
            dir.join(&name),
            canvas::png(big.w as u32, big.h as u32, &big.px),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn bench() {
    let mut app = shot_app("c64", None);
    play_moves(
        &mut app,
        "e4 e5 Nf3 Nc6 Bb5 a6",
        Mode::Cpu {
            human: cozy_chess::Color::White,
            level: 3,
        },
        Some((300, 0)),
    );
    let mut c = Canvas::new(W, H);
    let (ww, wh) = (1920u32, 1080u32);
    let mut out = vec![0u32; (ww * wh) as usize];
    let mut crt = Crt::new();
    for (label, use_crt) in [("plain", false), ("crt", true)] {
        let t = Instant::now();
        let n = 120;
        for _ in 0..n {
            app.draw(&mut c);
            canvas::present(
                &c,
                &mut out,
                ww,
                wh,
                0,
                if use_crt { Some(&mut crt) } else { None },
            );
        }
        let per = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("{label}: {per:.2} ms per frame at {ww}x{wh}");
    }
}
