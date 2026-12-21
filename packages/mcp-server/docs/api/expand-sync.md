# expandSync()

macroforge v0.7.0

Expands the macros in \`code\`, the source of \`filepath\`, and returns the expanded code, its type
declarations, diagnostics and source mapping.

## Signature

TypeScript

```
function expandSync(
  code: string,
  filepath: string,
  options?: ExpandOptions
): ExpandResult
```

## Parameters

| Parameter  | Type            | Description                                                 |
| ---------- | --------------- | ----------------------------------------------------------- |
| `code`     | `string`        | TypeScript source code to transform                         |
| `filepath` | `string`        | Source path used for diagnostics and companion module paths |
| `options`  | `ExpandOptions` | Optional configuration                                      |

## ExpandOptions

TypeScript

```
interface ExpandOptions {
  // Keep @derive decorators in output (default: false)
  keepDecorators?: boolean;

  // External decorator module packages to load
  externalDecoratorModules?: Array<string>;

  // Path to a previously loaded config file
  configPath?: string;

  // JSON string of project-wide type registry for cross-file awareness
  typeRegistryJson?: string;

  // JSON string of the project-wide declarative macro registry, produced by
  // scanProjectSync(). Required for cross-file "import macro" JSDoc resolution.
  declarativeRegistryJson?: string;

  // Registry handles from setTypeRegistry and setDeclarativeRegistry.
  // For each registry, pass its ID or its JSON, never both.
  typeRegistryId?: number;
  declarativeRegistryId?: number;

  // "dev" | "prod" (default: "dev"). Controls declarative macro emission:
  // prod enables reverse monomorphization, dev expands inline.
  buildMode?: string;

  // Set to false to skip serializing class metadata.
  emitMetadata?: boolean;
}
```

## ExpandResult

TypeScript

```
interface ExpandResult {
  // Transformed TypeScript code
  code: string;

  // ES modules to emit relative to the transformed file's directory
  generatedModules: Array<{ path: string; code: string }>;

  // Generated type declarations (.d.ts content)
  types?: string;

  // Macro expansion metadata (JSON string)
  metadata?: string;

  // Warnings and errors from macro expansion
  diagnostics: MacroDiagnostic[];

  // Position mapping data for source maps
  sourceMapping?: SourceMappingResult;

  // Files read at build time via the buildtime API. Use these to invalidate
  // caches / trigger rebuilds when a dependency changes.
  buildtimeDependencies: string[];
}
```

## MacroDiagnostic

TypeScript

```
interface MacroDiagnostic {
  level: string;    // "error", "warning", or "info"
  message: string;
  start?: number;   // Start position in source
  end?: number;     // End position in source
}
```

## Example: expanding an interface

An integration that writes only `result.code` leaves imports unresolved. Write each
`generatedModules` entry relative to the directory containing the expanded file, or register it at
that path in your bundler's virtual file system. For separate declarations, use the same re-exports
with `.d.ts` filenames.

TypeScript

```
import { expandSync } from "@macroforge/core";

const sourceCode = `
/** @derive(Clone) */
export interface User {
  name: string;
}
`;

const result = expandSync(sourceCode, "models.ts", {});

console.log("models.ts", result.code);
for (const { path, code } of result.generatedModules) {
  console.log(path, code);
}

if (result.types) {
  console.log("Type declarations:");
  console.log(result.types);
}

for (const diag of result.diagnostics) {
  console.log(`[${diag.level}] ${diag.message}`);
}
```

By default, `models/user/index.ts` exports `clone` and the type `Type`. The directory index
`models/index.ts` re-exports `User`. With `modules: 'none'` in the loaded config, `generatedModules`
is empty and `models.ts` exports `userClone`.

## Error Handling

Check `diagnostics` for errors reported by macros before writing output. The call can also throw,
for example if `configPath` names a config that you have not loaded with `loadConfig`.

TypeScript

```
const result = expandSync(invalidCode, "file.ts", {});

for (const diag of result.diagnostics) {
  if (diag.level === "error") {
    console.error(`Error at ${diag.start}: ${diag.message}`);
  }
}
```
