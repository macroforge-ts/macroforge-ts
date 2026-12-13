# fix(core): retain generated imports used by declaration signatures

- **Date:** 2026-12-12 22:28
- **Commit:** this commit
- **Area:** Expansion, declaration output

## Problem

TypeScript reported missing names such as `__mf_DecodeOptions` when checking declarations emitted by
`expand --types-out`.

## Cause

The host inserted imports after it built the declaration surface. The consumer test inherited
`skipLibCheck: true`, so TypeScript never checked the declarations themselves.

## Introduced

`1cc2f3c4b` (2026-10-08, "feat(core)!: release 0.5.0 with Rust-shaped derives and shared foreign
handlers") built isolated declarations before inserting imports and added the consumer test.

## Fix

Insert the same imports after the preamble of both outputs. The declaration emitter drops the ones
used only in function bodies.

## Verified

`pixi run deno task --cwd tooling/testground/tests test types-out-tsc` passed both tests, including
consuming the emitted declarations with `skipLibCheck: false`. All 10 conformance tests passed on
regeneration.
