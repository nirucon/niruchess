//! Network play over the local network and Tailscale: a host listens on
//! TCP 7464 and announces itself on UDP 7465, a guest joins. Never the
//! internet: both sides only talk to private, link-local, unique-local and
//! Tailscale addresses. docs/PROTOCOL.md describes the protocol.
//!
//! Everything here is non-blocking for the UI: [`NetSession`] and
//! [`Discovery`] run their own threads, queue events, and call `wake` after
//! queuing one so the UI can poll.
pub mod addr;
pub mod discovery;
pub mod protocol;
mod session;
pub mod tailscale;

pub use addr::{is_tailscale, local_addresses, peer_allowed};
pub use discovery::{Discovery, FoundHost};
pub use session::NetSession;
pub use tailscale::{tailscale_peers, TsPeer};

use cozy_chess::Color;
use std::net::SocketAddr;
use std::sync::Arc;

/// The TCP port of a game.
pub const GAME_PORT: u16 = 7464;
/// The UDP port of LAN discovery.
pub const DISCOVERY_PORT: u16 = 7465;
/// The protocol version both sides must speak.
pub const PROTOCOL_VERSION: u32 = 1;

/// Called by the network threads after they queued an event.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The host's own colour in the first game (rematches swap colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    White,
    Black,
    Random,
}

/// How to host.
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// TCP port; 0 picks a free one (tests).
    pub port: u16,
    pub name: String,
    pub color: ColorChoice,
    /// Base seconds and increment seconds, or no clock.
    pub clock: Option<(u32, u32)>,
    /// Where announcements go ([`DISCOVERY_PORT`]).
    pub discovery_port: u16,
    /// Announce on the LAN while waiting for an opponent.
    pub announce: bool,
}

impl HostConfig {
    pub fn new(name: impl Into<String>) -> Self {
        HostConfig {
            port: GAME_PORT,
            name: name.into(),
            color: ColorChoice::Random,
            clock: None,
            discovery_port: DISCOVERY_PORT,
            announce: true,
        }
    }
}

/// What the session tells the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetEvent {
    /// The host listens on this port.
    Listening {
        port: u16,
    },
    /// An opponent joined (host), or the host welcomed us (guest).
    PeerConnected {
        name: String,
        addr: SocketAddr,
    },
    /// A new game (also after a rematch). Clock: base and increment seconds.
    Start {
        game_id: u64,
        my_color: Color,
        clock: Option<(u32, u32)>,
    },
    /// The opponent's move, already checked against the rules. `uci` uses
    /// standard castling notation (e1g1); `clock_ms` is the opponent's
    /// remaining time after the move, when the game has a clock.
    Move {
        ply: u32,
        uci: String,
        clock_ms: Option<u64>,
    },
    DrawOffered,
    DrawAccepted,
    DrawDeclined,
    Resigned,
    /// The opponent's clock ran out.
    Flagged,
    RematchOffered,
    RematchDeclined,
    /// The connection dropped. `retrying`: the game is unfinished and the
    /// guest reconnects (the host waits) for up to two minutes.
    Disconnected {
        retrying: bool,
    },
    /// The connection is back; `moves` is the whole game as both sides now
    /// agree on it (rebuild the board when it differs from yours).
    Resumed {
        moves: Vec<String>,
    },
    /// The opponent left for good (or did not come back). A host is
    /// listening for a new opponent again.
    PeerLeft,
    /// Something went wrong (refused, protocol violation, network). The
    /// session is over, except on a host, which listens again.
    Error(String),
}

/// What the UI tells the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetCommand {
    /// My move (UCI, either castling notation), with my remaining time.
    Move {
        uci: String,
        clock_ms: Option<u64>,
    },
    OfferDraw,
    AcceptDraw,
    DeclineDraw,
    Resign,
    /// My clock ran out.
    Flag,
    OfferRematch,
    AcceptRematch,
    DeclineRematch,
    /// The game ended by the rules on this side (mate, stalemate, draw
    /// rules): no more moves, a rematch may follow.
    GameOver,
    /// Leave for good (sends BYE).
    Leave,
}
