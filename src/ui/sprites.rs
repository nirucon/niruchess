//! Hand-made pixel-art chess pieces.
//!
//! Each piece is drawn as a silhouette (`#`) with inner detail lines
//! (`+`). The renderer adds a one-pixel outline, a highlight on the upper
//! left edges, a shade on the right, and a soft drop shadow, so every
//! palette gets consistent, readable pieces from the same drawings.
use super::canvas::{blend, Canvas};
use cozy_chess::Piece;

pub const PW: i32 = 20;
pub const PH: i32 = 22;

#[rustfmt::skip]
const PAWN: [&str; 22] = [
    "....................",
    "....................",
    "....................",
    "....................",
    "....................",
    "........####........",
    ".......######.......",
    "......########......",
    "......########......",
    ".......######.......",
    "......########......",
    ".....##########.....",
    ".......######.......",
    ".......######.......",
    "......########......",
    ".....##########.....",
    "....############....",
    "....############....",
    "...##############...",
    "..################..",
    "..++++++++++++++++..",
    "..################..",
];

#[rustfmt::skip]
const ROOK: [&str; 22] = [
    "....................",
    "....................",
    "...###..####..###...",
    "...###..####..###...",
    "...##############...",
    "...##############...",
    "....++++++++++++....",
    ".....##########.....",
    ".....##########.....",
    ".....###+##+###.....",
    ".....##########.....",
    ".....##########.....",
    ".....##+##+####.....",
    ".....##########.....",
    "....++++++++++++....",
    "....############....",
    "...##############...",
    "...##############...",
    "..################..",
    "..++++++++++++++++..",
    "..################..",
    "..################..",
];

#[rustfmt::skip]
const KNIGHT: [&str; 22] = [
    "....................",
    ".......#.#..........",
    "......######........",
    ".....########.......",
    "....##+#######......",
    "...############.....",
    "..##############....",
    ".###############....",
    ".####...#########...",
    "..##...##########...",
    "......####+#######..",
    ".....####+########..",
    "....####+#########..",
    "....##############..",
    ".....############...",
    ".....###########....",
    "....++++++++++++....",
    "....############....",
    "...##############...",
    "..++++++++++++++++..",
    "..################..",
    "..################..",
];

#[rustfmt::skip]
const BISHOP: [&str; 22] = [
    "....................",
    ".........##.........",
    "........####........",
    ".........##.........",
    "........####........",
    ".......######.......",
    "......####+###......",
    "......###+####......",
    "......##+#####......",
    "......########......",
    ".......######.......",
    "......++++++++......",
    ".......######.......",
    ".......######.......",
    "......########......",
    ".....##########.....",
    "....++++++++++++....",
    "....############....",
    "...##############...",
    "..++++++++++++++++..",
    "..################..",
    "..################..",
];

#[rustfmt::skip]
const QUEEN: [&str; 22] = [
    "....................",
    "..#....#.##.#....#..",
    "..#....#.##.#....#..",
    "..##..##.##.##..##..",
    "..###.########.###..",
    "...##############...",
    "...##############...",
    "....############....",
    "....++++++++++++....",
    ".....##########.....",
    "......########......",
    "......########......",
    "......########......",
    ".....##########.....",
    "......++++++++......",
    ".....##########.....",
    "....############....",
    "...##############...",
    "...##############...",
    "..++++++++++++++++..",
    "..################..",
    "..################..",
];

#[rustfmt::skip]
const KING: [&str; 22] = [
    ".........##.........",
    "........####........",
    ".........##.........",
    ".........##.........",
    "......##.##.##......",
    "....############....",
    "...##############...",
    "...######++######...",
    "...##############...",
    "....############....",
    ".....##########.....",
    ".....++++++++++.....",
    "......########......",
    "......########......",
    "......########......",
    ".....##########.....",
    "....++++++++++++....",
    "....############....",
    "...##############...",
    "..++++++++++++++++..",
    "..################..",
    "..################..",
];

/// Small 7x7 pieces for the captured rows.
#[rustfmt::skip]
const MINI: [[&str; 7]; 6] = [
    [".......", "..###..", "..###..", "...#...", "..###..", ".#####.", "......."],
    [".#.#.#.", ".#####.", "..###..", "..###..", "..###..", ".#####.", "......."],
    ["..##...", ".####..", "##.###.", "...###.", "..####.", ".#####.", "......."],
    ["...#...", "..###..", "..#.#..", "..###..", "...#...", ".#####.", "......."],
    ["#.#.#.#", "#######", ".#####.", "..###..", "..###..", ".#####.", "......."],
    ["...#...", "..###..", ".#####.", ".#####.", "..###..", ".#####.", "......."],
];

fn art(p: Piece) -> &'static [&'static str; 22] {
    match p {
        Piece::Pawn => &PAWN,
        Piece::Knight => &KNIGHT,
        Piece::Bishop => &BISHOP,
        Piece::Rook => &ROOK,
        Piece::Queen => &QUEEN,
        Piece::King => &KING,
    }
}

/// The colours of one side's pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieceColors {
    pub fill: u32,
    pub light: u32,
    pub shade: u32,
    pub outline: u32,
    /// The inner lines (`+`); the outline colour on most palettes.
    pub detail: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Empty,
    Fill,
    Detail,
}

fn cell(a: &[&str; 22], x: i32, y: i32) -> Px {
    if x < 0 || y < 0 || x >= PW || y >= PH {
        return Px::Empty;
    }
    match a[y as usize].as_bytes()[x as usize] {
        b'#' => Px::Fill,
        b'+' => Px::Detail,
        _ => Px::Empty,
    }
}

fn solid(a: &[&str; 22], x: i32, y: i32) -> bool {
    cell(a, x, y) != Px::Empty
}

/// Draw a piece with the top-left of its 22x24 box (outline included) at
/// (x, y). `shadow` darkens what lies under the piece's drop shadow.
pub fn draw_piece(c: &mut Canvas, x: i32, y: i32, p: Piece, col: &PieceColors, shadow: bool) {
    let a = art(p);
    let ox = x + 1;
    let oy = y + 1;
    if shadow {
        // Shadow: the outlined silhouette, one pixel right and down.
        for yy in -1..=PH {
            for xx in -1..=PW {
                if outlined(a, xx, yy) && !outlined(a, xx - 1, yy - 1) {
                    let (sx, sy) = (ox + xx + 1, oy + yy + 1);
                    let under = c.get(sx, sy);
                    c.set(sx, sy, blend(under, 0x000000, 0.35));
                }
            }
        }
    }
    for yy in -1..=PH {
        for xx in -1..=PW {
            let px = cell(a, xx, yy);
            let color = match px {
                Px::Empty => {
                    if outlined(a, xx, yy) {
                        col.outline
                    } else {
                        continue;
                    }
                }
                Px::Detail => col.detail,
                Px::Fill => {
                    let open_left = !solid(a, xx - 1, yy);
                    let open_up = !solid(a, xx, yy - 1);
                    let open_right = !solid(a, xx + 1, yy) || !solid(a, xx + 2, yy);
                    let open_down = !solid(a, xx, yy + 1);
                    if open_left || (open_up && !open_right) {
                        col.light
                    } else if open_right || open_down {
                        col.shade
                    } else {
                        col.fill
                    }
                }
            };
            c.set(ox + xx, oy + yy, color);
        }
    }
}

fn outlined(a: &[&str; 22], x: i32, y: i32) -> bool {
    if solid(a, x, y) {
        return true;
    }
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if solid(a, x + dx, y + dy) {
            return true;
        }
    }
    false
}

/// A piece scaled up by `k` (title screen), top-left at (x, y).
pub fn draw_piece_big(c: &mut Canvas, x: i32, y: i32, p: Piece, col: &PieceColors, k: i32) {
    let mut tmp = Canvas::new(PW + 4, PH + 4);
    tmp.clear(0xff00ff);
    draw_piece(&mut tmp, 0, 0, p, col, false);
    for yy in 0..tmp.h {
        for xx in 0..tmp.w {
            let v = tmp.get(xx, yy);
            if v != 0xff00ff {
                c.fill(x + xx * k, y + yy * k, k, k, v);
            }
        }
    }
}

/// A small 7x7 piece in one colour with an outline.
pub fn draw_mini(c: &mut Canvas, x: i32, y: i32, p: Piece, fill: u32, outline: u32) {
    let m = &MINI[p as usize];
    let at = |xx: i32, yy: i32| -> bool {
        xx >= 0 && yy >= 0 && xx < 7 && yy < 7 && m[yy as usize].as_bytes()[xx as usize] == b'#'
    };
    for yy in -1..8 {
        for xx in -1..8 {
            if at(xx, yy) {
                c.set(x + xx, y + yy, fill);
            } else if at(xx - 1, yy) || at(xx + 1, yy) || at(xx, yy - 1) || at(xx, yy + 1) {
                c.set(x + xx, y + yy, outline);
            }
        }
    }
}

/// The window icon: a knight in the given colours as RGBA, `size` square.
pub fn icon_rgba(col: &PieceColors, bg: u32, size: u32) -> Vec<u8> {
    let mut c = Canvas::new(size as i32, size as i32);
    c.clear(bg);
    let k = (size as i32 / 26).max(1);
    let w = (PW + 2) * k;
    let h = (PH + 2) * k;
    draw_piece_big(
        &mut c,
        (size as i32 - w) / 2,
        (size as i32 - h) / 2,
        Piece::Knight,
        col,
        k,
    );
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for p in &c.px {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_is_rectangular_and_symmetric_where_meant() {
        for p in Piece::ALL {
            let a = art(p);
            for row in a.iter() {
                assert_eq!(row.len(), PW as usize, "{p:?}");
            }
        }
        for p in [Piece::Pawn, Piece::Queen, Piece::King] {
            for row in art(p).iter() {
                let rev: String = row.chars().rev().collect();
                assert_eq!(&rev, row, "{p:?} is not symmetric");
            }
        }
        for m in MINI.iter() {
            for row in m.iter() {
                assert_eq!(row.len(), 7);
            }
        }
    }
}
