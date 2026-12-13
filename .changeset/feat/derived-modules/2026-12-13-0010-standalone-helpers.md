# feat(config): support modules: 'none' for standalone helpers

- **Date:** 2026-12-13 00:10
- **Commit:** `5afe0b254`
- **Area:** Configuration, expansion, CLI, documentation

## Problem

Projects that import only standalone functions such as `userClone` had to use a deprecated option to
avoid generating extra files.

## Cause

Both module styles group helpers by type. Only `generateConvenienceConst: false` disabled grouping.

## Fix

Accept `modules: 'none'` in the config and skip grouping for interfaces, aliases and enums. Keep
class methods and standalone exports. The deprecated flag still works.

## Verified

`pixi run verify` passed all eight stages, including 48 testground suites, 638 validator steps and
236 browser tests. The CLI scan test switched module generation off and back on. Deno type-checked
and ran a two-file project before and after the switch to `'none'`, with identical results and no
generated indexes left. The Vite plugin test confirmed that the code and declarations match the
deprecated opt-out.
