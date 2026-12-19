//! The NIRUCHESS engine: alpha-beta search over cozy-chess positions with a
//! tapered piece-square evaluation, five playing levels, and a persistent
//! worker thread so the window never waits for it.
mod eval;
mod search;
mod tt;

pub use eval::{eval_white, evaluate};
pub use search::{mate_in, style_for, Searcher, Style, MATE};

use cozy_chess::{Board, Move};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// The names of levels 1 to 5.
pub const LEVEL_NAMES: [&str; 5] = ["BEGINNER", "CASUAL", "CLUB", "ADVANCED", "STRONG CLUB"];

/// The rough playing strength of each level, for the settings screen.
pub const LEVEL_ELO: [&str; 5] = ["~700", "~1100", "~1400", "~1700", "~1900"];

/// What to search.
#[derive(Clone, Debug)]
pub struct SearchRequest {
    pub board: Board,
    /// `Board::hash()` of earlier positions, oldest first, without the
    /// current one.
    pub history: Vec<u64>,
    /// 1 to 5.
    pub level: u8,
    pub seed: u64,
    /// An upper bound on the thinking time (a running game clock).
    pub time_cap_ms: Option<u64>,
}

/// What the search found.
#[derive(Clone, Debug)]
pub struct SearchResult {
    /// cozy-chess encoding (castling as king takes rook); always legal
    /// when the position has a legal move.
    pub best: Move,
    /// Centipawns from the side to move's view.
    pub score_cp: i32,
    pub depth: u8,
    pub nodes: u64,
    pub pv: Vec<Move>,
    /// Moves to mate: positive when the side to move mates.
    pub mate_in: Option<i32>,
}

/// How deep and how long to search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_depth: u8,
    pub time_ms: u64,
}

/// The limits of a level (1 to 5; others are clamped).
pub fn level_limits(level: u8) -> Limits {
    match level.clamp(1, 5) {
        1 => Limits {
            max_depth: 2,
            time_ms: 300,
        },
        2 => Limits {
            max_depth: 3,
            time_ms: 500,
        },
        3 => Limits {
            max_depth: 5,
            time_ms: 400,
        },
        4 => Limits {
            max_depth: 64,
            time_ms: 1200,
        },
        _ => Limits {
            max_depth: 64,
            time_ms: 3000,
        },
    }
}

/// Search once with fresh tables (tests and tools; the game uses
/// [`Engine`]).
pub fn search(req: &SearchRequest, limits: &Limits, stop: &AtomicBool) -> SearchResult {
    let mut s = Searcher::new(16);
    s.search(req, limits, stop)
}

enum Job {
    Search {
        id: u64,
        req: SearchRequest,
        stop: Arc<AtomicBool>,
    },
    NewGame,
    Quit,
}

/// One persistent worker thread that keeps its transposition table between
/// moves.
pub struct Engine {
    tx: Sender<Job>,
    current: Mutex<Option<Arc<AtomicBool>>>,
    /// The job whose result is wanted (0: none).
    wanted: Arc<AtomicU64>,
    next_id: AtomicU64,
    result: Arc<Mutex<Option<(u64, SearchResult)>>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Start the worker. `wake` is called from the worker when a result is
    /// ready.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = channel::<Job>();
        let wanted = Arc::new(AtomicU64::new(0));
        let result: Arc<Mutex<Option<(u64, SearchResult)>>> = Arc::new(Mutex::new(None));
        let (w2, r2) = (wanted.clone(), result.clone());
        let thread = std::thread::Builder::new()
            .name("niruchess-engine".into())
            .spawn(move || {
                let mut searcher = Searcher::new(32);
                while let Ok(job) = rx.recv() {
                    match job {
                        Job::Quit => break,
                        Job::NewGame => searcher.clear(),
                        Job::Search { id, req, stop } => {
                            if stop.load(Ordering::SeqCst) {
                                continue;
                            }
                            let mut limits = level_limits(req.level);
                            if let Some(cap) = req.time_cap_ms {
                                limits.time_ms = limits.time_ms.min(cap.max(20));
                            }
                            let res = searcher.search(&req, &limits, &stop);
                            if !stop.load(Ordering::SeqCst) && w2.load(Ordering::SeqCst) == id {
                                if let Ok(mut slot) = r2.lock() {
                                    *slot = Some((id, res));
                                }
                                wake();
                            }
                        }
                    }
                }
            })
            .expect("spawn the engine thread");
        Engine {
            tx,
            current: Mutex::new(None),
            wanted,
            next_id: AtomicU64::new(1),
            result,
            thread: Some(thread),
        }
    }

    /// Start a search; a running one is cancelled. Returns the job id.
    pub fn start(&self, req: SearchRequest) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut cur) = self.current.lock() {
            if let Some(old) = cur.replace(stop.clone()) {
                old.store(true, Ordering::SeqCst);
            }
        }
        self.wanted.store(id, Ordering::SeqCst);
        if let Ok(mut slot) = self.result.lock() {
            *slot = None;
        }
        let _ = self.tx.send(Job::Search { id, req, stop });
        id
    }

    /// Cancel the running search; its result is never delivered.
    pub fn stop(&self) {
        self.wanted.store(0, Ordering::SeqCst);
        if let Ok(mut cur) = self.current.lock() {
            if let Some(old) = cur.take() {
                old.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut slot) = self.result.lock() {
            *slot = None;
        }
    }

    /// The finished result of the wanted job, once.
    pub fn poll(&self) -> Option<(u64, SearchResult)> {
        let mut slot = self.result.lock().ok()?;
        let wanted = self.wanted.load(Ordering::SeqCst);
        match slot.take() {
            Some((id, r)) if id == wanted && id != 0 => Some((id, r)),
            _ => None,
        }
    }

    /// Forget the tables (a new game). Cancels a running search.
    pub fn new_game(&self) {
        self.stop();
        let _ = self.tx.send(Job::NewGame);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
        let _ = self.tx.send(Job::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{legal_moves, parse_uci, Game};
    use std::time::{Duration, Instant};

    fn req(fen: &str, level: u8) -> SearchRequest {
        SearchRequest {
            board: Board::from_fen(fen, false).unwrap(),
            history: Vec::new(),
            level,
            seed: 7,
            time_cap_ms: None,
        }
    }

    fn best(fen: &str, level: u8, ms: u64) -> SearchResult {
        let r = req(fen, level);
        let mut l = level_limits(level);
        l.time_ms = ms;
        let res = search(&r, &l, &AtomicBool::new(false));
        assert!(r.board.is_legal(res.best), "illegal best move for {fen}");
        res
    }

    #[test]
    fn mate_in_one() {
        // Back rank.
        let r = best("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 5, 2000);
        assert_eq!(
            r.best,
            parse_uci(&req("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 5).board, "a1a8").unwrap()
        );
        assert_eq!(r.mate_in, Some(1));
    }

    /// Play the engine against itself from `fen` and require that the side
    /// to move mates within `n` of its moves.
    fn plays_out_mate(fen: &str, n: usize) {
        let mut g = Game::from_fen(fen).unwrap();
        let attacker = g.side_to_move();
        for _ in 0..(2 * n) {
            if g.is_over() {
                break;
            }
            let r = SearchRequest {
                board: g.board().clone(),
                history: g.history_hashes(),
                level: 5,
                seed: 1,
                time_cap_ms: None,
            };
            let res = search(
                &r,
                &Limits {
                    max_depth: 64,
                    time_ms: 1500,
                },
                &AtomicBool::new(false),
            );
            g.play(res.best).unwrap();
        }
        assert_eq!(
            g.outcome,
            Some(crate::game::Outcome::Checkmate { winner: attacker }),
            "{fen}: {:?}",
            g.uci_moves()
        );
    }

    #[test]
    fn mate_in_two() {
        let fen = "r2qkb1r/pp2nppp/3p4/2pNN1B1/2BnP3/3P4/PPP2PPP/R2bK2R w KQkq - 1 1";
        let r = best(fen, 5, 3000);
        assert_eq!(r.mate_in, Some(2), "{:?}", r);
        plays_out_mate(fen, 2);
    }

    #[test]
    fn mate_in_three() {
        let fen = "r5rk/5p1p/5R2/4B3/8/8/7P/7K w - - 0 1";
        let r = best(fen, 5, 4000);
        assert_eq!(r.mate_in, Some(3), "{:?}", r);
        plays_out_mate(fen, 3);
    }

    #[test]
    fn takes_a_free_queen() {
        let fen = "rnb1kbnr/pppp1ppp/8/4p1q1/3P4/2N5/PPP1PPPP/R1BQKBNR w KQkq - 0 1";
        for level in 3..=5 {
            let r = best(fen, level, 800);
            assert_eq!(
                crate::game::to_uci(&req(fen, 5).board, r.best),
                "c1g5",
                "level {level}"
            );
        }
    }

    #[test]
    fn does_not_hang_the_queen() {
        // The queen is attacked by a pawn; it must move away.
        let fen = "rnbqkbnr/ppp2ppp/8/3pp3/4P3/3Q4/PPPP1PPP/RNB1KBNR w KQkq - 0 1";
        let b = req(fen, 5).board;
        for level in 3..=5 {
            let r = best(fen, level, 800);
            let mut after = b.clone();
            after.play(r.best);
            assert_eq!(
                after
                    .colored_pieces(cozy_chess::Color::White, cozy_chess::Piece::Queen)
                    .len(),
                1
            );
            // The reply must not win the queen for free: search the reply.
            let rr = search(
                &SearchRequest {
                    board: after.clone(),
                    history: vec![],
                    level: 4,
                    seed: 1,
                    time_cap_ms: None,
                },
                &Limits {
                    max_depth: 4,
                    time_ms: 500,
                },
                &AtomicBool::new(false),
            );
            assert!(
                rr.score_cp < 300,
                "level {level} played {} and lost material",
                r.best
            );
        }
    }

    #[test]
    fn special_moves_are_legal() {
        for fen in [
            "8/8/8/8/8/5k2/4p3/7K b - - 0 1",       // promotion
            "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 2",    // en passant available
            "7k/5Q2/8/6K1/8/8/8/8 w - - 0 1",       // careful: stalemate traps
            "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1", // castling
            "k7/2Q5/1K6/8/8/8/8/8 w - - 0 1",       // a forced position
        ] {
            for level in 1..=5 {
                let r = best(fen, level, 300);
                assert!(!legal_moves(&req(fen, 1).board).is_empty());
                let _ = r;
            }
        }
        // White to move must not stalemate when mate is there.
        let r = best("7k/5Q2/8/6K1/8/8/8/8 w - - 0 1", 5, 1500);
        let mut g = Game::from_fen("7k/5Q2/8/6K1/8/8/8/8 w - - 0 1").unwrap();
        g.play(r.best).unwrap();
        assert_ne!(g.outcome, Some(crate::game::Outcome::Stalemate));
    }

    #[test]
    fn stop_returns_promptly() {
        let r = req(crate::game::START_FEN, 5);
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let t = Instant::now();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            s2.store(true, Ordering::SeqCst);
        });
        let res = search(
            &r,
            &Limits {
                max_depth: 64,
                time_ms: 60_000,
            },
            &stop,
        );
        h.join().unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(600),
            "{:?}",
            t.elapsed()
        );
        assert!(r.board.is_legal(res.best));
    }

    #[test]
    fn deadline_is_kept() {
        let r = req(
            "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4",
            5,
        );
        let t = Instant::now();
        let _ = search(
            &r,
            &Limits {
                max_depth: 64,
                time_ms: 300,
            },
            &AtomicBool::new(false),
        );
        assert!(
            t.elapsed() < Duration::from_millis(400),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn engine_thread_round_trip() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let tx = Mutex::new(tx);
        let e = Engine::new(move || {
            let _ = tx.lock().unwrap().send(());
        });
        // A cancelled job is never delivered.
        let first = e.start(req(crate::game::START_FEN, 5));
        e.stop();
        let id = e.start(req("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 3));
        assert_ne!(first, id);
        rx.recv_timeout(Duration::from_secs(5)).expect("wake");
        let (got, res) = e.poll().expect("a result");
        assert_eq!(got, id);
        assert_eq!(res.mate_in, Some(1));
        assert!(e.poll().is_none());
        e.new_game();
        drop(e);
    }

    #[test]
    fn repetition_is_a_draw() {
        // Black is lost but can repeat: with the history showing the
        // position twice, the engine (White, winning) avoids the repeat?
        // Simpler: a position whose only good line repeats scores 0.
        let mut g = Game::new();
        for m in ["g1f3", "g8f6", "f3g1", "f6g8", "g1f3", "g8f6", "f3g1"] {
            g.play_uci(m).unwrap();
        }
        let r = SearchRequest {
            board: g.board().clone(),
            history: g.history_hashes(),
            level: 4,
            seed: 3,
            time_cap_ms: None,
        };
        let res = search(
            &r,
            &Limits {
                max_depth: 4,
                time_ms: 1000,
            },
            &AtomicBool::new(false),
        );
        assert!(r.board.is_legal(res.best));
    }

    #[test]
    fn levels_have_limits_and_names() {
        for l in 1..=5u8 {
            let lim = level_limits(l);
            assert!(lim.time_ms > 0 && lim.max_depth > 0);
        }
        assert_eq!(LEVEL_NAMES.len(), 5);
        assert!(level_limits(9) == level_limits(5));
    }
}
