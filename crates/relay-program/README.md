# yori-relay-program

`yori-relay`: the relay as a program of its own. How to get
it, run it, give it a certificate or let it keep its own key, and set its
limits is in the [relay's README](../relay/README.md), "Running a relay".

The program itself, its arguments, running it and finding its home, is
the relay library's (`yori_relay::program`). This package is only the
binary: it parses its command line, sets up its runtime and says how the
run ended (`2` for an argument or a setting for tests it can't take, `1`
and `yori-relay: <why>` for anything else). It is a package of its own so
that its version stamp (`build.rs`, the same rule as `yori --version`'s),
which moves with every commit, rebuilds only it. It depends on no Yori
crate but the relay and the relay protocol, its tests included, and `just
check` fails if it does.

## Tests

`tests/` runs the built binary with only the environment each test gives
it, on 127.0.0.1 at a port the OS picks, and reaches it as a machine
would, frame by frame, through the relay's `by_hand`: packets passed
between two machines over UDP and a machine proved over TCP, its own key
found and kept where `yori relay` kept it, what it can't use, and its
version; and its interface for tests (the relay's README): the settings
for tests taken, ignored or refused, the listening line's two shapes,
its counts pinned name by name and each read at the moment once a
machine heard what changed it (20 times over), its counts folder, its
stop on SIGTERM and on SIGINT with a machine over UDP and one over TCP,
and its stop once the process that started it is gone.

```sh
cargo nextest run -E 'package(yori-relay-program)'
```
