# NIRUCHESS

A retro pixel-art chess game. Play the computer on five levels, a friend at
the same computer, or anyone on your local network or Tailscale. Written in
Rust, with its own engine, pixel renderer and chip-sound synthesizer, for
Linux and Windows. Part of the [NIRUX](https://github.com/nirucon/nirux)
suite as an optional extra.

![The title screen](docs/screenshots/title-c64.png)

![A game against the computer, C64 palette](docs/screenshots/play-c64.png)

## Features

- **Against the computer:** five levels from BEGINNER to STRONG CLUB (about
  700 to 1900 Elo). The engine is an own alpha-beta search with iterative
  deepening, quiescence search, a transposition table, move ordering and a
  tapered piece-square evaluation. It thinks in a worker thread, so the
  screen never stutters.
- **Two players at one computer**, with an optional board that turns toward
  the side to move.
- **Network games** over the local network and Tailscale. A hosted game shows
  up on the join screen of other computers on the LAN, online Tailscale
  peers are listed, and any name or address can be typed. Both sides check
  every move, and a dropped connection resumes the game.
- **The look:** hand-made pixel-art pieces and font on a 480x270 screen that
  is scaled in whole steps, so it stays crisp at any window size and on
  HiDPI screens. Pieces slide, the computer types THINKING, the last move and
  check are marked, and an optional CRT effect adds scanlines and a slight
  glow.
- **Palettes:** C64, amber, green phosphor and Noir. On NIRUX the game
  follows the active desktop theme live, and checks the contrast so the
  pieces stay readable in every theme.
- **Sound:** SID-style chip sounds made at run time for moves, captures,
  castling, check, mate and illegal moves, and a short title jingle. M turns
  the sound on and off.
- **All the rules:** castling, en passant, promotion with a picker,
  stalemate, threefold repetition, the 50-move rule and insufficient
  material.
- Take back moves, turn the board, offer a draw, resign, optional clocks,
  and save and load games as PGN. The game in progress is kept when you
  quit.

![NIRUX theme, Nord](docs/screenshots/play-nirux-nord.png)

![Amber with the CRT effect](docs/screenshots/play-amber-crt.png)

| | |
|---|---|
| ![The computer thinking, green phosphor](docs/screenshots/thinking-green.png) | ![Joining a network game, Noir](docs/screenshots/join-noir.png) |
| ![The promotion picker, NIRUX Carl Larsson theme](docs/screenshots/promotion-nirux-carl-larsson.png) | ![Game over, Noir](docs/screenshots/gameover-noir.png) |

## Install

**NIRUX:**

```sh
nirux extras install niruchess
```

**Other Linux (x86_64, glibc 2.36 or newer, X11 or XWayland):** download
`niruchess-VERSION-x86_64-linux.tar.gz` from the
[releases](https://github.com/nirucon/niruchess/releases), unpack it, and
run `./install.sh` (or `./install.sh --uninstall`). It installs to
`~/.local/bin` with a menu entry and icon. The program needs the ALSA
library (`libasound2`), which every desktop has.

**Windows (x86_64):** download `niruchess-VERSION-windows-x86_64.zip`,
unpack it and start `niruchess.exe`. There is nothing to install. The zip
has a README about the firewall question that Windows asks the first time
you host a network game.

Check downloads against `SHA256SUMS` on the release page;
`SHA256SUMS.minisig` is its [minisign](https://jedisct1.github.io/minisign/)
signature with the NIRUX release key.

**From source:** `cargo build --release` (Rust 1.85 or newer; on Linux the
ALSA and X11 development headers, for example `libasound2-dev libx11-dev
libx11-xcb-dev` on Debian).

## Keys

| Key | Does |
|---|---|
| Mouse | Click a piece and then a square, or drag it |
| Arrows, Enter | Move the cursor, pick up and put down a piece |
| Esc | Menu: take back, turn the board, offer a draw, resign, save |
| F | Turn the board |
| U | Take back a move (against the computer: your last move and its answer) |
| S | Save the game as PGN |
| D | Offer a draw (network games) |
| Page Up, Page Down | Step through the moves; Left and Right once the game is over |
| Q R B N | Choose the piece when a pawn promotes |
| M, C, P | Sound on or off, CRT effect, next palette |
| F11 | Fullscreen |

## Network games

One player chooses **Network game, Host a game**, the other **Join a game**.
The host listens on TCP port 7464 only while hosting, and announces the game
on the local network over UDP port 7465 once a second. The join screen
lists those games, the online peers of `tailscale status`, and lets you
type a host name or address (`host`, `host:port`, an IPv4 or IPv6 address).

NIRUCHESS accepts and connects only to private addresses: the local network
(10/8, 172.16/12, 192.168/16, 169.254/16, fe80::/10, fc00::/7) and Tailscale
(100.64.0.0/10 and fd7a:115c:a1e0::/48). Everything else is refused before a
byte is read. It never uses the internet, a relay or a chess server. The
line protocol is described in [docs/PROTOCOL.md](docs/PROTOCOL.md).

- **Firewall on Linux:** on NIRUX the extra opens the two ports for the local
  network when the firewall (NIRUSEC, ufw) is on; Tailscale traffic is
  always allowed there. Elsewhere allow TCP 7464 (to host) and UDP 7465 (to
  see LAN games) from your local network, or type the host's address.
- **Firewall on Windows:** allow NIRUCHESS on private networks when Windows
  asks the first time you host.

## Settings and files

| What | Linux | Windows |
|---|---|---|
| Settings | `~/.config/niruchess/config.toml` | `%APPDATA%\niruchess\config.toml` |
| Saved games (PGN) | `~/.local/share/niruchess/games` | `%APPDATA%\niruchess\games` |
| Game in progress | `~/.local/share/niruchess/current.pgn` | `%APPDATA%\niruchess\current.pgn` |

The settings screen covers everything: palette, CRT effect, sound and
volume, coordinates, legal-move markers, animation speed, your name and
fullscreen. `palette = "auto"` uses the NIRUX theme on NIRUX and the C64
colours elsewhere.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release          # rules, perft, engine, network, UI
sh tests/xvfb.sh target/release/niruchess 97 /tmp/xvfb   # real window, private Xvfb
niruchess --screenshots /tmp/shots     # every screen in every palette
niruchess --render-sounds /tmp/sounds  # every sound as WAV
tools/release.sh dist                  # Linux (Debian 12 container) + Windows assets
sh tests/wine.sh dist/niruchess-*-windows-x86_64/niruchess.exe 96 /tmp/wine
```

Dependencies are MIT, Apache-2.0, BSD, ISC or zlib licensed; `cargo deny
check licenses` enforces it (see `deny.toml`). The rules come from
[cozy-chess](https://github.com/analog-hors/cozy-chess) (MIT).

## Licence

MIT, (c) 2026 Nicklas Rudolfsson. The capitals of the pixel font come from
the NIRUX pixel font in NIRUKIT (MIT, same author).
