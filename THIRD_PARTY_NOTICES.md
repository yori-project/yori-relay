# Third-party code outside Cargo: the relay

`cargo deny check` covers every Rust crate the relay depends on (D11). It
can't see code that reaches the `yori-relay` binary another way, so that
code is listed here, with its licence. Each licence must be one D11
allows.

## Linked into the static Linux builds

The static Linux builds of `yori-relay` link musl libc into the binary: on
x86_64 the pinned Zig's copy, on aarch64 Rust's own (`.cargo/config.toml`).
musl is under the MIT licence; its copyright and licence, with the parts
under other permissive terms, are in [musl-COPYRIGHT](notices/musl-COPYRIGHT), as
musl gives them.
