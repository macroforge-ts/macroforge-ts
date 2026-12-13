<script lang="ts">
    import CodeBlock from "$lib/components/ui/CodeBlock.svelte";
    import Alert from "$lib/components/ui/Alert.svelte";
    import { resolve } from "$app/paths";

    let { data } = $props();
</script>

<svelte:head>
    <title>CLI - Macroforge Documentation</title>
    <meta
        name="description"
        content="Command-line interface for macro expansion and TypeScript type checking."
    />
</svelte:head>

<h1>Command Line Interface</h1>

{#if data.version}
    <p class="version-badge">macroforge v{data.version}</p>
{/if}

<p class="lead">
    {data.cli?.description ||
        "The macroforge CLI provides commands for expanding macros and running type checks with macro support."}
</p>

<h2 id="installation">Installation</h2>

<p>The CLI is a Rust binary. You can install it using Cargo:</p>

<CodeBlock code="cargo install macroforge_ts" lang="bash" />

<p>Or build from source:</p>

<CodeBlock
    code={`git clone https://gitlab.com/macroforge-ts/macroforge-ts.git
cd macroforge-ts/crates
cargo install --path macroforge_ts

# The binary is installed globally`}
    lang="bash"
/>

<h2 id="commands">Commands</h2>

<p>
    Each command works on a project: the nearest directory at or above its
    target that holds a
    <code>macroforge.config.*</code>, <code>package.json</code>,
    <code>deno.json</code>
    or
    <code>deno.jsonc</code>. The target is the file or directory given to
    <code>expand</code>, otherwise the current directory. The project's state
    lives in its <code>.macroforge/</code>
    directory. <code>expand</code> on a file outside any project expands it on its
    own and writes no state; the other commands report that no project was found.
</p>

<h3 id="expand">macroforge expand</h3>

<p>Expand one TypeScript file or scan a directory tree.</p>

<CodeBlock code="macroforge expand <input> [options]" lang="bash" />

<h4>Arguments</h4>

<table>
    <thead>
        <tr>
            <th>Argument</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>&lt;input&gt;</code></td>
            <td>TypeScript or TSX file, or a directory to scan. With <code>--scan</code> the default is the current directory.</td>
        </tr>
    </tbody>
</table>

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>--out &lt;path&gt;</code></td>
            <td>Write expanded TypeScript and its companion modules. For a scan, supply an output directory.</td>
        </tr>
        <tr>
            <td><code>--types-out &lt;path&gt;</code></td>
            <td>Write declarations for the file and its companions. For a scan, supply a declaration directory.</td>
        </tr>
        <tr>
            <td><code>--print</code></td>
            <td
                >Print output to stdout even when <code>--out</code> is specified</td
            >
        </tr>
        <tr>
            <td><code>--scan</code></td>
            <td>Scan directory for TypeScript files with macros</td>
        </tr>
        <tr>
            <td><code>--emit-expanded</code></td>
            <td>With <code>--scan</code>, write debug copies such as <code>user.expanded.ts</code> beside the sources.</td>
        </tr>
        <tr>
            <td><code>--include-ignored</code></td>
            <td>Include files ignored by .gitignore when scanning</td>
        </tr>
        <tr>
            <td><code>-q, --quiet</code></td>
            <td>Suppress output when no macros are found</td>
        </tr>
    </tbody>
</table>

<h4>Examples</h4>

<p>Print the expanded file and any companion modules to stdout:</p>

<CodeBlock code="macroforge expand src/user.ts" lang="bash" />

<p>Write the files and also print the expansion:</p>

<CodeBlock
    code="macroforge expand src/user.ts --out dist/user.ts --print"
    lang="bash"
/>

<p>Expand with both runtime output and type declarations:</p>

<CodeBlock
    code="macroforge expand src/user.ts --out dist/user.ts --types-out dist/user.d.ts"
    lang="bash"
/>

<p>
    For an exported <code>User</code> interface with <code>@derive(Default)</code>,
    this writes <code>dist/user.ts</code>, <code>dist/user/index.ts</code> and
    <code>dist/user/user/index.ts</code>, plus a matching <code>.d.ts</code> for each.
    The first directory follows the output filename; the second names the derived type.
    Set <code>modules: 'none'</code> in <code>macroforge.config.ts</code> to keep
    <code>userDefaultValue()</code> without the companion files.
</p>

<Alert type="note">
    The Rust CLI runs external WebAssembly macros with Wasmtime. Expansion leaves
    TypeScript syntax in the output. Use a TypeScript compiler or bundler to produce JavaScript.
</Alert>

<h3 id="tsc">macroforge tsc</h3>

<p>
    Runs TypeScript type checking with macro expansion. This wraps <code
        >tsc --noEmit</code
    > and expands macros before type checking, so your generated methods are properly
    type-checked.
</p>

<CodeBlock code="macroforge tsc [options]" lang="bash" />

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>-p, --project &lt;path&gt;</code></td>
            <td
                >Path to <code>tsconfig.json</code> (defaults to
                <code>tsconfig.json</code> in current directory)</td
            >
        </tr>
    </tbody>
</table>

<h4>Examples</h4>

<p>Type check with default tsconfig.json:</p>

<CodeBlock code="macroforge tsc" lang="bash" />

<p>Type check with a specific config:</p>

<CodeBlock code="macroforge tsc -p tsconfig.build.json" lang="bash" />

<p>
    The check runs your project's own <code>typescript</code> package, version 5 or 6, with
    your <code>tsconfig.json</code> as written. That includes
    <code>libReplacement</code>: the code the built-in derives generate is tested against
    TypeScript's standard library and against a stricter replacement with no
    <code>any</code> in a value position.
</p>

<h3 id="svelte-check">macroforge svelte-check</h3>

<p>
    Runs <code>svelte-check</code> with macro expansion, so Svelte components using
    macros are properly type-checked.
</p>

<CodeBlock code="macroforge svelte-check [options]" lang="bash" />

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>--workspace &lt;path&gt;</code></td>
            <td>Workspace directory (defaults to current directory)</td>
        </tr>
        <tr>
            <td><code>--tsconfig &lt;path&gt;</code></td>
            <td>Path to <code>tsconfig.json</code></td>
        </tr>
        <tr>
            <td><code>--output &lt;format&gt;</code></td>
            <td
                >Output format: <code>human</code>, <code>human-verbose</code>,
                <code>machine</code>, <code>machine-verbose</code></td
            >
        </tr>
        <tr>
            <td><code>--fail-on-warnings</code></td>
            <td>Exit with error on warnings (not just errors)</td>
        </tr>
    </tbody>
</table>

<h3 id="svelte-package">macroforge svelte-package</h3>

<p>
    Runs <code>svelte-package</code> with macro expansion, so a published Svelte library
    ships fully expanded source and type declarations.
</p>

<CodeBlock code="macroforge svelte-package [options]" lang="bash" />

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>-i, --input &lt;path&gt;</code></td>
            <td>Source directory (defaults to <code>src/lib</code>)</td>
        </tr>
        <tr>
            <td><code>-o, --output &lt;path&gt;</code></td>
            <td>Output directory (defaults to <code>dist</code>)</td>
        </tr>
        <tr>
            <td><code>--tsconfig &lt;path&gt;</code></td>
            <td>Path to <code>tsconfig.json</code></td>
        </tr>
        <tr>
            <td><code>--no-types</code></td>
            <td>Skip generating type declarations</td>
        </tr>
        <tr>
            <td><code>--full-rebuild</code></td>
            <td>Ignore the previous build and repackage everything</td>
        </tr>
    </tbody>
</table>

<h4>Incremental builds</h4>

<p>
    Packaging is incremental. Each run records what it consumed and produced
    under
    <code>.macroforge/svelte-package/</code>, and a run whose inputs all match
    the previous one exits without repackaging. When a rebuild is needed, only
    the files that changed are re-expanded. The rest keep the expanded output
    from last time.
</p>

<p>
    A file that differs only in formatting (trailing whitespace, runs of blank
    lines) does not count as a change. Note that <code>.ts</code> is transpiled
    on the way into the package so its layout is discarded anyway, but
    <code>.svelte</code>
    and <code>.js</code> are copied through verbatim: a formatting-only edit to
    those will not reach the package until the next real change or a
    <code>--full-rebuild</code>.
</p>

<p>Any of these forces a full rebuild on its own:</p>

<ul>
    <li>
        a changed macroforge version, <code>macroforge.config.*</code>, or
        external macro binary
    </li>
    <li>
        a changed <code>svelte.config.*</code>, <code>package.json</code>, or
        tsconfig
    </li>
    <li>
        a changed <code>@sveltejs/package</code>, <code>macroforge</code>, or
        <code>@macroforge/svelte-preprocessor</code> version
    </li>
    <li>different command-line options</li>
    <li>a changed project source outside the input directory</li>
    <li>
        an output directory that was deleted or modified behind the CLI's back
    </li>
</ul>

<p>
    A locally rebuilt linked package whose version did not change is the one
    thing this cannot see; <code>--full-rebuild</code> is the escape hatch.
    <code>macroforge refresh</code> also discards the build state along with the expansion
    cache.
</p>

<p>
    Expansion failures fail the build. A module that cannot be expanded has no
    correct packaged form, and shipping its unexpanded source publishes a
    library whose generated runtime is silently missing.
</p>

<h3 id="watch">macroforge watch</h3>

<p>
    Watches source files and maintains the macro expansion cache, keeping it up
    to date as files change.
</p>

<CodeBlock code="macroforge watch [root] [options]" lang="bash" />

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>--debounce-ms &lt;ms&gt;</code></td>
            <td>Debounce interval in milliseconds (default: 100)</td>
        </tr>
    </tbody>
</table>

<h3 id="cache">macroforge cache</h3>

<p>
    Builds the <code>.macroforge/cache</code> directory once for all source files.
    Useful for CI or pre-build steps. A file whose expansion fails is reported and left out of
    the cache, so a plugin reading the cache expands it and reports the same errors, and the
    command exits with an error. <code>macroforge refresh</code> does the same.
</p>

<CodeBlock code="macroforge cache [root] [options]" lang="bash" />

<h3 id="refresh">macroforge refresh</h3>

<p>Deletes and rebuilds the macro cache from scratch.</p>

<CodeBlock code="macroforge refresh [root] [options]" lang="bash" />

<h3 id="init">macroforge init</h3>

<p>
    Declares <code>#macroforge/config</code> in the project's <code>package.json</code>, or its
    <code>deno.json</code> when there is no <code>package.json</code>. Generated code imports
    foreign-type handlers from that specifier. See
    <a href={resolve('/docs/endec/foreign-types/expanded-config')}>Expanded Config</a>.
</p>

<CodeBlock code="macroforge init [root]" lang="bash" />

<h3 id="sync">macroforge sync</h3>

<p>
    Writes the generated files a type check reads, without expanding anything: the type and
    declarative registries under <code>.macroforge/</code> and the expanded config under
    <code>.macroforge/config/</code>. Run it before <code>tsc</code> or <code>svelte-check</code> in
    CI, as a SvelteKit project runs <code>svelte-kit sync</code>.
</p>

<CodeBlock code="macroforge sync [root]" lang="bash" />

<h3 id="build">macroforge build</h3>

<p>
    Builds a macro crate to WebAssembly with <code>wasm-bindgen</code> and
    post-processes the output to add <code>$</code>-prefixed re-exports for
    function-like (Call) macros. Used when distributing your own macro packages.
</p>

<CodeBlock code="macroforge build [crate_dir] [options]" lang="bash" />

<p>Steps:</p>

<ol>
    <li><code>cargo build --release --target wasm32-unknown-unknown</code></li>
    <li>
        Runs <code>wasm-bindgen --target nodejs</code> into <code>pkg/</code>
        (or the directory given via <code>-o</code>)
    </li>
    <li>
        Parses the generated <code>.d.ts</code> to discover Call macros and
        appends <code>export &#123; state as $state &#125;</code>-style aliases
        so consumers can import both forms.
    </li>
</ol>

<h4>Options</h4>

<table>
    <thead>
        <tr>
            <th>Option</th>
            <th>Description</th>
        </tr>
    </thead>
    <tbody>
        <tr>
            <td><code>[crate_dir]</code></td>
            <td>Path to the macro crate (defaults to <code>.</code>)</td>
        </tr>
        <tr>
            <td><code>-o, --out &lt;out&gt;</code></td>
            <td
                >Output directory for the WASM package (defaults to
                <code>&lt;crate_dir&gt;/pkg</code>)</td
            >
        </tr>
    </tbody>
</table>

<h4>Examples</h4>

<CodeBlock
    code={`# Build the current macro crate
macroforge build

# Build a specific crate into a custom directory
macroforge build ./packages/my-macros -o dist/wasm`}
    lang="bash"
/>

<h2 id="output-format">Output Format</h2>

<h3>Expanded Code</h3>

<p>When expanding a file like this:</p>

<CodeBlock
    code={`/** @derive(Debug) */
class User {
  name: string;
  age: number;

  constructor(name: string, age: number) {
    this.name = name;
    this.age = age;
  }
}`}
    lang="typescript"
/>

<p>The CLI adds a static method to <code>User</code> and exports a standalone function.
    You can call either one in the same file:</p>

<CodeBlock
    code={`const user = new User("Lee", 28);
console.log(User.toString(user));
console.log(userToString(user));`}
    lang="typescript"
/>

<h3>Diagnostics</h3>

<p>Errors and warnings are printed to stderr in a readable format:</p>

<CodeBlock
    code={`[macroforge] error at src/user.ts:5:1: Unknown derive macro: InvalidMacro
[macroforge] warning at src/user.ts:10:3: Field 'unused' is never used`}
    lang="text"
/>

<h2 id="use-cases">Use Cases</h2>

<h3>CI/CD Type Checking</h3>

<p>
    Use <code>macroforge tsc</code> in your CI pipeline to type-check with macro expansion:
</p>

<CodeBlock
    code={`{
  "scripts": {
    "typecheck": "macroforge tsc"
  }
}`}
    lang="json"
/>

<h3>Debugging Macro Output</h3>

<p>
    Use <code>macroforge expand</code> to inspect what code your macros generate:
</p>

<CodeBlock
    code="macroforge expand src/models/user.ts --print | less"
    lang="bash"
/>

<h3>Build Pipeline</h3>

<p>Preserve the directory structure under <code>src</code> and write the expanded
    sources and declarations to separate trees:</p>

<CodeBlock
    code="macroforge expand --scan src --out expanded --types-out types"
    lang="bash"
/>

<style>
    .version-badge {
        display: inline-block;
        background: var(--color-primary);
        color: white;
        padding: 0.25rem 0.75rem;
        border-radius: 9999px;
        font-size: 0.75rem;
        font-weight: 500;
        margin-bottom: 1rem;
    }
</style>
