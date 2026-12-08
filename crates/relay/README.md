# yori-relay

How a relay runs is in [relay-architecture](../../docs/architecture.md).

This crate is the relay, and the relay as a program (`program`: its
arguments, running it, finding its home), which `yori-relay`
([`crates/relay-program`](../relay-program/README.md)) runs. `yori
relay` only says where the relay went.
The relay protocol is [`crates/relay-protocol`](../relay-protocol/README.md), the
one Yori crate this crate depends on, its tests included. A machine's end
of it is the daemon's `yori-relay-client`, whose tests reach this crate's
test relay. The daemon doesn't depend on this crate,
and a relay needs no daemon (and, given a certificate, no Yori home).

## Running a relay

A relay is its own program, `yori-relay`. Take a release's build for
your system (`yori-relay-linux-x86_64`, `yori-relay-linux-aarch64` or
`yori-relay-macos-aarch64`), checked against the release's `SHA256SUMS`
and its signature ([relay-releases](../../docs/engineering/releases.md)), or
build it from this repository (`target/release/yori-relay`):

```sh
cargo build --release --locked -p yori-relay-program
```

`yori update` doesn't update it: take each release's the same way.

```sh
yori-relay --certificate relay.pem --key relay.key --limits limits.toml
```

It runs in the foreground and logs to stderr. A relay serves UDP (QUIC)
and TCP (TLS, started as an HTTPS request upgraded to the relay
protocol, so a firewall that doesn't decrypt sees ordinary HTTPS) on one
port number: 443 on every address, unless `--listen
<address:port>` gives another. Both must be reachable from outside:
machines use UDP, and TCP only where UDP is blocked. Binding port 443
needs the right to (on Linux, `CAP_NET_BIND_SERVICE`). On Linux it
raises its own limit of open files to the most the system allows it, so
what bounds its TCP connections is its own number (below), not the 1024
a login or a service usually starts with.

### Its certificate

Machines check a relay one of two ways, and the relay
needs a certificate for the one its users will use:

- **By name.** A relay with a public name uses an ordinary web
  certificate for that name, from any certificate authority the machines'
  systems trust. `--certificate` is the PEM file with the relay's
  certificate first and the ones that vouch for it after; `--key` is its
  private key in PEM. Renew them in place (a renewal tool's links are
  followed): the relay reads both files again every two seconds and shows
  the new certificate to every new connection once two looks running
  found the same files, without a restart and without touching the
  connections there (a connection keeps the certificate it was shown,
  and its proof names that one). The log says so, with the new pin when
  the key is new. New files that can't be used (a key that isn't the
  certificate's, a file that holds none, one that isn't a regular file)
  are said in the log, and the certificate shown stays as it was.
- **By pin.** A relay without a public name needs no certificate at all:
  given none, it makes a key of its own the first time, keeps it in its
  Yori home (`relay.key`, private, never written over), and shows a
  certificate it signs for that key. Its home is `YORI_HOME` as given,
  else `~/.yori` (made, private to its owner, if missing), where `yori
  relay` kept its key, so a relay moved from `yori relay` keeps its key
  and its pin. Machines are given its **pin**, the SHA-256 of that key,
  which `yori-relay` prints when it starts, and `yori-relay --pin` alone
  (making the key, if there is none yet):

  ```sh
  yori-relay --pin
  # sha256:…
  yori-relay
  # yori-relay: given no certificate, it shows one it made for its own key, kept in ~/.yori/relay.key
  # yori-relay: listening on [::]:443 (UDP and TCP); its pin is sha256:…
  ```

  The pin stays the same for as long as the key does. Keep `relay.key`
  with the relay: a new key is a new pin, which every machine would have
  to be given again.

### Nothing in front of it

A relay ends its own TLS, on its own machine with nothing in front of
it: a machine's proof of its key is bound to its TLS session with the
relay, so nothing that ends TLS (a web server, a load balancer) can stand
between them.

### Its limits

Without `--limits` nothing is limited by key, and every relay still
limits what it takes in all and what one range of addresses may use. A
connection counts in every range it comes from: an IPv4 address, or an
IPv6 /64, /56 (a home) and /48 (a site, or a tunnel's block). Keys cost
nothing to make, so without these one address, a few, or one home using
many of its addresses could prove keys until they held every slot, or
hold slots with handshakes they never finish.

What holds: no range holds more than its own limits; once the relay is
three quarters full, none holding its fair share (a sixteenth of the
relay) takes more; nothing that proved a key is ever cut; connections
that never prove one (**unproved** connections) hold at most a quarter
of the slots, and give one up to any range with fewer unproved, at once
if their range holds its share of the unproved (the unproved slots over
`fair_shares`, never less than two: 16 of 256) and after 2 s if not; a
quiet place (below) keeps its holder's slot, counted as proved, until it
ends; a full relay ends the place quiet longest of a range over its fair
share for a newcomer, so a machine that moved gets back to its place
while a flood of quiet places fills the relay;
and only an arrival let in, or a refusal told, spends any rate or is
remembered, so nothing turned away uses up anyone's. That bounds what few
ranges take, not what many do: with no limits file, 7 IPv4 addresses (or
6 IPv6 /48s) can still take every slot within about 10 s, since keys
cost nothing to make, and hold them without a word for the silence and
the grace a quiet place is kept for, each within its share;
⌈(W−h)/(s−1)⌉ ranges each keeping s−1 connections unproved (W unproved
slots, s the share, h what the newcomer's own range already has
unproved), starting each again within 2 s (about W/2 a second: 18 ranges,
or 17 against a range already holding one, and 130 a second by default;
16 or 15, and 8 a second, on a relay of 64 connections), can keep out a
newcomer that can't wait, without proving any key; 64 ranges each
keeping one refusal that sent its ClientHello, replaced within a second,
can keep every other refused machine from being told why; and about 31
ranges each keeping a pair of them, replaced within a second (62
ClientHellos a second), can keep a range already told one untold. Among the refusals told, one that hasn't sent its ClientHello (or
sent it over a second ago) is always ended first to make room; only
when there is none does a range told all it may at once (2) lose its
protection, and then only to a range told none, so two machines behind
one address refused together are never cut while a silent refusal
could be instead, nor only for a range told one to take their place.
The shares are judged at an address's widest range (an IPv6 /48), so
homes given /56s of one /48 share one.

What one shared IPv4 address (an office's NAT, or a carrier's that many
households share) may get, with no limits file: up to 256 proved
connections at once, about 64 people at four connections each (a
daemon, the app and two `yori attach`), while the relay has room, 16
starting at once and 32 new a second; once the relay is nearly full, more
only while it holds fewer than its share (64); and nothing once it is
full. Past those the next is turned away, saying which.

Every relay-wide number left out is in proportion to `[relay]
connections`, so a relay sized for a bigger machine sets that and gets
the rest in proportion; a range's numbers are what one network needs,
whatever the relay's size. A relay open to anyone should set its key
limits. A connection turned away is told why: over QUIC by QUIC's
refusal (no reason; the machine then tries TCP), over TCP by `503` to
its request with a header of the relay's own,
`Yori-Relay-Turned-Away: busy`, `too-fast` or `nearly-full`. Telling over
TCP costs a TLS handshake, so one range is told at most 2 at once and 2
a second, each within 3 s; each told draws on the relay's rate, and one
turned away because that rate had no room is closed without a word; and
the relay tells at most `telling` at once, shared fairly between ranges,
those that haven't sent their ClientHello making room first. One whose
range has as many proved connections as it may is refused at its proof,
saying so. The file is looked at every two seconds, and a change takes
effect without a restart once two looks running found the same text.
Replace the file in one step (write a new one beside it and rename it
over the old): a file caught half written is waited out, but one left
half written says what it says. A file that can't be used leaves the
limits as they were and is said in the log.

```toml
# What the relay takes in all. Never unlimited; what is left out is in
# proportion to its connections.
[relay]
connections = 1024          # at once, proved or not (each holds at most about a MiB)
handshakes_per_second = 256 # taken, and refusals told: a quarter of its connections (at least 32)
handshake_burst = 1024      # at once after a quiet time: as many as its connections (at least 64)
unproved = 256              # not yet proved a key, from everyone: a quarter (at least 16)
telling = 64                # refusals told over TCP at once: a sixteenth (at least 4)
ranges = 65536              # ranges of addresses remembered: 64 for each connection (at least 3)
nearly_full_percent = 75    # from here, a range holding its fair share takes no more
fair_shares = 16            # a range's fair share is its connections over this

# What one device key may use, over all its connections.
[key]
bytes_per_second = 262144   # at least 1200; past it packets wait, nothing is cut
burst_bytes = 4194304       # after a quiet time; a second's worth when left out
machines = 16               # the keys it may have dials to at once
connections = 16

# What one range may use. Never unlimited; these when left out.
[address]                   # an IPv4 address, or an IPv6 /64
unproved = 16               # connections that haven't proved a key yet
proved = 256                # connections that proved one
handshakes_per_second = 32  # new connections it starts, taken or turned away
handshake_burst = 64        # new connections at once after a quiet time

[ipv6_56]                   # a home
unproved = 32
proved = 256
handshakes_per_second = 64
handshake_burst = 128

[ipv6_48]                   # a site, or a tunnel's block
unproved = 64
proved = 512
handshakes_per_second = 128
handshake_burst = 256
```

### A machine that goes quiet

A machine whose connection goes silent, or whose transport fails, may
only have moved to another network, so the relay keeps its place (what
it listens for, and its dials) as a **quiet place**, for it to take over
from there:
`--place-grace <seconds>`, 90 unless given, at least 60 and at most 600,
the bounds machines take it within. A place whose machine says it is
leaving goes at once, and so does one whose connection the relay hangs
up on. A machine's
daemon that comes back on a fresh connection and listens again ends its
old quiet place, and so does a new connection of a key that has as many
connections as `[key] connections` allows (the one quiet longest), when
ending its quiet places makes room for it and its range has room for it
first. A quiet place counts as its holder did: against its key's
connections, and its last holder's slot among the relay's connections
and its ranges' proved; a full relay ends the one quiet longest of a
range over its fair share for a newcomer.

### Stopping it

SIGTERM or SIGINT stops it. It says
`yori-relay: stopping (SIGTERM): closing its 12 connections`, says its
counts if they changed since it last said them, then closes every
connection: each over TCP closes, and each over QUIC is told at once, so
every machine hears straight away and tries again (where a relay killed
outright is found gone only by its silence, after 30 s). It waits for
the connections to drain, at most 2 s, then says `yori-relay: stopped:
every connection was told` (or that 2 s passed first) and exits 0. A
second signal while it waits ends it at once, saying so, and it exits 0
then too: the stop was asked for either way. Docker gives a container
10 s, and systemd a service 90 s, before they kill it, both well past
the 2 s.

### Its log

Counts, once a minute when something changed (connections, keys listened
for, dials, quiet places, packets and bytes passed, held back, dropped,
turned away, and of those turned away how many with the relay full, with
their address's unproved full, with their address too fast, with the
relay starting all it may, with their address holding its share, with
the relay remembering all the addresses it may and with the relay's
unproved full, and how many went away before proving anything; how many unproved and quiet places were ended to make
room, places taken over, places left, and quiet places ended for a
returning listener or for their key, and how many frames of kinds the
relay doesn't know came, each answered `NotUnderstood`, none logged on
its own), and what became of the limits file
and the certificate files (with the relay's own new pin when a renewed
certificate has a new key, and without it when the key is the same).
Never a device key, a fingerprint or an address of anyone who reached it. A
relay writes nothing to disk but its own key (when it made one), and keeps
nothing about a machine once its place is gone.

## Its interface for tests

What a test outside this repository may rely on of a relay release (the
daemon side's tests and scenarios start the released `yori-relay` and
reach it only through this). A release keeps
it, and `crates/relay-program`'s tests pin each part.

- **The settings for tests**, taken only by a relay a test started, as a
  daemon takes its own (`program::for_tests`). The marker,
  `YORI_RELAY_TEST_STARTED`, is the pid of the process that started the
  relay, which must be its parent; it stops, as for a signal, once its
  parent is no longer that process (looked at every 100 ms). Under it:
  - `YORI_RELAY_TEST_TIMERS`: any of its timers by field name, in whole
    milliseconds, none 0: `proved_within`, `accepted_within`,
    `silent_for`, `place_grace` (with no 60 s floor), `refused_within`,
    `reread_every`, `count_every`, as `silent_for=500ms
    place_grace=300ms`;
  - `YORI_RELAY_TEST_COUNTS`: an absolute path that doesn't exist, where
    it makes a folder for its counts socket (below);
  - `YORI_RELAY_TEST_TCP_AT`: where TCP listens instead of `--listen`'s
    address, whose port is then UDP's alone (not port 0).

  With the marker it says, before it listens, `yori-relay:
  YORI_RELAY_TEST_STARTED is set (by <pid>): this relay takes the settings
  for tests (for tests only)`, then `: ` and each one set with its value.
  One it can't take (a marker that isn't a pid or isn't its parent, an
  unknown timer, a value without `ms`, a relative path or one too long
  for a Unix socket, port 0) stops it with exit 2, naming the variable
  and why. Without the marker it takes none, and says of each one set
  `yori-relay: <variable> is for relays tests start only: ignored`.
- **The listening line**, once it listens: `yori-relay: listening on
  <address> (UDP and TCP); its pin is <pin>`, or, with TCP elsewhere,
  `yori-relay: listening on <udp> (UDP) and <tcp> (TCP); its pin is
  <pin>`. Other lines may come before it.
- **Its counts**, asked on `counts.sock` in the folder
  `YORI_RELAY_TEST_COUNTS` names. The folder is made private to its
  owner (0700) as it is made, and it and the socket are removed when the
  relay stops. A connection is the question: the relay reads nothing from
  it, takes its counts once it accepted it, writes one line and closes
  it: every count by name (`Counts::named`), `name=value`, separated by
  spaces, totals since it started, as `connections=2 listening=1 dials=0
  quiet=0 ranges=1 packets=10 bytes=1200 … unknown=0`. A newer relay may
  add names; a reader passes over those it doesn't know. Each count, and
  each number of what is there now, changes before the relay tells a
  machine of what changed it, or drops that machine's link, so one asked
  once a machine heard includes it, but three: packets and their bytes
  are counted just after they are handed on, and only rise; a connection
  turned away before it was counted is counted in `refused` and
  `gone_unproved` only once it closes; and `ranges` falls only at the
  sweep that forgets a range (every 100 ms, once its rates are no longer
  owed), after any connection ends. A test waits for those.
- **Its stop** on SIGTERM or SIGINT (above), which tells every
  connection.

## Tests

The tests reach real relays on 127.0.0.1, on ports the OS picks, each
with a certificate made for the test; nothing reaches past the machine.
What they share is this crate's `by-hand` feature (`by_hand`, for tests
alone):
- a test relay (`test_relay`), with its certificates, its scratch folder
  and what it logs;
- a device key made for a test, which signs as a machine's does
  (`signer`);
- waiting for what the relay counts or logs (`waiting`);
- and `ByHand`, a connection that opens a link with the contract's
  handshake, over UDP or TCP as the test names it, and then says only
  what the test tells it to, frame by frame, with no policy of a
  machine's.

`tests/` checks the relay's rules through `ByHand`, and
`src/server/serve/tests` what a machine's end would never send, and
`src/program/tests` the program's arguments and where its home is, with
`src/program/for_tests/tests` the settings for tests as they are read,
and `src/program/stopping/tests` its stop, given stops as a stream (a
second one, and a wait that runs out). The program as it runs is
[`crates/relay-program`](../relay-program/README.md)'s to test. How a
machine reaches a relay, falls back to TCP and says why it didn't is
`yori-relay-client`'s to test, against the same test relay. `just
check` fails if this crate reaches any Yori crate but the relay protocol,
through any kind of dependency.

```sh
cargo nextest run -E 'package(yori-relay)'
```
