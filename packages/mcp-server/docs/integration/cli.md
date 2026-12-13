# Command Line Interface

macroforge v0.7.0

Command-line interface for expanding Macroforge macros

## Installation

The CLI is a Rust binary. You can install it using Cargo:

Bash

```
cargo install macroforge_ts
```

Or build from source:

Bash

```
git clone https://gitlab.com/macroforge-ts/macroforge-ts.git
cd macroforge-ts/crates
cargo install --path macroforge_ts

# The binary is installed globally
```

## Commands

Each command works on a project: the nearest directory at or above its target that holds a
`macroforge.config.*`, `package.json`, `deno.json` or `deno.jsonc`. The target is the file or
directory given to `expand`, otherwise the current directory. The project's state lives in its
`.macroforge/` directory. `expand` on a file outside any project expands it on its own and writes no
state; the other commands report that no project was found.

### macroforge expand

Expand one TypeScript file or scan a directory tree.

Bash

```
macroforge expand <input> [options]
```

#### Arguments

| Argument  | Description                                                                                         |
| --------- | --------------------------------------------------------------------------------------------------- |
| `<input>` | TypeScript or TSX file, or a directory to scan. With `--scan` the default is the current directory. |

#### Options

| Option               | Description                                                                                     |
| -------------------- | ----------------------------------------------------------------------------------------------- |
| `--out <path>`       | Write expanded TypeScript and its companion modules. For a scan, supply an output directory.    |
| `--types-out <path>` | Write declarations for the file and its companions. For a scan, supply a declaration directory. |
| `--print`            | Print output to stdout even when `--out` is specified                                           |
| `--scan`             | Scan directory for TypeScript files with macros                                                 |
| `--emit-expanded`    | With `--scan`, write debug copies such as `user.expanded.ts` beside the sources.                |
| `--include-ignored`  | Include files ignored by .gitignore when scanning                                               |
| `-q, --quiet`        | Suppress output when no macros are found                                                        |

#### Examples

Print the expanded file and any companion modules to stdout:

Bash

```
macroforge expand src/user.ts
```

Write the files and also print the expansion:

Bash

```
macroforge expand src/user.ts --out dist/user.ts --print
```

Expand with both runtime output and type declarations:

Bash

```
macroforge expand src/user.ts --out dist/user.ts --types-out dist/user.d.ts
```

For an exported `User` interface with `@derive(Default)`, this writes `dist/user.ts`,
`dist/user/index.ts` and `dist/user/user/index.ts`, plus a matching `.d.ts` for each. The first
directory follows the output filename; the second names the derived type. Set `modules: 'none'` in
`macroforge.config.ts` to keep `userDefaultValue()` without the companion files.

Note

The Rust CLI runs external WebAssembly macros with Wasmtime. Expansion leaves TypeScript syntax in
the output. Use a TypeScript compiler or bundler to produce JavaScript.

### macroforge tsc

Runs TypeScript type checking with macro expansion. This wraps `tsc --noEmit` and expands macros
before type checking, so your generated methods are properly type-checked.

Bash

```
macroforge tsc [options]
```

#### Options

| Option                 | Description                                                                |
| ---------------------- | -------------------------------------------------------------------------- |
| `-p, --project <path>` | Path to `tsconfig.json` (defaults to `tsconfig.json` in current directory) |

#### Examples

Type check with default tsconfig.json:

Bash

```
macroforge tsc
```

Type check with a specific config:

Bash

```
macroforge tsc -p tsconfig.build.json
```

The check runs your project's own `typescript` package, version 5 or 6, with your `tsconfig.json` as
written. That includes `libReplacement`: the code the built-in derives generate is tested against
TypeScript's standard library and against a stricter replacement with no `any` in a value position.

### macroforge svelte-check

Runs `svelte-check` with macro expansion, so Svelte components using macros are properly
type-checked.

Bash

```
macroforge svelte-check [options]
```

#### Options

| Option               | Description                                                           |
| -------------------- | --------------------------------------------------------------------- |
| `--workspace <path>` | Workspace directory (defaults to current directory)                   |
| `--tsconfig <path>`  | Path to `tsconfig.json`                                               |
| `--output <format>`  | Output format: `human`, `human-verbose`, `machine`, `machine-verbose` |
| `--fail-on-warnings` | Exit with error on warnings (not just errors)                         |

### macroforge svelte-package

Runs `svelte-package` with macro expansion, so a published Svelte library ships fully expanded
source and type declarations.

Bash

```
macroforge svelte-package [options]
```

#### Options

| Option                | Description                                        |
| --------------------- | -------------------------------------------------- |
| `-i, --input <path>`  | Source directory (defaults to `src/lib`)           |
| `-o, --output <path>` | Output directory (defaults to `dist`)              |
| `--tsconfig <path>`   | Path to `tsconfig.json`                            |
| `--no-types`          | Skip generating type declarations                  |
| `--full-rebuild`      | Ignore the previous build and repackage everything |

#### Incremental builds

Packaging is incremental. Each run records what it consumed and produced under
`.macroforge/svelte-package/`, and a run whose inputs all match the previous one exits without
repackaging. When a rebuild is needed, only the files that changed are re-expanded. The rest keep
the expanded output from last time.

A file that differs only in formatting (trailing whitespace, runs of blank lines) does not count as
a change. Note that `.ts` is transpiled on the way into the package so its layout is discarded
anyway, but `.svelte` and `.js` are copied through verbatim: a formatting-only edit to those will
not reach the package until the next real change or a `--full-rebuild`.

Any of these forces a full rebuild on its own:

- a changed macroforge version, `macroforge.config.*`, or external macro binary
- a changed `svelte.config.*`, `package.json`, or tsconfig
- a changed `@sveltejs/package`, `macroforge`, or `@macroforge/svelte-preprocessor` version
- different command-line options
- a changed project source outside the input directory
- an output directory that was deleted or modified behind the CLI's back

A locally rebuilt linked package whose version did not change is the one thing this cannot see;
`--full-rebuild` is the escape hatch. `macroforge refresh` also discards the build state along with
the expansion cache.

Expansion failures fail the build. A module that cannot be expanded has no correct packaged form,
and shipping its unexpanded source publishes a library whose generated runtime is silently missing.

### macroforge watch

Watches source files and maintains the macro expansion cache, keeping it up to date as files change.

Bash

```
macroforge watch [root] [options]
```

#### Options

| Option               | Description                                      |
| -------------------- | ------------------------------------------------ |
| `--debounce-ms <ms>` | Debounce interval in milliseconds (default: 100) |

### macroforge cache

Builds the `.macroforge/cache` directory once for all source files. Useful for CI or pre-build
steps. A file whose expansion fails is reported and left out of the cache, so a plugin reading the
cache expands it and reports the same errors, and the command exits with an error.
`macroforge refresh` does the same.

Bash

```
macroforge cache [root] [options]
```

### macroforge refresh

Deletes and rebuilds the macro cache from scratch.

Bash

```
macroforge refresh [root] [options]
```

### macroforge init

Declares `#macroforge/config` in the project's `package.json`, or its `deno.json` when there is no
`package.json`. Generated code imports foreign-type handlers from that specifier. See
[Expanded Config](../../docs/endec/foreign-types/expanded-config).

Bash

```
macroforge init [root]
```

### macroforge sync

Writes the generated files a type check reads, without expanding anything: the type and declarative
registries under `.macroforge/` and the expanded config under `.macroforge/config/`. Run it before
`tsc` or `svelte-check` in CI, as a SvelteKit project runs `svelte-kit sync`.

Bash

```
macroforge sync [root]
```

### macroforge build

Builds a macro crate to WebAssembly with `wasm-bindgen` and post-processes the output to add
`$`-prefixed re-exports for function-like (Call) macros. Used when distributing your own macro
packages.

Bash

```
macroforge build [crate_dir] [options]
```

Steps:

1. `cargo build --release --target wasm32-unknown-unknown`
2. Runs `wasm-bindgen --target nodejs` into `pkg/` (or the directory given via `-o`)
3. Parses the generated `.d.ts` to discover Call macros and appends
   `export { state as $state }`-style aliases so consumers can import both forms.

#### Options

| Option            | Description                                                           |
| ----------------- | --------------------------------------------------------------------- |
| `[crate_dir]`     | Path to the macro crate (defaults to `.`)                             |
| `-o, --out <out>` | Output directory for the WASM package (defaults to `<crate_dir>/pkg`) |

#### Examples

Bash

```
# Build the current macro crate
macroforge build

# Build a specific crate into a custom directory
macroforge build ./packages/my-macros -o dist/wasm
```

## Output Format

### Expanded Code

When expanding a file like this:

TypeScript

```
/** @derive(Debug) */
class User {
  name: string;
  age: number;

  constructor(name: string, age: number) {
    this.name = name;
    this.age = age;
  }
}
```

The CLI adds a static method to `User` and exports a standalone function. You can call either one in
the same file:

TypeScript

```
const user = new User("Lee", 28);
console.log(User.toString(user));
console.log(userToString(user));
```

### Diagnostics

Errors and warnings are printed to stderr in a readable format:

Text

```
[macroforge] error at src/user.ts:5:1: Unknown derive macro: InvalidMacro
[macroforge] warning at src/user.ts:10:3: Field 'unused' is never used
```

## Use Cases

### CI/CD Type Checking

Use `macroforge tsc` in your CI pipeline to type-check with macro expansion:

JSON

```
{
  "scripts": {
    "typecheck": "macroforge tsc"
  }
}
```

### Debugging Macro Output

Use `macroforge expand` to inspect what code your macros generate:

Bash

```
macroforge expand src/models/user.ts --print | less
```

### Build Pipeline

Preserve the directory structure under `src` and write the expanded sources and declarations to
separate trees:

Bash

```
macroforge expand --scan src --out expanded --types-out types
```
