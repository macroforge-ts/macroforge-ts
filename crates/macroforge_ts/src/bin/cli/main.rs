//! # Macroforge CLI Binary
//!
//! This binary provides command-line utilities for working with Macroforge TypeScript macros.
//! It is designed for development workflows, enabling macro expansion and type checking
//! without requiring Node.js integration.
//!
//! ## Commands
//!
//! ### `macroforge expand`
//!
//! Expands macros in TypeScript/TSX files:
//!
//! ```bash
//! # Print an expanded file and its generated modules
//! macroforge expand src/User.ts
//!
//! # Expand to specific output file
//! macroforge expand src/User.ts --out dist/User.ts
//!
//! # Check pass: scan a directory, expand in memory, write nothing
//! macroforge expand --scan src/
//!
//! # Emit a packager-ready mirrored tree of the expanded sources into <dir>
//! macroforge expand --scan src/ --out dist/expanded
//!
//! # Emit the generated .d.ts type surfaces into <dir> (mirrored layout)
//! macroforge expand --scan src/ --types-out dist/types
//!
//! # Legacy: write <name>.expanded.<ext> siblings next to each source
//! macroforge expand --scan src/ --emit-expanded
//!
//! # Also print the output when writing to a file
//! macroforge expand src/User.ts --out dist/User.ts --print
//! ```
//!
//! ### Scan output routing
//!
//! In `--scan` (or directory-input) mode, `--out` and `--types-out` name
//! **directories**, and the scanned tree is mirrored into them:
//!
//! - `--out <dir>` writes each macro file expanded at `<dir>/<relative-path>`
//!   (same filename) and copies every other file (`.svelte`, `.css`, `.d.ts`,
//!   macro-free `.ts`, assets) verbatim: a complete, packager-ready staging
//!   tree.
//! - `--types-out <dir>` writes the generated `.d.ts` type surfaces mirrored
//!   under `<dir>` (`foo.ts` → `foo.d.ts`, `foo.svelte.ts` → `foo.svelte.d.ts`).
//!
//! Debug siblings and their module directories are never scanned or mirrored. An
//! output directory nested inside the scanned root (e.g. `--scan . --types-out
//! dist/types`) is pruned from the walk, so a re-run never re-ingests its own
//! output; only an output directory that *is* the scan root or an ancestor of
//! it is rejected. A scan fails with a non-zero exit if any file cannot be
//! expanded, so a partial staging tree never silently feeds a downstream
//! packager.
//!
//! ### `macroforge tsc`
//!
//! Run TypeScript type checking with macro expansion baked in:
//!
//! ```bash
//! # Type check with default tsconfig.json
//! macroforge tsc
//!
//! # Type check with custom tsconfig
//! macroforge tsc -p tsconfig.build.json
//! ```
//!
//! ### `macroforge svelte-check`
//!
//! Run svelte-check with macro expansion baked into file reads:
//!
//! ```bash
//! # Type check a SvelteKit project
//! macroforge svelte-check
//!
//! # Explicit tsconfig
//! macroforge svelte-check --tsconfig tsconfig.json
//!
//! # Fail on warnings
//! macroforge svelte-check --fail-on-warnings
//!
//! # Machine-readable output
//! macroforge svelte-check --output machine
//! ```
//!
//! ### `macroforge svelte-package`
//!
//! Run `@sveltejs/package` over macro-expanded sources, so a published library
//! ships the generated derive runtime (and correct `.d.ts`) for its
//! `.ts`/`.svelte.ts` type modules, with no separate expand step or staging tree.
//! Drop-in replacement for `svelte-package` in a library build:
//!
//! ```bash
//! # Package src/lib into dist with macros expanded
//! macroforge svelte-package --input src/lib --output dist
//!
//! # Explicit tsconfig; skip .d.ts emission
//! macroforge svelte-package --tsconfig tsconfig.json --no-types
//!
//! # Ignore the previous build and repackage from nothing
//! macroforge svelte-package --full-rebuild
//! ```
//!
//! Builds are incremental. Each run records what it consumed and produced in
//! `.macroforge/svelte-package/`, and a run whose inputs all match the previous
//! one exits without repackaging. When a rebuild is needed, only the files that
//! changed are re-expanded; the rest keep the expanded output from last time.
//!
//! A file that differs only in formatting (trailing whitespace, blank-line runs)
//! does not count as changed. `.ts` is transpiled on the way into the package
//! so its formatting is discarded anyway, but `.svelte` and `.js` are copied
//! through verbatim, which means a formatting-only edit to those will not reach
//! the package until the next real change or a `--full-rebuild`.
//!
//! Any of these forces a full rebuild on its own: a changed macroforge version,
//! `macroforge.config.*`, or external macro binary; a changed `svelte.config.*`,
//! `package.json`, or tsconfig; a changed `@sveltejs/package`, `@macroforge/core`, or
//! `@macroforge/svelte-preprocessor` version; different command-line options; a
//! changed project source outside the input directory; or an output directory
//! that was deleted or modified behind the CLI's back.
//!
//! Expansion failures fail the build. A module that cannot be expanded has no
//! correct packaged form, and shipping its unexpanded source publishes a library
//! whose generated runtime is silently missing.
//!
//! ### `macroforge init`
//!
//! Declares `#macroforge/config` in the project's `package.json` (or its
//! `deno.json` when it has no `package.json`). Generated code imports
//! foreign-type handlers from that specifier, which maps to the expanded config.
//!
//! ### `macroforge sync`
//!
//! Writes the generated files a type check reads, without expanding anything:
//! the type and declarative registries under `.macroforge/`, and the expanded
//! config under `.macroforge/config/`. Run it before `tsc` or `svelte-check`
//! in CI, as a SvelteKit project runs `svelte-kit sync`.
//!
//! ## Configuration
//!
//! The CLI automatically searches for a configuration file starting from the input file's
//! directory, walking up to the nearest `package.json` (project root). Configuration files
//! are searched in this order:
//!
//! 1. `macroforge.config.ts`
//! 2. `macroforge.config.mts`
//! 3. `macroforge.config.js`
//! 4. `macroforge.config.mjs`
//! 5. `macroforge.config.cjs`
//!
//! ### Foreign Types
//!
//! Configuration files can define foreign type handlers for external types like Effect's
//! `DateTime`. When a matching type is found during expansion, the configured handlers
//! are used automatically:
//!
//! ```javascript
//! // macroforge.config.ts
//! import { DateTime } from "effect";
//!
//! export default {
//!   foreignTypes: {
//!     "DateTime.DateTime": {
//!       from: ["effect"],
//!       encode: (v) => DateTime.formatIso(v),
//!       decode: (raw) => DateTime.unsafeFromDate(new Date(raw)),
//!       default: () => DateTime.unsafeNow()
//!     }
//!   }
//! }
//! ```
//!
//! Each handler becomes a named export of the expanded config in
//! `.macroforge/config/`, and generated code imports it from
//! `#macroforge/config`, which `macroforge init` declares.
//!
//! See the [Configuration](crate::host::config) module for full documentation.
//!
//! ## Output File Naming
//!
//! Single-file mode prints to stdout unless `--out` names a file. With
//! `--scan --emit-expanded`, debug siblings insert `.expanded` before the extension:
//!
//! - `foo.ts` → `foo.expanded.ts`
//! - `foo.svelte.ts` → `foo.expanded.svelte.ts`
//!
//! In `--scan` mode with `--out`/`--types-out`, the original filenames are
//! preserved and mirrored under the target directory (see *Scan output
//! routing* above).
//!
//! ## Exit Codes
//!
//! - `0` - Success
//! - `1` - Error during expansion
//! - `2` - No macros found in the input file (with `--quiet` suppresses output)
//!
//! ## Configuration
//!
//! The CLI loads and respects `macroforge.config.ts/js` for foreign type configuration.
//! The config is parsed natively without requiring Node.js. External macros are
//! supported by running the package's wasm, which `macroforge build` produces.

mod atomic_fs;
mod build;
mod cache;
mod expand;
mod hash_cache;
mod init;
mod lock;
mod package_config;
mod package_expand;
mod package_state;
mod sync;
mod watch;
mod wrappers;

#[cfg(test)]
mod tests;

use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use build::run_build;
use cache::{run_cache, run_refresh};
use expand::{ScanOptions, expand_file, scan_and_expand};
use init::run_init;
use lock::{ProjectLock, resolve_project_root};
use sync::run_sync;
use watch::run_watch;
use wrappers::{run_svelte_check_wrapper, run_svelte_package_wrapper, run_tsc_wrapper};

/// Command-line interface for Macroforge TypeScript macro utilities.
#[derive(Parser)]
#[command(name = "macroforge", about = "TypeScript macro development utilities")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Available CLI subcommands.
#[derive(Subcommand)]
enum Command {
    /// Expand macros in a TypeScript file or directory.
    Expand {
        /// Path to the TypeScript/TSX file or directory to expand
        input: Option<PathBuf>,
        /// Write the transformed JS/TS output here instead of printing it
        #[arg(long)]
        out: Option<PathBuf>,
        /// Optional path to write the generated .d.ts surface
        #[arg(long = "types-out")]
        types_out: Option<PathBuf>,
        /// Also print the expansion to stdout when --out writes it to a file
        #[arg(long)]
        print: bool,
        /// Suppress output when no macros are found (exit silently with code 2)
        #[arg(long, short = 'q')]
        quiet: bool,
        /// Scan directory for TypeScript files with macros (uses input as root, or cwd if not specified)
        #[arg(long)]
        scan: bool,
        /// Include files ignored by .gitignore when scanning
        #[arg(long)]
        include_ignored: bool,
        /// With --scan: also write `<name>.expanded.<ext>` debug siblings next to
        /// each expanded source file (legacy behavior; default off)
        #[arg(long)]
        emit_expanded: bool,
    },
    /// Run tsc with macro expansion baked into file reads (tsc --noEmit semantics)
    Tsc {
        /// Path to tsconfig.json (defaults to tsconfig.json in cwd)
        #[arg(long, short = 'p')]
        project: Option<PathBuf>,
    },
    /// Run svelte-check with macro expansion baked into file reads
    SvelteCheck {
        /// Path to the workspace directory (defaults to cwd)
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Path to tsconfig.json (defaults to tsconfig.json in cwd)
        #[arg(long)]
        tsconfig: Option<PathBuf>,
        /// Output format: human, human-verbose, machine, machine-verbose
        #[arg(long)]
        output: Option<String>,
        /// Fail on warnings in addition to errors
        #[arg(long)]
        fail_on_warnings: bool,
    },
    /// Run @sveltejs/package with macro expansion baked into file reads.
    ///
    /// Emits a published library whose `.ts`/`.svelte.ts` type modules ship the
    /// generated derive runtime and correct `.d.ts`, with no separate expand step.
    SveltePackage {
        /// Input directory (defaults to svelte-package's own default, src/lib)
        #[arg(long, short = 'i')]
        input: Option<PathBuf>,
        /// Output directory (defaults to svelte-package's own default, dist)
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
        /// Path to a tsconfig/jsconfig file
        #[arg(long)]
        tsconfig: Option<PathBuf>,
        /// Do not emit type declarations (.d.ts)
        #[arg(long)]
        no_types: bool,
        /// Re-expand and repackage everything, ignoring the previous build
        #[arg(long)]
        full_rebuild: bool,
    },
    /// Watch source files and maintain a .macroforge/cache for fast Vite dev mode.
    ///
    /// Expands macros in all TypeScript files and writes results to .macroforge/cache/.
    /// When a file changes, only that file is re-expanded. When the config changes,
    /// all files are re-expanded. Use with `vite dev` for instant macro expansion.
    Watch {
        /// Root directory to watch (defaults to the project containing the cwd)
        root: Option<PathBuf>,
        /// Debounce interval in milliseconds
        #[arg(long, default_value = "100")]
        debounce_ms: u64,
    },
    /// Build the .macroforge/cache once and exit.
    ///
    /// Declare `#macroforge/config` in the project's manifest.
    ///
    /// Generated code imports foreign-type handlers from `#macroforge/config`, a
    /// subpath import of the expanded config. Adds it to `package.json` (or to a
    /// `deno.json` when there is no `package.json`), keeping the file's order and
    /// indentation. Does nothing when it is already declared.
    Init {
        /// Project root (defaults to the project containing the cwd)
        root: Option<PathBuf>,
    },
    /// Write the generated files a type check reads, without expanding anything.
    ///
    /// Writes the type and declarative registries under `.macroforge/` and the
    /// expanded config under `.macroforge/config/`, which `#macroforge/config`
    /// resolves to. Run it before `tsc` or `svelte-check` in CI, as SvelteKit
    /// projects run `svelte-kit sync`.
    Sync {
        /// Project root (defaults to the project containing the cwd)
        root: Option<PathBuf>,
    },
    /// Same as `watch` but without the file-watching loop: expands all TypeScript
    /// files, writes the cache, then exits. Useful in CI or as a pre-build step.
    Cache {
        /// Root directory to cache (defaults to the project containing the cwd)
        root: Option<PathBuf>,
    },
    /// Delete the .macroforge/cache directory and rebuild from scratch.
    ///
    /// Equivalent to manually deleting the cache and running `cache`.
    /// Useful when the cache is corrupted or you want a guaranteed clean state.
    Refresh {
        /// Root directory (defaults to the project containing the cwd)
        root: Option<PathBuf>,
    },
    /// Build a macro crate to WASM with wasm-bindgen and add $ aliases for Call macros.
    ///
    /// Compiles the crate at the given path (or cwd) to `wasm32-unknown-unknown`,
    /// runs `wasm-bindgen`, then post-processes the output to add `$`-prefixed
    /// re-exports for function-like (Call) macros (e.g. `$state`, `$derived`).
    Build {
        /// Path to the macro crate directory (defaults to cwd)
        crate_dir: Option<PathBuf>,
        /// Output directory for the WASM package (defaults to <crate_dir>/pkg)
        #[arg(long, short = 'o')]
        out: Option<PathBuf>,
    },
}

impl Command {
    /// The subcommand's name, recorded in the project lock so a waiting process
    /// can report what it is waiting for.
    fn label(&self) -> &'static str {
        match self {
            Command::Expand { .. } => "expand",
            Command::Tsc { .. } => "tsc",
            Command::SvelteCheck { .. } => "svelte-check",
            Command::SveltePackage { .. } => "svelte-package",
            Command::Watch { .. } => "watch",
            Command::Cache { .. } => "cache",
            Command::Refresh { .. } => "refresh",
            Command::Init { .. } => "init",
            Command::Sync { .. } => "sync",
            Command::Build { .. } => "build",
        }
    }

    /// The directory this subcommand operates on, if it names one.
    ///
    /// The cache-oriented subcommands take a project root. `build` takes a
    /// crate directory and writes its WASM package there, so keying on that
    /// rather than the current directory serializes two builds of the same
    /// crate no matter where they were invoked from. Everything else finds its
    /// project by walking up from [`Self::anchor`].
    fn explicit_root(&self) -> Option<PathBuf> {
        match self {
            Command::Watch { root, .. }
            | Command::Cache { root }
            | Command::Refresh { root }
            | Command::Init { root }
            | Command::Sync { root } => root.clone(),
            // A crate is its own project, whether or not it has a manifest.
            Command::Build { crate_dir, .. } => {
                Some(crate_dir.clone().unwrap_or_else(|| PathBuf::from(".")))
            }
            // A checker's project is the one its tsconfig or workspace names,
            // wherever it was run from.
            Command::Tsc { project } => project.as_deref().map(config_dir),
            Command::SvelteCheck {
                workspace,
                tsconfig,
                ..
            } => workspace
                .clone()
                .or_else(|| tsconfig.as_deref().map(config_dir)),
            _ => None,
        }
    }

    /// Where the search for the command's project starts, when that is not the
    /// current directory: the file or directory `expand` is given.
    fn anchor(&self) -> Option<PathBuf> {
        match self {
            Command::Expand { input, .. } => input.clone(),
            _ => None,
        }
    }

    /// Whether the command takes the project lock only around its own writes.
    /// The checkers write nothing for a project without macros, so holding
    /// the lock for their whole run would create `.macroforge/` regardless.
    fn locks_its_own_writes(&self) -> bool {
        matches!(
            self,
            Command::Watch { .. }
                | Command::Tsc { .. }
                | Command::SvelteCheck { .. }
                | Command::Sync { .. }
        )
    }

    /// Whether this invocation promises a clean stderr.
    ///
    /// `expand --quiet` exists so callers can parse stderr; a message about
    /// waiting on a lock this process happened to contend on would break that.
    fn is_quiet(&self) -> bool {
        matches!(self, Command::Expand { quiet: true, .. })
    }
}

/// The directory a config path lives in: the path itself when it names a
/// directory, otherwise its parent (`.` for a bare file name).
fn config_dir(config: &std::path::Path) -> PathBuf {
    if config.is_dir() {
        return config.to_path_buf();
    }
    match config.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // One lock per project, taken here so every subcommand is covered by the
    // same rule. `.macroforge/`: the type registry, the declarative registry,
    // the expansion cache and its manifest: is shared mutable state, and
    // running two macroforge processes against one project is routine
    // (`watch` beside `vite dev`, `svelte-package` from another terminal, an
    // editor invoking `svelte-check`).
    let anchor = match cli.command.anchor() {
        Some(anchor) => anchor,
        None => std::env::current_dir().context("failed to read the current directory")?,
    };
    let root = resolve_project_root(cli.command.explicit_root().as_deref(), &anchor);
    let required_root = || {
        root.as_deref().ok_or_else(|| {
            anyhow!(
                "no project found at or above {}: expected a macroforge.config.*, package.json, deno.json or deno.jsonc",
                anchor.display()
            )
        })
    };

    // `watch` is a daemon, so holding the lock for its lifetime would block
    // every other command until the watcher is killed; it locks around each
    // cache-mutation burst instead. The checkers lock only around writing the
    // registries, which a project without macros never needs.
    // An `expand` outside any project has no shared state to protect.
    let lock = match &root {
        Some(root) if !cli.command.locks_its_own_writes() => Some(ProjectLock::acquire(
            root,
            cli.command.label(),
            cli.command.is_quiet(),
        )?),
        _ => None,
    };

    let outcome = match cli.command {
        Command::Expand {
            input,
            out,
            types_out,
            print,
            quiet,
            scan,
            include_ignored,
            emit_expanded,
        } => {
            // The expanded files import their foreign-type handlers from it.
            if let Some(root) = root.as_deref() {
                macroforge_ts::host::config::hoist::sync_expanded_config(root).with_context(
                    || format!("failed to expand the config of {}", root.display()),
                )?;
            }
            let scan_options = || ScanOptions {
                include_ignored,
                out_dir: out.clone(),
                types_out_dir: types_out.clone(),
                emit_expanded,
            };

            if scan {
                let scan_root = input.unwrap_or_else(|| PathBuf::from("."));
                scan_and_expand(root.as_deref(), scan_root, scan_options())
            } else {
                let input = input.ok_or_else(|| {
                    anyhow!("input file required (use --scan to scan a directory)")
                })?;

                // If input is a directory, treat it as --scan
                if input.is_dir() {
                    scan_and_expand(root.as_deref(), input, scan_options())
                } else {
                    if emit_expanded {
                        return Err(anyhow!(
                            "--emit-expanded is only valid with --scan; use --out to write a single file and its generated modules"
                        ));
                    }
                    expand_file(root.as_deref(), input, out, types_out, print, quiet)
                }
            }
        }
        Command::Tsc { project } => run_tsc_wrapper(required_root()?, project),
        Command::SvelteCheck {
            workspace,
            tsconfig,
            output,
            fail_on_warnings,
        } => run_svelte_check_wrapper(
            required_root()?,
            workspace,
            tsconfig,
            output,
            fail_on_warnings,
        ),
        Command::SveltePackage {
            input,
            output,
            tsconfig,
            no_types,
            full_rebuild,
        } => run_svelte_package_wrapper(
            required_root()?,
            input,
            output,
            tsconfig,
            no_types,
            full_rebuild,
        ),
        Command::Watch { debounce_ms, .. } => run_watch(required_root()?, debounce_ms),
        Command::Cache { .. } => run_cache(required_root()?),
        Command::Refresh { .. } => run_refresh(required_root()?),
        Command::Init { .. } => run_init(required_root()?),
        Command::Sync { .. } => run_sync(required_root()?),
        Command::Build { crate_dir, out } => run_build(crate_dir, out),
    };
    drop(lock);
    outcome
}
