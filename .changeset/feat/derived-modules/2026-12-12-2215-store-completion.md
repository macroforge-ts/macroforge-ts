# fix(svelte): distinguish store member access from macro calls

- **Date:** 2026-12-12 22:15
- **Commit:** this commit
- **Area:** Expansion gate, Svelte completions

## Problem

Typing `$store.` in a component sent an incomplete expression to the macro parser and logged
a parse error during completion.

## Cause

The gate treated a dollar-prefixed identifier followed by a dot as a possible call macro.

## Introduced

`c729f98c7` (2026-09-22, "Release 0.3.0") checked for a dollar sign followed by a letter.
`48fc5def5` (2026-10-02, "perf: make macro expansion 3.7x faster on real projects") added a
lexer with Svelte rune detection but kept the match for store members.

## Fix

Skip member access on a store in a component and keep scanning for macro calls.

## Verified

The Rust regression test passed for an incomplete store access and a macro called on a store field.
The Svelte language server suite passed (644 passing, 7 pending), including reactive statement
completion without the macro parser error.
