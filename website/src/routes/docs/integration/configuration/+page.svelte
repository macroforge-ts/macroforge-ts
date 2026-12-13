<script lang="ts">
	import { resolve } from '$app/paths';
	import CodeBlock from '$lib/components/ui/CodeBlock.svelte';
	import Alert from '$lib/components/ui/Alert.svelte';
</script>

<svelte:head>
	<title>Configuration - Macroforge Documentation</title>
	<meta name="description" content="Configure Macroforge with macroforge.config.ts." />
</svelte:head>

<h1>Configuration</h1>

<p class="lead">
	Macroforge can be configured with a <code>macroforge.config.ts</code> (or <code>.js</code>) file in your project root.
</p>

<h2 id="config-file">Configuration File</h2>

<p>
	Macroforge searches for config files in the following order, walking up from the input file's directory:
</p>

<ul>
	<li><code>macroforge.config.ts</code></li>
	<li><code>macroforge.config.mts</code></li>
	<li><code>macroforge.config.js</code></li>
	<li><code>macroforge.config.mjs</code></li>
	<li><code>macroforge.config.cjs</code></li>
</ul>

<p>Create a <code>macroforge.config.ts</code> file:</p>

<CodeBlock code={`export default {
  modules: { style: 'type-under' },
};`} lang="typescript" filename="macroforge.config.ts" />

<h2 id="sharing">Sharing a Base Config</h2>

<p>
	The config is read statically, never run, and the reader follows what a config inherits.
	Name a base with <code>extends</code>, a path or an array of them with later ones winning:
</p>

<CodeBlock code={`export default {
  extends: "../../macroforge.base.ts",
  foreignTypes: {
    "Option.Option": { from: ["effect"] },
  },
};`} lang="typescript" filename="apps/web/macroforge.config.ts" />

<p>
	Fields the config sets replace the base's, except <code>foreignTypes</code>, which merge by
	type name: an entry the config names again replaces the base's, and the rest are added.
</p>

<p>
	A config can also export, spread or wrap a config it imports, with JavaScript's spread
	semantics, so a field set after a spread replaces the spread one:
</p>

<CodeBlock code={`import base from "@acme/macroforge-config";

export default defineConfig({
  ...base,
  keepDecorators: true,
  foreignTypes: { ...base.foreignTypes, "Option.Option": { from: ["effect"] } },
});`} lang="typescript" filename="macroforge.config.ts" />

<p>
	Relative specifiers resolve against the importing file, and package specifiers from the
	nearest <code>node_modules</code>, honouring its <code>exports</code> and <code>main</code>.
	A reference the reader cannot follow, such as a config a function builds, is an error rather
	than an empty config. Editing a base config reaches every config built on it.
</p>

<h2 id="options">Options Reference</h2>

<h3>keepDecorators</h3>

<table>
	<tbody>
		<tr>
			<td>Type</td>
			<td><code>boolean</code></td>
		</tr>
		<tr>
			<td>Default</td>
			<td><code>false</code></td>
		</tr>
	</tbody>
</table>

<p>
	Whether to preserve <code>@derive</code> decorators in the output code after macro expansion.
	When <code>false</code>, decorators are removed after expansion since they serve only as build-time directives. When <code>true</code>, decorators are kept in the output, which can be useful for debugging or when using runtime reflection.
</p>

<h3>modules</h3>

<p>
	Derived interfaces and type aliases get ES modules. With <code>style: 'class-like'</code>
	(the default), an import like <code>UserProfile</code> names both the type and its helpers.
	With <code>style: 'type-under'</code>, annotate values with <code>UserProfile.Type</code>.
	Both styles expose the original prefixed functions and the short names below.
</p>

<CodeBlock code={`import { UserProfile } from './models.js';
const user: UserProfile.Type = UserProfile.defaultValue();
const copy = UserProfile.clone(user);

// Direct import of the generated module:
import * as Profile from './models/user-profile/index.js';
const another: Profile.Type = Profile.clone(copy);`} lang="typescript" />

<p>
	For <code>models.ts</code>, <code>folderCase: 'kebab-case'</code> (default) writes
	<code>models/user-profile/index.ts</code>. Use <code>'PascalCase'</code> for
	<code>models/UserProfile/index.ts</code>. A directory index re-exports the public groups.
	For bundlers such as esbuild that retain every helper through a namespace re-export,
	import the type module directly or use <code>userProfileClone</code>.
	When calling <code>expandSync</code> yourself, emit each <code>generatedModules</code>
	entry's <code>code</code> at its <code>path</code> relative to the expanded file's directory.
</p>

<p>
	Set <code>modules: 'none'</code> to use only standalone functions such as
	<code>userProfileClone(user)</code>. Macroforge skips companion files, directory indexes,
	enum helper namespaces and local helper objects in Svelte scripts. Class methods are unaffected.
</p>

<CodeBlock code={`export default {
  modules: 'none',
};`} lang="typescript" filename="macroforge.config.ts" />

<p>
	<code>generateConvenienceConst</code> is deprecated. Replace <code>false</code> with
	<code>modules: 'none'</code> or remove <code>true</code> to use the defaults.
</p>

<h3>foreignTypes</h3>

<table>
	<tbody>
		<tr>
			<td>Type</td>
			<td><code>Record&lt;string, ForeignTypeHandler&gt;</code></td>
		</tr>
	</tbody>
</table>

<p>
	Configuration files can define foreign type handlers for external types like Effect's <code>DateTime</code>. When a matching type is found during expansion, the configured handlers are used automatically.
</p>

<CodeBlock code={`// macroforge.config.ts
import { DateTime } from "effect";
export default {
  foreignTypes: {
    "DateTime.DateTime": {
      from: ["effect"],
      aliases: [
        { name: "DateTime", from: "effect/DateTime" }
      ],
      encode: (v) => DateTime.formatIso(v),
      decode: (raw) => DateTime.unsafeFromDate(new Date(raw)),
      default: () => DateTime.unsafeNow(),
      // Raw input a union's decoder takes for this type
      hasShape: (v) => DateTime.isDateTime(v) || typeof v === "string",
      // A live value a union's encoder takes for this type
      is: (v) => DateTime.isDateTime(v)
    }
  }
};`} lang="typescript" filename="macroforge.config.ts" />

<p>
  Each foreign type handler supports the following properties:
</p>

<ul>
  <li><code>from</code>: Array of module paths this type can be imported from.</li>
  <li><code>encode</code>: Function <code>(value) => unknown</code> for encoding.</li>
  <li><code>decode</code>: Function <code>(raw) => T</code> for decoding.</li>
  <li><code>default</code>: Function <code>() => T</code> for default value generation.</li>
  <li><code>hasShape</code>: Function <code>(raw) => boolean</code>: whether raw input could be this type, so a union's decoder tells it from the other members.</li>
  <li><code>is</code>: Function <code>(value) => value is T</code>: whether a value is this type, so a union's encoder tells it from the other members.</li>
  <li><code>clone</code>, <code>toString</code>, <code>equals</code>, <code>hashCode</code>, <code>partialCompare</code>, <code>compare</code>: what <code>Clone</code>, <code>Debug</code>, <code>PartialEq</code>, <code>Hash</code>, <code>PartialOrd</code> and <code>Ord</code> call on a field of this type. A derive that needs one the type does not configure fails to expand. See <a href={resolve('/docs/endec/foreign-types')}>Foreign Types</a>.</li>
  <li><code>aliases</code>: Array of <code>&#123; name: string, from: string &#125;</code> objects for alternative type-package pairs.</li>
</ul>

<h3>vite</h3>

<table>
	<tbody>
		<tr>
			<td>Type</td>
			<td><code>VitePluginConfig</code></td>
		</tr>
	</tbody>
</table>

<p>
	These options configure the <code>@macroforge/vite-plugin</code> behavior.
</p>

<CodeBlock code={`// macroforge.config.ts
export default {
  vite: {
    // Whether to generate .d.ts type definition files from expanded code
    generateTypes: true,
    typesOutputDir: ".macroforge/types",

    // Whether to emit macro IR metadata as JSON files
    emitMetadata: true,
    metadataOutputDir: ".macroforge/meta",

    // Enable disk-based expansion cache in dev mode (vite dev)
    devCache: true
  }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>generateTypes</code>: Whether to generate <code>.d.ts</code> type definition files from expanded code (default: <code>true</code>).</li>
  <li><code>typesOutputDir</code>: Output directory for generated type definitions, relative to project root (default: <code>".macroforge/types"</code>).</li>
  <li><code>emitMetadata</code>: Whether to emit macro IR metadata as JSON files (default: <code>true</code>).</li>
  <li><code>metadataOutputDir</code>: Output directory for metadata JSON files, relative to project root (default: <code>".macroforge/meta"</code>).</li>
  <li><code>devCache</code>: Enable disk-based expansion cache in dev mode (<code>vite dev</code>) (default: <code>true</code>).</li>
</ul>

<h3>cfg</h3>

<p>
	Build flags consumed by the <code>@cfg</code> attribute macro. See
	<a href={resolve('/docs/attributes')}>Attribute Macros</a> for the annotation syntax.
</p>

<CodeBlock code={`export default {
  cfg: {
    features: ["beta", "experimental"],
    target: "node",
    debugAssertions: false,
    custom: { tier: "pro" }
  }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>features</code>: Active feature flags; <code>@cfg(&lbrace; feature: "beta" &rbrace;)</code> passes when the value is a member (default: <code>[]</code>).</li>
  <li><code>target</code>: Matched exactly against <code>@cfg(&lbrace; target: … &rbrace;)</code> (default: unset).</li>
  <li><code>debugAssertions</code>: Boolean matched against <code>@cfg(&lbrace; debugAssertions: … &rbrace;)</code> (default: <code>false</code>).</li>
  <li><code>custom</code>: Arbitrary keys matched exactly by any other annotation key (default: <code>&lbrace;&rbrace;</code>).</li>
</ul>

<h3>deprecated</h3>

<p>Behavior of the <code>@deprecated</code> attribute macro.</p>

<CodeBlock code={`export default {
  deprecated: {
    runtimeWarn: true,
    failOnUse: false
  }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>failOnUse</code>: Promote use of a deprecated symbol from an editor hint to a hard expansion error (default: <code>false</code>).</li>
  <li><code>runtimeWarn</code>: Reserved. Defaults to <code>true</code> but currently has no effect: no runtime warning is injected.</li>
</ul>

<h3>mustUse</h3>

<p>Behavior of the <code>@mustUse</code> attribute macro.</p>

<CodeBlock code={`export default {
  mustUse: { mode: "lint" }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>mode</code>: Currently only <code>"lint"</code> is recognised, which emits a diagnostic when a return value is discarded (default: <code>"lint"</code>).</li>
</ul>

<h3>nonExhaustive</h3>

<p>Behavior of the <code>@nonExhaustive</code> attribute macro.</p>

<CodeBlock code={`export default {
  nonExhaustive: { brand: "__nonExhaustive" }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>brand</code>: Property name used in the branding intersection. Keep it stable across a project (default: <code>"__nonExhaustive"</code>).</li>
</ul>

<h3>buildtime</h3>

<p>
	Sandbox settings for <code>@buildtime</code> evaluation. See
	<a href={resolve('/docs/buildtime')}>Buildtime Evaluation</a> for the API.
</p>

<CodeBlock code={`export default {
  buildtime: {
    capabilities: {
      timeout: 5000,
      maxHeap: 256,
      filesystem: { read: ["src/**"] },
      env: ["NODE_ENV"]
    },
    flags: { CHANNEL: "beta" }
  }
};`} lang="typescript" filename="macroforge.config.ts" />

<ul>
  <li><code>capabilities.timeout</code>: Evaluation budget in milliseconds, enforced (default: <code>5000</code>).</li>
  <li><code>capabilities.maxHeap</code>: Heap ceiling in MiB. Advisory: not currently enforced (default: <code>256</code>).</li>
  <li><code>capabilities.filesystem.read</code>: Globs readable via <code>buildtime.fs</code> (default: <code>["**"]</code>).</li>
  <li><code>capabilities.env</code>: Environment variable names exposed as <code>buildtime.env.NAME</code>. Deny-by-default (default: <code>[]</code>).</li>
  <li><code>flags</code>: Values returned by <code>buildtime.flags.has()</code> / <code>.get()</code> (default: <code>&lbrace;&rbrace;</code>).</li>
</ul>

<p>
	Capability keys may also be written flat (<code>buildtime.timeout</code>); the nested
	form is canonical because it matches the path sandbox diagnostics point at.
	Build-time code can never write files or reach the network, so
	<code>filesystem.write</code> and <code>network</code> are rejected.
</p>
