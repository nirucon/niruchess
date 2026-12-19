//! NIRUCHESS: a retro pixel-art chess game.
//!
//! The library holds everything that can be tested without a window: the
//! rules glue around cozy-chess (SAN, PGN, draw rules), the engine, the
//! network protocol, the palettes, the pixel renderer and the synthesizer.
pub mod audio;
pub mod config;
pub mod engine;
pub mod game;
pub mod net;
pub mod ui;
