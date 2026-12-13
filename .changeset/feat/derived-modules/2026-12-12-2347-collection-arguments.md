# fix(endec): reject collection types with the wrong number of arguments

- **Date:** 2026-12-12 23:47
- **Commit:** `e250cc4a6`
- **Area:** Encode and Decode

## Problem

Deriving `Decode` on `Set<"", string extends string ? string : "">[]` failed while parsing the
generated declaration patches.

## Cause

The set decoder took everything between the angle brackets as one element type. The text started and
ended with quotes, so the literal check copied both arguments into a runtime comparison.

## Introduced

`cfbe66610` (2026-11-09, "fix(core)!: make the built-in derives right at the edges of what a type
can say") applied the literal check to nested collection elements. `3ca86021a` (2026-10-25,
"feat(core)!: move to TypeScript 6 and generate code that type-checks without lib anys") supplied
the full argument list as the element type for `Set` and `ReadonlySet`.

## Fix

Check the parsed type argument count before generating collection coders. Arrays and sets take one
argument, maps and records two. Commas in nested generics and string literals do not count.

## Verified

Both `generated_fields` tests passed, including the minimized case and a valid nested collection.
The CLI reported the wrong argument count at the field and wrote no output.
