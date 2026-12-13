# fix(deps): clear RustSec advisories and yanked versions from both Cargo locks

- **Date:** 2026-12-13 08:24
- **Commit:** `05376235e`
- **Area:** Native macro host, release tooling and testground macro

## Problem

The workspace scan reported 56 vulnerabilities and four yanked versions. The testground macro also
locked `crossbeam-epoch` 0.9.18, which RustSec flagged under RUSTSEC-2026-0204.

## Cause

The lockfiles kept affected releases. The workspace requirement confined Wasmtime to 49.x, where
even the last patch still triggered 14 advisories. The testground resolves its dependencies
independently, so updating the workspace alone could not clear both graphs.

## Introduced

- `65c22961d` (2026-04-07, Syncing monorepo) recorded `crossbeam-epoch` 0.9.18 in the macro lock.
- `41d3887b9` (2026-04-07, Update all repository links to monorepo) recorded `url` 2.5.8 and
  `pin-project-lite` 0.2.17 in the workspace. `0f6b0b288` (2026-04-13, Formatting) recorded the same
  `pin-project-lite` version in the macro lock.
- `e18eb3e23` (2026-09-16, chore(deps): bump crate dependencies and fix what surfaced) locked Serde
  1.0.229 and `serde_json` 1.0.151 in both graphs.
- `cca06306c` (2026-09-21, feat!: publish the engine as @macroforge/core and root both workspaces)
  locked the affected rustls, webpki and root certificate packages.
- `48fc5def5` (2026-10-02, perf: make macro expansion 3.7x faster on real projects) brought Wasmtime
  49.0.1 and its zstd dependencies into both lockfiles.

## Fix

Move the native host to Wasmtime 51.0.1, raise the Serde, `serde_json` and `url` requirements, and
update the affected transitive dependencies in each lockfile.

## Verified

`cargo deny --locked --all-features check advisories` passed for both projects without exceptions.
`pixi run verify` passed, including 48 testground suites, 638 validator steps and 236 browser tests.
