//! Static evaluation: tapered piece-square tables (PeSTO-style values) plus
//! a few cheap terms (bishop pair, mobility, pawn structure, rooks on open
//! files, king shelter) and a mop-up term that drives a lone king to the
//! edge so the engine can finish won endgames.
use cozy_chess::{
    get_bishop_moves, get_king_moves, get_knight_moves, get_pawn_attacks, get_rook_moves, BitBoard,
    Board, Color, Piece, Square,
};

/// Material in centipawns, middle game and end game, by piece index.
pub const MG_VALUE: [i32; 6] = [82, 337, 365, 477, 1025, 0];
pub const EG_VALUE: [i32; 6] = [94, 281, 297, 512, 936, 0];
const PHASE_INC: [i32; 6] = [0, 1, 1, 2, 4, 0];

/// A rough value for move ordering and delta pruning.
pub const SIMPLE_VALUE: [i32; 6] = [100, 320, 330, 500, 900, 20000];

// Tables are written from White's view with a8 first (index 0), as in the
// usual published layout; a White piece on cozy square `sq` uses
// `sq ^ 56`, a Black piece uses `sq`.
#[rustfmt::skip]
const MG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,  0,   0,
     98, 134,  61,  95,  68, 126, 34, -11,
     -6,   7,  26,  31,  65,  56, 25, -20,
    -14,  13,   6,  21,  23,  12, 17, -23,
    -27,  -2,  -5,  12,  17,   6, 10, -25,
    -26,  -4,  -4, -10,   3,   3, 33, -12,
    -35,  -1, -20, -23, -15,  24, 38, -22,
      0,   0,   0,   0,   0,   0,  0,   0,
];
#[rustfmt::skip]
const EG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
    178, 173, 158, 134, 147, 132, 165, 187,
     94, 100,  85,  67,  56,  53,  82,  84,
     32,  24,  13,   5,  -2,   4,  17,  17,
     13,   9,  -3,  -7,  -7,  -8,   3,  -1,
      4,   7,  -6,   1,   0,  -5,  -1,  -8,
     13,   8,   8,  10,  13,   0,   2,  -7,
      0,   0,   0,   0,   0,   0,   0,   0,
];
#[rustfmt::skip]
const MG_KNIGHT: [i32; 64] = [
    -167, -89, -34, -49,  61, -97, -15, -107,
     -73, -41,  72,  36,  23,  62,   7,  -17,
     -47,  60,  37,  65,  84, 129,  73,   44,
      -9,  17,  19,  53,  37,  69,  18,   22,
     -13,   4,  16,  13,  28,  19,  21,   -8,
     -23,  -9,  12,  10,  19,  17,  25,  -16,
     -29, -53, -12,  -3,  -1,  18, -14,  -19,
    -105, -21, -58, -33, -17, -28, -19,  -23,
];
#[rustfmt::skip]
const EG_KNIGHT: [i32; 64] = [
    -58, -38, -13, -28, -31, -27, -63, -99,
    -25,  -8, -25,  -2,  -9, -25, -24, -52,
    -24, -20,  10,   9,  -1,  -9, -19, -41,
    -17,   3,  22,  22,  22,  11,   8, -18,
    -18,  -6,  16,  25,  16,  17,   4, -18,
    -23,  -3,  -1,  15,  10,  -3, -20, -22,
    -42, -20, -10,  -5,  -2, -20, -23, -44,
    -29, -51, -23, -15, -22, -18, -50, -64,
];
#[rustfmt::skip]
const MG_BISHOP: [i32; 64] = [
    -29,   4, -82, -37, -25, -42,   7,  -8,
    -26,  16, -18, -13,  30,  59,  18, -47,
    -16,  37,  43,  40,  35,  50,  37,  -2,
     -4,   5,  19,  50,  37,  37,   7,  -2,
     -6,  13,  13,  26,  34,  12,  10,   4,
      0,  15,  15,  15,  14,  27,  18,  10,
      4,  15,  16,   0,   7,  21,  33,   1,
    -33,  -3, -14, -21, -13, -12, -39, -21,
];
#[rustfmt::skip]
const EG_BISHOP: [i32; 64] = [
    -14, -21, -11,  -8,  -7,  -9, -17, -24,
     -8,  -4,   7, -12,  -3, -13,  -4, -14,
      2,  -8,   0,  -1,  -2,   6,   0,   4,
     -3,   9,  12,   9,  14,  10,   3,   2,
     -6,   3,  13,  19,   7,  10,  -3,  -9,
    -12,  -3,   8,  10,  13,   3,  -7, -15,
    -14, -18,  -7,  -1,   4,  -9, -15, -27,
    -23,  -9, -23,  -5,  -9, -16,  -5, -17,
];
#[rustfmt::skip]
const MG_ROOK: [i32; 64] = [
     32,  42,  32,  51,  63,   9,  31,  43,
     27,  32,  58,  62,  80,  67,  26,  44,
     -5,  19,  26,  36,  17,  45,  61,  16,
    -24, -11,   7,  26,  24,  35,  -8, -20,
    -36, -26, -12,  -1,   9,  -7,   6, -23,
    -45, -25, -16, -17,   3,   0,  -5, -33,
    -44, -16, -20,  -9,  -1,  11,  -6, -71,
    -19, -13,   1,  17,  16,   7, -37, -26,
];
#[rustfmt::skip]
const EG_ROOK: [i32; 64] = [
     13,  10,  18,  15,  12,  12,   8,   5,
     11,  13,  13,  11,  -3,   3,   8,   3,
      7,   7,   7,   5,   4,  -3,  -5,  -3,
      4,   3,  13,   1,   2,   1,  -1,   2,
      3,   5,   8,   4,  -5,  -6,  -8, -11,
     -4,   0,  -5,  -1,  -7, -12,  -8, -16,
     -6,  -6,   0,   2,  -9,  -9, -11,  -3,
     -9,   2,   3,  -1,  -5, -13,   4, -20,
];
#[rustfmt::skip]
const MG_QUEEN: [i32; 64] = [
    -28,   0,  29,  12,  59,  44,  43,  45,
    -24, -39,  -5,   1, -16,  57,  28,  54,
    -13, -17,   7,   8,  29,  56,  47,  57,
    -27, -27, -16, -16,  -1,  17,  -2,   1,
     -9, -26,  -9, -10,  -2,  -4,   3,  -3,
    -14,   2, -11,  -2,  -5,   2,  14,   5,
    -35,  -8,  11,   2,   8,  15,  -3,   1,
     -1, -18,  -9,  10, -15, -25, -31, -50,
];
#[rustfmt::skip]
const EG_QUEEN: [i32; 64] = [
     -9,  22,  22,  27,  27,  19,  10,  20,
    -17,  20,  32,  41,  58,  25,  30,   0,
    -20,   6,   9,  49,  47,  35,  19,   9,
      3,  22,  24,  45,  57,  40,  57,  36,
    -18,  28,  19,  47,  31,  34,  39,  23,
    -16, -27,  15,   6,   9,  17,  10,   5,
    -22, -23, -30, -16, -16, -23, -36, -32,
    -33, -28, -22, -43,  -5, -32, -20, -41,
];
#[rustfmt::skip]
const MG_KING: [i32; 64] = [
    -65,  23,  16, -15, -56, -34,   2,  13,
     29,  -1, -20,  -7,  -8,  -4, -38, -29,
     -9,  24,   2, -16, -20,   6,  22, -22,
    -17, -20, -12, -27, -30, -25, -14, -36,
    -49,  -1, -27, -39, -46, -44, -33, -51,
    -14, -14, -22, -46, -44, -30, -15, -27,
      1,   7,  -8, -64, -43, -16,   9,   8,
    -15,  36,  12, -54,   8, -28,  24,  14,
];
#[rustfmt::skip]
const EG_KING: [i32; 64] = [
    -74, -35, -18, -18, -11,  15,   4, -17,
    -12,  17,  14,  17,  17,  38,  23,  11,
     10,  17,  23,  15,  20,  45,  44,  13,
     -8,  22,  24,  27,  26,  33,  26,   3,
    -18,  -4,  21,  24,  27,  23,   9, -11,
    -19,  -3,  11,  21,  23,  16,   7,  -9,
    -27, -11,   4,  13,  14,   4,  -5, -17,
    -53, -34, -21, -11, -28, -14, -24, -43,
];

const MG_TABLES: [&[i32; 64]; 6] = [
    &MG_PAWN, &MG_KNIGHT, &MG_BISHOP, &MG_ROOK, &MG_QUEEN, &MG_KING,
];
const EG_TABLES: [&[i32; 64]; 6] = [
    &EG_PAWN, &EG_KNIGHT, &EG_BISHOP, &EG_ROOK, &EG_QUEEN, &EG_KING,
];

/// Passed pawn bonus by relative rank (0 = first rank), middle and end game.
const PASSED_MG: [i32; 8] = [0, 2, 5, 10, 22, 40, 60, 0];
const PASSED_EG: [i32; 8] = [0, 8, 14, 26, 46, 80, 120, 0];

fn file_mask(f: usize) -> u64 {
    0x0101_0101_0101_0101u64 << f
}

fn adjacent_files(f: usize) -> u64 {
    let mut m = 0;
    if f > 0 {
        m |= file_mask(f - 1);
    }
    if f < 7 {
        m |= file_mask(f + 1);
    }
    m
}

/// Squares in front of a pawn of `color` on `sq`, on its file and the
/// neighbouring ones (where an enemy pawn would stop it).
fn passed_span(sq: usize, color: Color) -> u64 {
    let f = sq % 8;
    let r = sq / 8;
    let files = file_mask(f) | adjacent_files(f);
    let ahead = match color {
        Color::White => {
            if r >= 7 {
                0
            } else {
                !0u64 << ((r + 1) * 8)
            }
        }
        Color::Black => {
            if r == 0 {
                0
            } else {
                !0u64 >> ((8 - r) * 8)
            }
        }
    };
    files & ahead
}

fn chebyshev(a: Square, b: Square) -> i32 {
    let df = (a.file() as i32 - b.file() as i32).abs();
    let dr = (a.rank() as i32 - b.rank() as i32).abs();
    df.max(dr)
}

fn center_distance(sq: Square) -> i32 {
    let f = sq.file() as i32;
    let r = sq.rank() as i32;
    let df = (2 * f - 7).abs() / 2;
    let dr = (2 * r - 7).abs() / 2;
    df + dr
}

/// Evaluation in centipawns from the side to move's view.
pub fn evaluate(board: &Board) -> i32 {
    let white = eval_white(board);
    if board.side_to_move() == Color::White {
        white
    } else {
        -white
    }
}

/// Evaluation in centipawns from White's view.
pub fn eval_white(board: &Board) -> i32 {
    let mut mg = [0i32; 2];
    let mut eg = [0i32; 2];
    let mut phase = 0;
    let occ = board.occupied();
    let pawns = [
        board.colored_pieces(Color::White, Piece::Pawn).0,
        board.colored_pieces(Color::Black, Piece::Pawn).0,
    ];
    let mut pawn_attacks = [BitBoard::EMPTY; 2];
    for (ci, color) in [Color::White, Color::Black].into_iter().enumerate() {
        for sq in board.colored_pieces(color, Piece::Pawn) {
            pawn_attacks[ci] |= get_pawn_attacks(sq, color);
        }
    }
    for (ci, color) in [Color::White, Color::Black].into_iter().enumerate() {
        let own = board.colors(color);
        let enemy_pawn_att = pawn_attacks[1 - ci];
        for (pi, piece) in Piece::ALL.into_iter().enumerate() {
            for sq in board.colored_pieces(color, piece) {
                let idx = if color == Color::White {
                    sq as usize ^ 56
                } else {
                    sq as usize
                };
                mg[ci] += MG_VALUE[pi] + MG_TABLES[pi][idx];
                eg[ci] += EG_VALUE[pi] + EG_TABLES[pi][idx];
                phase += PHASE_INC[pi];
                // Mobility: squares not taken by own pieces nor attacked
                // by enemy pawns.
                let mob = match piece {
                    Piece::Knight => Some((get_knight_moves(sq), 4, 4, 4)),
                    Piece::Bishop => Some((get_bishop_moves(sq, occ), 6, 5, 5)),
                    Piece::Rook => Some((get_rook_moves(sq, occ), 7, 2, 4)),
                    Piece::Queen => Some((
                        get_bishop_moves(sq, occ) | get_rook_moves(sq, occ),
                        13,
                        1,
                        2,
                    )),
                    _ => None,
                };
                if let Some((att, center, wmg, weg)) = mob {
                    let n = (att & !own & !enemy_pawn_att).len() as i32 - center / 2;
                    mg[ci] += n * wmg;
                    eg[ci] += n * weg;
                }
                if piece == Piece::Rook {
                    let f = sq.file() as usize;
                    let own_p = pawns[ci] & file_mask(f) != 0;
                    let their_p = pawns[1 - ci] & file_mask(f) != 0;
                    if !own_p {
                        let b = if their_p { 10 } else { 22 };
                        mg[ci] += b;
                        eg[ci] += b / 2;
                    }
                }
                if piece == Piece::Pawn {
                    let s = sq as usize;
                    let f = s % 8;
                    let rel_rank = if color == Color::White {
                        s / 8
                    } else {
                        7 - s / 8
                    };
                    if pawns[1 - ci] & passed_span(s, color) == 0 {
                        mg[ci] += PASSED_MG[rel_rank];
                        eg[ci] += PASSED_EG[rel_rank];
                    }
                    if pawns[ci] & adjacent_files(f) == 0 {
                        mg[ci] -= 10;
                        eg[ci] -= 14;
                    }
                }
            }
        }
        // Doubled pawns.
        for f in 0..8 {
            let n = (pawns[ci] & file_mask(f)).count_ones() as i32;
            if n > 1 {
                mg[ci] -= 10 * (n - 1);
                eg[ci] -= 22 * (n - 1);
            }
        }
        if board.colored_pieces(color, Piece::Bishop).len() >= 2 {
            mg[ci] += 30;
            eg[ci] += 50;
        }
        // King shelter: own pawns right in front of the king (middle game).
        let k = board.king(color);
        let shield = get_king_moves(k) & board.colored_pieces(color, Piece::Pawn);
        let fwd = match color {
            Color::White => shield.iter().filter(|s| s.rank() > k.rank()).count(),
            Color::Black => shield.iter().filter(|s| s.rank() < k.rank()).count(),
        } as i32;
        mg[ci] += fwd * 12;
    }
    let phase = phase.min(24);
    let mgs = mg[0] - mg[1];
    let egs = eg[0] - eg[1];
    let mut score = (mgs * phase + egs * (24 - phase)) / 24;
    score += mop_up(board);
    // Tempo.
    score += if board.side_to_move() == Color::White {
        10
    } else {
        -10
    };
    // Drawish: without pawns a side up by less than a rook rarely wins.
    let no_pawns = board.pieces(Piece::Pawn).is_empty();
    if no_pawns && score.abs() < 400 {
        score /= 4;
    }
    score
}

/// A lone king: push it to the edge and bring the winning king closer.
fn mop_up(board: &Board) -> i32 {
    for color in [Color::White, Color::Black] {
        let loser = !color;
        if board.colors(loser).len() == 1 {
            let mat: i32 = [Piece::Knight, Piece::Bishop, Piece::Rook, Piece::Queen]
                .iter()
                .map(|&p| board.colored_pieces(color, p).len() as i32 * SIMPLE_VALUE[p as usize])
                .sum();
            if mat >= 500 || !board.colored_pieces(color, Piece::Pawn).is_empty() && mat > 0 {
                let lk = board.king(loser);
                let wk = board.king(color);
                let bonus = 10 * center_distance(lk) + 4 * (14 - 2 * chebyshev(lk, wk)) + 300;
                return if color == Color::White { bonus } else { -bonus };
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_is_balanced_and_symmetric() {
        let b = Board::default();
        assert_eq!(eval_white(&b), 10, "only the tempo");
        let b: Board = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
            .parse()
            .unwrap();
        let m: Board = "rnbqkbnr/pppp1ppp/8/4p3/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
            .parse()
            .unwrap();
        assert_eq!(evaluate(&b), evaluate(&m));
    }

    #[test]
    fn material_counts() {
        let up_queen: Board = "rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
            .parse()
            .unwrap();
        assert!(evaluate(&up_queen) > 800);
    }
}
