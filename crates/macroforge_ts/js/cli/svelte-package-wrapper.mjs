/**
 * svelte-package wrapper: spawned by the CLI's `run_svelte_package_wrapper`.
 *
 * Macro expansion has already happened by the time this runs. The CLI expands
 * the changed TypeScript modules in parallel, up front, into a tree
 * under `.macroforge/svelte-package/expanded/`; this script's only job is to
 * make @sveltejs/package read that tree instead of the raw sources, so the
 * published package ships the generated derive runtime and correct `.d.ts`.
 *
 * Three paths are covered, each routed through `globalThis.__macroforgeExpanded`:
 *   - JS emit: svelte-package reads source via `import * as fs from 'node:fs'`.
 *     A resolve hook registered with `registerHooks` redirects `node:fs` to a
 *     shim whose `readFileSync` calls us.
 *   - Copies: the `.tsx`, `.mts` and `.cts` modules it does not compile are
 *     copied through the shim's `copyFileSync`, which writes the expanded source.
 *   - .d.ts emit: svelte2tsx reads `.ts` sources through `ts.sys.readFile`,
 *     which we monkeypatch directly (a writable property on the ts.sys object).
 *
 * The same shim shows the packager the project manifest without its
 * `#macroforge/config` import (see `globalThis.__macroforgeManifest` below).
 *
 * The packager still runs against the *real* input directory. Redirecting the
 * bytes rather than the path keeps `$lib` alias resolution and `.d.ts.map`
 * sources (both computed relative to the input dir) pointing at the actual
 * sources, which packaging from a scratch directory would silently break.
 *
 * Arguments (forwarded to svelte-package): --input, --output, --tsconfig, --no-types
 * Environment:
 *   MACROFORGE_PACKAGE_INPUT     absolute input directory
 *   MACROFORGE_PACKAGE_EXPANDED  absolute expanded tree
 *   MACROFORGE_PACKAGE_ENTRIES   JSON of expanded paths and their companion files
 *
 * Also supports `--macroforge-resolve-config`, which reports the options the
 * packager would run with and exits. `input` and `extensions` come from
 * `svelte.config.js`, so only Node can answer them, and the CLI needs both
 * before it can decide whether a build is necessary at all.
 */
import { createRequire, registerHooks } from 'node:module';
import { pathToFileURL } from 'node:url';
import path from 'node:path';
import { generatedFiles, loadProjectTypeScript } from './wrapper-common.mjs';

const cwdRequire = createRequire(process.cwd() + '/package.json');
const fsReal = cwdRequire('fs');

/** Resolve a file inside the installed @sveltejs/package, whose exports map hides its internals. */
function sveltePackageFile(relative) {
    const pkgJsonPath = cwdRequire.resolve('@sveltejs/package/package.json');
    return path.join(path.dirname(pkgJsonPath), relative);
}

function missingSveltePackage() {
    console.error('[macroforge] error: @sveltejs/package is not installed in this project');
    console.error('[macroforge] install it with: npm install --save-dev @sveltejs/package');
    process.exit(1);
}

const argv = process.argv.slice(2);

// --- Config probe -----------------------------------------------------------
// Answers only what requires evaluating svelte.config.js. Everything else the
// CLI already knows, so keeping this narrow keeps it cheap: the CLI caches the
// answer and re-runs the probe only when its inputs change.
if (argv.includes('--macroforge-resolve-config')) {
    const flag = (name) => {
        const index = argv.indexOf(name);
        return index !== -1 && index + 1 < argv.length ? argv[index + 1] : undefined;
    };

    let configFile;
    try {
        configFile = sveltePackageFile('src/config.js');
    } catch {
        missingSveltePackage();
    }

    const { load_config } = await import(pathToFileURL(configFile).href);
    const config = await load_config();

    // Same precedence as svelte-package's own CLI (src/cli.js).
    const input = flag('--input') ?? config.kit?.files?.lib ?? 'src/lib';

    process.stdout.write(
        JSON.stringify({
            input: path.resolve(process.cwd(), input),
            extensions: config.extensions ?? ['.svelte']
        })
    );
    process.exit(0);
}

// --- Read redirection -------------------------------------------------------
const ts = loadProjectTypeScript();

const inputDir = process.env.MACROFORGE_PACKAGE_INPUT;
const expandedDir = process.env.MACROFORGE_PACKAGE_EXPANDED;

/** Paths (relative to the input dir) that have an expanded artifact. */
const entries = new Set();
const generated = generatedFiles(ts.sys);
const declarationPath = (file) => file.replace(/\.([cm]?ts)$/, '.d.$1');
if (process.env.MACROFORGE_PACKAGE_ENTRIES) {
    try {
        const listed = JSON.parse(
            fsReal.readFileSync(process.env.MACROFORGE_PACKAGE_ENTRIES, 'utf8')
        );
        for (const entry of listed.entries) entries.add(entry);
        for (const [rel, modules] of Object.entries(listed.generatedModules)) {
            generated.register(path.resolve(inputDir, rel), modules);
        }
        for (const file of generated.files.keys()) {
            if (fsReal.existsSync(declarationPath(file))) {
                throw new Error(`Generated declaration conflicts with ${declarationPath(file)}`);
            }
        }
    } catch (e) {
        console.error(`[macroforge] error: could not read the expanded file list: ${e.message}`);
        process.exit(1);
    }
}

/** The path relative to the input directory, or null if it lies outside it. */
function relativeToInput(filePath) {
    if (typeof filePath !== 'string' || !inputDir) return null;
    const rel = path.relative(inputDir, path.resolve(filePath));
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return null;
    return rel.split(path.sep).join('/');
}

/** Entries actually served, so a silent path mismatch can be caught at exit. */
const served = new Set();

/**
 * Serves an expanded module in place of its source.
 *
 * A listed entry that cannot be read is fatal rather than a fall-through to the
 * raw source: passing the unexpanded module through is what publishes a library
 * whose generated runtime is missing, and that failure is invisible until
 * someone imports the package.
 */
globalThis.__macroforgeExpanded = function (filePath) {
    const rel = relativeToInput(filePath);
    if (rel === null || !entries.has(rel)) return undefined;

    const expandedPath = path.join(expandedDir, rel);
    let expanded;
    try {
        expanded = fsReal.readFileSync(expandedPath, 'utf8');
    } catch (e) {
        throw new Error(
            `[macroforge] expanded source for ${rel} is missing or unreadable ` +
                `(${expandedPath}): ${e.message}. Re-run with --full-rebuild.`
        );
    }
    served.add(rel);
    return expanded;
};

/** The import that names the expanded config, as the generated code writes it. */
const CONFIG_SPECIFIER = '#macroforge/config';
const manifestPath = path.resolve(process.cwd(), 'package.json');

/**
 * Serves the project manifest without its `#macroforge/config` import.
 *
 * The packager rewrites each `#` import the manifest maps into a path relative
 * to the source file in the input tree, which is wrong once the file lands in
 * the output and its target lies outside both. The CLI ships the expanded
 * config into the output itself and points every import of the specifier at
 * the copy (`package_config.rs`), so the packager must leave it alone.
 * TypeScript reads the real manifest through `ts.sys`, so `.d.ts` emit still
 * resolves the handlers.
 */
globalThis.__macroforgeManifest = function (filePath) {
    if (typeof filePath !== 'string' || path.resolve(filePath) !== manifestPath) return undefined;
    const manifest = JSON.parse(fsReal.readFileSync(manifestPath, 'utf8'));
    if (manifest.imports === undefined || !(CONFIG_SPECIFIER in manifest.imports)) {
        return undefined;
    }
    delete manifest.imports[CONFIG_SPECIFIER];
    return JSON.stringify(manifest);
};

// Every module the CLI expanded is read or copied at least once by the packager,
// so one that was never served means the redirect never matched its path, and
// the package being written right now contains its raw source. Failing here is
// what keeps that from being discovered by whoever installs the published library.
process.on('exit', () => {
    // The packager walks the real source tree. Emit the virtual re-export
    // modules into its staging tree before the CLI publishes it.
    if (!process.exitCode) {
        const output = argv[argv.indexOf('--output') + 1];
        for (const [file, { owner, code }] of generated.files) {
            const rel = relativeToInput(file);
            if (!rel) throw new Error(`Invalid generated module path: ${file}`);
            const target = path.join(output, rel);
            fsReal.mkdirSync(path.dirname(target), { recursive: true });
            // Only .ts owners are transpiled. In particular, an uncompiled
            // .cts file must never get an ESM re-export written as .cjs.
            if (owner.endsWith('.ts')) {
                const runtime = ts.transpileModule(code, {
                    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ESNext }
                });
                fsReal.writeFileSync(target.replace(/\.ts$/, '.js'), runtime.outputText, { flag: 'wx' });
            } else {
                fsReal.writeFileSync(target, code, { flag: 'wx' });
            }
            // svelte2tsx emits declarations for imports reached from an
            // owner, but an unreferenced directory index is outside its graph.
            if (!argv.includes('--no-types') && !fsReal.existsSync(declarationPath(target))) {
                fsReal.writeFileSync(declarationPath(target), code, { flag: 'wx' });
            }
        }
    }
    const missed = [...entries].filter((rel) => !served.has(rel));
    if (missed.length === 0) return;

    console.error(
        `[macroforge] error: ${missed.length} expanded module(s) were never read by ` +
            `the packager, so the output would ship unexpanded source:`
    );
    for (const rel of missed) console.error(`  ${rel}`);
    console.error(`[macroforge] input directory: ${inputDir}`);
    process.exitCode = process.exitCode || 1;
});

// .d.ts side: svelte2tsx's emitDts reads .ts sources through ts.sys.readFile.
const origTsRead = ts.sys.readFile.bind(ts.sys);
ts.sys.readFile = (filePath, encoding) =>
    globalThis.__macroforgeExpanded(filePath) ?? origTsRead(filePath, encoding);

// JS side: redirect node:fs to the shim before svelte-package loads. Its
// `import * as fs from 'node:fs'` namespace cannot be patched in place; the
// shim's own `node:fs` import passes through to the real module.
const fsShim = new URL('./svelte-package-fs-shim.mjs', import.meta.url).href;
registerHooks({
    resolve(specifier, context, nextResolve) {
        if ((specifier === 'node:fs' || specifier === 'fs') && context.parentURL !== fsShim) {
            return { url: fsShim, shortCircuit: true };
        }
        return nextResolve(specifier, context);
    }
});

// Hand off to svelte-package's own CLI (reuses its arg parsing / build pipeline).
process.argv = [process.argv[0], 'svelte-package', ...argv];

let binPath;
try {
    binPath = sveltePackageFile('svelte-package.js');
} catch {
    missingSveltePackage();
}

await import(pathToFileURL(binPath).href);
