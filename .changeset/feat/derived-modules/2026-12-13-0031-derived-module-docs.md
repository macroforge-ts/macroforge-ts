# docs(expansion): show how to emit and use derived modules

- **Date:** 2026-12-13 00:31
- **Commit:** `f03e31e17`
- **Area:** Website, core README, WebAssembly API and MCP docs

## Problem

The examples left custom integrations without the files imported by expanded interfaces. The CLI
guide promised a sibling file when the command prints to stdout.

## Cause

The examples described a single output file. The API pages also repeated options, methods and return
values that no longer matched the WebAssembly bindings.

## Introduced

- `65c22961d` (2026-04-07, Syncing monorepo) brought in the interface namespace description and the
  CLI and plugin examples.
- `986c292a0` (2026-07-21, docs(website): remove documented APIs that do not exist) documented
  sibling output and listed production as the default despite `d0953080b` (2026-04-11, Harden
  declarative macro system for production) selecting development mode.
- `c729f98c7` (2026-09-22, Release 0.3.0) switched single-file expansion to stdout, removed plugin
  logging methods and changed how the bindings serialize unmapped spans.
- `48fc5def5` (2026-10-02, perf: make macro expansion 3.7x faster on real projects) added registry
  handles and metadata control.
- `3edef0702` (2026-12-12, feat(expansion): expose interface and alias helpers through ES modules)
  added companion files to expansion results.

## Fix

Show the output tree, how to emit `generatedModules` and how to select standalone helpers. Correct
the CLI and API examples and regenerate the README, API data and MCP docs.

## Verified

The CLI printed the expanded source and wrote the documented files with explicit outputs and a
directory scan. Deno checked the built WebAssembly package's companion paths, standalone output and
unmapped positions. Chromium followed the website navigation through seven docs pages and checked
the examples. `pixi run docs:all`, `pixi run docs:check` and `git diff --check` passed.
