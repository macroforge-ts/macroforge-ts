# fix(deno): update watched files without an event callback

- **Date:** 2026-12-12 22:13
- **Commit:** this commit
- **Area:** Deno project watcher

## Problem

Without `onFile`, a watched mirror kept the initial expansion after an edit.

## Cause

The watcher called `expandFile` inside the argument of an optional call. Without a callback
JavaScript skipped evaluation of the argument, including the write.

## Introduced

`cfbe66610` (2026-11-09, "fix(core)!: make the built-in derives right at the edges of what a type can say")
moved expansion and failure handling into the optional call.

## Fix

Expand the file before reporting the result. Log failures when no callback is registered.

## Verified

`pixi run deno task --cwd packages/deno-plugin test` passed all 15 tests. The watcher test
renamed a derived interface without registering `onFile` and read the new helper from the mirror.
