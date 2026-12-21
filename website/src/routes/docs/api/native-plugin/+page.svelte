<script lang="ts">
	import { resolve } from '$app/paths';
	import CodeBlock from '$lib/components/ui/CodeBlock.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>NativePlugin - Macroforge Documentation</title>
	<meta name="description" content="API reference for the NativePlugin class." />
</svelte:head>

<h1>NativePlugin</h1>

{#if data.version}
	<p class="version-badge">macroforge v{data.version}</p>
{/if}

<p class="lead">
	{data.api.NativePlugin?.description ||
		'A stateful plugin class with version-based caching, designed for integration with language servers and IDEs.'}
</p>

<h2 id="constructor">Constructor</h2>

<CodeBlock code="const plugin = new NativePlugin();" lang="typescript" />

<h2 id="methods">Methods</h2>

<h3>processFile()</h3>

<p>Process a file with version-based caching:</p>

<CodeBlock code={`processFile(
  filepath: string,
  code: string,
  options?: ProcessFileOptions
): ExpandResult`} lang="typescript" />

<p>
	<code>processFile</code> accepts the options for
	<a href={resolve('/docs/api/expand-sync')}>expandSync()</a> plus a cache version.
	Register the returned <code>generatedModules</code> alongside the expanded file so
	the language server can resolve imports of derived helpers.
</p>

<CodeBlock code={`interface ProcessFileOptions extends ExpandOptions {
  // Cache key - if unchanged, returns cached result
  version?: string;
}`} lang="typescript" />

<h3>expandSync()</h3>

<p>Expand without reading or updating the plugin cache. The source comes first:</p>

<CodeBlock code={`plugin.expandSync(code, "models.ts", {})`} lang="typescript" />

<h3>getMapper()</h3>

<p>Get the position mapper for a cached file:</p>

<CodeBlock code="getMapper(filepath: string): PositionMapper | undefined" lang="typescript" />

<h3>mapDiagnostics()</h3>

<p>Map diagnostics from expanded positions to original positions:</p>

<CodeBlock code={`mapDiagnostics(
  filepath: string,
  diagnostics: JsDiagnostic[]
): JsDiagnostic[]`} lang="typescript" />

<h2 id="caching">Caching Behavior</h2>

<p>
	The plugin caches expansion results by file path and version. Change the version
	when the source or any input to expansion changes. Omitting it bypasses the cache.
</p>

<CodeBlock code={`const plugin = new NativePlugin();

// First call - performs expansion
const result1 = plugin.processFile("user.ts", code, { version: "1" });

// Same version - returns cached result instantly
const result2 = plugin.processFile("user.ts", code, { version: "1" });

// Different version - re-expands
const result3 = plugin.processFile("user.ts", newCode, { version: "2" });`} lang="typescript" />

<h2 id="example">Example: Language Server Integration</h2>

<CodeBlock code={`import { NativePlugin } from "@macroforge/core";

class MacroforgeLanguageService {
  private plugin = new NativePlugin();

  processDocument(uri: string, content: string, version: number) {
    // Process with version-based caching
    const result = this.plugin.processFile(uri, content, {
      version: String(version)
    });

    // Get mapper for position translation
    const mapper = this.plugin.getMapper(uri);

    return { result, mapper };
  }

  getSemanticDiagnostics(uri: string, diagnostics: Diagnostic[]) {
    // Map positions from expanded to original
    return this.plugin.mapDiagnostics(uri, diagnostics);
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
