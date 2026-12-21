use anyhow::{Context, Result, anyhow, bail};
use ignore::WalkBuilder;
use macroforge_ts::host::declarative::ProjectDeclarativeRegistry;
use macroforge_ts::host::file_stamp::FileStamp;
use macroforge_ts::host::project::{ProjectRegistries, expand_project_file};
use macroforge_ts::ts_syn::abi::ir::type_registry::{RegistryRead, TypeRegistry};
use macroforge_ts::ts_syn::source_path::is_typescript_source;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::atomic_fs::write_atomic;
use crate::hash_cache::HashCache;
use crate::wrappers::{
    DECLARATIVE_REGISTRY_CACHE_PATH, TYPE_REGISTRY_CACHE_PATH, ensure_type_registry_cache,
};

/// Cache manifest stored at `.macroforge/cache/manifest.json`.
///
/// Tracks expanded file hashes so the Vite plugin (and subsequent watch runs)
/// can skip re-expansion for unchanged files.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CacheManifest {
    /// Macroforge crate version. An upgrade invalidates everything.
    pub(crate) version: String,
    /// SHA-256 of the macroforge config file content (or `"none"`).
    pub(crate) config_hash: String,
    /// Hash of the external macro packages' artifacts. Invalidates the cache
    /// when a local macro package is rebuilt.
    #[serde(default)]
    pub(crate) external_macro_hash: String,
    /// One fingerprint per engine that writes here, keyed by writer: this CLI
    /// under `cli`, the Vite plugin's wasm under `wasm`. Each writer compares
    /// and updates only its own key, so neither discards the other's entries.
    #[serde(default)]
    pub(crate) engine_hashes: BTreeMap<String, String>,
    /// Per-file entries keyed by path relative to project root. Ordered, so
    /// the same project writes the same manifest.
    pub(crate) entries: BTreeMap<String, CacheEntry>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CacheEntry {
    /// Companion files served by the Vite plugin on a cache hit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) generated_modules: Vec<macroforge_ts::GeneratedModule>,
    /// SHA-256 of the source file content.
    pub(crate) source_hash: String,
    /// Whether the file contained macros.
    pub(crate) has_macros: bool,
    /// SHA-256 of the whitespace-normalized source content.
    /// Used to detect whitespace-only changes in watch mode.
    #[serde(default)]
    pub(crate) normalized_hash: String,
}

/// Computes SHA-256 of a byte slice, returned as lowercase hex.
pub(crate) fn content_hash(content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content);
    hex::encode(hasher.finalize())
}

/// Computes SHA-256 of whitespace-normalized content.
///
/// Normalization: trim trailing whitespace per line, collapse runs of blank
/// lines into a single newline, trim leading/trailing blank lines. Leading
/// indentation is preserved (meaningful in TS template literals).
pub(crate) fn normalized_content_hash(content: &str) -> String {
    let mut normalized = String::with_capacity(content.len());
    let mut prev_blank = false;

    for line in content.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            if !prev_blank && !normalized.is_empty() {
                normalized.push('\n');
            }
            prev_blank = true;
        } else {
            if !normalized.is_empty() {
                normalized.push('\n');
            }
            normalized.push_str(trimmed);
            prev_blank = false;
        }
    }

    // Trim trailing blank lines so "foo\n" and "foo\n\n\n" hash the same
    let normalized = normalized.trim_end_matches('\n');
    content_hash(normalized.as_bytes())
}

/// Config file names searched in order of precedence.
pub(crate) const CONFIG_FILE_NAMES: &[&str] = &[
    "macroforge.config.ts",
    "macroforge.config.mts",
    "macroforge.config.js",
    "macroforge.config.mjs",
    "macroforge.config.cjs",
];

/// Computes a hash of the macroforge config file for cache invalidation.
pub(crate) fn compute_config_hash(root: &Path) -> String {
    for name in CONFIG_FILE_NAMES {
        let path = root.join(name);
        if let Ok(content) = fs::read(&path) {
            return content_hash(&content);
        }
    }
    "none".to_string()
}

/// This writer's key in `engine_hashes`. The Vite plugin owns `wasm`.
pub(crate) const CLI_ENGINE_KEY: &str = "cli";

/// Fingerprints the running CLI, so expansions it cached are dropped once it
/// is rebuilt. The engine is linked into this binary, which is why the plugin's
/// wasm fingerprint cannot stand in for it.
pub(crate) fn compute_cli_engine_hash() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return "none".to_string();
    };
    let Ok(meta) = fs::metadata(&exe) else {
        return "none".to_string();
    };
    let modified = meta
        .modified()
        .map(|time| {
            time.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        })
        .unwrap_or(0);
    content_hash(format!("{}:{}", meta.len(), modified).as_bytes())
}

/// Computes a hash over external macro package binaries so the cache
/// invalidates when a local macro package is rebuilt.
///
/// Scans `node_modules` for packages that export `__macroforgeRun` from any of
/// their JS entry scripts, then hashes the contents of their `.wasm` and `.js`
/// artifacts. Content, not mtime: an install copies these files, and
/// copying identical bytes must not throw the cache away.
///
/// Every ancestor's `node_modules` is scanned, not just the project's own,
/// because that is where Node finds a package and therefore where a workspace
/// installs one: a package in `apps/web` gets its dependencies from the
/// repository root. Looking only in `<root>/node_modules` finds nothing there
/// and pins this hash at `"none"`, so rebuilding a macro package never
/// invalidates anything and every consumer keeps serving expansions produced by
/// the previous build.
///
/// Both the package root and its `pkg/` subdirectory are probed: `macroforge
/// build` emits `pkg/<name>.js` + `pkg/<name>_bg.wasm`, and a package may put
/// its own entry script at the root.
///
/// Must stay byte-for-byte equivalent to `getExternalMacroHash` in
/// `packages/vite-plugin/src/index.js`. The two writers share one manifest, so
/// any disagreement makes each invalidate the other's entries on every run.
pub(crate) fn compute_external_macro_hash(root: &Path, hashes: &mut HashCache) -> String {
    // Collect path:size:content parts, sort for deterministic ordering
    // (readdir order varies across platforms and runtimes), then hash.
    let mut parts: Vec<String> = Vec::new();

    let mut check_package = |pkg_dir: &Path| {
        let mut dirs = vec![pkg_dir.to_path_buf()];
        let pkg_subdir = pkg_dir.join("pkg");
        if pkg_subdir.is_dir() {
            dirs.push(pkg_subdir);
        }

        let is_macro_pkg = dirs.iter().any(|dir| {
            fs::read_dir(dir)
                .map(|entries| {
                    entries.flatten().any(|entry| {
                        let path = entry.path();
                        path.extension().and_then(|e| e.to_str()) == Some("js")
                            && hashes.has_macro_exports(&path)
                    })
                })
                .unwrap_or(false)
        });
        if !is_macro_pkg {
            return;
        }

        let extensions = ["wasm", "js"];
        for dir in &dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let tracked = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| extensions.contains(&ext));
                if !tracked {
                    continue;
                }
                if let Some((len, hash)) = hashes.sized_hash(&path) {
                    parts.push(format!("{}:{}:{}", path.display(), len, hash));
                }
            }
        }
    };

    // `Path::parent` yields `None` at the filesystem root, so this visits the
    // project directory and every ancestor exactly once. The JS twin breaks
    // when `dirname` stops changing, which reaches the same set.
    let mut dir = Some(root);
    while let Some(current) = dir {
        let node_modules = current.join("node_modules");
        if let Ok(entries) = fs::read_dir(&node_modules) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();
                    if name_str.starts_with('@') {
                        if let Ok(scoped) = fs::read_dir(&path) {
                            for sub in scoped.flatten() {
                                if sub.path().is_dir() {
                                    check_package(&sub.path());
                                }
                            }
                        }
                    } else if !name_str.starts_with('.') {
                        check_package(&path);
                    }
                }
            }
        }
        dir = current.parent();
    }

    if parts.is_empty() {
        return "none".to_string();
    }

    parts.sort();
    let mut hasher = Sha256::new();
    for part in &parts {
        hasher.update(part.as_bytes());
    }

    hex::encode(hasher.finalize())
}

impl CacheManifest {
    pub(crate) fn new(
        version: String,
        config_hash: String,
        external_macro_hash: String,
        engine_hash: String,
    ) -> Self {
        Self {
            version,
            config_hash,
            external_macro_hash,
            engine_hashes: BTreeMap::from([(CLI_ENGINE_KEY.to_string(), engine_hash)]),
            entries: BTreeMap::new(),
        }
    }

    pub(crate) fn load(cache_dir: &Path) -> Option<Self> {
        let manifest_path = cache_dir.join("manifest.json");
        let content = fs::read_to_string(manifest_path).ok()?;
        serde_json::from_str(&content).ok()
    }

    /// Atomically saves the manifest via write-to-tmp + rename.
    ///
    /// The Vite plugin writes this same file, so the temporary name has to be
    /// unique per writer: a fixed `.manifest.json.tmp` would have two writers
    /// filling one buffer.
    pub(crate) fn save(&self, cache_dir: &Path) -> Result<()> {
        let json = serde_json::to_string(self)?;
        write_atomic(&cache_dir.join("manifest.json"), json.as_bytes())
    }
}

/// Writes expanded code to `<cache_dir>/<rel_path>.cache`.
///
/// Written atomically: the Vite plugin reads these entries while `watch` is
/// rewriting them, and a partially-written entry would be served to the browser
/// as if it were valid expanded output.
pub(crate) fn write_cache_file(
    cache_dir: &Path,
    rel_path: &str,
    expanded_code: &str,
) -> Result<()> {
    write_atomic(
        &cache_dir.join(format!("{rel_path}.cache")),
        expanded_code.as_bytes(),
    )
}

/// Returns true if `path` is a TypeScript module that should be processed.
pub(crate) fn is_watchable_ts_file(path: &Path, root: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !is_typescript_source(&name) || crate::expand::is_debug_output(path, root) {
        return false;
    }
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
    if rel.contains("node_modules") || rel.contains(".macroforge") {
        return false;
    }
    true
}

/// Collects all watchable TypeScript files under `root`.
pub(crate) fn collect_watch_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .build();

    for entry in walker.flatten() {
        let path = entry.path();
        if path.is_file() && is_watchable_ts_file(path, root) {
            files.push(path.to_path_buf());
        }
    }
    files
}

/// The project-wide type and declarative registries from the `.macroforge/`
/// cache, where a scan has built them. Without them, generic aliases and
/// cross-file `/** import macro */` comments cannot resolve.
pub(crate) fn project_registries() -> Result<ProjectRegistries> {
    Ok(ProjectRegistries {
        type_registry: cached_type_registry()?,
        declarative_registry: cached_declarative_registry()?,
    })
}

/// One file's expansion, together with anything the macros reported as an error.
///
/// The errors travel with the code rather than being logged and dropped inside
/// the expander, because whether they are fatal depends on the caller: a watch
/// loop should report and keep going, while a command that publishes a package
/// has no business writing output a macro said it could not produce.
pub(crate) struct CacheExpansion {
    pub(crate) code: String,
    pub(crate) generated_modules: Vec<macroforge_ts::GeneratedModule>,
    /// Error-level diagnostics, already rendered for display.
    pub(crate) errors: Vec<String>,
    /// The type registry lookups the expansion made, so a cache can tell which
    /// registry changes affect it.
    pub(crate) registry_reads: BTreeSet<RegistryRead>,
}

/// The pool files are expanded on in parallel: the engine's own workers.
pub(crate) fn expansion_pool() -> Result<&'static rayon::ThreadPool> {
    macroforge_ts::workers::worker_pool().map_err(anyhow::Error::msg)
}

/// A registry file as last parsed, kept while the file is unchanged.
struct ParsedRegistry<T> {
    path: String,
    stamp: FileStamp,
    registry: T,
}

/// The registry at the path in `path_slot`, parsed once for as long as the
/// file is unchanged, or `None` before any scan wrote one. The slot's lock is
/// held while parsing, so workers that ask at once wait for one parse rather
/// than each doing their own.
fn parsed_registry<T: Clone>(
    path_slot: &Mutex<Option<String>>,
    parsed_slot: &Mutex<Option<ParsedRegistry<T>>>,
    kind: &str,
    parse: impl FnOnce(&str) -> Result<T>,
) -> Result<Option<T>> {
    let registry_path = path_slot
        .lock()
        .map_err(|err| anyhow!("{kind} path lock poisoned: {err}"))?
        .clone();
    let Some(registry_path) = registry_path else {
        return Ok(None);
    };
    let stamp = FileStamp::of(Path::new(&registry_path))
        .with_context(|| format!("failed to stat the {kind} {registry_path}"))?;
    let mut parsed = parsed_slot
        .lock()
        .map_err(|err| anyhow!("{kind} cache lock poisoned: {err}"))?;
    if let Some(cached) = parsed.as_ref()
        && cached.path == registry_path
        && cached.stamp == stamp
    {
        return Ok(Some(cached.registry.clone()));
    }
    let json = fs::read_to_string(&registry_path)
        .with_context(|| format!("failed to read the {kind} {registry_path}"))?;
    let registry =
        parse(&json).with_context(|| format!("failed to parse the {kind} {registry_path}"))?;
    *parsed = Some(ParsedRegistry {
        path: registry_path,
        stamp,
        registry: registry.clone(),
    });
    Ok(Some(registry))
}

static PARSED_TYPE_REGISTRY: Mutex<Option<ParsedRegistry<TypeRegistry>>> = Mutex::new(None);

static PARSED_DECLARATIVE_REGISTRY: Mutex<Option<ParsedRegistry<Arc<ProjectDeclarativeRegistry>>>> =
    Mutex::new(None);

/// The type registry the last scan wrote, or `None` before any scan.
pub(crate) fn cached_type_registry() -> Result<Option<TypeRegistry>> {
    parsed_registry(
        &TYPE_REGISTRY_CACHE_PATH,
        &PARSED_TYPE_REGISTRY,
        "type registry",
        |json| serde_json::from_str(json).map_err(anyhow::Error::from),
    )
}

/// The declarative registry the last scan wrote, or `None` before any scan.
pub(crate) fn cached_declarative_registry() -> Result<Option<Arc<ProjectDeclarativeRegistry>>> {
    parsed_registry(
        &DECLARATIVE_REGISTRY_CACHE_PATH,
        &PARSED_DECLARATIVE_REGISTRY,
        "declarative registry",
        |json| {
            ProjectDeclarativeRegistry::from_json(json)
                .map(Arc::new)
                .map_err(anyhow::Error::from)
        },
    )
}

/// Expands one file for the build cache, or `None` when it has no macros.
pub(crate) fn expand_for_cache(
    root: &Path,
    path: &Path,
    source: &str,
) -> Result<Option<CacheExpansion>> {
    if !macroforge_ts::has_macro_annotations(source, &path.to_string_lossy()) {
        return Ok(None);
    }

    let mut expansion = expand_project_file(root, path, source, &project_registries()?)?;
    // `expand_project_file` always records; were it not to, depending on
    // everything is the answer that stays correct.
    let registry_reads = expansion
        .registry_reads
        .take()
        .unwrap_or_else(|| BTreeSet::from([RegistryRead::All]));

    let errors: Vec<String> = expansion
        .diagnostics
        .iter()
        .filter(|d| d.level == macroforge_ts::host::DiagnosticLevel::Error)
        .map(|d| d.message.clone())
        .collect();

    // Errors are reported even when nothing was rewritten. A macro that fails
    // to load contributes no output at all, so `changed` stays false and the
    // file is otherwise indistinguishable from one that simply has no macros,
    // which is exactly how a broken macro package disappears from a build
    // without anyone noticing.
    if !expansion.changed && errors.is_empty() {
        return Ok(None);
    }

    Ok(Some(CacheExpansion {
        code: expansion.code,
        generated_modules: expansion.generated_modules,
        errors,
        registry_reads,
    }))
}

/// Warm the cache: expand all files and save the manifest. Returns how many
/// files failed to expand.
pub(crate) fn warm_cache(
    label: &str,
    root: &Path,
    cache_dir: &Path,
    manifest: &mut CacheManifest,
) -> Result<usize> {
    use rayon::prelude::*;

    eprintln!("[macroforge {label}] Warming cache for {}", root.display());

    // Build the type registry before expanding so macros have cross-module type awareness
    ensure_type_registry_cache(root)?;

    let start = std::time::Instant::now();
    let files = collect_watch_files(root);
    let mut expanded_count = 0u32;

    // Phase 1: Read files, hash, filter out already-cached (sequential for manifest reads)
    let mut files_to_expand: Vec<(PathBuf, String, String, String, String)> = Vec::new();
    for file_path in &files {
        let rel_path = file_path
            .strip_prefix(root)
            .unwrap_or(file_path)
            .to_string_lossy()
            .to_string();

        let source = match fs::read_to_string(file_path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let source_hash = content_hash(source.as_bytes());

        // Skip if already cached with matching hash, and with its code there
        // when it has some: an entry whose code is gone is expanded again.
        if let Some(entry) = manifest.entries.get(&rel_path)
            && entry.source_hash == source_hash
            && (!entry.has_macros || cache_dir.join(format!("{rel_path}.cache")).is_file())
        {
            // Backfill normalized_hash for entries from older manifests
            if entry.normalized_hash.is_empty() {
                let norm_hash = normalized_content_hash(&source);
                manifest.entries.insert(
                    rel_path,
                    CacheEntry {
                        generated_modules: entry.generated_modules.clone(),
                        source_hash,
                        has_macros: entry.has_macros,
                        normalized_hash: norm_hash,
                    },
                );
            }
            continue;
        }

        let norm_hash = normalized_content_hash(&source);
        files_to_expand.push((file_path.clone(), rel_path, source, source_hash, norm_hash));
    }

    // Phase 2: Expand in parallel
    let pool = expansion_pool()?;

    let results: Vec<_> = pool.install(|| {
        files_to_expand
            .par_iter()
            .map(|(file_path, rel_path, source, source_hash, norm_hash)| {
                let result = expand_for_cache(root, file_path, source);
                (
                    rel_path.clone(),
                    source_hash.clone(),
                    norm_hash.clone(),
                    result,
                )
            })
            .collect()
    });

    // Phase 3: Apply results to manifest (sequential)
    let mut failed = 0usize;
    for (rel_path, source_hash, norm_hash, result) in results {
        match record_expansion(
            cache_dir,
            manifest,
            &rel_path,
            source_hash,
            norm_hash,
            result,
        ) {
            Cached::Expanded => {
                expanded_count += 1;
                eprintln!("  [+] {rel_path}");
            }
            Cached::Untouched => {}
            Cached::Failed => failed += 1,
        }
    }

    manifest.save(cache_dir)?;
    let elapsed = start.elapsed();
    eprintln!(
        "[macroforge {label}] Cache warm: {} files expanded, {failed} failed, in {:.1}s ({} total files)",
        expanded_count,
        elapsed.as_secs_f64(),
        files.len()
    );
    Ok(failed)
}

/// What became of a file in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cached {
    /// Its expansion was written to the cache.
    Expanded,
    /// It has no macros, or expanding it changed nothing.
    Untouched,
    /// Its expansion failed, and it is left out of the cache.
    Failed,
}

/// Records `expansion`, the expansion of the file at `rel_path`, in the cache
/// and prints what failed. A failed expansion gets no entry: a cached one would
/// be served as the file's code without the errors that make it incomplete, so
/// whatever reads the cache expands the file itself and meets them.
pub(crate) fn record_expansion(
    cache_dir: &Path,
    manifest: &mut CacheManifest,
    rel_path: &str,
    source_hash: String,
    normalized_hash: String,
    expansion: Result<Option<CacheExpansion>>,
) -> Cached {
    let mut generated_modules = Vec::new();
    let has_macros = match expansion {
        Ok(Some(expansion)) if expansion.errors.is_empty() => {
            generated_modules = expansion.generated_modules;
            write_cache_file(cache_dir, rel_path, &expansion.code)
                .map(|()| true)
                .map_err(|error| vec![format!("{error:#}")])
        }
        Ok(Some(expansion)) => Err(expansion.errors),
        Ok(None) => Ok(false),
        Err(error) => Err(vec![format!("{error:#}")]),
    };
    match has_macros {
        Ok(has_macros) => {
            manifest.entries.insert(
                rel_path.to_string(),
                CacheEntry {
                    generated_modules,
                    source_hash,
                    has_macros,
                    normalized_hash,
                },
            );
            if has_macros {
                Cached::Expanded
            } else {
                Cached::Untouched
            }
        }
        Err(errors) => {
            for error in errors {
                eprintln!("  [!] {rel_path}: {error}");
            }
            forget_cached_file(cache_dir, manifest, rel_path);
            Cached::Failed
        }
    }
}

/// Takes the file at `rel_path` out of the cache: its entry and its code.
pub(crate) fn forget_cached_file(cache_dir: &Path, manifest: &mut CacheManifest, rel_path: &str) {
    manifest.entries.remove(rel_path);
    let cache_path = cache_dir.join(format!("{rel_path}.cache"));
    match fs::remove_file(&cache_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("  [!] failed to remove {}: {error}", cache_path.display()),
    }
}

/// Derives the cache directory for `root` and loads (or creates) its manifest.
///
/// `root` is the resolved project root, the same path the project lock is
/// keyed on, so every subcommand agrees on which `.macroforge/` it is using.
pub(crate) fn init_cache(root: &Path, label: &str) -> Result<(PathBuf, CacheManifest)> {
    // The cached expansions import their foreign-type handlers from it.
    macroforge_ts::host::config::hoist::sync_expanded_config(root)
        .with_context(|| format!("failed to expand the config of {}", root.display()))?;
    let cache_dir = root.join(".macroforge").join("cache");
    let version = env!("CARGO_PKG_VERSION").to_string();
    let config_hash = compute_config_hash(root);
    let mut hashes = HashCache::load(root);
    let external_macro_hash = compute_external_macro_hash(root, &mut hashes);
    hashes.save(root);
    let engine_hash = compute_cli_engine_hash();

    let mut manifest = CacheManifest::load(&cache_dir)
        .filter(|m| {
            if m.version != version {
                eprintln!("[macroforge {label}] Cache invalidated: macroforge version changed");
                return false;
            }
            if m.config_hash != config_hash {
                eprintln!("[macroforge {label}] Cache invalidated: config changed");
                return false;
            }
            if m.external_macro_hash != external_macro_hash {
                eprintln!("[macroforge {label}] Cache invalidated: external macro binary changed");
                return false;
            }
            // Only this writer's key: a manifest last written by the plugin
            // carries `wasm` alone, and its entries are as good as ours.
            if m.engine_hashes
                .get(CLI_ENGINE_KEY)
                .is_some_and(|recorded| recorded != &engine_hash)
            {
                eprintln!("[macroforge {label}] Cache invalidated: the CLI was rebuilt");
                return false;
            }
            true
        })
        .unwrap_or_else(|| {
            eprintln!("[macroforge {label}] Creating fresh cache");
            CacheManifest::new(
                version.clone(),
                config_hash.clone(),
                external_macro_hash.clone(),
                engine_hash.clone(),
            )
        });
    manifest
        .engine_hashes
        .insert(CLI_ENGINE_KEY.to_string(), engine_hash);

    Ok((cache_dir, manifest))
}

/// Build the .macroforge/cache once and exit.
pub fn run_cache(root: &Path) -> Result<()> {
    let (cache_dir, mut manifest) = init_cache(root, "cache")?;
    fail_on_failed_files(warm_cache("cache", root, &cache_dir, &mut manifest)?)
}

/// A one-shot cache build fails when a file in it did: its errors were printed,
/// and a build reading the cache would expand the file to meet them again.
fn fail_on_failed_files(failed: usize) -> Result<()> {
    if failed > 0 {
        bail!("macro expansion failed for {failed} file(s)");
    }
    Ok(())
}

/// Delete the .macroforge/cache directory and rebuild from scratch.
///
/// Also discards the `svelte-package` build state and its expanded tree. This
/// command is the answer to "give me a guaranteed clean state", so leaving
/// another cache behind would make it only partly true.
pub fn run_refresh(root: &Path) -> Result<()> {
    let cache_dir = root.join(".macroforge").join("cache");

    if cache_dir.exists() {
        eprintln!("[macroforge refresh] Deleting {}", cache_dir.display());
        fs::remove_dir_all(&cache_dir).context("failed to delete .macroforge/cache")?;
    } else {
        eprintln!("[macroforge refresh] No existing cache found, building fresh");
    }

    let package_dir = crate::package_state::state_dir(root);
    if package_dir.exists() {
        eprintln!("[macroforge refresh] Deleting {}", package_dir.display());
        fs::remove_dir_all(&package_dir).context("failed to delete .macroforge/svelte-package")?;
    }

    let (cache_dir, mut manifest) = init_cache(root, "refresh")?;
    fail_on_failed_files(warm_cache("refresh", root, &cache_dir, &mut manifest)?)
}
