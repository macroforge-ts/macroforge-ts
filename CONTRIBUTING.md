# Contributing to Macroforge

## Project structure

```
crates/                          # Rust workspace
  macroforge_ts/                 # Core macro expansion engine (WASM + CLI)
  macroforge_ts_syn/             # TypeScript syntax types and IR
  macroforge_ts_quote/           # ts_quote! and ts_template! macros
  macroforge_ts_macros/          # #[ts_macro_derive] proc macro
  extensions/
    svelte_macroforge/           # Zed editor extension
    vtsls_macroforge/            # Language server extension
packages/                        # NPM packages (TypeScript/Deno)
  vite-plugin/                   # Vite integration
  typescript-plugin/             # TypeScript language service plugin
  svelte-language-server/        # Svelte IDE support
  svelte-preprocessor/           # Svelte preprocessor
  mcp-server/                    # Claude MCP server
  shared/                        # Shared utilities
tooling/
  scripts/                       # `mf` CLI tool (Rust)
  testground/                    # Demo projects (macro, svelte, vanilla)
  tests/                         # E2E tests
website/                         # Documentation site (SvelteKit)
```

## Prerequisites

- [Pixi](https://pixi.sh): task runner and environment manager. It provides Deno, wasm-pack,
  cargo-deny and rustup, which installs the Rust toolchain pinned in `rust-toolchain.toml` on first
  use.

Install wasm-bindgen-cli and build the `mf` CLI first (many pixi tasks depend on it):

```bash
pixi install --locked
pixi run setup
```

## Building

```bash
# Build the WASM package (core engine)
pixi run build:rust

# Build the Vite plugin
pixi run build:plugin

# Build both
pixi run build
```

## Running tests

### Rust tests

```bash
# All Rust tests
pixi run test:rust

# Or directly with cargo. The snapshot suites run the test-only macros, so they
# need the `test-macros` feature; `pixi run test:rust` passes it.
cargo test -p macroforge_ts --features test-macros
```

### Snapshot tests

The conformance suite (`crates/macroforge_ts/tests/conformance.rs`) snapshots with
[insta](https://insta.rs). It expands every fixture and every source file of the testground projects
the way the integrations expand them, and compares the expanded code, declarations, diagnostics,
source mapping, metadata and registry reads against committed goldens. It also snapshots each
testground project's registries and checks that a registry survives a JSON round trip. A change that
only makes expansion faster moves no golden.

```bash
# Run the conformance suite
pixi run test:conformance

# Accept new/changed snapshots, then review them in the diff
pixi run test:conformance:update

# Or use cargo-insta for interactive review
cargo install cargo-insta
cargo insta test -p macroforge_ts --features test-macros --test conformance
cargo insta review
```

The testground corpus resolves the testground's external macro package from each app's
`node_modules`, so it needs the macro package built and installed. `pixi run test:rust` prepares it
when it is missing (after `pixi run build:cli`); `MACROFORGE_CONFORMANCE_SKIP_TESTGROUND=1` skips
the testground corpus when that is impossible, such as offline.

#### Adding a snapshot test

1. Create a `.ts` file in `crates/macroforge_ts/tests/fixtures/ok/` (expected to expand
   successfully) or `tests/fixtures/error/` (edge cases, bailouts, unknown macros)
2. Run `pixi run test:conformance` -- the test will fail and create a `.snap.new` file
3. Review the snapshot, then accept: `pixi run test:conformance:update`
4. Commit both the fixture and the `.snap` file

Fixtures in `ok/` must contain `@derive` annotations and are expected to produce `changed == true`.
Fixtures in `error/` accept any outcome and snapshot whatever happens.

### Package tests

```bash
pixi run test:packages
```

### Testground tests

```bash
pixi run test:testground
```

The end-to-end step serves the vanilla testground on port 3000. Point it somewhere else when that
port is already taken, or Playwright attaches to whatever is listening and every test fails:

```bash
TESTGROUND_VANILLA_PORT=3177 pixi run test:testground
```

### All tests

```bash
pixi run test:all
```

## Architecture

The core expansion pipeline:

1. **Input** -- TypeScript source with `/** @derive(Debug, Clone, ...) */` JSDoc decorators
2. **Parse** -- OXC parses the TypeScript into an AST
3. **Lower** -- AST is lowered to `ClassIR`, `InterfaceIR`, `EnumIR`, `TypeAliasIR`
4. **Dispatch** -- `MacroDispatcher` routes each derive name to its registered macro
5. **Expand** -- Each macro produces `Patch` objects (code insertions)
6. **Emit** -- Patches produce expanded TypeScript, declarations and any companion ES modules

Key types:

- `MacroExpander` (`host/expand/mod.rs`) -- entry point, call `expand_source(code, filename)`
- `MacroExpansion` -- result with `code`, `generated_modules`, `type_output`, `diagnostics` and
  `changed`
- `ClassIR` / `InterfaceIR` / `EnumIR` / `TypeAliasIR` (`macroforge_ts_syn`) -- intermediate
  representations

## Writing a built-in macro

Built-in macros live in `crates/macroforge_ts/src/builtin/`. Each macro implements the expansion
trait and is registered via `inventory`. See the existing `Debug` or `Clone` macros for the pattern.

## Code style

- Rust 2024 edition
- Default features: `wasm` + `buildtime-boa`
- Don't suppress warnings with `#[allow(...)]` -- fix the root cause
- Don't add `TODO` comments unless you intend to leave them as-is

## Useful commands

```bash
pixi run diagnostics         # Run project diagnostics
pixi run docs:all            # Generate all documentation
```

## Releasing

Every merge request into `main` runs `pixi run verify --check` in CI. Both `verify` modes start with
`cargo deny check advisories` for the workspace and each excluded crate with its own lockfile. The
check enables all features, refuses to rewrite the locks and rejects yanked versions under the root
`deny.toml` policy.

Locally, `verify` formats the tree, applies lint fixes and regenerates the docs. With `--check` it
fails on formatting differences or stale generated files. `pixi run docs:check` checks documentation
freshness on its own. A release is one version for every package:

```bash
pixi run bump                # On a branch: raise the version and everything stamped with it
pixi run verify              # Regenerate what the bump changed, then open the merge request
pixi run tag                 # After the merge, on main: tag vX.Y.Z and push the tag
```

`pixi run tag --forge github` pushes the tag to GitHub instead, whose workflows release it off the
self-hosted machine.

`pixi run bump` increments the patch version; `pixi run bump --version X.Y.Z` sets one, and
rerunning it finishes an interrupted bump. When a release pipeline fails and needs a new commit on
`main`, `pixi run tag --retag` moves the tag to it and pushes it again.

The tag's pipeline checks that it is on `main` and matches `crates/macroforge_ts/package.json`,
verifies again, and publishes to crates.io, npm and JSR whatever is not there yet.
`pixi run publish` does the same from this machine.

CI jobs run on a self-hosted GitLab runner tagged `mac-docker`, in the image `pixi run ci:image`
builds from `tooling/ci/Dockerfile` on the runner's host. Rebuild it after changing that file; jobs
refuse an image built from an older one. The release jobs run on `mac-docker-release`, a protected
runner in the same `gitlab-runner` container with cache volumes of its own, so nothing a branch
pipeline writes reaches a release build.

crates.io and npm authenticate the release jobs through trusted publishing, and JSR through the
protected `JSR_TOKEN` CI/CD variable. npm accepts trusted publishing from GitLab-hosted runners, not
self-hosted ones, so the tag pipeline publishes the crates and builds the packages on
`mac-docker-release`, then publishes the npm and JSR packages from a GitLab-hosted runner with the
`mf` it built.

### GitHub

The GitHub repository runs the same pipeline on GitHub-hosted runners, in an image built from the
same Dockerfile. A pull request into `main` runs `pixi run verify --check` (`ci.yml`), and a tag
pushed with `pixi run tag --forge github` releases (`release.yml`) in the `release` environment.
crates.io, npm and JSR all authenticate it through trusted publishing, so each package needs a
GitHub publisher for `release.yml` and that environment beside its GitLab one.

A failed `ci.yml` run uploads the snapshots it would have recorded as the `pending-snapshots`
artifact. `gh run download <run-id> -n pending-snapshots` puts each `.snap.new` beside its golden;
review the diff and rename the ones to accept onto their `.snap`.

The two repositories mirror each other without force-pushing:

- GitLab push-mirrors `main` and its tags to GitHub, keeping divergent refs. `sync-gitlab.yml`
  pushes `main` back to GitLab after every merge on GitHub, through a write deploy key (the
  `GITLAB_DEPLOY_KEY` secret) allowed to push the protected `main` and create `v*` tags. When both
  sides merge at once the sync fails until GitLab's `main` is merged into GitHub's.
- `sync-releases.yml` creates on each side the releases the other has. It runs every 30 minutes,
  which copies a GitLab release to GitHub, and at the end of `release.yml`, which pushes the tag to
  GitLab with `ci.skip` and creates the GitLab Release as a project service account (the
  `GITLAB_RELEASE_TOKEN` secret). GitLab's release webhook then deploys the website either way.
- `release.yml` skips a tag GitLab already has, since that tag came through the mirror and GitLab's
  pipeline releases it.
