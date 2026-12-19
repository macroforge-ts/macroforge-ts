# fix(endec): reject forbidden host spaces in URL validation and decoding

- **Date:** 2026-12-19 03:48
- **Commit:** `d0c5b0a09`
- **Area:** `@macroforge/core/endec`, `crates/macroforge_ts/src/builtin/derive/endec/`

## Problem

Per WHATWG URL Standard §3.2, a space in a host is a forbidden code point, so Firefox, Safari,
Deno, and Rust's `url::Url::parse` reject inputs such as `https://our main site`. Chromium's
`URL.canParse` and `new URL` instead percent-encode spaces in special-scheme hosts (`http:`,
`https:`, `ws:`, `wss:`, `ftp:`, `file:`) and accept them. Macroforge's `url` validator and
built-in `URL` foreign type decoder therefore gave different answers across browsers.

## Cause

`validation.rs` emitted `!URL.canParse(value)` for `Validator::Url`, and `foreign_types.rs` decoded
`URL` with a bare `new URL(raw)`.

## Introduced

- `1cc2f3c4b` (2026-10-08, "feat(core)!: release 0.5.0 with Rust-shaped derives and shared foreign
  handlers") introduced `!URL.canParse(...)` for `Validator::Url`.
- `cfbe66610` (2026-11-09, "fix(core)!: make the built-in derives right at the edges of what a type
  can say") added the built-in `URL` foreign type decoder using `new URL(raw)`.

## Fix

Added `isUrl(value)` to `@macroforge/core/endec` (`crates/macroforge_ts/js/endec/index.ts`) using
`new URL(value)` plus a special-scheme hostname check rejecting `%` and space, routed
`Validator::Url` in `validation.rs` to `!__mf_isUrl(value)` (matching `Validator::MultipleOf`), and
added the same host check to the built-in `URL` foreign type decoder in `foreign_types.rs`. Updated
conformance/spec snapshots, validator tests, and website/MCP docs.

## Verified

`pixi run verify` passed all 9 steps: Cargo advisory checks, API doc extraction, dependency
install, package builds, diagnostics, Rust tests (including conformance), package tests, testground
unit and Playwright E2E tests (110 passed), WASI extensions, and MCP doc extraction.
