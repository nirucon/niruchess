# NIRUCHESS network protocol, version 1

NIRUCHESS plays over the local network and Tailscale only. One player hosts,
the other joins. This document describes what goes over the wire; the code is
in `src/net/`.

## Ports and addresses

| What | Protocol | Port | Direction |
|---|---|---|---|
| Game | TCP | 7464 | inbound on the host |
| LAN discovery | UDP broadcast | 7465 | inbound on the player who joins |

The host listens only while it is hosting. Both sides talk only to these
addresses and refuse everything else (a refused connection is closed before
anything is read):

- loopback (127.0.0.0/8, ::1)
- private IPv4: 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16
- IPv4 link-local 169.254.0.0/16, IPv6 link-local fe80::/10
- IPv6 unique local fc00::/7
- Tailscale: 100.64.0.0/10 and fd7a:115c:a1e0::/48

IPv4-mapped IPv6 addresses (`::ffff:192.168.1.2`) count as the IPv4 address
they carry. Joining a name that resolves only to other addresses is refused
with a message instead of a connection attempt.

## Discovery

While a host waits for an opponent it sends, once a second, one UDP packet

```
NIRUCHESS-HOST 1 <tcp-port> <name>
```

to 255.255.255.255:7465, to the directed broadcast address of every IPv4
interface on the local network, and to 127.0.0.1:7465. The join screen
listens on UDP 7465 (shared, so several copies on one computer work), ignores
packets over 512 bytes, malformed packets and packets from refused addresses,
and forgets a host it has not heard for 4 seconds. Tailscale does not carry
broadcasts; Tailscale peers are listed from `tailscale status --json`
instead.

## Lines

Every message is one line of printable ASCII ended by `\n` (a `\r` before it
is ignored), at most 8192 bytes. Keywords are upper case, fields are separated
by spaces. A line that is too long, is not UTF-8, contains control
characters or is not exactly one of the messages below is a protocol error:
the receiver sends `ERROR <reason>` and closes the connection. More than 64
messages in one second is also an error. Names are cut to 24 printable ASCII
characters (`PLAYER` when empty).

| Message | Meaning |
|---|---|
| `HELLO 1 <name>` | the guest's first line: protocol version and name |
| `RESUME <game-id>` | right after HELLO when the guest reconnects to an unfinished game |
| `WELCOME 1 <name>` | the host accepts |
| `START <game-id> <w\|b> <base-s> <inc-s>` | the host starts a game; `w`/`b` is the guest's colour; `0 0` means no clock |
| `MOVE <ply> <uci> [clock-ms]` | a move; `ply` counts from 0; castling as `e1g1`; the mover's remaining time after the move |
| `DRAW offer\|accept\|decline` | draw offer and answer |
| `RESIGN` | the sender resigns |
| `FLAG` | the sender's clock ran out |
| `REMATCH offer\|accept\|decline` | after a game; on accept the host sends a new START with the colours swapped |
| `PING <n>` / `PONG <n>` | keepalive every 5 seconds |
| `SYNC <game-id> <uci>...` | the whole move list, exchanged on resume |
| `BYE` | the sender leaves for good |
| `ERROR <text>` | refusal or protocol error; the connection closes |

Game ids are 64-bit numbers in hexadecimal. A game holds at most 1200 plies.

## Handshake

```
guest: HELLO 1 Ada
host:  WELCOME 1 Nicklas
host:  START 3f2a9c0d11e4b7a1 b 300 2
```

A host with another protocol version answers `ERROR version`. A host that
already has an opponent answers `ERROR busy` (after waiting one second for a
possible RESUME line). The guest must say HELLO within 10 seconds.

## Moves are checked on both sides

Each side keeps its own copy of the game. A MOVE is accepted only when its ply
number is the next one, it is the sender's turn, and the move is legal. Anything
else ends the session with `ERROR illegal move ...` or `ERROR ... out of
turn`. Moves the user makes are checked the same way before they are sent.

## Dropped connections

If the connection drops during an unfinished game without BYE (or nothing
arrives for 15 seconds), the guest reconnects every 2 seconds for up to 2
minutes, and the host keeps listening for it (150 seconds). Moves made
meanwhile are kept. On reconnecting:

```
guest: HELLO 1 Ada
guest: RESUME 3f2a9c0d11e4b7a1
host:  WELCOME 1 Nicklas
host:  SYNC 3f2a9c0d11e4b7a1 e2e4 e7e5 g1f3
guest: SYNC 3f2a9c0d11e4b7a1 e2e4 e7e5 g1f3
```

When one list is the start of the other, the shorter side adds the missing
moves (each checked: legal, and the other side's move). Moves the host made
after it sent its SYNC follow as ordinary MOVE lines. Lists that differ in any
other way end the session with an error.

## Firewall

The host needs TCP 7464 inbound and the joining player UDP 7465 inbound
(only for the automatic LAN list; typing the host's address works without
it), from the local network ranges and Tailscale. On Windows, allow
NIRUCHESS on private networks when Windows asks the first time you host.
