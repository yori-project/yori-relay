# Design T8f.1: QUIC transport congestion window between a machine and a relay

Gate: [M8f](../gates/M8f.md) · Status: **Reviewed** (2026-12-12)

Written before the task's first line of code and kept true as the task is
built (`docs/stage-gates.md`, step 4). When the task is built, what users
and other agents need lives in [../protocol.md](../protocol.md), and this
file stays as the record of why.

## Problem

Every QUIC connection between a machine and a relay is built by
`yori_relay_protocol::transport::transport`, on both ends: the machine
calling `handshake::quic::connect` (`accepting = false`) and `yori-relay`
building its server configuration (`accepting = true`).

Today `transport` leaves quinn's congestion controller at its default:
CUBIC with an initial window of 12,000 bytes (about 10 packets). Two
behaviours of default CUBIC combine to starve a carried forward:

1. **Small starting window.** A forward's end-to-end QUIC connection runs
   a yielding delay-based congestion controller so it yields to terminals
   and everything else on the path. On a 20 Mbit/s, 60 ms round-trip
   link (30 ms per leg, 75 KiB BDP per leg), as soon as a forward sends
   more than ~10 packets, the outer connection's 12 KiB window and its
   pacer (`1.25 * window / rtt`) hold datagrams for a few milliseconds.
   The forward reads that hold-up as path queuing and backs off; the
   outer connection is then application-limited (`app_limited = true`),
   so CUBIC refuses to grow its window, locking both ends into a 1 to 4
   Mbit/s crawl for 5 to 20 s.
2. **Collapse under sparse loss while application-limited.** A relay
   connection lives for hours or days carrying low-rate terminal traffic
   (`app_limited = true`), or carries a yielding forward over a 1% loss
   link whose own inner controller has already backed off. In quinn's
   CUBIC, `on_congestion_event` reduces `window` by 0.7× (and persistent
   congestion slams it to `2 * MTU`) even when `app_limited` is true,
   while `on_ack` never grows `window` while `app_limited` is true. After
   about a dozen isolated packet drops — or a single brief outage — even
   a 1 MiB starting window collapses to `2 * MTU` (~2.8 KiB) and stays
   stuck there until something saturates it, recreating the exact crawl.

## Choice of mechanism

Three designs were compared:

- **Non-throttling / constant-window controller (no backoff on loss).**
  Eliminates outer queuing on clean and lossy paths, but disables outer
  congestion control on two paths that genuinely need it: (a) reliable
  stream fallback (`Packet` frames on paths stuck at 1232-byte MTU, which
  outer QUIC retransmits) would suffer congestion collapse under loss;
  (b) a hostile or non-yielding peer sending on an accepted dial from a
  fast link through a relay to a machine on a slow link would flood the
  victim's access link without the relay backing off. Rejected.
- **Plain `CubicConfig` with a 1 MiB `initial_window`.** Safe under
  congestion, and eliminates the crawl on a brand-new clean connection,
  but fails problem (2) above: ~12 isolated losses over hours of terminal
  use, 15 seconds of 1% random loss, or one brief outage shrinks `window`
  down to `2 * MTU` with no way to recover while `app_limited`, bringing
  the crawl right back. Rejected.
- **Bounded-recovery CUBIC (`RelayCubic`, chosen).** Wraps quinn's
  `Cubic` configured with a 1 MiB starting window (`STARTING_WINDOW =
  1 << 20`), forwarding every callback unchanged except one rule: while
  `window < STARTING_WINDOW`, clean acknowledgements (`on_ack` and
  `on_end_acks`) pass `app_limited = false` to `Cubic`.

Why this works for every path and peer:

- **Clean path, fresh or idle connection:** starts at 1 MiB. On a 30 ms
  leg, 1 MiB gives 13× headroom over a 20 Mbit/s BDP (75 KiB) and a
  pacing rate of ~350 Mbit/s; even at 100 ms leg RTT it gives >100
  Mbit/s. Neither the outer window nor the outer pacer holds datagrams
  back. Above 1 MiB, `app_limited = true` is preserved, so idle traffic
  can never grow the window unboundedly; if a faster path fills 1 MiB
  (`app_limited = false`), CUBIC grows past 1 MiB normally.
- **Sparse loss or brief outage on a long-lived connection:** loss cuts
  `window` immediately (0.7×, or `2 * MTU` on persistent congestion), so
  real congestion is respected at once. Once packets are acknowledged
  cleanly again, `Cubic` recovers toward 1 MiB (exponentially in slow
  start after persistent congestion, smoothly along CUBIC's curve after
  isolated losses) even if inner traffic is low-rate, preventing the
  ratchet-down-to-2-MTU stall.
- **Sustained congestion, stream fallback, or hostile sender:** whenever
  a sender actually fills the outer window (`app_limited = false`),
  `RelayCubic` is byte-for-byte identical to standard CUBIC: it backs off
  to the path's real capacity and paces transmissions. Memory per
  connection stays strictly bounded by `DATAGRAMS` (256 KiB send and
  receive buffers, dropping oldest unsent datagrams) and `STREAM_WINDOW`
  (256 KiB flow control). Anti-amplification (3× before address
  validation) and the relay's QUIC retry are unaffected.
- **Terminals on the same connection:** benefit from the same headroom on
  clean and lightly-lossy paths without sacrificing backoff when the
  outer path is congested.

## Promises

1. **Starting window:** every QUIC connection built by
   `yori_relay_protocol::transport::transport` (both `accepting = true`
   and `accepting = false`) starts with a congestion window of 1 MiB
   (`STARTING_WINDOW`).
2. **Backoff on congestion:** packet loss and persistent congestion
   reduce the window just as CUBIC does, down to `2 * MTU` under
   persistent or repeated loss.
3. **Recovery when application-limited below 1 MiB:** after loss shrinks
   the window below 1 MiB, clean acknowledgements grow it back toward
   1 MiB even when `app_limited` is true.
4. **Bounded while application-limited:** once the window is at or above
   1 MiB, `app_limited` acknowledgements do not grow it further.
5. **No cap on fast paths:** when the connection is full
   (`app_limited = false`), clean acknowledgements still grow the window
   above 1 MiB as standard CUBIC does.
6. **No wire change:** no protocol major, frame, capability, ALPN,
   legacy encoding, or golden file changes. Any daemon works with any
   relay of its protocol major, in any order of updates (M8f Q1).

## State

- Per QUIC connection, in memory, inside quinn's path state: one
  `quinn::congestion::Cubic` instance and the constant recovery ceiling
  (`STARTING_WINDOW`, 1 MiB). No disk state, no shared mutable state
  across connections, no new per-connection allocation beyond `Cubic`.

## Messages

None. The wire protocol is unchanged in both legacy and major 1.

## Transitions

1. Connection opens (machine or relay): `transport(accepting)` installs
   `RelayCubicFactory` on `quinn::TransportConfig`. Quinn constructs
   `RelayCubic` with `CubicConfig::initial_window(1 MiB)`.
2. `on_ack` / `on_end_acks`: if `inner.window() < STARTING_WINDOW`, pass
   `app_limited = false` to `Cubic`; otherwise forward `app_limited` as
   given.
3. `on_congestion_event`, `on_sent`, `on_mtu_update`, `window`,
   `initial_window`, `metrics`: forwarded directly to `Cubic`.
   `clone_box` clones `RelayCubic` (`Box::new(self.clone())`).

## How it fails

- **Network loses packets (random loss):** each loss event reduces
  `window` by 0.7×; clean acknowledgements between losses keep `window`
  near CUBIC's equilibrium rather than ratcheting to `2 * MTU`, and once
  loss clears, `window` recovers to 1 MiB.
- **Brief network outage (persistent congestion):** `window` drops to
  `2 * MTU` (`ssthresh` is set to 0.49× the previous window, from two
  `BETA_CUBIC` applications in `quinn-proto` 0.11.19). When packets
  get through again, slow start doubles `window` per RTT back toward
  `ssthresh` even while `app_limited`.
- **Path stuck at 1232-byte MTU (stream fallback) on a slow link:**
  `STREAM_WINDOW` caps stream flight at 256 KiB; as soon as the slow link
  drops a packet, CUBIC cuts `window` and holds it to the link's capacity
  while full (`app_limited = false`).
- **Hostile peer flooding through a relay toward a slow machine:** on the
  relay's connection to the victim, `app_limited` is false; CUBIC cuts
  the outer window to the victim link's capacity, and excess datagrams
  are dropped at the 256 KiB `DATAGRAMS` send buffer.
- **Older peer on the other end:** the change is strictly local to each
  end's QUIC sender. An updated relay serves older daemons (legacy and
  major 1) with no issue; an updated daemon talks to older relays with no
  issue (`just released`). The full fix for both directions of a relayed
  forward applies once both ends update.
- **Process killed / restarted:** all state is per-connection in memory;
  nothing is written to disk.

## Tests

- Unit tests in `crates/relay-protocol/src/transport/tests.rs` (written first,
  verified failing before the implementation):
  1. Starting window is 1 MiB on a fresh controller and on live QUIC
     connections built by `transport(true)` and `transport(false)`
     (`handshake::quic::connect`).
  2. Congestion events (loss and persistent congestion) shrink the window
     as CUBIC does.
  3. After loss or persistent congestion shrinks the window below 1 MiB,
     `app_limited` acknowledgements grow it back to 1 MiB.
  4. Once at or above 1 MiB, `app_limited` acknowledgements do not grow
     the window further.
  5. When not `app_limited`, acknowledgements grow the window above 1 MiB.
- Integration test in `crates/relay`
  (`crates/relay/src/server/serve/tests/handshake.rs`): a machine's QUIC
  connection to a real `TestRelay` starts with `cwnd >= 1 MiB` (while
  `crates/relay-protocol/src/transport/tests.rs` proves both
  `transport(true)` and `transport(false)`).
- `just check` and `just released` pass cleanly.
- End-to-end verification with a daemon running relayed forwards over
  clean and 1% loss shaped links.

## Questions for the owner

None: Open during build row 1 was answered A on 2026-12-12.

## Review

Reviewed 2026-12-12 against the implementation (`crates/relay-protocol/src/transport/`
and `crates/relay`). It found: persistent congestion sets `ssthresh` to
0.49× (two `BETA_CUBIC` applications in `quinn-proto` 0.11.19), not 0.7×;
`clone_box` clones `RelayCubic` (`Box::new(self.clone())`); the unit tests
live in `crates/relay-protocol/src/transport/tests.rs` and the `crates/relay`
integration test checks the machine's connection `cwnd` while the unit
tests prove both ends; the end-to-end verification note referenced an
external worktree and test name; and `sample_rtt` / the recovery-window
test loop needed cleanups in `transport/tests.rs`. Each is fixed.
