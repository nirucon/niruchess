# Changelog

## 1.0.1 (2026-12-19)

- NIRUX: the app descriptor asks NIRUX to allow network games through the
  firewall from the local network when it is on (TCP 7464, UDP 7465).
- The README states the real glibc floor of the Linux build: 2.34.

## 1.0.0 (2026-12-19)

The first release.

- Play the computer on five levels, from BEGINNER to STRONG CLUB (about
  700 to 1900 Elo): an own alpha-beta engine with iterative deepening,
  quiescence search, a transposition table and a tapered evaluation, in a
  worker thread so the screen never stutters.
- Two players at one computer, with an optional board that turns toward
  the side to move.
- Network games over the local network and Tailscale: games on the LAN show
  up by themselves, Tailscale peers are listed, or type a name or address.
  Both sides check every move; a dropped connection is resumed. Only
  private and Tailscale addresses are accepted.
- Hand-made pixel-art pieces and font on a crisp, integer-scaled 480x270
  screen; pieces slide, the computer types THINKING, last move and check
  are marked, and an optional CRT look adds scanlines and glow.
- Palettes: C64, amber, green phosphor and Noir, and on NIRUX the active
  desktop theme, followed live, with contrast checks so the pieces stay
  readable.
- SID-style chip sounds made at run time, and a title jingle; M mutes.
- All the rules: castling, en passant, promotion with a picker, stalemate,
  threefold repetition, the 50-move rule and insufficient material.
- Take back moves, turn the board, offer a draw, resign, optional clocks,
  save and load games as PGN, and the game in progress is kept on exit.
- Linux (NIRUX extra and a standalone tarball) and Windows (a zip).
