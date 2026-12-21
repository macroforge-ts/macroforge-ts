# feat(expansion): expose interface and alias helpers through ES modules

- **Date:** 2026-12-12 23:14
- **Commit:** `3edef0702`
- **Area:** Expansion, CLI, package and editor integrations, documentation

## Problem

Importing a derived type to call one operation could retain every generated helper in a bundle.

## Cause

The convenience object referenced every function when the module initialized. Bundlers could not
reliably discard the unused members.

## Fix

Expose the existing standalone exports as live bindings in a module per interface or alias. Keep the
defining file as the public entry, and expose `Type` from each direct module. The `modules` config
selects `class-like` or `type-under` and kebab-case or PascalCase folders. Deprecate
`generateConvenienceConst` while retaining its standalone-only opt-out.

The expansion result carries the files through the CLI, caches, bundler, Deno mirror, package
builder and editor hosts. Direct imports provide a tree-shaking path even when a bundler treats the
parent namespace as a single value.

The CLI, Vite and Deno remove obsolete generated indexes before writing replacements so that
case-only folder changes work on case-insensitive filesystems. The Svelte packager keeps
declarations emitted by svelte2tsx and fills in indexes outside its import graph. Embedded Svelte
scripts use a typed local binding because a component instance has no module path.

## Verified

`pixi run verify --check` passed all seven stages. The Rust workspace, testground macro, six package
test groups and all 48 testground suites passed. The validators passed 638 steps and Playwright
passed 126 vanilla and 110 Svelte browser tests. Both WASI extensions built and generated docs were
current.

Deno executed parent, directory index and direct imports. TypeScript checked both styles against
generated declarations. Vite and Rollup removed unused helpers through parent and direct imports;
esbuild removed them through the direct import. The Svelte language server suite reported 644
passing and 7 pending.
