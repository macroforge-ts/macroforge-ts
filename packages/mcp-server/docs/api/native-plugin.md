# NativePlugin

macroforge v0.7.0

A stateful expander for editor integrations: it caches each file's expansion by version and maps
positions and diagnostics back to the source.

## Constructor

TypeScript

```
const plugin = new NativePlugin();
```

## Methods

### processFile()

Process a file with version-based caching:

TypeScript

```
processFile(
  filepath: string,
  code: string,
  options?: ProcessFileOptions
): ExpandResult
```

`processFile` accepts the options for [expandSync()](../../docs/api/expand-sync) plus a cache
version. Register the returned `generatedModules` alongside the expanded file so the language server
can resolve imports of derived helpers.

TypeScript

```
interface ProcessFileOptions extends ExpandOptions {
  // Cache key - if unchanged, returns cached result
  version?: string;
}
```

### expandSync()

Expand without reading or updating the plugin cache. The source comes first:

TypeScript

```
plugin.expandSync(code, "models.ts", {})
```

### getMapper()

Get the position mapper for a cached file:

TypeScript

```
getMapper(filepath: string): PositionMapper | undefined
```

### mapDiagnostics()

Map diagnostics from expanded positions to original positions:

TypeScript

```
mapDiagnostics(
  filepath: string,
  diagnostics: JsDiagnostic[]
): JsDiagnostic[]
```

## Caching Behavior

The plugin caches expansion results by file path and version. Change the version when the source or
any input to expansion changes. Omitting it bypasses the cache.

TypeScript

```
const plugin = new NativePlugin();

// First call - performs expansion
const result1 = plugin.processFile("user.ts", code, { version: "1" });

// Same version - returns cached result instantly
const result2 = plugin.processFile("user.ts", code, { version: "1" });

// Different version - re-expands
const result3 = plugin.processFile("user.ts", newCode, { version: "2" });
```

## Example: Language Server Integration

TypeScript

```
import { NativePlugin } from "@macroforge/core";

class MacroforgeLanguageService {
  private plugin = new NativePlugin();

  processDocument(uri: string, content: string, version: number) {
    // Process with version-based caching
    const result = this.plugin.processFile(uri, content, {
      version: String(version)
    });

    // Get mapper for position translation
    const mapper = this.plugin.getMapper(uri);

    return { result, mapper };
  }

  getSemanticDiagnostics(uri: string, diagnostics: Diagnostic[]) {
    // Map positions from expanded to original
    return this.plugin.mapDiagnostics(uri, diagnostics);
  }
}
```
