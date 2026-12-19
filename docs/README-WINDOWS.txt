NIRUCHESS for Windows
=====================

A retro pixel-art chess game: play the computer on five levels, a friend
at the same computer, or anyone on your local network or Tailscale.

Start it by double-clicking niruchess.exe. There is nothing to install;
keep the folder wherever you like.

Settings:     %APPDATA%\niruchess\config.toml
Saved games:  %APPDATA%\niruchess\games (PGN files)

Keys: click or drag the pieces, or use the arrow keys and Enter.
Esc opens the menu. F turns the board, U takes back a move, S saves the
game, M turns the sound on and off, C the CRT look, P changes the palette,
F11 switches fullscreen.

Network games
-------------
The first time you host a game, Windows Defender Firewall asks whether
NIRUCHESS may communicate on networks. Allow it on PRIVATE networks only
(home or work). The game then listens on TCP port 7464 while you host, and
the join screen listens for LAN announcements on UDP port 7465.

NIRUCHESS only accepts players from private addresses: your local network
(10.x, 172.16-31.x, 192.168.x, link-local, IPv6 unique local) and Tailscale
(100.64.0.0/10 and fd7a:115c:a1e0::/48). Everything else is refused. It
never connects to the internet.

If the firewall question was answered "no" by mistake: Windows Security >
Firewall & network protection > Allow an app through firewall, and tick
NIRUCHESS for Private.

Windows may warn that the program is from an unknown publisher (it is not
code-signed). Choose "More info" and "Run anyway" if you trust the file;
check it against SHA256SUMS on the release page first.

Source, licence (MIT) and the Linux version:
https://github.com/nirucon/niruchess
