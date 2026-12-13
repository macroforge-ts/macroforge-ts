<script lang="ts">
	import CodeBlock from '$lib/components/ui/CodeBlock.svelte';
	import Alert from '$lib/components/ui/Alert.svelte';

	// API data injected from doc comments at build time
	let { data } = $props();
</script>

<svelte:head>
	<title>expandSync() - Macroforge Documentation</title>
	<meta name="description" content="API reference for the expandSync function." />
</svelte:head>

<h1>expandSync()</h1>

{#if data.version}
	<p class="version-badge">macroforge v{data.version}</p>
{/if}

<p class="lead">
	{data.api.expand_sync?.description || 'Expands macros in TypeScript code synchronously and returns the transformed output.'}
</p>

<h2 id="signature">Signature</h2>

<CodeBlock code={`function expandSync(
  code: string,
  filepath: string,
  options?: ExpandOptions
): ExpandResult`} lang="typescript" />

<h2 id="parameters">Parameters</h2>

<table>
	<thead>
		<tr>
			<th>Parameter</th>
			<th>Type</th>
			<th>Description</th>
		</tr>
	</thead>
	<tbody>
		<tr>
			<td><code>code</code></td>
			<td><code>string</code></td>
			<td>TypeScript source code to transform</td>
		</tr>
		<tr>
			<td><code>filepath</code></td>
			<td><code>string</code></td>
			<td>Source path used for diagnostics and companion module paths</td>
		</tr>
		<tr>
			<td><code>options</code></td>
			<td><code>ExpandOptions</code></td>
			<td>Optional configuration</td>
		</tr>
	</tbody>
</table>

<h2 id="expand-options">ExpandOptions</h2>

<CodeBlock code={`interface ExpandOptions {
  // Keep @derive decorators in output (default: false)
  keepDecorators?: boolean;

  // External decorator module packages to load
  externalDecoratorModules?: Array<string>;

  // Path to a previously loaded config file
  configPath?: string;

  // JSON string of project-wide type registry for cross-file awareness
  typeRegistryJson?: string;

  // JSON string of the project-wide declarative macro registry, produced by
  // scanProjectSync(). Required for cross-file "import macro" JSDoc resolution.
  declarativeRegistryJson?: string;

  // Registry handles from setTypeRegistry and setDeclarativeRegistry.
  // For each registry, pass its ID or its JSON, never both.
  typeRegistryId?: number;
  declarativeRegistryId?: number;

  // "dev" | "prod" (default: "dev"). Controls declarative macro emission:
  // prod enables reverse monomorphization, dev expands inline.
  buildMode?: string;

  // Set to false to skip serializing class metadata.
  emitMetadata?: boolean;
}`} lang="typescript" />

<h2 id="expand-result">ExpandResult</h2>

<CodeBlock code={`interface ExpandResult {
  // Transformed TypeScript code
  code: string;

  // ES modules to emit relative to the transformed file's directory
  generatedModules: Array<{ path: string; code: string }>;

  // Generated type declarations (.d.ts content)
  types?: string;

  // Macro expansion metadata (JSON string)
  metadata?: string;

  // Warnings and errors from macro expansion
  diagnostics: MacroDiagnostic[];

  // Position mapping data for source maps
  sourceMapping?: SourceMappingResult;

  // Files read at build time via the buildtime API. Use these to invalidate
  // caches / trigger rebuilds when a dependency changes.
  buildtimeDependencies: string[];
}`} lang="typescript" />

<h2 id="macro-diagnostic">MacroDiagnostic</h2>

<CodeBlock code={`interface MacroDiagnostic {
  level: string;    // "error", "warning", or "info"
  message: string;
  start?: number;   // Start position in source
  end?: number;     // End position in source
}`} lang="typescript" />

<h2 id="example">Example: expanding an interface</h2>

<p>
	An integration that writes only <code>result.code</code> leaves imports unresolved.
	Write each <code>generatedModules</code> entry relative to the directory containing
	the expanded file, or register it at that path in your bundler's virtual file system.
	For separate declarations, use the same re-exports with <code>.d.ts</code> filenames.
</p>

<CodeBlock code={`import { expandSync } from "@macroforge/core";

const sourceCode = \`
/** @derive(Clone) */
export interface User {
  name: string;
}
\`;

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
  console.log(\`[\${diag.level}] \${diag.message}\`);
}`} lang="typescript" />

<p>
	By default, <code>models/user/index.ts</code> exports <code>clone</code> and the
	type <code>Type</code>. The directory index <code>models/index.ts</code> re-exports
	<code>User</code>. With <code>modules: 'none'</code> in the loaded config,
	<code>generatedModules</code> is empty and <code>models.ts</code> exports <code>userClone</code>.
</p>

<h2 id="error-handling">Error Handling</h2>

<p>
	Check <code>diagnostics</code> for errors reported by macros before writing output.
	The call can also throw, for example if <code>configPath</code> names a config
	that you have not loaded with <code>loadConfig</code>.
</p>

<CodeBlock code={`const result = expandSync(invalidCode, "file.ts", {});

for (const diag of result.diagnostics) {
  if (diag.level === "error") {
    console.error(\`Error at \${diag.start}: \${diag.message}\`);
  }
}`} lang="typescript" />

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
