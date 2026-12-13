# Releases of the relay

The relay's releases, the version it says, how someone running their own
relay checks a build, and how a release is made. The pipeline is
`.github/workflows/release.yml`.

## What a release is

A release is version `v0.2.0` of this repository's releases, at
<https://github.com/yori-project/yori-relay/releases>. Each release has
exactly:

| File | What |
|---|---|
| `yori-relay-linux-x86_64`, `yori-relay-linux-aarch64` | the relay, static for Linux, any libc |
| `yori-relay-macos-aarch64` | the relay for Apple silicon Macs |
| `SHA256SUMS` | each of the three files' SHA-256 |
| `SHA256SUMS.minisig` | the list's minisign signature, its trusted comment `yori-relay <version> <commit>`: the program first, so it can't pass as a joint release of Yori of the same number (signed `yori <version> <commit>`), nor the other way |

`yori-relay` says its version and commit (`yori-relay --version`:
`yori-relay 0.2.0 (a1b2c3d)`); any other build says it is a local build
(`0.2.0 (a1b2c3d, local build)`), even one of the tagged commit.

Someone running their own relay takes the build for their system and
checks it against `SHA256SUMS` and its signature, with the release key
(`crates/relay-end-to-end/release.pub`): `minisign -V -p release.pub -m
SHA256SUMS`, then `sha256sum -c --ignore-missing SHA256SUMS`. Or they
build it with `cargo build --release --locked -p yori-relay-program`.

## Before the tag: the schemas' baseline

The relay protocol's schemas change only by addition within a protocol
major, checked against the last release's baseline,
`crates/relay-protocol/released/` (protocol.md, "Protocol majors"). The
release commit, the one the tag names, records its own: `just
schema-baseline` (`yori-schema baseline`, at the version
`just/relay.just` pins), which writes nothing if `yori-schema check`
refuses anything, then commit what it wrote. Then rehearse what the
pipeline checks with `just schema-release <previous tag>` (`v0.1.0`
before 0.2.0): it runs on a copy of the schema files and changes nothing.
The pipeline refuses a tag whose baseline isn't what its schemas make.

## The pipeline

0. **The schemas**, first and on their own, by `just schema-release`
   given the tag before this one: the tag's schemas checked against that
   tag's baseline (`yori-schema check`, every change since then an
   addition within its major and no capability removed; a previous tag
   with no baseline, from before Protocol Buffers, is an empty one), then
   the tag's own baseline checked to be what its schemas make. Neither the
   crate nor the draft goes ahead unless it passes. A baseline edited to
   let a change through is caught here: the previous tag's is the one
   compared.
1. **A version tag** (`v0.2.0`, the workspace's version: the build
   refuses any other) builds the relay for Linux (static, x86_64 and
   aarch64) and macOS (Apple silicon), each checked to say the tagged
   version and this commit, and puts the three in a draft of release
   `v0.2.0`. A published release, or a draft that holds `SHA256SUMS`, is
   refused. Once the builds and the schemas pass, the same tag publishes
   `yori-relay-protocol`, in the environment `release` (the owner's
   approval): `cargo publish --dry-run` packages it and builds it as
   crates.io will hold it, then crates.io gives the job a token for 30
   minutes, which it gives only this workflow in that environment
   (trusted publishing), and the crate is uploaded. The token is revoked
   when the job ends; none is stored anywhere.
2. **The check**, apart from the key, so nothing a draft holds ever
   runs where the key is: a job with no environment and a token that
   only reads takes exactly the draft's three builds, checks that
   `yori-relay-linux-x86_64 --version` says the version and this commit,
   and passes on their SHA-256s. A draft is seen only by a token that may
   push, so the job that made it, which runs nothing it holds, hands the
   check what it holds.
3. **The signing job**, in the environment `release` (the owner's
   approval, version tags only), runs nothing it takes: it takes the
   draft's builds again, compares their SHA-256s with the check's
   exactly, signs that list as `SHA256SUMS`, as this commit's, checks the
   signature against `crates/relay-end-to-end/release.pub`, uploads the
   list and its signature, and stops.
4. **Publishing** needs no key. The signed draft is checked first: its
   signature with the release key, as `yori-relay <version>`, each file
   against the list, and the build that runs on the checking machine;
   then, its files compared with the signed list once more, it is
   published as the latest (`gh release edit v0.2.0 --draft=false
   --latest`). Releases are immutable: a published release never
   changes.
5. **The container image** (`.github/workflows/container.yml`, `Dockerfile`)
   runs when a release is published (or by hand for a published tag). It
   downloads the release's static Linux builds, checks `SHA256SUMS` and
   `SHA256SUMS.minisig` against `crates/relay-end-to-end/release.pub`,
   and pushes a multi-arch (`linux/amd64`, `linux/arm64`) `FROM scratch`
   image to `ghcr.io/yori-project/yori-relay` (`vX.Y.Z`, `X.Y.Z`, and
   `latest` for the newest release).

A failed run publishes nothing: fix it, delete the draft and the tag, and
tag again. A published release is never replaced: publish the next patch
version instead.

## Caching

The Linux builds (by `scripts/static-builds.sh`) run one after the other
in one job, side by side with the macOS one. The pinned Zig they compile
with is cached, keyed on `crates/zig/`, and so are Cargo's crates and
compiled dependencies, keyed on `Cargo.lock`, `rust-toolchain.toml`,
`.cargo/config.toml`, `scripts/static-builds.sh` and the Zig wrappers in
`scripts/zig-cc/`. GitHub lets a tag's run restore only caches saved on
`main` (or by that tag), so a push to `main` that changes any of those
files, or the workflow, runs the builds without drafting anything, saving
them for the next tag; `workflow_dispatch` does it by hand (`gh workflow
run release.yml --ref main`). The relay's own crates are kept too: each
run records every tracked file's SHA-256 and time beside its build
(`scripts/ci-mtimes.py record`), and the next puts back the time of each
file whose content is the same (`restore`), so only crates whose sources
changed are rebuilt.

## Once: the environment

The environment `release`, deployable from `v*` tags only and needing
the owner's approval, holds the release key: `SIGNING_KEY` (the minisign
secret key file's text) and `SIGNING_PASSWORD` (its password). Turn on
immutable releases. `crates/relay-end-to-end/release.pub` is the key's
public half; a new key is put there too.

On crates.io, `yori-relay-protocol` trusts this repository, in its
Settings → Trusted Publishing: GitHub, owner `yori-project`, repository
`yori-relay`, workflow `release.yml`, environment `release`.
