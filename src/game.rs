//! The rules glue around cozy-chess: UCI and SAN notation, the game record
//! with its draw rules (stalemate, threefold repetition, the 50-move rule,
//! insufficient material), captured pieces, and PGN in and out.
//!
//! cozy-chess encodes castling as "king takes own rook" (e1h1). Everything
//! that leaves this module (UCI on the wire, PGN, the move list) uses the
//! standard notation (e1g1, O-O); [`parse_uci`] accepts both.
use cozy_chess::{Board, Color, File, GameStatus, Move, Piece, Rank, Square};
use std::fmt::Write as _;

/// The standard start position in FEN.
pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Every legal move of `board`, in cozy-chess encoding.
pub fn legal_moves(board: &Board) -> Vec<Move> {
    let mut out = Vec::with_capacity(48);
    board.generate_moves(|pm| {
        out.extend(pm);
        false
    });
    out
}

/// True when `mv` (cozy-chess encoding) castles.
pub fn is_castle(board: &Board, mv: Move) -> bool {
    board.piece_on(mv.from) == Some(Piece::King)
        && board.color_on(mv.to) == Some(board.side_to_move())
}

/// The square the king lands on, for display: castling moves go to the
/// g or c file instead of the rook's square.
pub fn display_to(board: &Board, mv: Move) -> Square {
    if is_castle(board, mv) {
        let file = if mv.to.file() > mv.from.file() {
            File::G
        } else {
            File::C
        };
        Square::new(file, mv.from.rank())
    } else {
        mv.to
    }
}

/// A move in standard UCI notation (castling as e1g1).
pub fn to_uci(board: &Board, mv: Move) -> String {
    let to = display_to(board, mv);
    let mut s = format!("{}{}", mv.from, to);
    if let Some(p) = mv.promotion {
        s.push(piece_char(p).to_ascii_lowercase());
    }
    s
}

/// Parse a UCI move and return the legal move it names in cozy-chess
/// encoding, or `None`. Castling may be given as e1g1 or e1h1.
pub fn parse_uci(board: &Board, s: &str) -> Option<Move> {
    let s = s.trim();
    if !(4..=5).contains(&s.len()) || !s.is_ascii() {
        return None;
    }
    let mut mv: Move = s.parse().ok()?;
    if board.piece_on(mv.from) == Some(Piece::King)
        && board.color_on(mv.from) == Some(board.side_to_move())
        && mv.from.rank() == mv.to.rank()
        && board.color_on(mv.to) != Some(board.side_to_move())
    {
        let df = mv.to.file() as i32 - mv.from.file() as i32;
        if df.abs() == 2 {
            let rights = board.castle_rights(board.side_to_move());
            let rook = if df > 0 { rights.short } else { rights.long };
            if let Some(rook) = rook {
                mv.to = Square::new(rook, mv.from.rank());
            }
        }
    }
    board.is_legal(mv).then_some(mv)
}

/// The FEN letter of a piece, upper case.
pub fn piece_char(p: Piece) -> char {
    match p {
        Piece::Pawn => 'P',
        Piece::Knight => 'N',
        Piece::Bishop => 'B',
        Piece::Rook => 'R',
        Piece::Queen => 'Q',
        Piece::King => 'K',
    }
}

fn piece_from_char(c: char) -> Option<Piece> {
    Some(match c.to_ascii_uppercase() {
        'N' => Piece::Knight,
        'B' => Piece::Bishop,
        'R' => Piece::Rook,
        'Q' => Piece::Queen,
        'K' => Piece::King,
        'P' => Piece::Pawn,
        _ => return None,
    })
}

/// Standard algebraic notation of a legal move, with + or #.
pub fn san(board: &Board, mv: Move) -> String {
    let mut s = String::with_capacity(8);
    let piece = board.piece_on(mv.from).unwrap_or(Piece::Pawn);
    if is_castle(board, mv) {
        s.push_str(if mv.to.file() > mv.from.file() {
            "O-O"
        } else {
            "O-O-O"
        });
    } else {
        let capture = board.piece_on(mv.to).is_some()
            || (piece == Piece::Pawn && mv.from.file() != mv.to.file());
        if piece == Piece::Pawn {
            if capture {
                s.push(file_char(mv.from.file()));
            }
        } else {
            s.push(piece_char(piece));
            // Disambiguation among the other pieces of the same kind that
            // can reach the same square.
            let others: Vec<Move> = legal_moves(board)
                .into_iter()
                .filter(|m| {
                    m.to == mv.to
                        && m.from != mv.from
                        && board.piece_on(m.from) == Some(piece)
                        && !is_castle(board, *m)
                })
                .collect();
            if !others.is_empty() {
                let same_file = others.iter().any(|m| m.from.file() == mv.from.file());
                let same_rank = others.iter().any(|m| m.from.rank() == mv.from.rank());
                if !same_file {
                    s.push(file_char(mv.from.file()));
                } else if !same_rank {
                    s.push(rank_char(mv.from.rank()));
                } else {
                    s.push(file_char(mv.from.file()));
                    s.push(rank_char(mv.from.rank()));
                }
            }
        }
        if capture {
            s.push('x');
        }
        let _ = write!(s, "{}", mv.to);
        if let Some(p) = mv.promotion {
            s.push('=');
            s.push(piece_char(p));
        }
    }
    let mut after = board.clone();
    after.play_unchecked(mv);
    if !after.checkers().is_empty() {
        s.push(if after.status() == GameStatus::Won {
            '#'
        } else {
            '+'
        });
    }
    s
}

fn file_char(f: File) -> char {
    (b'a' + f as u8) as char
}

fn rank_char(r: Rank) -> char {
    (b'1' + r as u8) as char
}

/// Parse SAN (lenient: accepts 0-0, missing or extra +/#, "e8Q", "exd6
/// e.p.", and long algebraic like e2e4) into the legal move it names.
pub fn parse_san(board: &Board, text: &str) -> Option<Move> {
    let mut s: String = text
        .trim()
        .trim_end_matches(['+', '#', '!', '?'])
        .replace("e.p.", "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty() {
        return None;
    }
    if let Some(mv) = parse_uci(board, &s.to_ascii_lowercase()) {
        return Some(mv);
    }
    let moves = legal_moves(board);
    let castle_short = matches!(s.as_str(), "O-O" | "0-0" | "o-o");
    let castle_long = matches!(s.as_str(), "O-O-O" | "0-0-0" | "o-o-o");
    if castle_short || castle_long {
        return moves
            .into_iter()
            .find(|m| is_castle(board, *m) && ((m.to.file() > m.from.file()) == castle_short));
    }
    // Promotion: "e8=Q" or "e8Q".
    let mut promo = None;
    if let Some(idx) = s.find('=') {
        promo = s[idx + 1..].chars().next().and_then(piece_from_char);
        s.truncate(idx);
    } else if s.len() >= 3 {
        let last = s.chars().last()?;
        if last.is_ascii_uppercase() && "NBRQ".contains(last) {
            let before = s.chars().nth(s.len() - 2)?;
            if before.is_ascii_digit() {
                promo = piece_from_char(last);
                s.pop();
            }
        }
    }
    let first = s.chars().next()?;
    let piece = if first.is_ascii_uppercase() && "NBRQK".contains(first) {
        s.remove(0);
        piece_from_char(first)?
    } else {
        Piece::Pawn
    };
    let s = s.replace(['x', ':', '-'], "");
    if s.len() < 2 {
        return None;
    }
    let to: Square = s[s.len() - 2..].parse().ok()?;
    let hint = &s[..s.len() - 2];
    let mut from_file = None;
    let mut from_rank = None;
    for c in hint.chars() {
        match c {
            'a'..='h' => from_file = Some(c as u8 - b'a'),
            '1'..='8' => from_rank = Some(c as u8 - b'1'),
            _ => return None,
        }
    }
    let found: Vec<Move> = moves
        .into_iter()
        .filter(|m| {
            !is_castle(board, *m)
                && m.to == to
                && board.piece_on(m.from) == Some(piece)
                && m.promotion == promo
                && from_file.is_none_or(|f| m.from.file() as u8 == f)
                && from_rank.is_none_or(|r| m.from.rank() as u8 == r)
        })
        .collect();
    (found.len() == 1).then(|| found[0])
}

/// Neither side can mate with what is left: K v K, K+minor v K, and
/// kings with bishops that all stand on one square colour.
pub fn insufficient_material(board: &Board) -> bool {
    let heavy = board.pieces(Piece::Pawn) | board.pieces(Piece::Rook) | board.pieces(Piece::Queen);
    if !heavy.is_empty() {
        return false;
    }
    let knights = board.pieces(Piece::Knight).len();
    let bishops = board.pieces(Piece::Bishop);
    if knights == 0 && bishops.is_empty() {
        return true;
    }
    if knights == 1 && bishops.is_empty() {
        return true;
    }
    if knights == 0 {
        if bishops.len() == 1 {
            return true;
        }
        let light = bishops
            .iter()
            .filter(|sq| (sq.file() as u8 + sq.rank() as u8) % 2 == 1)
            .count();
        return light == 0 || light == bishops.len() as usize;
    }
    false
}

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Checkmate {
        winner: Color,
    },
    Stalemate,
    Threefold,
    FiftyMoves,
    Insufficient,
    Agreed,
    Resigned {
        winner: Color,
    },
    Timeout {
        winner: Color,
    },
    /// The flag fell but the winner has no mating material.
    TimeoutDraw,
    /// A network game whose opponent left for good.
    Abandoned {
        winner: Color,
    },
}

impl Outcome {
    pub fn winner(self) -> Option<Color> {
        match self {
            Outcome::Checkmate { winner }
            | Outcome::Resigned { winner }
            | Outcome::Timeout { winner }
            | Outcome::Abandoned { winner } => Some(winner),
            _ => None,
        }
    }

    /// The PGN result: 1-0, 0-1 or 1/2-1/2.
    pub fn result(self) -> &'static str {
        match self.winner() {
            Some(Color::White) => "1-0",
            Some(Color::Black) => "0-1",
            None => "1/2-1/2",
        }
    }

    /// A short headline for the screen.
    pub fn headline(self) -> String {
        let side = |c: Color| if c == Color::White { "WHITE" } else { "BLACK" };
        match self {
            Outcome::Checkmate { winner } => format!("CHECKMATE! {} WINS", side(winner)),
            Outcome::Stalemate => "STALEMATE. DRAW".into(),
            Outcome::Threefold => "THREEFOLD REPETITION. DRAW".into(),
            Outcome::FiftyMoves => "50-MOVE RULE. DRAW".into(),
            Outcome::Insufficient => "INSUFFICIENT MATERIAL. DRAW".into(),
            Outcome::Agreed => "DRAW AGREED".into(),
            Outcome::Resigned { winner } => {
                format!("{} RESIGNS. {} WINS", side(!winner), side(winner))
            }
            Outcome::Timeout { winner } => {
                format!("{} FLAG FELL. {} WINS", side(!winner), side(winner))
            }
            Outcome::TimeoutDraw => "TIME OUT, NO MATING MATERIAL. DRAW".into(),
            Outcome::Abandoned { winner } => format!("OPPONENT LEFT. {} WINS", side(winner)),
        }
    }

    /// The PGN Termination wording.
    pub fn termination(self) -> &'static str {
        match self {
            Outcome::Timeout { .. } | Outcome::TimeoutDraw => "time forfeit",
            Outcome::Abandoned { .. } => "abandoned",
            _ => "normal",
        }
    }
}

/// One played move with everything the screen needs.
#[derive(Clone, Debug)]
pub struct Ply {
    pub mv: Move,
    pub uci: String,
    pub san: String,
    pub captured: Option<Piece>,
    pub mover: Color,
    pub castle: bool,
}

/// A game: the start position, the moves, and how it ended.
#[derive(Clone, Debug)]
pub struct Game {
    start: Board,
    boards: Vec<Board>,
    plies: Vec<Ply>,
    pub outcome: Option<Outcome>,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    pub fn new() -> Self {
        Self::from_board(Board::default())
    }

    pub fn from_board(board: Board) -> Self {
        let mut g = Game {
            start: board.clone(),
            boards: vec![board],
            plies: Vec::new(),
            outcome: None,
        };
        g.outcome = g.rules_outcome();
        g
    }

    pub fn from_fen(fen: &str) -> Option<Self> {
        Board::from_fen(fen, false).ok().map(Self::from_board)
    }

    pub fn board(&self) -> &Board {
        self.boards.last().expect("a game always has a position")
    }

    pub fn start(&self) -> &Board {
        &self.start
    }

    /// The position before ply `i` (0 is the start).
    pub fn board_at(&self, i: usize) -> &Board {
        &self.boards[i.min(self.boards.len() - 1)]
    }

    pub fn plies(&self) -> &[Ply] {
        &self.plies
    }

    pub fn len(&self) -> usize {
        self.plies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plies.is_empty()
    }

    pub fn last(&self) -> Option<&Ply> {
        self.plies.last()
    }

    pub fn side_to_move(&self) -> Color {
        self.board().side_to_move()
    }

    pub fn is_over(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn in_check(&self) -> bool {
        !self.board().checkers().is_empty()
    }

    /// The hashes of the positions before the current one, oldest first
    /// (for the engine's repetition check).
    pub fn history_hashes(&self) -> Vec<u64> {
        self.boards[..self.boards.len() - 1]
            .iter()
            .map(|b| b.hash())
            .collect()
    }

    /// The UCI moves of the game, for the network and saves.
    pub fn uci_moves(&self) -> Vec<String> {
        self.plies.iter().map(|p| p.uci.clone()).collect()
    }

    /// Play a legal move (cozy-chess encoding). Errors when the game is over
    /// or the move is illegal.
    pub fn play(&mut self, mv: Move) -> Result<&Ply, &'static str> {
        if self.outcome.is_some() {
            return Err("the game is over");
        }
        let board = self.board().clone();
        if !board.is_legal(mv) {
            return Err("illegal move");
        }
        let mover = board.side_to_move();
        let castle = is_castle(&board, mv);
        let piece = board.piece_on(mv.from);
        let captured = if castle {
            None
        } else if let Some(p) = board.piece_on(mv.to) {
            Some(p)
        } else if piece == Some(Piece::Pawn) && mv.from.file() != mv.to.file() {
            Some(Piece::Pawn)
        } else {
            None
        };
        let ply = Ply {
            mv,
            uci: to_uci(&board, mv),
            san: san(&board, mv),
            captured,
            mover,
            castle,
        };
        let mut next = board;
        next.play_unchecked(mv);
        self.boards.push(next);
        self.plies.push(ply);
        self.outcome = self.rules_outcome();
        Ok(self.plies.last().expect("just pushed"))
    }

    /// Play a UCI move (either castling notation).
    pub fn play_uci(&mut self, uci: &str) -> Result<&Ply, &'static str> {
        let mv = parse_uci(self.board(), uci).ok_or("illegal move")?;
        self.play(mv)
    }

    /// Take back the last ply. Clears a finished game's outcome when the
    /// position allows play again.
    pub fn undo(&mut self) -> Option<Ply> {
        let p = self.plies.pop()?;
        self.boards.pop();
        self.outcome = self.rules_outcome();
        Some(p)
    }

    /// How the rules end the game in the current position, if they do.
    pub fn rules_outcome(&self) -> Option<Outcome> {
        let b = self.board();
        let mut any = false;
        b.generate_moves(|_| {
            any = true;
            true
        });
        if !any {
            return Some(if b.checkers().is_empty() {
                Outcome::Stalemate
            } else {
                Outcome::Checkmate {
                    winner: !b.side_to_move(),
                }
            });
        }
        if b.halfmove_clock() >= 100 {
            return Some(Outcome::FiftyMoves);
        }
        if insufficient_material(b) {
            return Some(Outcome::Insufficient);
        }
        if self.repetitions() >= 3 {
            return Some(Outcome::Threefold);
        }
        None
    }

    /// How often the current position has occurred (FIDE identity).
    pub fn repetitions(&self) -> usize {
        let cur = self.board();
        let n = self.boards.len();
        // Only positions since the last irreversible move can repeat.
        let window = (cur.halfmove_clock() as usize).min(n - 1);
        self.boards[n - 1 - window..]
            .iter()
            .filter(|b| b.same_position(cur))
            .count()
    }

    /// End the game by agreement, resignation, time or abandonment.
    pub fn finish(&mut self, outcome: Outcome) {
        if self.outcome.is_none() {
            self.outcome = Some(outcome);
        }
    }

    /// The flag of `loser` fell: a win for the other side, or a draw when
    /// that side has nothing to mate with.
    pub fn flag(&mut self, loser: Color) {
        let winner = !loser;
        let b = self.board();
        let w = b.colors(winner);
        let only_minor = (w
            & (b.pieces(Piece::Pawn) | b.pieces(Piece::Rook) | b.pieces(Piece::Queen)))
        .is_empty()
            && (w & (b.pieces(Piece::Knight) | b.pieces(Piece::Bishop))).len() <= 1;
        self.finish(if only_minor {
            Outcome::TimeoutDraw
        } else {
            Outcome::Timeout { winner }
        });
    }

    /// Captured pieces by the side that lost them, in capture order.
    pub fn captured(&self, owner: Color) -> Vec<Piece> {
        self.plies
            .iter()
            .filter(|p| p.mover != owner)
            .filter_map(|p| p.captured)
            .collect()
    }

    /// Material balance in pawns from White's view (1/3/3/5/9).
    pub fn material_balance(&self) -> i32 {
        let b = self.board();
        let val = |c: Color| -> i32 {
            [
                (Piece::Pawn, 1),
                (Piece::Knight, 3),
                (Piece::Bishop, 3),
                (Piece::Rook, 5),
                (Piece::Queen, 9),
            ]
            .iter()
            .map(|&(p, v)| b.colored_pieces(c, p).len() as i32 * v)
            .sum()
        };
        val(Color::White) - val(Color::Black)
    }

    /// The game as PGN with the given header tags (Event, White, ...).
    /// Result, SetUp/FEN and Termination are added here.
    pub fn to_pgn(&self, tags: &[(&str, String)]) -> String {
        let result = self.outcome.map(|o| o.result()).unwrap_or("*");
        let mut out = String::new();
        for (k, v) in tags {
            let v = v.replace(['"', '\\'], "");
            let _ = writeln!(out, "[{k} \"{v}\"]");
        }
        let _ = writeln!(out, "[Result \"{result}\"]");
        let start_fen = self.start.to_string();
        if start_fen != START_FEN {
            let _ = writeln!(out, "[SetUp \"1\"]");
            let _ = writeln!(out, "[FEN \"{start_fen}\"]");
        }
        if let Some(o) = self.outcome {
            let _ = writeln!(out, "[Termination \"{}\"]", o.termination());
        }
        out.push('\n');
        let mut line = String::new();
        let mut number = self.start.fullmove_number() as usize;
        let push = |tok: &str, line: &mut String, out: &mut String| {
            if !line.is_empty() && line.len() + 1 + tok.len() > 79 {
                out.push_str(line);
                out.push('\n');
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(tok);
        };
        for (i, p) in self.plies.iter().enumerate() {
            if p.mover == Color::White {
                push(&format!("{number}."), &mut line, &mut out);
            } else if i == 0 {
                push(&format!("{number}..."), &mut line, &mut out);
            }
            push(&p.san, &mut line, &mut out);
            if p.mover == Color::Black {
                number += 1;
            }
        }
        push(result, &mut line, &mut out);
        out.push_str(&line);
        out.push('\n');
        out
    }
}

/// A game read from PGN, with its header tags.
#[derive(Clone, Debug)]
pub struct PgnGame {
    pub tags: Vec<(String, String)>,
    pub game: Game,
    pub result: String,
}

impl PgnGame {
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// Read the first game of a PGN text. Comments, variations, NAGs and move
/// numbers are skipped; every move must be legal.
pub fn from_pgn(text: &str) -> Result<PgnGame, String> {
    if text.len() > 4 * 1024 * 1024 {
        return Err("the PGN file is too large".into());
    }
    let mut tags = Vec::new();
    let mut movetext = String::new();
    let mut in_moves = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('%') {
            continue;
        }
        if !in_moves && t.starts_with('[') && t.ends_with(']') {
            let inner = &t[1..t.len() - 1];
            if let Some((k, v)) = inner.split_once(' ') {
                let v = v.trim().trim_matches('"').to_string();
                tags.push((k.trim().to_string(), v));
            }
            continue;
        }
        if t.is_empty() {
            if in_moves {
                break;
            }
            continue;
        }
        if t.starts_with('[') && in_moves {
            break;
        }
        in_moves = true;
        movetext.push_str(t);
        movetext.push(' ');
    }
    let fen = tags
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("FEN"))
        .map(|(_, v)| v.clone());
    let mut game = match &fen {
        Some(f) => Game::from_fen(f).ok_or_else(|| format!("bad FEN: {f}"))?,
        None => Game::new(),
    };
    // Strip comments and variations.
    let mut clean = String::with_capacity(movetext.len());
    let mut depth_brace = 0usize;
    let mut depth_paren = 0usize;
    let mut skip_line = false;
    for c in movetext.chars() {
        if skip_line {
            continue;
        }
        match c {
            '{' => depth_brace += 1,
            '}' if depth_brace > 0 => depth_brace -= 1,
            _ if depth_brace > 0 => {}
            '(' => depth_paren += 1,
            ')' if depth_paren > 0 => depth_paren -= 1,
            _ if depth_paren > 0 => {}
            ';' => skip_line = true,
            _ => clean.push(c),
        }
    }
    let mut result = "*".to_string();
    for tok in clean.split_whitespace() {
        if matches!(tok, "1-0" | "0-1" | "1/2-1/2" | "*") {
            result = tok.to_string();
            break;
        }
        if tok.starts_with('$') {
            continue;
        }
        // "12." "12..." "12.e4"
        let tok = tok.trim_start_matches(|c: char| c.is_ascii_digit());
        let tok = tok.trim_start_matches('.');
        if tok.is_empty() {
            continue;
        }
        if game.is_over() {
            return Err(format!("move {tok} after the end of the game"));
        }
        let mv = parse_san(game.board(), tok)
            .ok_or_else(|| format!("illegal or unknown move {tok} at ply {}", game.len() + 1))?;
        game.play(mv).map_err(|e| e.to_string())?;
    }
    if game.outcome.is_none() {
        match result.as_str() {
            "1/2-1/2" => game.finish(Outcome::Agreed),
            "1-0" => game.finish(Outcome::Resigned {
                winner: Color::White,
            }),
            "0-1" => game.finish(Outcome::Resigned {
                winner: Color::Black,
            }),
            _ => {}
        }
    }
    Ok(PgnGame { tags, game, result })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play_all(g: &mut Game, moves: &str) {
        for m in moves.split_whitespace() {
            let mv = parse_san(g.board(), m).unwrap_or_else(|| panic!("bad move {m}"));
            g.play(mv).unwrap();
        }
    }

    #[test]
    fn uci_castling_both_notations() {
        let b = Board::from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1", false).unwrap();
        let a = parse_uci(&b, "e1g1").unwrap();
        let c = parse_uci(&b, "e1h1").unwrap();
        assert_eq!(a, c);
        assert_eq!(to_uci(&b, a), "e1g1");
        assert_eq!(san(&b, a), "O-O");
        let l = parse_uci(&b, "e1c1").unwrap();
        assert_eq!(to_uci(&b, l), "e1c1");
        assert_eq!(san(&b, l), "O-O-O");
        assert!(parse_uci(&b, "e1e3").is_none());
        assert!(parse_uci(&b, "zz").is_none());
        assert!(parse_uci(&b, "e1g1q").is_none());
    }

    #[test]
    fn san_round_trip_and_disambiguation() {
        let b = Board::from_fen("4k3/8/8/8/8/8/4K3/R6R w - - 0 1", false).unwrap();
        let m = parse_uci(&b, "a1d1").unwrap();
        assert_eq!(san(&b, m), "Rad1");
        let b = Board::from_fen("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1", false).unwrap();
        let m = parse_uci(&b, "a1a3").unwrap();
        assert_eq!(san(&b, m), "R1a3");
        let b = Board::from_fen("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1", false).unwrap();
        let m = parse_uci(&b, "b7b8q").unwrap();
        assert_eq!(san(&b, m), "b8=Q+");
        assert_eq!(parse_san(&b, "b8=Q+"), Some(m));
        assert_eq!(parse_san(&b, "b8Q"), Some(m));
        for mv in legal_moves(&Board::default()) {
            let s = san(&Board::default(), mv);
            assert_eq!(parse_san(&Board::default(), &s), Some(mv), "{s}");
        }
    }

    #[test]
    fn fools_mate_and_pgn() {
        let mut g = Game::new();
        play_all(&mut g, "f3 e5 g4 Qh4#");
        assert_eq!(
            g.outcome,
            Some(Outcome::Checkmate {
                winner: Color::Black
            })
        );
        assert_eq!(g.last().unwrap().san, "Qh4#");
        let pgn = g.to_pgn(&[("Event", "Test".into())]);
        assert!(pgn.contains("1. f3 e5 2. g4 Qh4# 0-1"), "{pgn}");
        let back = from_pgn(&pgn).unwrap();
        assert_eq!(back.game.uci_moves(), g.uci_moves());
        assert_eq!(back.tag("Event"), Some("Test"));
    }

    #[test]
    fn pgn_with_comments_variations_and_fen() {
        let text = "[Event \"x\"]\n[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]\n\n1. e4 {a comment} Kd7 (1... Kf7 2. e5) 2. e5 $1 Ke6 ; rest\n*\n";
        let g = from_pgn(text).unwrap();
        assert_eq!(g.game.uci_moves(), vec!["e2e4", "e8d7", "e4e5", "d7e6"]);
        let out = g.game.to_pgn(&[]);
        assert!(out.contains("[FEN \"4k3/8/8/8/8/8/4P3/4K3 w - - 0 1\"]"));
        assert!(from_pgn("1. e5").is_err());
    }

    #[test]
    fn draw_rules() {
        let g = Game::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(g.outcome, Some(Outcome::Stalemate));
        let g = Game::from_fen("8/8/4k3/8/8/2B5/4K3/8 w - - 0 1").unwrap();
        assert_eq!(g.outcome, Some(Outcome::Insufficient));
        let g = Game::from_fen("8/8/4k3/8/2b5/2B5/4K3/8 w - - 0 1").unwrap();
        assert_eq!(g.outcome, None, "bishops on different colours can mate");
        let g = Game::from_fen("8/8/4k3/8/3b4/2B5/4K3/8 w - - 0 1").unwrap();
        assert_eq!(g.outcome, Some(Outcome::Insufficient));
        let mut g = Game::new();
        play_all(&mut g, "Nf3 Nf6 Ng1 Ng8 Nf3 Nf6 Ng1");
        assert!(g.outcome.is_none());
        play_all(&mut g, "Ng8");
        assert_eq!(g.outcome, Some(Outcome::Threefold));
        g.undo();
        assert!(g.outcome.is_none());
        let mut g = Game::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 99 80").unwrap();
        play_all(&mut g, "Ra2");
        assert_eq!(g.outcome, Some(Outcome::FiftyMoves));
    }

    #[test]
    fn captures_and_en_passant() {
        let mut g = Game::new();
        play_all(&mut g, "e4 d5 exd5 c5 dxc6");
        assert_eq!(g.captured(Color::Black), vec![Piece::Pawn, Piece::Pawn]);
        assert_eq!(g.last().unwrap().san, "dxc6");
        assert_eq!(g.material_balance(), 2);
    }

    #[test]
    fn flag_without_mating_material_is_a_draw() {
        let mut g = Game::from_fen("4k3/8/8/8/8/8/8/2N1K3 b - - 0 1").unwrap();
        // K+N v K is already insufficient; use a pawn for Black.
        assert!(g.is_over());
        g = Game::from_fen("4k3/4p3/8/8/8/8/8/2N1K3 b - - 0 1").unwrap();
        g.flag(Color::Black);
        assert_eq!(
            g.outcome,
            Some(Outcome::Timeout {
                winner: Color::White
            })
            .map(|_| Outcome::TimeoutDraw)
        );
        let mut g = Game::from_fen("4k3/4p3/8/8/8/8/8/2N1K3 w - - 0 1").unwrap();
        g.flag(Color::White);
        assert_eq!(
            g.outcome,
            Some(Outcome::Timeout {
                winner: Color::Black
            })
        );
    }
}
