# chore(toolchain): take rustup from theedstow and drop setup-rust

- **Date:** 2026-11-22 15:15
- **Commit:** this commit
- **Area:** Toolchain, pixi tasks, docs

## Problem

`pixi run setup` began with `setup-rust`, a per-machine script that installed a global rustup from
brads-forge, linked `cargo`, `rustc` and the other proxies into `~/.cargo/bin`, appended
`RUSTUP_HOME` to `~/.zshenv`, and on Linux switched the default host to gnu. Every machine and CI
job carried that state outside the repository, and a fresh run reinstalled the brads-forge build.

## Cause

The brads-forge rustup ships only the `rustup` binary, so nothing provided the toolchain proxies,
and its static musl build defaults to musl-host toolchains.

## Fix

`rustup` comes from the theedstow channel, whose build ships the proxies in the environment, leaves
self-update to pixi and links glibc, so the project environment's `cargo` runs the toolchain in
`rust-toolchain.toml` with no setup. `scripts/setup-rust.sh` and the `setup-rust` task are deleted,
and `setup` installs wasm-bindgen-cli and builds `mf`. The `CARGO_HOME` pin is gone: it countered
the brads-forge package setting `CARGO_HOME` to `$CONDA_PREFIX/.cargo` and putting its `bin` first
on `PATH`, and the theedstow package sets only `RUSTUP_HOME`, so cargo already uses `~/.cargo`.
`AGENTS.md` and `CONTRIBUTING.md` no longer list a separate Rust toolchain or wasm-pack install.
Changing the channel list re-solves both environments, so the lock also moves every other package to
its newest build in range, among them deno 2.9.8, nodejs 26.13.1, cargo-nextest 0.9.152 and
wasm-pack 0.15.1.

## Verified

With `RUSTUP_HOME` and `CARGO_HOME` unset in the shell, `pixi run setup` resolved `cargo` to the
project environment's proxy, auto-installed the pinned 1.99.0 toolchain into the shared
`RUSTUP_HOME`, found wasm-bindgen-cli 0.2.130 already in `~/.cargo`, and built `mf` to completion.
`tooling/ci/dockerfile-digest.sh` gives the same digest before and after the Dockerfile comment
edit, so the CI image needs no rebuild. CI has not run on this branch.
