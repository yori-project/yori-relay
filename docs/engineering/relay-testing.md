# Testing the relay

The relay's layers of tests, its interface for tests (what the daemon
side's tests reach a relay through), its property and fuzz targets, and
where its tests run and how. The
rules every test here follows are [testing.md](testing.md)'s.

## Layers

| Layer | Where | Speed | Proves |
|---|---|---|---|
| Relay | `crates/relay` tests (the relay, reached by connections driven by hand, frame by frame, from its own `by-hand` feature's `by_hand`, which opens them with the contract's handshake: `tests/` and `#[cfg(test)]` in `src/server/serve/tests`; the protocol's own unit tests are in `crates/relay-protocol`); real relays on 127.0.0.1, ports the OS picks, a certificate made for each test | ms to seconds | The relay protocol at the relay (protocol.md), the relay halves of S-081 and S-084. By hand: a connection that proved no key can't listen, dial, cancel, accept, hang up or send, over UDP or TCP; a proof by another key, made on another connection (UDP's on TCP too) or in another session (over TCP too: what a proxy that ends the TLS would pass on), or for another relay (by name or pin, over UDP and TCP) is refused, one for the name the relay's certificate is for taken, a proof listing capabilities within their bounds taken and one past them refused (`serve/tests/proof.rs`), a second proof and no proof in time end the connection, a frame of a kind the relay doesn't know charged its length, counted and answered `NotUnderstood` with the connection going on (refused `NotProved` before a proof, hung up on from a connection whose place another holds) while a known kind that can't be read ends it, each in both majors (`serve/tests/unknown.rs`); each connection settling the newest major both ends speak, over UDP and TCP, a machine that speaks none the relay does told its majors over QUIC before any proof, machines of different majors dialing each other both ways, a place taken over in the other major, and a place told in as few frames as the new connection's major fits (`serve/tests/majors.rs`), a QUIC connection that lets the relay open no stream is given up in the same time, and none of it touches the machines that are there; a listener gone silent is given up and its place free; a dial the listener never accepts is given up with both told, one the dialer gives up is taken back, and an accepted one stays; a whole packet fits one datagram once the path is known to carry it. `listen.rs`: a second listener for a key is refused while the first lives and may listen once it is gone. `dial.rs`: whole packets both ways between a dialer and the listener for the key; the listener told the dialer's address as the relay saw it, which is what the relay tells the dialer of itself; connections sharing a key each getting only the answers to their own dials; a packet on a dial that isn't the sender's going nowhere; a dial ending for both ends; only so many dials at once. `limits.rs` (small numbers, a handful of packets): a key past its rate slowed with every packet arriving in order and nothing cut; the limits file read again, and one that can't be used changing nothing; many proved connections from one address all let in; handshakes from one address past its unproved turned away by QUIC's refusal over UDP and the turned-away answer (`busy`) over TCP (the log counting which limit); a key's machines, and the relay's own number of connections (an unproved one holding a place) turned away, `busy` for the relay's, with what is there left alone. `tcp.rs`: one port serving UDP and TCP, with the same refusals; anything else asked over TCP answered as a web server would (404, 426 listing the majors the relay speaks, 400), with no ALPN too, a request for majors the relay doesn't speak told those it does, what isn't HTTP answered 400 before it ends a line, a head past 8 KiB by a byte answered 400 and one of 8 KiB taken, and the relay protocol's own names over TCP refused. `src/server/serve/tests/renewal.rs`: a renewal with a new key between a connection's handshake and its proof refuses nobody, over UDP and TCP, and the key no longer shown is held by nothing (the QUIC endpoint's own server config renewed too). `handshake.rs`: QUIC speaks the relay protocol's names alone. `transport/tests.rs`: both ends of a QUIC connection to a relay start with a 1 MiB congestion window, loss and persistent congestion still cut it as CUBIC does, clean acknowledgements recover a shrunk window back to 1 MiB even while application-limited without growing past 1 MiB while application-limited, and full-window acknowledgements still grow past 1 MiB. `certificate.rs`: a FIFO given as a certificate, a key or a limits file refused, never waited on; a web certificate checked for the relay's name against trusted roots, a relay known by its pin, and one that fails either never spoken to, over UDP and TCP; the certificate and key read from PEM files, and ones that can't be used (no certificate, no key, a key that isn't the certificate's) said without a byte of the key. `reload.rs`: renewed certificate files shown to new connections over UDP and TCP while a connection there goes on, the new pin said only when the key is new, and new files that can't be used refused, said, and the certificate in use kept. `own.rs`: a relay given no certificate making its key once (0600, no temp left), keeping it and its pin from one start to the next, known by that pin over UDP and TCP, and a key that can't be read, or a link, left as it is and never said. `log.rs`: the log holding counts and never a key (its bytes, or the contract's printing of it) or an address. Unit tests: legacy held to 0.1.0's golden bytes, every frame and datagram both ways read and written by the frozen types and by a live link, and major 1 to its own (`golden/0.2.0/`, with the majors answer's); every kind of major 1 at its biggest within the frame limit, and a place of 1024 dials split by size; unknown kinds, unknown reasons and unreadable frames in both majors, and capability bounds both ways; a relay's `Upgrade` answers taken only naming one major asked for, its `426` read as its majors; datagrams, the proof, the link (an end that reads no control frames hung up on, a packet frame over 1200 bytes passed over), the token bucket, the limits file, who listens and the dials (taking one back, a listener's unaccepted dials bounded), what each key and address uses (an IPv6 address by its /64). Taking a place over: by hand, a take-over holds the place, its dials going on by their numbers and the old connection hung up, the place ending with its new holder; one with another key, another secret or a secret from another relay refused and changing nothing; of two take-overs of one place by one number only one taken, a later number taking it with the secret before and an earlier one, come late, never; a take-over lost before it holds its secret leaving the place quiet, its dials kept, for one with the secret before, and given up after the silence a connection is given up after; once the new holder holds its secret, the secret before refused; a quiet place counting among its last holder's address's proved; quiet places (`serve/tests/quiet.rs`, `admission/tests.rs`): a relay full of quiet places within their ranges' shares turning the next arrival away, a full relay ending the place quiet longest of a range over its share for a newcomer (counted as such, never as turned away) so a machine that moved takes its place over through a flood of them, a quiet place ended only when that lets the newcomer in and never for room among the unproved alone, and a new connection that its range has no room for, or past a lowered key count, ending none of its key's quiet places; a take-over told its place's dials as they are, not one ended while its holder was away, a dial asked for and not open answered to the new holder and, never accepted, given up in time after it; how fast a place may dial kept through a take-over; a place with no more than 1024 dials, made or arrived; what a connection says once another holds its place refused; the relay's connection ids never retired; in the table, a place taken over told its dials as they are with none taken back, in frames that say more when there are many, claims by number and secret, a take-over taking only the place its claim names and the names kept only for the secrets that take a place, and holding a secret said only by the holder; by hand (`tests/take_over.rs`), a key with every connection it may have still taking one over. The relay as a program: `crates/relay`'s `src/program/tests.rs` (the place grace given and its bounds; the home, `YORI_HOME` as given, else `$HOME/.yori`, else "HOME is not set"), and `crates/relay-program`'s `tests/` (the built `yori-relay`, each run with only the environment its test gives it, reached by hand): with a certificate, no home and no daemon, a packet passed each way between two machines over UDP, the listener told where the relay saw the dialer, a machine proving over TCP at the same port, nothing it says naming a key, and no home made; what it can't use said as `yori-relay: <why>` and exit 1, half a certificate or a place grace outside 60 to 600 s exit 2 (`arguments.rs`); given no certificate, `--pin` making its key (0600) and printing the same pin from one start to the next, the run showing a certificate for that key and saying where it is kept, never writing it again; a key already there found by `YORI_HOME` and by `HOME` alone (`$HOME/.yori`), a missing home made with its parents (0700), and with neither, failing saying "HOME is not set" without a certificate and running with one (`own_key.rs`); `--version` saying the workspace's version and a local build (`version.rs`). |

## The relay's interface for tests

The daemon side's tests (`yori-net`, `yori-relay-client`, `yori-daemon`,
`yori-client`) run the relay as machines meet it, a program of another
repository: `yori-test-relay` starts the one
`YORI_RELAY_BIN` names, on loopback, and reaches it only through this
interface; none of them depends on the relay's library, which no other
repository can take (it isn't published). A count the relay changes before it tells a machine of
what changed it is read at the moment; packet counts, a refusal's, and
`ranges` after a connection ends are waited for.

The relay takes settings for tests by the same rule as the daemon
(testing.md, "Settings for tests"), with names of its
own, so a variable set for one program never switches the other's:
`YORI_RELAY_TEST_STARTED` (the starter's pid, which must be its parent;
it stops once its parent is no longer that process), then
`YORI_RELAY_TEST_TIMERS`, `YORI_RELAY_TEST_COUNTS` and
`YORI_RELAY_TEST_TCP_AT`. A relay a test started also answers its
counts on a socket, exactly as they are when asked, and every relay
closes every connection when it is stopped by SIGTERM or SIGINT. Each part,
what a relay release keeps for tests outside its repository, is written in
the [relay's README](../../crates/relay/README.md), "Its interface for
tests", and pinned by `crates/relay-program`'s tests.

## Waiting in tests

The waits the rules ask for (testing.md, "Rules") use the relay's one
helper for polling here, `eventually` (and `until` on it) in its
`by_hand::waiting`, for what the relay counts or logs, which nothing
tells a test of.

## Property and fuzz targets (keep these running)

- Relay frames: arbitrary bytes read as a frame in either major or as a
  datagram, or are refused, never panic, and what reads writes back the
  same (`crates/relay-protocol/src/frame/tests.rs`).

## Where tests run

In the coordinator's soak (testing.md, "Where tests run"), besides `just
check`: `just released`, the relay's own test against the daemons of
release 0.1.0 (the oldest supported) and the latest, the listener over
UDP and TCP and in legacy and major 1, and of this build's machine end
against `yori-relay` 0.1.0, which it reaches in legacy over UDP and TCP
and which tells it over TCP it speaks only legacy, each fetched and
checked (`crates/relay-end-to-end`; it fetches, so `cargo test` ignores
it), three sweeps.

## Commands

```sh
just released                               # this build's relay with released daemons, and its machine end with released relays, fetched (in the soak)
just server-builds                          # the static Linux builds of the relay's program, `yori-relay`
cargo nextest run -E 'package(yori-relay) & test(/^listen::/)'   # one file's integration tests (its tests/listen.rs)
```

## One build

What the relay's commands and crates ask for (testing.md, "One build"):
`yori-relay-end-to-end` holds the relay's test build's features in its
own `[dependencies]` (`yori-relay` with `by-hand`), so the workspace's
plain build matches its test build crate for crate. The shipped program
is built alone (`-p yori-relay-program`) and never has them.
`scripts/with-test-yori.sh` gives the tests nothing: they start the
relay's own program as cargo built it for them
(`CARGO_BIN_EXE_yori-relay`, built before any test starts), never with
a build of their own.
