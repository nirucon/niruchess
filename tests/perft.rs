//! Move generation checks against the published perft numbers (the rules
//! come from cozy-chess; these guard the version in use and our glue).
use cozy_chess::Board;
use niruchess::game::{legal_moves, parse_uci, to_uci};

fn perft(board: &Board, depth: u8) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut n = 0;
    if depth == 1 {
        board.generate_moves(|pm| {
            n += pm.len() as u64;
            false
        });
        return n;
    }
    board.generate_moves(|pm| {
        for mv in pm {
            let mut b = board.clone();
            b.play_unchecked(mv);
            n += perft(&b, depth - 1);
        }
        false
    });
    n
}

fn check(fen: &str, depth: u8, want: u64) {
    let b = Board::from_fen(fen, false).unwrap();
    assert_eq!(perft(&b, depth), want, "{fen} depth {depth}");
}

#[test]
fn perft_start() {
    check(
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        5,
        4_865_609,
    );
}

#[test]
fn perft_kiwipete() {
    check(
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        4,
        4_085_603,
    );
}

#[test]
fn perft_position_3() {
    check("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 5, 674_624);
}

#[test]
fn perft_position_4() {
    check(
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        4,
        422_333,
    );
}

#[test]
fn perft_position_5() {
    check(
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
        4,
        2_103_487,
    );
}

/// Every legal move survives the trip through standard UCI notation
/// (castling as e1g1), the form used on the wire and in saves.
#[test]
fn uci_round_trip_over_a_perft_tree() {
    fn walk(board: &Board, depth: u8, seen: &mut u64) {
        for mv in legal_moves(board) {
            let uci = to_uci(board, mv);
            assert_eq!(parse_uci(board, &uci), Some(mv), "{board} {uci}");
            *seen += 1;
            if depth > 1 {
                let mut b = board.clone();
                b.play_unchecked(mv);
                walk(&b, depth - 1, seen);
            }
        }
    }
    let mut seen = 0;
    for fen in [
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    ] {
        walk(&Board::from_fen(fen, false).unwrap(), 3, &mut seen);
    }
    assert!(seen > 10_000);
}
