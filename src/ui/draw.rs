//! Drawing every screen into the 480x270 frame, and the hit tests that map
//! mouse positions back to menu rows, squares and moves.
use super::app::{font_safe, App, Item, Match, Mode, NetState, Screen};
use super::canvas::{blend, Canvas, H, W};
use super::font::{self, CELL};
use super::palette::Palette;
use super::sprites::{self, PieceColors};
use crate::game;
use cozy_chess::{Color, File, Piece, Rank, Square};

pub const BX: i32 = 14;
pub const BY: i32 = 24;
pub const SQ: i32 = 28;
const PX: i32 = 250;
const PW: i32 = 224;
const LIST_Y: i32 = 38;
const LIST_H: i32 = 150;
const LIST_ROWS: usize = 14;
const ROW: i32 = 10;

fn colors(p: &Palette, c: Color) -> &PieceColors {
    if c == Color::White {
        &p.white
    } else {
        &p.black
    }
}

/// The top-left pixel of a square on screen.
pub fn square_xy(flipped: bool, sq: Square) -> (i32, i32) {
    let f = sq.file() as i32;
    let r = sq.rank() as i32;
    let (cx, cy) = if flipped { (7 - f, r) } else { (f, 7 - r) };
    (BX + cx * SQ, BY + cy * SQ)
}

pub fn board_hit(app: &App, x: i32, y: i32) -> Option<Square> {
    let m = app.m.as_ref()?;
    if x < BX || y < BY || x >= BX + 8 * SQ || y >= BY + 8 * SQ {
        return None;
    }
    let cx = (x - BX) / SQ;
    let cy = (y - BY) / SQ;
    let (f, r) = if m.flipped {
        (7 - cx, cy)
    } else {
        (cx, 7 - cy)
    };
    Some(Square::new(
        File::index(f as usize),
        Rank::index(r as usize),
    ))
}

/// Rows of the move list: (move number, white ply index, black ply index).
fn list_rows(m: &Match) -> Vec<(usize, Option<usize>, Option<usize>)> {
    let mut rows = Vec::new();
    let start_black = m.game.start().side_to_move() == Color::Black;
    let mut num = m.game.start().fullmove_number() as usize;
    let n = m.game.len();
    let mut i = 0;
    if start_black && n > 0 {
        rows.push((num, None, Some(0)));
        i = 1;
        num += 1;
    }
    while i < n {
        let b = if i + 1 < n { Some(i + 1) } else { None };
        rows.push((num, Some(i), b));
        i += 2;
        num += 1;
    }
    rows
}

fn list_first(m: &Match, rows: usize) -> usize {
    let max_first = rows.saturating_sub(LIST_ROWS);
    // Keep the reviewed move visible.
    if let Some(v) = m.view {
        let ply = v.saturating_sub(1);
        let rows_v = list_rows(m);
        if let Some(r) = rows_v
            .iter()
            .position(|(_, w, b)| *w == Some(ply) || *b == Some(ply))
        {
            let first = m.scroll.min(max_first);
            if r < first {
                return r;
            }
            if r >= first + LIST_ROWS {
                return r + 1 - LIST_ROWS;
            }
            return first;
        }
    }
    m.scroll.min(max_first)
}

/// The ply under the mouse in the move list.
pub fn movelist_hit(app: &App, x: i32, y: i32) -> Option<usize> {
    let m = app.m.as_ref()?;
    if !(PX..PX + PW).contains(&x)
        || !(LIST_Y + 4..LIST_Y + 4 + LIST_ROWS as i32 * ROW).contains(&y)
    {
        return None;
    }
    let rows = list_rows(m);
    let first = list_first(m, rows.len());
    let r = first + ((y - LIST_Y - 4) / ROW) as usize;
    let (_, w, b) = rows.get(r)?;
    if x < PX + 124 {
        w.or(*b)
    } else {
        b.or(*w)
    }
}

/// The promotion choice under the mouse.
pub fn promo_hit(app: &App, x: i32, y: i32) -> Option<usize> {
    let m = app.m.as_ref()?;
    let (mv, _) = m.promo?;
    let (px, py, dir) = promo_geom(m, mv.to);
    for i in 0..4 {
        let yy = py + dir * i * SQ;
        if x >= px && x < px + SQ && y >= yy && y < yy + SQ {
            return Some(i as usize);
        }
    }
    None
}

fn promo_geom(m: &Match, to: Square) -> (i32, i32, i32) {
    let (x, y) = square_xy(m.flipped, to);
    let dir = if y == BY { 1 } else { -1 };
    (x, y, dir)
}

pub fn draw(app: &mut App, c: &mut Canvas) {
    let p = app.pal.clone();
    c.clear(p.bg);
    match app.screen {
        Screen::Title => draw_title(app, c, &p),
        Screen::Play => draw_play(app, c, &p),
        Screen::Pause | Screen::ConfirmResign => {
            if app.m.is_some() {
                draw_play(app, c, &p);
                c.tint(0, 0, W, H, p.bg, 0.55);
            }
            draw_menu(app, c, &p, false);
        }
        _ => {
            draw_backdrop(app, c, &p);
            draw_menu(app, c, &p, true);
        }
    }
    // Toasts outside the game screen.
    if app.screen != Screen::Play {
        if let Some((msg, _)) = &app.toast {
            let msg = font_safe(msg, 54);
            let w = font::width(&msg, 1) + 16;
            let x = (W - w) / 2;
            c.panel(x, H - 24, w, 16, p.panel, p.accent, p.panel_dark);
            font::draw(c, x + 8, H - 20, &msg, p.text, 1);
        }
    }
}

// ── Title ──────────────────────────────────────────────────────────────

fn raster_bars(c: &mut Canvas, p: &Palette, t: f64, y0: i32, amp: f64, strength: f32) {
    let cols = [p.accent, p.last_move, p.select];
    for (k, col) in cols.iter().enumerate() {
        let y = y0 as f64 + (t * 1.6 + k as f64 * 1.15).sin() * amp;
        for i in 0..12 {
            let d = (i as f32 - 5.5).abs() / 6.0;
            let a = (1.0 - d) * strength;
            let yy = y as i32 + i;
            c.tint(0, yy, W, 1, *col, a);
        }
    }
}

/// Text whose colour runs through a gradient by row and time.
fn draw_logo(c: &mut Canvas, x: i32, y: i32, text: &str, scale: i32, p: &Palette, t: f64) {
    let shadow = blend(p.bg, 0x000000, 0.6);
    font::draw(c, x + scale, y + scale, text, shadow, scale);
    font::draw(
        c,
        x + scale * 2 / 2 + 1,
        y + scale * 2 / 2 + 1,
        text,
        shadow,
        scale,
    );
    let grad = [p.text, p.accent, p.select, p.last_move, p.accent, p.text];
    let mut cx = x;
    for ch in text.chars() {
        let g = font::glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            let phase = (row as f64 + t * 6.0 + (cx - x) as f64 / 40.0) as usize;
            let col = grad[phase % grad.len()];
            for colx in 0..8 {
                if bits & (0x80 >> colx) != 0 {
                    c.fill(cx + colx * scale, y + row as i32 * scale, scale, scale, col);
                    // A light top edge on every pixel block.
                    c.fill(
                        cx + colx * scale,
                        y + row as i32 * scale,
                        scale,
                        1,
                        blend(col, 0xffffff, 0.35),
                    );
                }
            }
        }
        cx += CELL * scale;
    }
}

const SCROLLER: &str = "WELCOME TO NIRUCHESS ...  PLAY THE COMPUTER ON FIVE LEVELS, A FRIEND AT THE SAME KEYBOARD, OR ANYONE ON YOUR LOCAL NETWORK OR TAILSCALE ...  CLICK OR DRAG THE PIECES, OR PLAY WITH THE KEYBOARD ...  M TURNS THE SOUND ON AND OFF, C THE CRT LOOK, P CHANGES THE PALETTE ...  PART OF THE NIRUX SUITE ...  GREETINGS TO EVERYONE WHO STILL REMEMBERS LOADING ...  ";

fn draw_title(app: &App, c: &mut Canvas, p: &Palette) {
    let t = app.now;
    // A subtle checkerboard floor.
    for yy in (150..H).step_by(10) {
        for xx in (0..W).step_by(10) {
            if ((xx / 10) + (yy / 10)) % 2 == 0 {
                c.tint(xx, yy, 10, 10, p.text, 0.035);
            }
        }
    }
    raster_bars(c, p, t, 44, 22.0, 0.55);
    let logo = "NIRUCHESS";
    let lw = font::width(logo, 4);
    draw_logo(c, (W - lw) / 2, 36, logo, 4, p, t);
    font::draw_center(c, W / 2, 80, "A RETRO CHESS GAME", p.muted, 1);
    // Two knights facing each other.
    let bob = ((t * 2.0).sin() * 2.0) as i32;
    draw_big(c, 44, 104 + bob, Piece::Knight, &p.white, 3, true);
    draw_big(c, W - 44 - 66, 104 - bob, Piece::Knight, &p.black, 3, false);
    // Press enter.
    if ((t * 1.6) as i64) % 2 == 0 {
        font::draw_center(c, W / 2, 140, "PRESS ENTER", p.text, 2);
    }
    font::draw_center(c, W / 2, 166, "OR CLICK TO START", p.muted, 1);
    // Scroller with a sine wave.
    let total = font::width(SCROLLER, 2);
    let off = ((t * 70.0) as i32) % total;
    let mut x = W - off;
    let grad = [p.text, p.accent, p.select, p.last_move];
    for (i, ch) in SCROLLER.chars().cycle().enumerate() {
        if x > W {
            break;
        }
        if x > -16 {
            let y = 212 + ((x as f64 / 30.0 + t * 3.0).sin() * 8.0) as i32;
            let col = grad[(i / 3 + (t * 4.0) as usize) % grad.len()];
            font::draw(c, x, y, &ch.to_string(), col, 2);
        }
        x += 16;
        if i > SCROLLER.len() * 2 {
            break;
        }
    }
    c.fill(0, 200, W, 1, blend(p.bg, p.text, 0.25));
    c.fill(0, 240, W, 1, blend(p.bg, p.text, 0.25));
    let foot = format!(
        "V{}  (C) 2026 NICKLAS RUDOLFSSON  MIT LICENCE",
        env!("CARGO_PKG_VERSION")
    );
    font::draw_center(c, W / 2, 252, &foot, p.muted, 1);
}

fn draw_big(c: &mut Canvas, x: i32, y: i32, piece: Piece, col: &PieceColors, k: i32, mirror: bool) {
    let mut tmp = Canvas::new(sprites::PW + 4, sprites::PH + 4);
    tmp.clear(0xff00ff);
    sprites::draw_piece(&mut tmp, 0, 0, piece, col, false);
    // Shadow first.
    for yy in 0..tmp.h {
        for xx in 0..tmp.w {
            let sx = if mirror { tmp.w - 1 - xx } else { xx };
            if tmp.get(sx, yy) != 0xff00ff {
                let (px, py) = (x + xx * k + k, y + yy * k + k);
                for dy in 0..k {
                    for dx in 0..k {
                        let under = c.get(px + dx, py + dy);
                        c.set(px + dx, py + dy, blend(under, 0, 0.4));
                    }
                }
            }
        }
    }
    for yy in 0..tmp.h {
        for xx in 0..tmp.w {
            let sx = if mirror { tmp.w - 1 - xx } else { xx };
            let v = tmp.get(sx, yy);
            if v != 0xff00ff {
                c.fill(x + xx * k, y + yy * k, k, k, v);
            }
        }
    }
}

// ── Menus ──────────────────────────────────────────────────────────────

fn draw_backdrop(app: &App, c: &mut Canvas, p: &Palette) {
    let t = app.now;
    raster_bars(c, p, t * 0.6, 14, 6.0, 0.30);
    let logo = "NIRUCHESS";
    let lw = font::width(logo, 2);
    draw_logo(c, (W - lw) / 2, 14, logo, 2, p, t * 0.5);
    // Faint pieces in the corners.
    for (i, piece) in [Piece::Rook, Piece::Knight, Piece::Bishop]
        .iter()
        .enumerate()
    {
        let y = 60 + i as i32 * 64;
        draw_faded(c, 8, y, *piece, &p.white, p.bg, 2, true);
        draw_faded(c, W - 8 - 44, y, *piece, &p.black, p.bg, 2, false);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_faded(
    c: &mut Canvas,
    x: i32,
    y: i32,
    piece: Piece,
    col: &PieceColors,
    bg: u32,
    k: i32,
    mirror: bool,
) {
    let faded = PieceColors {
        fill: blend(bg, col.fill, 0.22),
        light: blend(bg, col.light, 0.22),
        shade: blend(bg, col.shade, 0.22),
        outline: blend(bg, col.outline, 0.22),
        detail: blend(bg, col.detail, 0.22),
    };
    draw_big(c, x, y, piece, &faded, k, mirror);
}

struct MenuGeom {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    pre_y: i32,
    rows_y: i32,
    row_h: i32,
}

fn pre_lines(app: &App) -> Vec<(String, u8)> {
    // (text, style) where style 0 = normal, 1 = muted, 2 = accent, 3 = error.
    let mut v: Vec<(String, u8)> = Vec::new();
    match app.screen {
        Screen::Hosting => {
            let dots = ".".repeat(((app.now * 2.0) as usize) % 4);
            v.push((format!("WAITING FOR AN OPPONENT{dots}"), 2));
            v.push((String::new(), 0));
            v.push(("ASK THEM TO CHOOSE JOIN A GAME.".into(), 1));
            v.push(("YOUR GAME SHOWS UP ON THEIR LAN LIST,".into(), 1));
            v.push(("OR THEY TYPE ONE OF THESE ADDRESSES:".into(), 1));
            let port = app
                .net
                .as_ref()
                .and_then(|n| n.local_port())
                .unwrap_or(app.cfg.port);
            if app.host_addresses.is_empty() {
                v.push((format!("THIS COMPUTER, PORT {port}"), 0));
            }
            for a in &app.host_addresses {
                let tag = if a.starts_with("100.") || a.starts_with("fd7a") {
                    "TAILSCALE"
                } else {
                    "LAN"
                };
                v.push((format!("{a}  ({tag})"), 0));
            }
            if port != crate::net::GAME_PORT {
                v.push((format!("PORT {port}"), 0));
            }
            v.push((String::new(), 0));
        }
        Screen::Connecting => {
            let dots = ".".repeat(((app.now * 2.0) as usize) % 4);
            v.push((
                format!("CONNECTING TO {}{dots}", font_safe(&app.join_target, 28)),
                2,
            ));
            v.push((String::new(), 0));
        }
        Screen::Join => {
            if let Some(e) = &app.error {
                v.push((font_safe(e, 46), 3));
            }
            let searching = app.discovery.is_some();
            v.push((
                if searching {
                    "GAMES ON YOUR NETWORK AND TAILSCALE:".to_string()
                } else {
                    "TYPE THE HOST'S ADDRESS:".to_string()
                },
                1,
            ));
            v.push((String::new(), 0));
        }
        Screen::Help => {
            for l in [
                "MOUSE      CLICK OR DRAG A PIECE",
                "ARROWS     MOVE THE CURSOR ON THE BOARD",
                "ENTER      PICK UP AND PUT DOWN A PIECE",
                "ESC        MENU (TAKE BACK, SAVE, RESIGN)",
                "F          TURN THE BOARD",
                "U          TAKE BACK A MOVE",
                "S          SAVE THE GAME AS PGN",
                "D          OFFER A DRAW (NETWORK)",
                "PGUP PGDN  STEP THROUGH THE MOVES",
                "M  SOUND   C  CRT LOOK   P  PALETTE",
                "F11        FULLSCREEN",
                "",
                "PROMOTION: CLICK A PIECE OR PRESS Q R B N",
                "SAVED GAMES ARE PGN FILES IN YOUR DATA",
                "FOLDER; SETTINGS IN NIRUCHESS/CONFIG.TOML",
                "",
            ] {
                v.push((l.into(), if l.is_empty() { 0 } else { 1 }));
            }
        }
        Screen::Settings => {
            let ok = app.theme.available();
            v.push((
                if ok {
                    "PALETTE AUTO FOLLOWS THE NIRUX THEME LIVE.".into()
                } else {
                    "C64, AMBER, GREEN PHOSPHOR OR NOIR.".into()
                },
                1,
            ));
            v.push((String::new(), 0));
        }
        Screen::ConfirmResign => {
            v.push(("THE GAME COUNTS AS LOST.".into(), 1));
            v.push((String::new(), 0));
        }
        _ => {}
    }
    v
}

fn menu_geom(app: &App, items: usize) -> MenuGeom {
    let wide = matches!(
        app.screen,
        Screen::Join | Screen::Load | Screen::Help | Screen::Hosting
    );
    let w = if wide { 400 } else { 300 };
    let row_h = 13;
    let pre = pre_lines(app).len() as i32 * 10;
    let h = 26 + pre + items as i32 * row_h + 8;
    let x = (W - w) / 2;
    let top_min = if matches!(app.screen, Screen::Pause | Screen::ConfirmResign) {
        20
    } else {
        40
    };
    let y = (top_min + (H - top_min - 14 - h).max(0) / 2)
        .min(H - h)
        .max(2);
    MenuGeom {
        x,
        y,
        w,
        h,
        pre_y: y + 24,
        rows_y: y + 24 + pre,
        row_h,
    }
}

pub fn menu_hit(app: &App, x: i32, y: i32) -> Option<usize> {
    let items = app.items();
    let g = menu_geom(app, items.len());
    if x < g.x + 4 || x >= g.x + g.w - 4 || y < g.rows_y {
        return None;
    }
    let i = ((y - g.rows_y) / g.row_h) as usize;
    (i < items.len()).then_some(i)
}

fn draw_menu(app: &App, c: &mut Canvas, p: &Palette, footer: bool) {
    let items = app.items();
    let g = menu_geom(app, items.len());
    // Drop shadow, panel, double border.
    c.tint(g.x + 4, g.y + 4, g.w, g.h, 0x000000, 0.45);
    c.panel(g.x, g.y, g.w, g.h, p.panel, p.panel_light, p.panel_dark);
    c.rect(
        g.x + 2,
        g.y + 2,
        g.w - 4,
        g.h - 4,
        blend(p.panel, p.accent, 0.5),
    );
    let title = app.menu_title();
    c.fill(
        g.x + 3,
        g.y + 3,
        g.w - 6,
        14,
        blend(p.panel, p.accent, 0.22),
    );
    font::draw_shadow(c, g.x + 10, g.y + 6, title, p.accent, p.panel_dark, 1);
    let mut y = g.pre_y;
    for (text, style) in pre_lines(app) {
        let col = match style {
            1 => p.muted,
            2 => p.accent,
            3 => p.bad,
            _ => p.text,
        };
        font::draw(c, g.x + 12, y, &text, col, 1);
        y += 10;
    }
    for (i, it) in items.iter().enumerate() {
        draw_item(app, c, p, &g, i, it);
    }
    if footer {
        let hint = if app.edit.is_some() {
            "TYPE, ENTER TO KEEP, ESC TO CANCEL"
        } else {
            "ARROWS CHOOSE  ENTER OK  ESC BACK"
        };
        font::draw_center(c, W / 2, H - 11, hint, p.muted, 1);
    }
}

fn draw_item(app: &App, c: &mut Canvas, p: &Palette, g: &MenuGeom, i: usize, it: &Item) {
    let y = g.rows_y + i as i32 * g.row_h;
    let sel = i == app.sel;
    let (fg, valc) = if !it.enabled {
        (p.muted, p.muted)
    } else if sel {
        (p.panel, p.panel)
    } else {
        (p.text, p.accent)
    };
    if sel && it.enabled {
        // A raster-bar highlight.
        let bar = p.accent;
        c.fill(g.x + 6, y, g.w - 12, g.row_h - 1, bar);
        c.fill(g.x + 6, y, g.w - 12, 1, blend(bar, 0xffffff, 0.35));
        c.fill(
            g.x + 6,
            y + g.row_h - 2,
            g.w - 12,
            1,
            blend(bar, 0x000000, 0.3),
        );
        let blink = ((app.now * 3.0) as i64) % 2 == 0;
        if blink {
            font::draw(c, g.x + 8, y + 3, ">", fg, 1);
        }
    }
    let max_label = if it.value.is_some() { 24 } else { 44 };
    font::draw(c, g.x + 18, y + 3, &font_safe(&it.label, max_label), fg, 1);
    if let Some(v) = &it.value {
        let v = font_safe(v, 22);
        let vw = font::width(&v, 1);
        let vx = g.x + g.w - 18 - vw;
        font::draw(c, vx, y + 3, &v, valc, 1);
        let editing_this = app.edit.is_some() && sel;
        if sel
            && it.enabled
            && !editing_this
            && !matches!(
                it.act,
                super::app::Act::Join(_) | super::app::Act::LoadFile(_)
            )
        {
            font::draw(c, vx - 10, y + 3, "<", fg, 1);
            font::draw(c, g.x + g.w - 16, y + 3, ">", fg, 1);
        }
    }
}

// ── The game ───────────────────────────────────────────────────────────

fn draw_play(app: &App, c: &mut Canvas, p: &Palette) {
    let Some(m) = app.m.as_ref() else { return };
    let t = app.now;
    // Header above the board.
    let mode = match m.mode {
        Mode::Cpu { level, .. } => format!("VS CPU LEVEL {level}"),
        Mode::Hotseat => "TWO PLAYERS".to_string(),
        Mode::Net { .. } => match m.net {
            Some(NetState::Live) | None => "NETWORK GAME".to_string(),
            Some(NetState::Reconnecting) => "RECONNECTING".to_string(),
            Some(NetState::Gone) => "DISCONNECTED".to_string(),
        },
    };
    font::draw(c, BX, 8, "NIRUCHESS", p.accent, 1);
    let mw = font::width(&mode, 1);
    font::draw(c, BX + 8 * SQ - mw, 8, &mode, p.muted, 1);
    draw_board(app, m, c, p, t);
    draw_panel(app, m, c, p, t);
    if m.promo.is_some() {
        draw_promo(m, c, p);
    }
    if m.game.is_over() && m.view.is_none() && app.screen == Screen::Play {
        draw_game_over(app, m, c, p, t);
    }
}

fn draw_board(app: &App, m: &Match, c: &mut Canvas, p: &Palette, t: f64) {
    let board = m.shown().clone();
    // Frame.
    let fx = BX - 4;
    let fy = BY - 4;
    let fs = 8 * SQ + 8;
    c.fill(fx - 1, fy - 1, fs + 2, fs + 2, p.border);
    c.panel(
        fx,
        fy,
        fs,
        fs,
        p.board_edge,
        blend(p.board_edge, 0xffffff, 0.2),
        blend(p.board_edge, 0, 0.4),
    );
    c.rect(
        BX - 1,
        BY - 1,
        8 * SQ + 2,
        8 * SQ + 2,
        blend(p.board_edge, 0, 0.5),
    );
    // Squares.
    for sq in Square::ALL {
        let (x, y) = square_xy(m.flipped, sq);
        let light = (sq.file() as i32 + sq.rank() as i32) % 2 == 1;
        let base = if light { p.light_sq } else { p.dark_sq };
        c.fill(x, y, SQ, SQ, base);
        // A fine retro texture: a sparse dither and a light top-left edge.
        let tex = blend(base, if light { 0xffffff } else { 0x000000 }, 0.07);
        for yy in 0..SQ {
            for xx in 0..SQ {
                if (xx * 3 + yy * 5) % 7 == 0 && (xx + yy) % 2 == 0 {
                    c.set(x + xx, y + yy, tex);
                }
            }
        }
    }
    // Last move.
    let last_ply = match m.view {
        Some(v) if v > 0 => m.game.plies().get(v - 1),
        Some(_) => None,
        None => m.game.last(),
    };
    if let Some(ply) = last_ply {
        let idx = m
            .game
            .plies()
            .iter()
            .position(|q| std::ptr::eq(q, ply))
            .unwrap_or(0);
        let before = m.game.board_at(idx);
        let to = game::display_to(before, ply.mv);
        for sq in [ply.mv.from, to] {
            let (x, y) = square_xy(m.flipped, sq);
            c.tint(x, y, SQ, SQ, p.last_move, 0.42);
            c.rect(x, y, SQ, SQ, blend(p.last_move, 0, 0.15));
        }
    }
    // Check.
    if !board.checkers().is_empty() {
        let k = board.king(board.side_to_move());
        let (x, y) = square_xy(m.flipped, k);
        let pulse = 0.45 + 0.25 * (t * 6.0).sin() as f32;
        c.tint(x, y, SQ, SQ, p.check, pulse);
        c.frame(x, y, SQ, SQ, 2, p.check);
    }
    // Selection and legal targets.
    let live = m.view.is_none();
    if let (Some(sel), true) = (m.selected.or(m.drag.map(|d| d.0)), live) {
        let (x, y) = square_xy(m.flipped, sel);
        c.frame(x, y, SQ, SQ, 2, p.select);
        if app.cfg.show_moves {
            for mv in App::moves_from(&board, sel) {
                let to = game::display_to(&board, mv);
                let (tx, ty) = square_xy(m.flipped, to);
                let capture = board.piece_on(mv.to).is_some() && !game::is_castle(&board, mv);
                if capture {
                    for i in 0..6 {
                        let w = 6 - i;
                        c.fill(tx, ty + i, w, 1, p.select);
                        c.fill(tx + SQ - w, ty + i, w, 1, p.select);
                        c.fill(tx, ty + SQ - 1 - i, w, 1, p.select);
                        c.fill(tx + SQ - w, ty + SQ - 1 - i, w, 1, p.select);
                    }
                } else {
                    let (cx, cy) = (tx + SQ / 2 - 3, ty + SQ / 2 - 3);
                    c.fill(cx + 1, cy + 1, 6, 6, blend(p.select, 0, 0.5));
                    c.fill(cx, cy + 1, 6, 4, p.select);
                    c.fill(cx + 1, cy, 4, 6, p.select);
                }
            }
        }
    }
    // Keyboard cursor.
    if app.kbd && live && !m.game.is_over() {
        let (x, y) = square_xy(m.flipped, m.cursor);
        let on = ((t * 4.0) as i64) % 2 == 0;
        let col = if on {
            p.accent
        } else {
            blend(p.accent, p.select, 0.5)
        };
        for (ox, oy, w, h) in [
            (0, 0, 7, 2),
            (0, 0, 2, 7),
            (SQ - 7, 0, 7, 2),
            (SQ - 2, 0, 2, 7),
            (0, SQ - 2, 7, 2),
            (0, SQ - 7, 2, 7),
            (SQ - 7, SQ - 2, 7, 2),
            (SQ - 2, SQ - 7, 2, 7),
        ] {
            c.fill(x + ox, y + oy, w, h, col);
        }
    }
    // Pieces.
    let anim = if live { m.anim.as_ref() } else { None };
    let hidden: Vec<Square> = anim
        .map(|a| a.pieces.iter().map(|q| q.3).collect())
        .unwrap_or_default();
    let drag_from = if live { m.drag.map(|d| d.0) } else { None };
    for sq in Square::ALL {
        let (Some(piece), Some(color)) = (board.piece_on(sq), board.color_on(sq)) else {
            continue;
        };
        if hidden.contains(&sq) {
            continue;
        }
        let (x, y) = square_xy(m.flipped, sq);
        if drag_from == Some(sq) {
            // A ghost where the piece was lifted.
            let ghost = PieceColors {
                fill: blend(
                    colors(p, color).fill,
                    if (sq.file() as i32 + sq.rank() as i32) % 2 == 1 {
                        p.light_sq
                    } else {
                        p.dark_sq
                    },
                    0.6,
                ),
                light: blend(colors(p, color).light, p.dark_sq, 0.6),
                shade: blend(colors(p, color).shade, p.dark_sq, 0.6),
                outline: blend(colors(p, color).outline, p.dark_sq, 0.5),
                detail: blend(colors(p, color).detail, p.dark_sq, 0.5),
            };
            sprites::draw_piece(c, x + 3, y + 2, piece, &ghost, false);
            continue;
        }
        sprites::draw_piece(c, x + 3, y + 2, piece, colors(p, color), true);
    }
    if let Some(a) = anim {
        let k = ((t - a.start) / a.dur).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - k).powi(3);
        if let Some((piece, color, sq)) = a.captured {
            if k < 0.7 {
                let (x, y) = square_xy(m.flipped, sq);
                sprites::draw_piece(c, x + 3, y + 2, piece, colors(p, color), true);
            }
        }
        for &(piece, color, from, to) in &a.pieces {
            let (x0, y0) = square_xy(m.flipped, from);
            let (x1, y1) = square_xy(m.flipped, to);
            let x = x0 as f64 + (x1 - x0) as f64 * e;
            let y = y0 as f64 + (y1 - y0) as f64 * e;
            // The piece the board shows at `to` may be a promoted one.
            let shown = board
                .piece_on(to)
                .filter(|_| board.color_on(to) == Some(color))
                .unwrap_or(piece);
            let lift = ((k * std::f64::consts::PI).sin() * 3.0) as i32;
            sprites::draw_piece(
                c,
                x as i32 + 3,
                y as i32 + 2 - lift,
                if k > 0.9 { shown } else { piece },
                colors(p, color),
                true,
            );
        }
    }
    if let (Some((sq, mx, my)), true) = (m.drag, live) {
        if let (Some(piece), Some(color)) = (board.piece_on(sq), board.color_on(sq)) {
            // Lifted: a larger, softer shadow.
            let (x, y) = (mx - 11, my - 14);
            c.tint(x + 4, y + 20, 16, 4, 0x000000, 0.35);
            sprites::draw_piece(c, x, y, piece, colors(p, color), true);
        }
    }
    // Coordinates.
    if app.cfg.coordinates {
        for i in 0..8 {
            let file = if m.flipped { 7 - i } else { i };
            let rank = if m.flipped { i } else { 7 - i };
            let fl = ((b'a' + file as u8) as char).to_string();
            let rl = ((b'1' + rank as u8) as char).to_string();
            font::draw(
                c,
                BX + i * SQ + SQ / 2 - 4,
                BY + 8 * SQ + 6,
                &fl,
                p.muted,
                1,
            );
            font::draw(c, BX - 12, BY + i * SQ + SQ / 2 - 4, &rl, p.muted, 1);
        }
    }
}

fn fmt_clock(s: f64) -> String {
    let s = s.max(0.0);
    if s < 10.0 {
        format!("{:>4.1}", s)
    } else {
        let t = s.ceil() as u64;
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}

fn draw_player(m: &Match, c: &mut Canvas, p: &Palette, y: i32, color: Color, t: f64) {
    let to_move = !m.game.is_over() && m.game.side_to_move() == color;
    c.panel(PX, y, PW, 28, p.panel, p.panel_light, p.panel_dark);
    if to_move {
        c.fill(PX + 1, y + 1, 3, 26, p.accent);
    }
    sprites::draw_mini(
        c,
        PX + 8,
        y + 4,
        Piece::King,
        colors(p, color).fill,
        mini_outline(p, color),
    );
    let name = font_safe(&m.names[color as usize], 16);
    font::draw(
        c,
        PX + 20,
        y + 4,
        &name,
        if to_move { p.text } else { p.muted },
        1,
    );
    if let Some(cl) = &m.clock {
        let s = fmt_clock(cl.left[color as usize]);
        let w = font::width(&s, 1);
        let x = PX + PW - 8 - w;
        let low = cl.left[color as usize] < 20.0;
        if to_move {
            let col = if low && ((t * 4.0) as i64) % 2 == 0 {
                p.bad
            } else {
                p.accent
            };
            c.fill(x - 3, y + 2, w + 6, 12, col);
            font::draw(c, x, y + 4, &s, p.panel, 1);
        } else {
            font::draw(c, x, y + 4, &s, if low { p.bad } else { p.text }, 1);
        }
    }
    // What this side has taken.
    let mut taken = m.game.captured(!color);
    taken.sort_by_key(|pc| std::cmp::Reverse(*pc as usize));
    let mut x = PX + 20;
    for pc in taken.iter().take(15) {
        sprites::draw_mini(
            c,
            x,
            y + 17,
            *pc,
            colors(p, !color).fill,
            mini_outline(p, !color),
        );
        x += 9;
    }
    let bal = m.game.material_balance() * if color == Color::White { 1 } else { -1 };
    if bal > 0 {
        font::draw(c, x + 2, y + 17, &format!("+{bal}"), p.muted, 1);
    }
}

/// The outline of a small piece on the panel: its own outline unless the
/// piece would vanish against the panel.
fn mini_outline(p: &Palette, color: Color) -> u32 {
    let col = colors(p, color);
    if super::canvas::contrast(col.fill, p.panel) < 2.0
        && super::canvas::contrast(col.outline, p.panel) < 2.0
    {
        p.muted
    } else {
        col.outline
    }
}

fn draw_panel(app: &App, m: &Match, c: &mut Canvas, p: &Palette, t: f64) {
    let top = if m.flipped {
        Color::White
    } else {
        Color::Black
    };
    draw_player(m, c, p, 6, top, t);
    draw_player(m, c, p, 232, !top, t);
    // Move list.
    c.panel(
        PX,
        LIST_Y,
        PW,
        LIST_H,
        blend(p.panel, 0, 0.12),
        p.panel_dark,
        p.panel_light,
    );
    let rows = list_rows(m);
    let first = list_first(m, rows.len());
    let current = match m.view {
        Some(v) => v.checked_sub(1),
        None => m.game.len().checked_sub(1),
    };
    if rows.is_empty() {
        font::draw(c, PX + 10, LIST_Y + 8, "NO MOVES YET", p.muted, 1);
        let hint = match m.mode {
            Mode::Cpu {
                human: Color::Black,
                ..
            } => "THE COMPUTER OPENS",
            _ => "WHITE BEGINS",
        };
        font::draw(c, PX + 10, LIST_Y + 20, hint, p.muted, 1);
    }
    for (i, (num, w, b)) in rows.iter().enumerate().skip(first).take(LIST_ROWS) {
        let y = LIST_Y + 4 + (i - first) as i32 * ROW;
        if i % 2 == 1 {
            c.tint(PX + 2, y - 1, PW - 4, ROW, p.text, 0.03);
        }
        font::draw(c, PX + 6, y + 1, &format!("{num:>3}."), p.muted, 1);
        for (k, ply) in [(0, w), (1, b)] {
            let Some(ply) = ply else {
                if k == 0 {
                    font::draw(c, PX + 44, y + 1, "...", p.muted, 1);
                }
                continue;
            };
            let x = PX + 44 + k * 84;
            let san = &m.game.plies()[*ply].san;
            if current == Some(*ply) {
                c.fill(x - 3, y - 1, font::width(san, 1) + 6, ROW, p.accent);
                font::draw(c, x, y + 1, san, p.panel, 1);
            } else {
                font::draw(c, x, y + 1, san, p.text, 1);
            }
        }
    }
    if rows.len() > LIST_ROWS {
        // Scroll bar.
        let track = LIST_H - 8;
        let h = (track * LIST_ROWS as i32 / rows.len() as i32).max(6);
        let y = LIST_Y + 4 + (track - h) * first as i32 / (rows.len() - LIST_ROWS).max(1) as i32;
        c.fill(
            PX + PW - 5,
            LIST_Y + 4,
            2,
            track,
            blend(p.panel, p.text, 0.1),
        );
        c.fill(PX + PW - 5, y, 2, h, p.muted);
    }
    // Status.
    c.panel(PX, 192, PW, 36, p.panel, p.panel_light, p.panel_dark);
    let (line1, col1) = status_line(app, m, p, t);
    font::draw(c, PX + 8, 196, &line1, col1, 1);
    if let Some((typed, start)) = m.thinking.map(|(_, s)| ("THINKING", s)) {
        let el = t - start;
        let n = ((el * 18.0) as usize).min(typed.len() + 3);
        let mut s: String = "THINKING...".chars().take(n).collect();
        if n >= 11 {
            s = format!("THINKING{}", ".".repeat(((el * 3.0) as usize) % 4));
        }
        let end = font::draw(c, PX + 8, 196, &s, p.accent, 1);
        if ((el * 4.0) as i64) % 2 == 0 {
            c.fill(end + 1, 196, 7, 8, p.accent);
        }
    }
    let line2 = if m.peer_draw_offer {
        Some(("DRAW OFFERED: Y ACCEPT, N DECLINE".to_string(), p.accent))
    } else if let Some((msg, _)) = &app.toast {
        Some((font_safe(msg, 27), p.text))
    } else if let Some(v) = m.view {
        Some((format!("REVIEW {}/{}  PGUP PGDN", v, m.game.len()), p.muted))
    } else if m.my_draw_offer {
        Some(("YOU OFFERED A DRAW".to_string(), p.muted))
    } else if m.peer_rematch && m.game.is_over() {
        Some(("REMATCH? PRESS R".to_string(), p.accent))
    } else {
        None
    };
    if let Some((s, col)) = line2 {
        font::draw(c, PX + 8, 206, &font_safe(&s, 27), col, 1);
    }
    let hint = match (m.mode, m.game.is_over()) {
        (_, true) => "ESC MENU  N NEW  S SAVE",
        (Mode::Net { .. }, _) => "ESC MENU  F TURN  D DRAW",
        _ => "ESC MENU  F TURN  U UNDO",
    };
    font::draw(c, PX + 8, 217, hint, blend(p.muted, p.panel, 0.25), 1);
}

fn status_line(app: &App, m: &Match, p: &Palette, t: f64) -> (String, u32) {
    if let Some(o) = m.game.outcome {
        return (font_safe(&o.headline(), 27), p.accent);
    }
    if m.thinking.is_some() || m.cpu_result.is_some() {
        return (String::new(), p.accent);
    }
    let stm = m.game.side_to_move();
    let side = if stm == Color::White {
        "WHITE"
    } else {
        "BLACK"
    };
    let check = !m.game.board().checkers().is_empty();
    let mut s = match m.mode {
        Mode::Cpu { human, .. } if stm == human => "YOUR MOVE".to_string(),
        Mode::Cpu { .. } => "COMPUTER TO MOVE".to_string(),
        Mode::Hotseat => format!("{side} TO MOVE"),
        Mode::Net { me } => match m.net {
            Some(NetState::Reconnecting) => {
                let dots = ".".repeat(((t * 2.0) as usize) % 4);
                return (format!("RECONNECTING{dots}"), p.bad);
            }
            Some(NetState::Gone) => return ("CONNECTION LOST".into(), p.bad),
            _ => {
                if stm == me {
                    "YOUR MOVE".to_string()
                } else {
                    format!("{} TO MOVE", font_safe(&m.names[stm as usize], 12))
                }
            }
        },
    };
    let _ = app;
    if check {
        s.push_str("  CHECK!");
        let on = ((t * 3.0) as i64) % 2 == 0;
        return (s, if on { p.check } else { p.text });
    }
    (s, p.text)
}

fn draw_promo(m: &Match, c: &mut Canvas, p: &Palette) {
    let Some((mv, sel)) = m.promo else { return };
    let color = m.game.side_to_move();
    let (x, y, dir) = promo_geom(m, mv.to);
    let top = if dir > 0 { y } else { y - 3 * SQ };
    c.tint(BX, BY, 8 * SQ, 8 * SQ, 0x000000, 0.35);
    c.tint(x + 4, top + 4, SQ, 4 * SQ, 0x000000, 0.5);
    c.panel(
        x - 2,
        top - 2,
        SQ + 4,
        4 * SQ + 4,
        p.panel,
        p.accent,
        p.panel_dark,
    );
    for (i, pc) in [Piece::Queen, Piece::Rook, Piece::Bishop, Piece::Knight]
        .iter()
        .enumerate()
    {
        let yy = y + dir * i as i32 * SQ;
        if i == sel {
            c.fill(x, yy, SQ, SQ, p.accent);
        }
        sprites::draw_piece(c, x + 3, yy + 2, *pc, colors(p, color), true);
    }
}

fn draw_game_over(app: &App, m: &Match, c: &mut Canvas, p: &Palette, t: f64) {
    let Some(o) = m.game.outcome else { return };
    let since = m.over_at.map(|a| t - a).unwrap_or(10.0);
    if since < 0.6 {
        return;
    }
    let head = o.headline();
    let (l1, l2) = match head.find(". ") {
        Some(i) => (head[..i + 1].to_string(), head[i + 2..].to_string()),
        None => (head.clone(), String::new()),
    };
    let me = match m.mode {
        Mode::Cpu { human, .. } => Some(human),
        Mode::Net { me } => Some(me),
        Mode::Hotseat => None,
    };
    let verdict = match (o.winner(), me) {
        (None, _) => "DRAW",
        (Some(w), Some(me)) if w == me => "YOU WIN!",
        (Some(_), Some(_)) => "YOU LOSE",
        (Some(Color::White), None) => "WHITE WINS",
        (Some(_), None) => "BLACK WINS",
    };
    let net = matches!(m.mode, Mode::Net { .. });
    let w = 200;
    let h = 92;
    let x = BX + (8 * SQ - w) / 2;
    let y = BY + (8 * SQ - h) / 2;
    c.tint(x + 4, y + 4, w, h, 0, 0.5);
    c.panel(x, y, w, h, p.panel, p.accent, p.panel_dark);
    c.rect(x + 2, y + 2, w - 4, h - 4, blend(p.panel, p.accent, 0.5));
    let vw = font::width(verdict, 2);
    let col = if ((t * 2.0) as i64) % 2 == 0 {
        p.accent
    } else {
        p.text
    };
    font::draw_shadow(c, x + (w - vw) / 2, y + 10, verdict, col, p.panel_dark, 2);
    font::draw_center(c, x + w / 2, y + 32, &font_safe(&l1, 24), p.text, 1);
    if !l2.is_empty() {
        font::draw_center(c, x + w / 2, y + 42, &font_safe(&l2, 24), p.text, 1);
    }
    let keys = if net {
        "R REMATCH  ESC MENU"
    } else {
        "N NEW GAME  ESC MENU"
    };
    font::draw_center(c, x + w / 2, y + 60, keys, p.accent, 1);
    font::draw_center(c, x + w / 2, y + 72, "LEFT RIGHT: REVIEW", p.muted, 1);
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_mapping_round_trips() {
        for flipped in [false, true] {
            for sq in Square::ALL {
                let (x, y) = square_xy(flipped, sq);
                let cx = (x + 5 - BX) / SQ;
                let cy = (y + 5 - BY) / SQ;
                let (f, r) = if flipped { (7 - cx, cy) } else { (cx, 7 - cy) };
                assert_eq!(
                    Square::new(File::index(f as usize), Rank::index(r as usize)),
                    sq
                );
            }
        }
        assert_eq!(square_xy(false, Square::A8), (BX, BY));
        assert_eq!(square_xy(true, Square::H1), (BX, BY));
    }
}
