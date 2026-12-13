//! Build state for `macroforge svelte-package`.
//!
//! Packaging a library is a pure function of its inputs, so a run whose inputs
//! all match the previous one has nothing to produce. This module records what
//! the last successful run consumed and produced, and answers two questions on
//! the next one: is the existing output still correct, and if not, which files
//! actually moved.
//!
//! Both answers are deliberately conservative. A missed change ships a stale
//! published package, which is far worse than a rebuild that turns out to have
//! been unnecessary, so anything this module cannot account for precisely :
//! a config edit, a rebuilt macro binary, a changed declarative macro :
//! invalidates everything rather than guessing. The type surface is accounted
//! for precisely: each expansion records the registry lookups it made, and
//! re-expands when one of them resolves differently.
//!
//! State lives in `.macroforge/svelte-package/state.json` next to the expanded
//! tree it describes, and is written through [`write_atomic`] like the rest of
//! `.macroforge/`.

use anyhow::{Context, Result};
use macroforge_ts::ts_syn::abi::ir::type_registry::{RegistryRead, TypeRegistry};
use macroforge_ts::ts_syn::source_path::{TYPESCRIPT_EXTENSIONS, has_extension};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use crate::atomic_fs::write_atomic;
use crate::cache::{content_hash, normalized_content_hash};
use crate::hash_cache::HashCache;

/// Directory owning every `svelte-package` artifact for a project.
pub(crate) fn state_dir(root: &Path) -> PathBuf {
    root.join(".macroforge").join("svelte-package")
}

/// The persisted tree of expanded sources the packager reads through.
pub(crate) fn expanded_dir(root: &Path) -> PathBuf {
    state_dir(root).join("expanded")
}

fn state_path(root: &Path) -> PathBuf {
    state_dir(root).join("state.json")
}

/// The packager options that only `svelte.config.js` can answer.
///
/// Deliberately just these two. Everything else the packager takes is a direct
/// reading of the command line, which the CLI already has and which
/// [`PackageInputs::resolver_hash`] already covers: storing a second copy here
/// would be one more thing that can disagree with itself. These two require
/// evaluating a JavaScript module, so they are filled by the wrapper's
/// `--macroforge-resolve-config` probe and cached for as long as that hash holds.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResolvedPackageConfig {
    /// Absolute input directory (`config.kit.files.lib`, or `src/lib`).
    pub(crate) input: PathBuf,
    /// Extensions treated as Svelte components (`config.extensions`).
    pub(crate) extensions: Vec<String>,
}

/// Two hashes of one input file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileStamp {
    /// SHA-256 of the exact bytes the last successful run packaged.
    pub(crate) source_hash: String,
    /// SHA-256 of the whitespace-normalized text, for source files; equal to
    /// `source_hash` for everything else. This is what change detection
    /// compares, so reformatting a file is not a rebuild.
    pub(crate) normalized_hash: String,
    /// The file's modification time and length when it was hashed. A later
    /// scan that finds them unchanged reuses the hashes instead of reading
    /// the file. Absent when the file had just been written, since another
    /// write in the same instant would leave both unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stat: Option<StatStamp>,
}

/// A file's modification time and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatStamp {
    pub(crate) modified_nanos: u128,
    pub(crate) len: u64,
}

/// How recently written a file may be before its stat is not trusted: an
/// edit within the filesystem's timestamp resolution could keep both.
const RACY_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

impl StatStamp {
    /// The stamp of `meta`, or `None` when the file was written too recently
    /// for its stat to tell a later edit apart.
    pub(crate) fn of(meta: &fs::Metadata) -> Option<Self> {
        let modified = meta.modified().ok()?;
        let age = std::time::SystemTime::now().duration_since(modified).ok()?;
        if age < RACY_WINDOW {
            return None;
        }
        let modified_nanos = modified
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(Self {
            modified_nanos,
            len: meta.len(),
        })
    }
}

/// Everything a run's output depends on, other than the resolved config.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageInputs {
    /// Macroforge crate version.
    pub(crate) version: String,
    /// Fingerprint of the CLI binary (`cache::compute_cli_engine_hash`). The
    /// built-in derives are linked into it, so a build from a checkout
    /// generates different code under an unchanged version.
    pub(crate) engine_hash: String,
    /// SHA-256 of the macroforge config file (`cache::compute_config_hash`).
    pub(crate) config_hash: String,
    /// Metadata hash of external macro binaries
    /// (`cache::compute_external_macro_hash`).
    pub(crate) external_macro_hash: String,
    /// Hash of everything the config probe's answer depends on.
    pub(crate) resolver_hash: String,
    /// Aggregate hash of the project's TypeScript sources: the files that
    /// feed the type registry, which expansion output depends on.
    pub(crate) project_hash: String,
    /// Content hashes / versions of the surrounding toolchain.
    pub(crate) tool_hashes: BTreeMap<String, String>,
    /// Per-file stamps, keyed by `/`-separated path relative to the input dir.
    pub(crate) files: BTreeMap<String, FileStamp>,
    /// Fingerprint of the output directory, so an externally deleted or
    /// truncated `dist` is rebuilt even when every input matches.
    pub(crate) output_fingerprint: String,
}

/// One type registry lookup an expansion made, and what it resolved to then.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReadStamp {
    pub(crate) read: RegistryRead,
    /// Hash of the lookup's resolution ([`TypeRegistry::resolution_of`]).
    pub(crate) resolution: String,
}

/// What the last successful `svelte-package` run consumed and produced.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageState {
    pub(crate) inputs: PackageInputs,
    pub(crate) resolved: ResolvedPackageConfig,
    /// Hash of the declarative macro registry the expanded tree was produced
    /// against. Like the type registry it is only rebuilt once a run is under
    /// way, so it cannot take part in the skip decision and reaches the build
    /// through [`Self::expansion_stale_reason`] instead.
    pub(crate) declarative_hash: String,
    /// For each input path with an expanded artifact, the type registry lookups
    /// its expansion made. A module re-expands when one of them resolves
    /// differently, so a type change reaches exactly the expansions that read
    /// the type.
    pub(crate) module_reads: BTreeMap<String, Vec<ReadStamp>>,
    /// Input paths that had an expanded artifact when the run finished.
    ///
    /// Recorded so a missing artifact is noticed. Nothing else can tell a file
    /// that legitimately has none: no macros: from one whose artifact was
    /// deleted, and the second case would hand the packager raw source and
    /// publish a module with its generated runtime missing.
    #[serde(default)]
    pub(crate) expanded_entries: Vec<String>,
    /// Reused along with each unchanged expanded source.
    pub(crate) generated_modules: BTreeMap<String, Vec<macroforge_ts::GeneratedModule>>,
}

impl PackageState {
    /// The recorded state, or `None` when there is none to reuse. A state file
    /// that exists but cannot be read is reported, since it costs a full
    /// rebuild.
    pub(crate) fn load(root: &Path) -> Option<Self> {
        let path = state_path(root);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                eprintln!("[macroforge] ignoring {}: {error}", path.display());
                return None;
            }
        };
        match serde_json::from_str(&text) {
            Ok(state) => Some(state),
            Err(error) => {
                eprintln!(
                    "[macroforge] ignoring {}, written by another version: {error}",
                    path.display()
                );
                None
            }
        }
    }

    pub(crate) fn save(&self, root: &Path) -> Result<()> {
        let json = serde_json::to_string(self)?;
        write_atomic(&state_path(root), json.as_bytes())
    }

    /// Why the recorded output cannot be reused, or `None` if it can.
    ///
    /// The first mismatch wins and is phrased for the user, because "up to
    /// date" is a claim about correctness and an unexpected rebuild should be
    /// self-explaining rather than something to bisect.
    pub(crate) fn stale_reason(&self, current: &PackageInputs) -> Option<String> {
        let previous = &self.inputs;

        if previous.version != current.version {
            return Some("macroforge version changed".into());
        }
        if previous.engine_hash != current.engine_hash {
            return Some("the macroforge CLI was rebuilt".into());
        }
        if previous.config_hash != current.config_hash {
            return Some("macroforge config changed".into());
        }
        if previous.external_macro_hash != current.external_macro_hash {
            return Some("external macro binary changed".into());
        }
        if previous.resolver_hash != current.resolver_hash {
            return Some("svelte-package options changed".into());
        }
        for (name, hash) in &current.tool_hashes {
            if previous.tool_hashes.get(name) != Some(hash) {
                return Some(format!("{name} changed"));
            }
        }
        if previous.tool_hashes.len() != current.tool_hashes.len() {
            return Some("toolchain changed".into());
        }
        if previous.output_fingerprint != current.output_fingerprint {
            return Some(if current.output_fingerprint == MISSING_OUTPUT {
                "output directory is missing".into()
            } else {
                "output directory was modified".into()
            });
        }

        // Named files before the project-wide hash: an edit inside the input
        // directory moves both, and "index.ts changed" is the reason worth
        // reporting. What reaches the check below is a source the library
        // derives over from somewhere else in the project.
        let changes = diff_files(&previous.files, &current.files);
        if !changes.is_empty() {
            return Some(changes.describe());
        }
        if previous.project_hash != current.project_hash {
            return Some("a project source outside the input directory changed".into());
        }

        None
    }

    /// Why every expanded artifact has to be produced again, or `None` if the
    /// ones whose source did not move can be reused.
    ///
    /// [`Self::stale_reason`] decides whether to run at all; this decides what
    /// that run re-expands, and the two answers are not the same. Most of what
    /// makes a package stale (a tsconfig edit, a new `@sveltejs/package`, a
    /// deleted output directory) changes how sources are *packaged*, and the
    /// expansions still hold. What does not survive is a change to the engine
    /// that produced them, the config it read, or the type surface it resolved
    /// against. None of those touch a single input file, so comparing sources
    /// finds nothing to do and the run republishes the previous build's
    /// expansions under the new inputs, then records them as that build's work.
    /// That covers the case this command exists to prevent: a macro that would
    /// now fail is never invoked, and its last good output ships in place of
    /// the error.
    pub(crate) fn expansion_stale_reason(
        &self,
        current: &PackageInputs,
        declarative_hash: &str,
    ) -> Option<&'static str> {
        let previous = &self.inputs;

        if previous.version != current.version {
            return Some("the macroforge version changed");
        }
        if previous.engine_hash != current.engine_hash {
            return Some("the macroforge CLI was rebuilt");
        }
        if previous.config_hash != current.config_hash {
            return Some("the macroforge config changed");
        }
        if previous.external_macro_hash != current.external_macro_hash {
            return Some("the external macro binary changed");
        }
        if self.declarative_hash != declarative_hash {
            return Some("the project's declarative macros changed");
        }

        None
    }

    /// Expanded modules whose recorded registry lookups now resolve
    /// differently, including any with nothing recorded.
    pub(crate) fn stale_readers(&self, resolutions: &mut Resolutions<'_>) -> Result<Vec<String>> {
        let mut stale = Vec::new();
        for module in &self.expanded_entries {
            let Some(stamps) = self.module_reads.get(module) else {
                stale.push(module.clone());
                continue;
            };
            for stamp in stamps {
                if resolutions.of(&stamp.read)? != stamp.resolution {
                    stale.push(module.clone());
                    break;
                }
            }
        }
        Ok(stale)
    }
}

/// Resolves registry lookups against one registry, each distinct one once.
pub(crate) struct Resolutions<'a> {
    registry: &'a TypeRegistry,
    resolved: HashMap<RegistryRead, String>,
}

impl<'a> Resolutions<'a> {
    pub(crate) fn new(registry: &'a TypeRegistry) -> Self {
        Self {
            registry,
            resolved: HashMap::new(),
        }
    }

    /// Hash of what `read` resolves to.
    pub(crate) fn of(&mut self, read: &RegistryRead) -> Result<String> {
        if let Some(resolution) = self.resolved.get(read) {
            return Ok(resolution.clone());
        }
        let encoded = serde_json::to_vec(&self.registry.resolution_of(read))
            .with_context(|| format!("failed to encode the resolution of {read:?}"))?;
        let resolution = content_hash(&encoded);
        self.resolved.insert(read.clone(), resolution.clone());
        Ok(resolution)
    }

    /// Stamps each of `reads` with what it resolves to now.
    pub(crate) fn stamps(&mut self, reads: &BTreeSet<RegistryRead>) -> Result<Vec<ReadStamp>> {
        reads
            .iter()
            .map(|read| {
                Ok(ReadStamp {
                    read: read.clone(),
                    resolution: self.of(read)?,
                })
            })
            .collect()
    }
}

/// Input files that moved since the recorded run.
#[derive(Debug, Default)]
pub(crate) struct ChangeSet {
    /// Added, or changed by more than reformatting.
    pub(crate) changed: Vec<String>,
    /// Present in the recorded run, gone now.
    pub(crate) removed: Vec<String>,
}

impl ChangeSet {
    pub(crate) fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }

    /// A one-line summary naming the file when there is only one, because that
    /// is the common case and the name is the useful part.
    pub(crate) fn describe(&self) -> String {
        match (self.changed.len(), self.removed.len()) {
            (1, 0) => format!("{} changed", self.changed[0]),
            (0, 1) => format!("{} was removed", self.removed[0]),
            (c, 0) => format!("{c} files changed"),
            (0, r) => format!("{r} files were removed"),
            (c, r) => format!("{c} files changed, {r} removed"),
        }
    }
}

/// Compares two input snapshots.
///
/// A file counts as unchanged when its *normalized* hashes match, so trailing
/// whitespace and blank-line churn do not trigger a rebuild. Identical bytes
/// imply identical normalized text, so this subsumes the exact comparison.
pub(crate) fn diff_files(
    previous: &BTreeMap<String, FileStamp>,
    current: &BTreeMap<String, FileStamp>,
) -> ChangeSet {
    let mut changes = ChangeSet::default();

    for (rel, stamp) in current {
        match previous.get(rel) {
            Some(prev) if prev.normalized_hash == stamp.normalized_hash => {}
            _ => changes.changed.push(rel.clone()),
        }
    }
    for rel in previous.keys() {
        if !current.contains_key(rel) {
            changes.removed.push(rel.clone());
        }
    }

    changes
}

/// Fingerprint recorded when the output directory does not exist.
pub(crate) const MISSING_OUTPUT: &str = "missing";

/// Directories the project scan skips, mirroring the scanner's own
/// `ScanConfig::default().skip_dirs`.
const PROJECT_SKIP_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "dist",
    "build",
    ".macroforge",
    "coverage",
    ".next",
    ".nuxt",
    ".svelte-kit",
];

/// Extensions whose files are compared ignoring formatting.
///
/// Limited to code, because it is the only content whose meaning survives
/// reformatting. A `.json` or `.css` file is copied into the package verbatim,
/// so for those a byte is a byte.
const CODE_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".mts", ".cts", ".js", ".mjs", ".cjs"];

/// Names and paths a walk skips.
#[derive(Default)]
struct SkipRules {
    names: HashSet<String>,
    paths: Vec<PathBuf>,
}

impl SkipRules {
    fn skips(&self, name: &str, path: &Path) -> bool {
        if self.names.contains(name) {
            return true;
        }
        if self.paths.is_empty() {
            return false;
        }
        // Compared canonically as well as literally: the paths to skip are
        // canonical, and a `dist` that is a symlink would otherwise walk right
        // past the check and feed a build's own output back into its inputs.
        let canonical = path.canonicalize();
        self.paths
            .iter()
            .any(|p| p == path || canonical.as_deref().is_ok_and(|c| c == p))
    }
}

/// Collects the files under `root` as `/`-separated relative paths, sorted.
///
/// Mirrors `@sveltejs/package`'s own `walk()` (`src/filesystem.js`): plain
/// recursive readdir with no gitignore handling, no extension filter, dotfiles
/// included, and `stat` rather than `symlink_metadata` so a symlinked directory
/// is followed. Anything hidden here is a file whose change would go unnoticed,
/// so the default is to hide nothing.
///
/// The one deliberate departure is the visited set: `walk()` recurses forever
/// through a symlink that points back up its own tree, and a build command that
/// hangs is not an acceptable way to report a cyclic source directory.
fn walk_files(root: &Path, skip: &SkipRules) -> Result<Vec<(String, PathBuf)>> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];

    while let Some((dir, rel)) = stack.pop() {
        if let Ok(canonical) = dir.canonicalize()
            && !visited.insert(canonical)
        {
            continue;
        }

        let entries =
            fs::read_dir(&dir).with_context(|| format!("failed to read {}", dir.display()))?;

        for entry in entries {
            let entry =
                entry.with_context(|| format!("failed to read an entry in {}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };

            // A broken symlink is not a file the packager can read either, so
            // treating an unreadable entry as absent keeps the two in step.
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };

            if meta.is_dir() {
                if !skip.skips(&name, &path) {
                    stack.push((path, child_rel));
                }
            } else {
                out.push((child_rel, path));
            }
        }
    }

    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Whether `rel` names a file compared ignoring formatting.
fn compares_normalized(rel: &str, extensions: &[String]) -> bool {
    CODE_EXTENSIONS.iter().any(|ext| rel.ends_with(ext))
        || extensions.iter().any(|ext| rel.ends_with(ext.as_str()))
}

/// Stamps one file's bytes; `stat` is what the file's metadata said.
pub(crate) fn stamp_bytes(bytes: &[u8], normalized: bool, stat: Option<StatStamp>) -> FileStamp {
    let source_hash = content_hash(bytes);
    let normalized_hash = match normalized.then(|| std::str::from_utf8(bytes)) {
        Some(Ok(text)) => normalized_content_hash(text),
        // Not a source file, or not text at all: the bytes are the meaning.
        _ => source_hash.clone(),
    };
    FileStamp {
        source_hash,
        normalized_hash,
        stat,
    }
}

/// Stamps every file under the input directory. A file whose stat matches
/// its stamp in `previous` keeps that stamp unread; the rest are hashed in
/// parallel.
pub(crate) fn scan_input(
    input: &Path,
    extensions: &[String],
    previous: Option<&BTreeMap<String, FileStamp>>,
) -> Result<BTreeMap<String, FileStamp>> {
    use rayon::prelude::*;

    let files = walk_files(input, &SkipRules::default())
        .with_context(|| format!("failed to scan {}", input.display()))?;

    files
        .into_par_iter()
        .map(|(rel, path)| {
            let meta = fs::metadata(&path)
                .with_context(|| format!("failed to stat {}", path.display()))?;
            let stat = StatStamp::of(&meta);
            if let Some(known) = previous.and_then(|stamps| stamps.get(&rel))
                && stat.is_some()
                && known.stat == stat
            {
                return Ok((rel, known.clone()));
            }
            let bytes =
                fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
            let normalized = compares_normalized(&rel, extensions);
            let stamp = stamp_bytes(&bytes, normalized, stat);
            Ok((rel, stamp))
        })
        .collect()
}

/// Fingerprints the output directory from paths and sizes alone.
///
/// This exists to notice a `dist` that was deleted, partially deleted, or
/// overwritten by something else while every input stayed put. Sizes are enough
/// for that and cost only a `stat`, which matters because this runs on the fast
/// path that is supposed to beat a real build by orders of magnitude.
pub(crate) fn output_fingerprint(output: &Path) -> Result<String> {
    if !output.is_dir() {
        return Ok(MISSING_OUTPUT.to_string());
    }

    let files = walk_files(output, &SkipRules::default())
        .with_context(|| format!("failed to scan {}", output.display()))?;

    let mut buf = String::new();
    for (rel, path) in files {
        let len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        buf.push_str(&rel);
        buf.push(':');
        buf.push_str(&len.to_string());
        buf.push('\n');
    }
    Ok(content_hash(buf.as_bytes()))
}

/// Aggregate hash of the TypeScript sources that feed the type registry.
///
/// Expansion output depends on the whole project's type surface, not just on
/// the file being expanded: a type defined outside the input directory and
/// derived over inside it changes the generated code without changing any input
/// file. Tracking the sources the scanner reads closes that gap for the skip
/// decision; [`PackageState::module_reads`] closes it for the incremental one.
///
/// Mirrors `ScanConfig::default()`: TypeScript modules under the project root, minus
/// the usual non-source directories: plus the output directory, which is
/// otherwise a build's own product feeding back into its next input.
pub(crate) fn project_hash(root: &Path, output: &Path, hashes: &mut HashCache) -> Result<String> {
    let skip = SkipRules {
        names: PROJECT_SKIP_DIRS.iter().map(|s| s.to_string()).collect(),
        paths: vec![output.to_path_buf()],
    };

    let files =
        walk_files(root, &skip).with_context(|| format!("failed to scan {}", root.display()))?;

    let mut buf = String::new();
    for (rel, path) in files {
        if !has_extension(&rel, &TYPESCRIPT_EXTENSIONS) {
            continue;
        }
        // Normalized, so reformatting the project does not force every library
        // in it to repackage.
        buf.push_str(&rel);
        buf.push(':');
        buf.push_str(&hashes.normalized_hash(&path)?);
        buf.push('\n');
    }
    Ok(content_hash(buf.as_bytes()))
}

/// Hash of the declarative macro registry as it stands on disk.
///
/// Read after the scan that writes it, and compared against the value stored
/// with the expanded tree: a declarative macro can expand anywhere in the
/// project, so when one moves every expansion is suspect. The registry
/// encodes deterministically, so its bytes are its content.
pub(crate) fn declarative_hash(root: &Path) -> Result<String> {
    let path = root.join(".macroforge").join("declarative-registry.json");
    let bytes = fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(content_hash(&bytes))
}

/// The command-line options that reach `@sveltejs/package`.
#[derive(Debug, Clone)]
pub(crate) struct PackageFlags {
    pub(crate) input: Option<PathBuf>,
    pub(crate) output: Option<PathBuf>,
    pub(crate) tsconfig: Option<PathBuf>,
    pub(crate) no_types: bool,
}

impl PackageFlags {
    fn describe(&self) -> String {
        format!(
            "input={:?}\noutput={:?}\ntsconfig={:?}\nno_types={}\n",
            self.input, self.output, self.tsconfig, self.no_types
        )
    }
}

/// Hash of everything the config probe's answer depends on.
///
/// The probe costs a Node startup, which is most of the fast path's budget, so
/// its result is cached in the state file and reused while this hash holds.
/// That means covering every input to it: the command line, and the two files
/// `load_config()` reads.
pub(crate) fn resolver_hash(root: &Path, flags: &PackageFlags) -> Result<String> {
    let mut buf = flags.describe();
    for name in ["svelte.config.js", "svelte.config.ts", "package.json"] {
        buf.push_str(name);
        buf.push(':');
        buf.push_str(&file_hash(&root.join(name))?);
        buf.push('\n');
    }
    Ok(content_hash(buf.as_bytes()))
}

/// Content hashes and versions of the toolchain around the packager.
///
/// The tsconfig decides how sources are transpiled and typed; the three
/// packages decide how they are packaged, expanded, and preprocessed. None of
/// them is an input file, and all of them change the output.
///
/// Versions rather than content: a package's own files are too many to hash on
/// every invocation. A locally rebuilt link whose version did not change is the
/// gap this leaves, and `--full-rebuild` is its escape hatch: except for macro
/// packages, which `external_macro_hash` already covers by binary metadata.
pub(crate) fn tool_hashes(
    root: &Path,
    input: &Path,
    tsconfig: Option<&Path>,
) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();

    let tsconfig = tsconfig
        .map(Path::to_path_buf)
        .or_else(|| find_tsconfig(input, root));
    let tsconfig_hash = match tsconfig {
        Some(path) => file_hash(&path)?,
        None => none(),
    };
    hashes.insert("tsconfig".to_string(), tsconfig_hash);

    for name in [
        "@sveltejs/package",
        macroforge_ts::package::PACKAGE,
        "@macroforge/svelte-preprocessor",
    ] {
        hashes.insert(name.to_string(), dep_version(root, name)?);
    }

    Ok(hashes)
}

fn none() -> String {
    "none".to_string()
}

/// Hash of the file at `path`, or `none()` when there is no such file.
fn file_hash(path: &Path) -> Result<String> {
    match fs::read(path) {
        Ok(bytes) => Ok(content_hash(&bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(none()),
        Err(error) => Err(error).with_context(|| format!("failed to read {}", path.display())),
    }
}

/// Finds the tsconfig the packager would fall back to.
///
/// Mirrors `load_tsconfig`'s hand-rolled search (`typescript.js:157-181`) :
/// nearest `tsconfig.json` or `jsconfig.json` walking up: starting from the
/// input directory. Configs *inside* the input directory need no special
/// handling: they are input files, and already stamped as such.
fn find_tsconfig(input: &Path, root: &Path) -> Option<PathBuf> {
    let mut dir = input;
    loop {
        for name in ["tsconfig.json", "jsconfig.json"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if dir == root {
            return None;
        }
        dir = dir.parent()?;
    }
}

/// Reads an installed package's version from `node_modules`.
fn dep_version(root: &Path, name: &str) -> Result<String> {
    let path = root.join("node_modules").join(name).join("package.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(none()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", path.display()));
        }
    };
    let manifest: InstalledPackage = serde_json::from_str(&text)
        .with_context(|| format!("{} has no readable version", path.display()))?;
    Ok(manifest.version)
}

/// The part of an installed package's `package.json` that names its version.
#[derive(serde::Deserialize)]
struct InstalledPackage {
    version: String,
}
