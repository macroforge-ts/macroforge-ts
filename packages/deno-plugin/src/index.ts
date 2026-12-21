/**
 * @module @macroforge/deno-plugin
 *
 * Deno-native macro expansion for projects that don't use Vite.
 *
 * Deno has no public loader-hook API equivalent to Node's `--loader` flag,
 * so this package takes the file-on-disk approach: walk the project, expand
 * its TypeScript modules, and write the expanded output to a mirror directory
 * (`.macroforge/cache/` by default). Point Deno at the mirror via an
 * `imports` / `scopes` entry in `deno.json`, or via path mapping in your
 * task script.
 *
 * @example Programmatic
 * ```ts
 * import { expandFile } from '@macroforge/deno-plugin';
 *
 * const { code, hasMacros } = await expandFile('./src/forms/User.ts');
 * // Use expandProject to also write the generated modules.
 * ```
 *
 * @example CLI
 * ```sh
 * deno run -A jsr:@macroforge/deno-plugin/cli expand --root . --out .macroforge/cache
 * deno run -A jsr:@macroforge/deno-plugin/cli watch  --root .
 * ```
 *
 * @packageDocumentation
 */

import {
    expandSync,
    loadConfig,
    releaseRegistry,
    setDeclarativeRegistry,
    setTypeRegistry
} from '@macroforge/core';
import { type GeneratedModule, loadMacroConfig } from '@macroforge/shared';
import { denoModules } from './modules.ts';

/** Options for {@link expand} and {@link expandFile}. */
export interface ExpandOptions {
    /** Project root used for config discovery. Defaults to `Deno.cwd()`. */
    projectRoot?: string;
    /** Override `keepDecorators` from `macroforge.config.*`. */
    keepDecorators?: boolean;
    /**
     * Build mode passed to the engine. `dev` runs declarative macros expand-only for diagnostics.
     * Note this default is the opposite of the Vite plugin's dev-server behavior.
     * @default "prod"
     */
    buildMode?: 'dev' | 'prod';
    /** Pre-loaded type registry JSON (usually from `.macroforge/type-registry.json`). */
    typeRegistryJson?: string;
    /** Pre-loaded declarative macro registry JSON. */
    declarativeRegistryJson?: string;
    /** A type registry kept by the engine's `setTypeRegistry`; pass this or `typeRegistryJson`. */
    typeRegistryId?: number;
    /** A declarative registry kept by `setDeclarativeRegistry`; pass this or `declarativeRegistryJson`. */
    declarativeRegistryId?: number;
}

/**
 * `options` with any registry it carries as JSON kept by the engine and named
 * by id instead, so expanding many files sends each registry once. Call
 * `release` when the files are expanded.
 */
export function residentRegistries<T extends ExpandOptions>(
    options: T
): { options: T; release: () => void } {
    const ids: number[] = [];
    const resident: T = { ...options };
    if (options.typeRegistryJson !== undefined) {
        resident.typeRegistryId = setTypeRegistry(options.typeRegistryJson);
        resident.typeRegistryJson = undefined;
        ids.push(resident.typeRegistryId);
    }
    if (options.declarativeRegistryJson !== undefined) {
        resident.declarativeRegistryId = setDeclarativeRegistry(options.declarativeRegistryJson);
        resident.declarativeRegistryJson = undefined;
        ids.push(resident.declarativeRegistryId);
    }
    return {
        options: resident,
        release: () => {
            for (const id of ids) releaseRegistry(id);
        }
    };
}

/** What expanding one source produced. */
export interface ExpandResult {
    /** The post-expansion source. Equal to the input when nothing matched. */
    code: string;
    /** Re-export modules to write relative to the expanded source. */
    generatedModules: GeneratedModule[];
    /** True if derive macros emitted regions or `@buildtime` rewrote the source. */
    hasMacros: boolean;
    /** Diagnostics emitted by the engine. Errors are reported but not thrown. */
    diagnostics: Array<
        { level: string; message: string; start?: number; end?: number }
    >;
    /** Absolute paths the `@buildtime` pre-pass read; useful for watch-mode invalidation. */
    buildtimeDependencies: string[];
    /** Macro IR metadata as a JSON string, when emitted by the engine. */
    metadata?: string;
}

/**
 * Expand a single in-memory TypeScript source string.
 *
 * Looks up and parses `macroforge.config.*` from `projectRoot` (or
 * `Deno.cwd()`) on every call (the config is not cached) and forwards
 * every other concern to the Rust engine.
 */
export function expand(
    code: string,
    filepath: string,
    options: ExpandOptions = {}
): ExpandResult {
    const projectRoot = options.projectRoot ?? Deno.cwd();
    const macroConfig = loadMacroConfig(projectRoot, loadConfig);

    const result = expandSync(code, filepath, {
        keepDecorators: options.keepDecorators ?? macroConfig.keepDecorators,
        configPath: macroConfig.configPath,
        typeRegistryJson: options.typeRegistryJson,
        declarativeRegistryJson: options.declarativeRegistryJson,
        typeRegistryId: options.typeRegistryId,
        declarativeRegistryId: options.declarativeRegistryId,
        buildMode: options.buildMode ?? 'prod'
    });

    let outCode = result.code ?? code;
    // Deno executes the mirror as TypeScript and needs the actual extension,
    // whereas the core emits specifiers for the compiled JavaScript tree.
    const generatedModules: ExpandResult['generatedModules'] = result.generatedModules ?? [];
    outCode = denoModules(outCode, filepath, generatedModules);

    // The vite-plugin strips macro-only imports here so SSR doesn't load
    // native bindings. Same reasoning applies to Deno output.
    outCode = outCode.replace(/\/\*\*\s*import\s+macro[\s\S]*?\*\/\s*/gi, '');

    // For .svelte.ts modules, strip @derive JSDoc to prevent the Svelte
    // preprocessor from re-expanding macros downstream.
    if (filepath.endsWith('.svelte.ts') || filepath.endsWith('.svelte.js')) {
        outCode = outCode.replace(/\/\*\*\s*@derive\b[^*]*\*\//g, '');
    }

    const hasMacros = (result.sourceMapping?.generatedRegions?.length ?? 0) > 0 ||
        (result.buildtimeDependencies?.length ?? 0) > 0 ||
        outCode !== code;

    return {
        code: outCode,
        generatedModules,
        hasMacros,
        diagnostics: result.diagnostics ?? [],
        buildtimeDependencies: result.buildtimeDependencies ?? [],
        metadata: result.metadata
    };
}

/**
 * Read a file from disk and expand it.
 */
export async function expandFile(
    filepath: string,
    options: ExpandOptions = {}
): Promise<ExpandResult> {
    const code = await Deno.readTextFile(filepath);
    return expand(code, filepath, options);
}
