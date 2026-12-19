//! Negamax alpha-beta (PVS) with iterative deepening, a transposition
//! table, quiescence search, null-move pruning, late move reductions,
//! killer and history ordering, check extensions and repetition detection.
use super::eval::{eval_white, SIMPLE_VALUE};
use super::tt::{self, Table, EXACT, LOWER, UPPER};
use super::{Limits, SearchRequest, SearchResult};
use cozy_chess::{BitBoard, Board, Color, Move, Piece, Rank, Square};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const MATE: i32 = 30000;
const MATE_BOUND: i32 = MATE - 1000;
const INF: i32 = 32000;
const MAX_PLY: usize = 128;

/// How a level plays besides its limits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// Amplitude of the deterministic evaluation noise (cp).
    pub noise: i32,
    /// Chance in percent to pick a random root move within `margin`.
    pub random_pct: u32,
    /// Root moves within this many cp of the best count as candidates.
    pub margin: i32,
    /// Choose among candidates only while the game is shorter than this
    /// many plies (0: always).
    pub variety_plies: usize,
}

pub fn style_for(level: u8) -> Style {
    match level.clamp(1, 5) {
        1 => Style {
            noise: 140,
            random_pct: 25,
            margin: 220,
            variety_plies: 0,
        },
        2 => Style {
            noise: 55,
            random_pct: 10,
            margin: 70,
            variety_plies: 0,
        },
        3 => Style {
            noise: 18,
            random_pct: 0,
            margin: 0,
            variety_plies: 0,
        },
        4 => Style::default(),
        _ => Style {
            noise: 0,
            random_pct: 100,
            margin: 15,
            variety_plies: 8,
        },
    }
}

/// A small xorshift generator (no external crate).
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

/// The searcher keeps its tables between searches (the worker thread owns
/// one); [`super::search`] makes a fresh one.
pub struct Searcher {
    tt: Table,
    killers: [[u16; 2]; MAX_PLY],
    history: Box<[[[i32; 64]; 64]; 2]>,
    path: Vec<u64>,
    nodes: u64,
    deadline: Instant,
    aborted: bool,
    noise: i32,
    noise_seed: u64,
    pv_table: Vec<Vec<Move>>,
}

impl Default for Searcher {
    fn default() -> Self {
        Self::new(16)
    }
}

fn is_capture(board: &Board, mv: Move) -> bool {
    let them = board.colors(!board.side_to_move());
    them.has(mv.to)
        || (board.piece_on(mv.from) == Some(Piece::Pawn)
            && mv.from.file() != mv.to.file()
            && board.piece_on(mv.to).is_none())
}

fn victim_value(board: &Board, mv: Move) -> i32 {
    match board.piece_on(mv.to) {
        Some(p) if board.color_on(mv.to) != Some(board.side_to_move()) => SIMPLE_VALUE[p as usize],
        _ if board.piece_on(mv.from) == Some(Piece::Pawn) && mv.from.file() != mv.to.file() => 100,
        _ => 0,
    }
}

fn has_non_pawn_material(board: &Board) -> bool {
    let us = board.colors(board.side_to_move());
    !(us & (board.pieces(Piece::Knight)
        | board.pieces(Piece::Bishop)
        | board.pieces(Piece::Rook)
        | board.pieces(Piece::Queen)))
    .is_empty()
}

fn to_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score + ply as i32
    } else if score <= -MATE_BOUND {
        score - ply as i32
    } else {
        score
    }
}

fn from_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score - ply as i32
    } else if score <= -MATE_BOUND {
        score + ply as i32
    } else {
        score
    }
}

impl Searcher {
    pub fn new(tt_mb: usize) -> Self {
        Searcher {
            tt: Table::new(tt_mb),
            killers: [[0; 2]; MAX_PLY],
            history: Box::new([[[0; 64]; 64]; 2]),
            path: Vec::with_capacity(512),
            nodes: 0,
            deadline: Instant::now(),
            aborted: false,
            noise: 0,
            noise_seed: 0,
            pv_table: vec![Vec::new(); MAX_PLY + 1],
        }
    }

    /// Forget everything learned (a new game).
    pub fn clear(&mut self) {
        self.tt.clear();
        self.killers = [[0; 2]; MAX_PLY];
        for side in self.history.iter_mut() {
            for row in side.iter_mut() {
                row.iter_mut().for_each(|v| *v = 0);
            }
        }
    }

    fn eval(&self, board: &Board) -> i32 {
        let mut e = eval_white(board);
        if self.noise > 0 {
            let r = mix(board.hash() ^ self.noise_seed);
            e += (r % (2 * self.noise as u64 + 1)) as i32 - self.noise;
        }
        if board.side_to_move() == Color::White {
            e
        } else {
            -e
        }
    }

    #[inline]
    fn check_time(&mut self, stop: &AtomicBool) {
        if self.nodes & 2047 == 0
            && (stop.load(Ordering::Relaxed) || Instant::now() >= self.deadline)
        {
            self.aborted = true;
        }
    }

    fn is_repetition(&self, board: &Board) -> bool {
        let n = self.path.len();
        let hm = board.halfmove_clock() as usize;
        let key = board.hash();
        let mut i = 2;
        while i <= hm && i < n + 1 {
            // path[n-1] is the current position.
            if n < 1 + i {
                break;
            }
            if self.path[n - 1 - i] == key {
                return true;
            }
            i += 2;
        }
        false
    }

    fn order(&self, board: &Board, moves: &mut [Move], tt_move: u16, ply: usize) -> Vec<i32> {
        let side = board.side_to_move() as usize;
        moves
            .iter()
            .map(|&mv| {
                let packed = tt::pack(mv);
                if packed == tt_move {
                    return 10_000_000;
                }
                if let Some(p) = mv.promotion {
                    return if p == Piece::Queen { 9_000_000 } else { -1_000 };
                }
                if is_capture(board, mv) {
                    let attacker = board.piece_on(mv.from).map_or(0, |p| p as i32);
                    return 8_000_000 + victim_value(board, mv) * 10 - attacker;
                }
                if ply < MAX_PLY {
                    if self.killers[ply][0] == packed {
                        return 7_000_000;
                    }
                    if self.killers[ply][1] == packed {
                        return 6_900_000;
                    }
                }
                self.history[side][mv.from as usize][mv.to as usize]
            })
            .collect()
    }

    fn quiesce(
        &mut self,
        board: &Board,
        mut alpha: i32,
        beta: i32,
        ply: usize,
        stop: &AtomicBool,
    ) -> i32 {
        self.nodes += 1;
        self.check_time(stop);
        if self.aborted {
            return 0;
        }
        let in_check = !board.checkers().is_empty();
        if ply >= MAX_PLY {
            return self.eval(board);
        }
        let mut best = -INF;
        if !in_check {
            let stand = self.eval(board);
            if stand >= beta {
                return stand;
            }
            if stand > alpha {
                alpha = stand;
            }
            best = stand;
        }
        let mut moves: Vec<Move> = Vec::with_capacity(32);
        let them = board.colors(!board.side_to_move());
        let ep = board.en_passant().map(|f| {
            let rank = if board.side_to_move() == Color::White {
                Rank::Sixth
            } else {
                Rank::Third
            };
            Square::new(f, rank).bitboard()
        });
        let promo_ranks = BitBoard(0xFF00_0000_0000_00FF);
        let mut any = false;
        board.generate_moves(|pm| {
            any = true;
            let mut mask = them;
            if pm.piece == Piece::Pawn {
                mask |= promo_ranks;
                if let Some(e) = ep {
                    mask |= e;
                }
            }
            let mut pm = pm;
            if !in_check {
                pm.to &= mask;
            }
            for mv in pm {
                if !in_check && mv.promotion.is_some_and(|p| p != Piece::Queen) {
                    continue;
                }
                moves.push(mv);
            }
            false
        });
        if !any {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }
        let scores = self.order(board, &mut moves, 0, MAX_PLY);
        let mut idx: Vec<usize> = (0..moves.len()).collect();
        idx.sort_unstable_by_key(|&i| -scores[i]);
        for i in idx {
            let mv = moves[i];
            if !in_check && mv.promotion.is_none() && best + victim_value(board, mv) + 200 < alpha {
                continue;
            }
            let mut child = board.clone();
            child.play_unchecked(mv);
            let score = -self.quiesce(&child, -beta, -alpha, ply + 1, stop);
            if self.aborted {
                return 0;
            }
            if score > best {
                best = score;
                if score > alpha {
                    alpha = score;
                    if score >= beta {
                        break;
                    }
                }
            }
        }
        if best == -INF {
            // In check with every evasion pruned cannot happen (no pruning
            // in check), but keep a sane value.
            best = alpha;
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn negamax(
        &mut self,
        board: &Board,
        mut depth: i32,
        mut alpha: i32,
        beta: i32,
        ply: usize,
        can_null: bool,
        stop: &AtomicBool,
    ) -> i32 {
        self.pv_table[ply].clear();
        if ply > 0 {
            if board.halfmove_clock() >= 100 || self.is_repetition(board) {
                return 0;
            }
            // Mate distance pruning.
            let a = alpha.max(-MATE + ply as i32);
            let b = beta.min(MATE - ply as i32 - 1);
            if a >= b {
                return a;
            }
        }
        let in_check = !board.checkers().is_empty();
        if in_check {
            depth += 1;
        }
        if depth <= 0 || ply >= MAX_PLY - 1 {
            return self.quiesce(board, alpha, beta, ply, stop);
        }
        self.nodes += 1;
        self.check_time(stop);
        if self.aborted {
            return 0;
        }
        let pv_node = beta - alpha > 1;
        let key = board.hash();
        let mut tt_move = 0u16;
        if let Some(e) = self.tt.probe(key) {
            tt_move = e.mv;
            if !pv_node && ply > 0 && i32::from(e.depth) >= depth {
                let s = from_tt(i32::from(e.score), ply);
                match e.flag {
                    EXACT => return s,
                    LOWER if s >= beta => return s,
                    UPPER if s <= alpha => return s,
                    _ => {}
                }
            }
        }
        if !pv_node && !in_check {
            let static_eval = self.eval(board);
            // Reverse futility pruning.
            if depth <= 3 && static_eval - 110 * depth >= beta && beta.abs() < MATE_BOUND {
                return static_eval;
            }
            // Null move.
            if can_null && depth >= 3 && static_eval >= beta && has_non_pawn_material(board) {
                if let Some(nb) = board.null_move() {
                    let r = 2 + depth / 4;
                    self.path.push(nb.hash());
                    let s =
                        -self.negamax(&nb, depth - 1 - r, -beta, -beta + 1, ply + 1, false, stop);
                    self.path.pop();
                    if self.aborted {
                        return 0;
                    }
                    if s >= beta && s < MATE_BOUND {
                        return beta;
                    }
                }
            }
        }
        let mut moves: Vec<Move> = Vec::with_capacity(48);
        board.generate_moves(|pm| {
            moves.extend(pm);
            false
        });
        if moves.is_empty() {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }
        let mut scores = self.order(board, &mut moves, tt_move, ply);
        let side = board.side_to_move() as usize;
        let orig_alpha = alpha;
        let mut best = -INF;
        let mut best_move = moves[0];
        for i in 0..moves.len() {
            // Selection sort step.
            let mut bi = i;
            for j in i + 1..moves.len() {
                if scores[j] > scores[bi] {
                    bi = j;
                }
            }
            moves.swap(i, bi);
            scores.swap(i, bi);
            let mv = moves[i];
            let quiet = !is_capture(board, mv) && mv.promotion.is_none();
            let mut child = board.clone();
            child.play_unchecked(mv);
            let gives_check = !child.checkers().is_empty();
            // Late move pruning of quiet moves at shallow depth.
            if !pv_node
                && !in_check
                && quiet
                && !gives_check
                && depth <= 2
                && i >= 6 + 4 * depth as usize
                && best > -MATE_BOUND
            {
                continue;
            }
            self.path.push(child.hash());
            let mut score;
            if i == 0 {
                score = -self.negamax(&child, depth - 1, -beta, -alpha, ply + 1, true, stop);
            } else {
                let mut r = 0;
                if depth >= 3 && i >= 3 && quiet && !in_check && !gives_check {
                    r = 1 + (i as i32 > 8) as i32 + (depth > 7) as i32;
                    if pv_node {
                        r -= 1;
                    }
                    r = r.clamp(0, depth - 2);
                }
                score = -self.negamax(
                    &child,
                    depth - 1 - r,
                    -alpha - 1,
                    -alpha,
                    ply + 1,
                    true,
                    stop,
                );
                if score > alpha && r > 0 {
                    score =
                        -self.negamax(&child, depth - 1, -alpha - 1, -alpha, ply + 1, true, stop);
                }
                if score > alpha && score < beta {
                    score = -self.negamax(&child, depth - 1, -beta, -alpha, ply + 1, true, stop);
                }
            }
            self.path.pop();
            if self.aborted {
                return 0;
            }
            if score > best {
                best = score;
                best_move = mv;
                if score > alpha {
                    alpha = score;
                    let (head, tail) = self.pv_table.split_at_mut(ply + 1);
                    head[ply].clear();
                    head[ply].push(mv);
                    head[ply].extend_from_slice(&tail[0]);
                    if score >= beta {
                        if quiet && ply < MAX_PLY {
                            let p = tt::pack(mv);
                            if self.killers[ply][0] != p {
                                self.killers[ply][1] = self.killers[ply][0];
                                self.killers[ply][0] = p;
                            }
                            let h = &mut self.history[side][mv.from as usize][mv.to as usize];
                            *h += depth * depth;
                            if *h > 1_000_000 {
                                for row in self.history[side].iter_mut() {
                                    row.iter_mut().for_each(|v| *v /= 2);
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }
        let flag = if best >= beta {
            LOWER
        } else if best > orig_alpha {
            EXACT
        } else {
            UPPER
        };
        self.tt
            .store(key, tt::pack(best_move), to_tt(best, ply), depth, flag);
        best
    }

    /// Search the root moves, scoring those within `margin` of the best
    /// exactly (for the level's random pick). Returns (move, score) pairs
    /// ordered best first; `None` when the iteration was aborted.
    fn root(
        &mut self,
        board: &Board,
        moves: &mut [(Move, i32)],
        depth: i32,
        margin: i32,
        stop: &AtomicBool,
    ) -> Option<()> {
        let mut alpha = -INF;
        let beta = INF;
        let mut best = -INF;
        let mut root_pv: Vec<Move> = Vec::new();
        for (i, entry) in moves.iter_mut().enumerate() {
            let mv = entry.0;
            let mut child = board.clone();
            child.play_unchecked(mv);
            self.path.push(child.hash());
            // Bounds of moves outside the margin come back at or below
            // `best - margin - 1`, so they never count as candidates.
            let window_alpha = if best == -INF {
                alpha
            } else {
                (best - margin - 1).max(-INF)
            };
            let score = if i == 0 || margin > 0 {
                -self.negamax(&child, depth - 1, -beta, -window_alpha, 1, true, stop)
            } else {
                let s = -self.negamax(&child, depth - 1, -alpha - 1, -alpha, 1, true, stop);
                if s > alpha && !self.aborted {
                    -self.negamax(&child, depth - 1, -beta, -alpha, 1, true, stop)
                } else {
                    s
                }
            };
            self.path.pop();
            if self.aborted {
                return None;
            }
            entry.1 = score;
            if score > best {
                best = score;
                root_pv.clear();
                root_pv.push(mv);
                root_pv.extend_from_slice(&self.pv_table[1]);
            }
            if score > alpha {
                alpha = score;
            }
        }
        // Stable sort: best first, previous order breaks ties.
        moves.sort_by_key(|&(_, s)| -s);
        self.pv_table[0] = root_pv;
        let key = board.hash();
        self.tt.store(
            key,
            tt::pack(moves[0].0),
            to_tt(moves[0].1, 0),
            depth,
            EXACT,
        );
        Some(())
    }

    /// Run an iterative-deepening search.
    pub fn search(
        &mut self,
        req: &SearchRequest,
        limits: &Limits,
        stop: &AtomicBool,
    ) -> SearchResult {
        let start = Instant::now();
        let level = req.level.clamp(1, 5);
        let style = style_for(level);
        let mut rng = Rng::new(req.seed);
        self.noise = style.noise;
        self.noise_seed = mix(req.seed.wrapping_add(0x1234_5678));
        self.nodes = 0;
        self.aborted = false;
        self.tt.age = self.tt.age.wrapping_add(1);
        self.deadline = start + Duration::from_millis(limits.time_ms.max(1));
        self.path.clear();
        self.path.extend_from_slice(&req.history);
        self.path.push(req.board.hash());
        for k in self.killers.iter_mut() {
            *k = [0, 0];
        }

        let board = &req.board;
        let mut moves: Vec<(Move, i32)> = Vec::new();
        board.generate_moves(|pm| {
            moves.extend(pm.into_iter().map(|m| (m, 0)));
            false
        });
        let mut result = SearchResult {
            best: moves.first().map(|m| m.0).unwrap_or(Move {
                from: Square::A1,
                to: Square::A1,
                promotion: None,
            }),
            score_cp: 0,
            depth: 0,
            nodes: 0,
            pv: Vec::new(),
            mate_in: None,
        };
        if moves.is_empty() {
            return result;
        }
        // Order the first iteration by the ordinary heuristics.
        {
            let mut ms: Vec<Move> = moves.iter().map(|m| m.0).collect();
            let tt_move = self.tt.probe(board.hash()).map_or(0, |e| e.mv);
            let sc = self.order(board, &mut ms, tt_move, 0);
            let mut zipped: Vec<(Move, i32)> = ms.into_iter().zip(sc).collect();
            zipped.sort_by_key(|&(_, s)| -s);
            moves = zipped.into_iter().map(|(m, _)| (m, 0)).collect();
        }
        let use_variety = style.margin > 0
            && (style.variety_plies == 0 || req.history.len() < style.variety_plies)
            && rng.below(100) < u64::from(style.random_pct);
        let margin = if use_variety { style.margin } else { 0 };
        let mut completed: Option<Vec<(Move, i32)>> = None;
        let max_depth = limits.max_depth.clamp(1, 64) as i32;
        if moves.len() == 1 {
            // A forced move: still give a score, from a shallow search.
            let mut m = moves.clone();
            if self.root(board, &mut m, 1, 0, stop).is_some() {
                result.score_cp = m[0].1;
            }
            result.depth = 1;
            result.nodes = self.nodes;
            result.pv = vec![moves[0].0];
            result.mate_in = mate_in(result.score_cp);
            return result;
        }
        for depth in 1..=max_depth {
            let mut m = moves.clone();
            if self.root(board, &mut m, depth, margin, stop).is_none() {
                break;
            }
            moves = m;
            result.depth = depth as u8;
            result.score_cp = moves[0].1;
            result.best = moves[0].0;
            result.pv = self.pv_table[0].clone();
            completed = Some(moves.clone());
            // A found mate will not get better.
            if moves[0].1.abs() >= MATE_BOUND && depth > 2 {
                let dist = MATE - moves[0].1.abs();
                if depth > dist + 1 {
                    break;
                }
            }
            let elapsed = start.elapsed();
            if elapsed.as_millis() as u64 * 2 > limits.time_ms {
                break;
            }
        }
        if let Some(done) = completed {
            if use_variety {
                let best = done[0].1;
                if best.abs() < MATE_BOUND {
                    let cands: Vec<&(Move, i32)> = done
                        .iter()
                        .filter(|(_, s)| *s >= best - style.margin)
                        .collect();
                    let pick = cands[rng.below(cands.len() as u64) as usize];
                    if pick.0 != result.best {
                        result.best = pick.0;
                        result.score_cp = pick.1;
                        result.pv = vec![pick.0];
                    }
                }
            }
        }
        if result.pv.first() != Some(&result.best) {
            result.pv = vec![result.best];
        }
        result.nodes = self.nodes;
        result.mate_in = mate_in(result.score_cp);
        result
    }
}

/// Moves to mate (positive: we mate; negative: we are mated).
pub fn mate_in(score: i32) -> Option<i32> {
    if score >= MATE_BOUND {
        Some((MATE - score + 1) / 2)
    } else if score <= -MATE_BOUND {
        Some(-((MATE + score) / 2))
    } else {
        None
    }
}
