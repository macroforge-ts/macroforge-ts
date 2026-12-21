use anyhow::{Context, Result, anyhow};
use ignore::WalkBuilder;
use macroforge_ts::builtin::derive::common::js_string;
use macroforge_ts::host::MacroExpansion;
use macroforge_ts::host::project::{ProjectRegistries, expand_project_file};
use macroforge_ts::line_index::LineIndex;
use macroforge_ts::ts_syn::abi::{Diagnostic, DiagnosticLevel};
use macroforge_ts::ts_syn::source_path::{declaration_path, is_typescript_source};
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::atomic_fs::{is_stream, write_atomic};

/// Output routing for a directory scan.
///
/// A scan can emit into one or more destinations, each independent:
/// - `out_dir`: a **mirrored tree** of the scanned sources: every macro file
///   is written expanded at `<out_dir>/<relative-path>` (same filename), and
///   every other file (`.svelte`, `.css`, `.d.ts`, macro-free `.ts`, assets)
///   is copied verbatim. This produces a packager-ready staging tree.
/// - `types_out_dir`: mirrored `.d.ts` type surfaces for each macro file that
///   produces one (`foo.ts` → `foo.d.ts`, `foo.svelte.ts` → `foo.svelte.d.ts`).
/// - `emit_expanded`: legacy behavior: write a `<name>.expanded.<ext>` debug
///   sibling next to each expanded source file. Default off.
///
/// With none of these set, the scan is a diagnostics/check pass that writes
/// nothing (and still fails with a non-zero exit if any file cannot expand).
#[derive(Default)]
pub struct ScanOptions {
    /// Also process files ignored by `.gitignore`.
    pub include_ignored: bool,
    /// Directory for the mirrored expanded source tree.
    pub out_dir: Option<PathBuf>,
    /// Directory for the mirrored `.d.ts` type surfaces.
    pub types_out_dir: Option<PathBuf>,
    /// Write `<name>.expanded.<ext>` siblings next to each expanded source.
    pub emit_expanded: bool,
}

/// Recursively scans a directory for TypeScript files and expands macros in each.
///
/// This function walks the directory tree, respecting `.gitignore` rules (unless
/// `opts.include_ignored` is true). Where output is emitted is controlled by
/// [`ScanOptions`].
///
/// Files whose name contains `.expanded.` are always skipped so macroforge never
/// re-scans or mirrors its own debug artifacts. `.d.ts` declaration files are not
/// expanded, but are copied verbatim into `out_dir` when a mirrored tree is
/// requested.
///
/// `project_root` is the resolved project root that owns `.macroforge/`, or
/// `None` outside any project. It is distinct from `root`: a scan is
/// frequently rooted at a subdirectory (`--scan src/`) while the registries it
/// reads belong to the project above it.
///
/// # Returns
///
/// Returns `Ok(())` on success. Returns an error if any file fails to expand:
/// a partially-populated staging tree must never silently feed a packager.
pub fn scan_and_expand(
    project_root: Option<&Path>,
    root: PathBuf,
    opts: ScanOptions,
) -> Result<()> {
    use rayon::prelude::*;

    let root = root.canonicalize().unwrap_or(root);
    eprintln!("[macroforge] scanning {}", root.display());

    // Output directories commonly live inside the scanned tree: the canonical
    // form is `expand --scan . --types-out dist/types`. That is fine, since the
    // walk below prunes the output directories, so their contents are never
    // re-scanned, re-expanded, or recursively copied on a later run. An output
    // directory that *is* the scan root or an ancestor of it would overwrite
    // the sources in place, so only that case is rejected.
    let output_dirs: Vec<PathBuf> = [
        ("--out", opts.out_dir.as_ref()),
        ("--types-out", opts.types_out_dir.as_ref()),
    ]
    .into_iter()
    .filter_map(|(flag, dir)| dir.map(|d| (flag, canonicalized_target(d), d)))
    .map(|(flag, canonical, dir)| {
        if root.starts_with(&canonical) {
            return Err(anyhow!(
                "{flag} directory {} contains the scan root {}; choose a location that does not overwrite the scanned sources",
                dir.display(),
                root.display()
            ));
        }
        Ok(canonical)
    })
    .collect::<Result<_>>()?;

    // Phase 1: Collect files (sequential walk). TypeScript sources are expansion
    // candidates; every other file is a passthrough that is only tracked when a
    // mirrored tree is being produced. Output directories are pruned from the
    // walk so a re-run never ingests previously-emitted files.
    let mut ts_files: Vec<PathBuf> = Vec::new();
    let mut passthrough_files: Vec<PathBuf> = Vec::new();
    let walker = WalkBuilder::new(&root)
        .hidden(false)
        .git_ignore(!opts.include_ignored)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(move |entry| {
            let path = entry.path();
            !output_dirs.iter().any(|dir| path.starts_with(dir))
        })
        .sort_by_file_path(|left, right| left.cmp(right))
        .build();

    for entry in walker.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        if is_debug_output(path, &root) {
            continue;
        }

        if is_typescript_source(&filename) {
            ts_files.push(path.to_path_buf());
        } else if opts.out_dir.is_some() {
            passthrough_files.push(path.to_path_buf());
        }
    }

    let files_found = ts_files.len();

    // Phase 2: Expand candidates in parallel (no filesystem writes in workers).
    let pool = super::cache::expansion_pool()?;

    let results: Vec<(PathBuf, Result<Option<FileExpansion>>)> = pool.install(|| {
        ts_files
            .par_iter()
            .map(|path| (path.clone(), expand_file_in_memory(project_root, path)))
            .collect()
    });

    // Check the entire output set before writing: a generated directory may
    // already contain a hand-written index, or another source's modules.
    if opts.out_dir.is_some() || opts.types_out_dir.is_some() {
        let mut owners = std::collections::HashMap::new();
        for (path, result) in &results {
            if let Ok(Some(file)) = result {
                for module in &file.expansion.generated_modules {
                    let target = path.parent().unwrap_or(&root).join(&module.path);
                    if target.exists() || owners.insert(target.clone(), path).is_some() {
                        return Err(anyhow!(
                            "generated module conflicts with another file: {}",
                            target.display()
                        ));
                    }
                }
            }
        }
    }
    // Phase 3: Emit sequentially, mirroring each source's path under the outputs.
    let mut files_expanded = 0;
    let mut failures = 0;
    for (path, result) in &results {
        let rel = path.strip_prefix(&root).unwrap_or(path);
        match result {
            Ok(Some(file)) => {
                files_expanded += 1;
                emit_diagnostics(&file.expansion.diagnostics, &file.source, path);
                if error_count(&file.expansion) > 0 {
                    failures += 1;
                    continue;
                }

                if let Some(out_dir) = &opts.out_dir {
                    write_expansion(&out_dir.join(rel), &file.expansion, false)?;
                }
                if let Some(types_dir) = &opts.types_out_dir
                    && file.expansion.type_output.is_some()
                {
                    emit_diagnostics(&file.expansion.type_output_diagnostics, &file.source, path);
                    write_expansion(
                        &types_dir.join(type_surface_rel_path(rel)),
                        &file.expansion,
                        true,
                    )?;
                }
                if opts.emit_expanded {
                    write_expansion(&get_expanded_path(path), &file.expansion, false)?;
                }
            }
            Ok(None) => {
                // No macros: keep the mirrored tree complete by copying verbatim.
                if let Some(out_dir) = &opts.out_dir {
                    copy_file(path, &out_dir.join(rel))?;
                    prune_generated(&out_dir.join(rel), false, &[])?;
                }
                if let Some(types_dir) = &opts.types_out_dir {
                    prune_generated(&types_dir.join(type_surface_rel_path(rel)), true, &[])?;
                }
                if opts.emit_expanded {
                    prune_generated(&get_expanded_path(path), false, &[])?;
                }
            }
            Err(e) => {
                failures += 1;
                eprintln!("[macroforge] error expanding {}: {}", rel.display(), e);
            }
        }
    }

    // Copy non-TypeScript files verbatim so the staging tree is packager-ready.
    if let Some(out_dir) = &opts.out_dir {
        for path in &passthrough_files {
            let rel = path.strip_prefix(&root).unwrap_or(path);
            copy_file(path, &out_dir.join(rel))?;
        }
    }

    eprintln!(
        "[macroforge] scan complete: {} files found, {} expanded",
        files_found, files_expanded
    );

    if failures > 0 {
        return Err(anyhow!(
            "{} file(s) failed to expand under {}",
            failures,
            root.display()
        ));
    }

    Ok(())
}

/// Resolves `path` to an absolute location, canonicalizing the nearest existing
/// ancestor so symlinked prefixes (e.g. macOS `/tmp` → `/private/tmp`) match the
/// canonicalized scan root. The target itself need not exist yet.
fn canonicalized_target(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };

    let mut existing = absolute.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(canonical) = existing.canonicalize() {
            let mut resolved = canonical;
            for component in tail.iter().rev() {
                resolved.push(component);
            }
            return resolved;
        }
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                existing = parent;
            }
            _ => return absolute,
        }
    }
}

/// A debug sibling or a module under its companion directory, including
/// compound stems such as `account.expanded.svelte`.
pub(crate) fn is_debug_output(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).unwrap_or(path).iter().any(|part| {
        let name = part.to_string_lossy();
        name.contains(".expanded.") || name.ends_with(".expanded")
    })
}

/// Expands macros in a single TypeScript file.
///
/// This is the main entry point for single-file expansion. It handles output
/// routing (to file and/or stdout) and quiet mode behavior.
///
/// # Arguments
///
/// * `project_root` - The resolved project root that owns `.macroforge/`, or
///   `None` outside any project
/// * `input` - Path to the input TypeScript file
/// * `out` - Optional path for the expanded output (default: stdout)
/// * `types_out` - Optional path for the `.d.ts` type output
/// * `print` - If true, also print expanded code to stdout
/// * `quiet` - If true, suppress output when no macros are found
///
/// # Exit Codes
///
/// Calls `std::process::exit(2)` whenever no macros are found; `quiet`
/// only suppresses the stderr message, not the exit code.
pub fn expand_file(
    project_root: Option<&Path>,
    input: PathBuf,
    out: Option<PathBuf>,
    types_out: Option<PathBuf>,
    print: bool,
    quiet: bool,
) -> Result<()> {
    match try_expand_file(project_root, input.clone(), out, types_out, print)? {
        true => Ok(()),
        false => {
            if !quiet {
                eprintln!("[macroforge] no macros found in {}", input.display());
            }
            std::process::exit(2);
        }
    }
}

/// A source file together with the result of expanding its macros.
pub(crate) struct FileExpansion {
    /// The original source text (needed to resolve diagnostic spans).
    pub source: String,
    /// The macro expansion result.
    pub expansion: MacroExpansion,
}

/// Expands macros in a file entirely in memory, performing no filesystem writes.
///
/// Uses the Rust-native `MacroExpander` (the fast, Node-free path). Callers are
/// responsible for emitting diagnostics and routing output. This is the shared
/// core used by both single-file expansion and directory scans; keeping it
/// write-free lets scans expand in parallel and emit sequentially.
///
/// The expansion goes through [`expand_project_file`], so the file's
/// macroforge config and the project registries apply exactly as they do in a
/// build.
///
/// # Returns
///
/// - `Ok(Some(_))` - Macros were found and successfully expanded
/// - `Ok(None)` - No macros were found (the source is unchanged)
/// - `Err(...)` - An error occurred while reading or expanding the file
pub(crate) fn expand_file_in_memory(
    project_root: Option<&Path>,
    input: &Path,
) -> Result<Option<FileExpansion>> {
    let source =
        fs::read_to_string(input).with_context(|| format!("failed to read {}", input.display()))?;

    // The registry scan logs to stderr, so skip it for files without macros:
    // `--quiet` callers rely on a clean stderr.
    if !macroforge_ts::has_macro_annotations(&source, &input.to_string_lossy()) {
        return Ok(None);
    }
    // The registries name a file by its canonical path, as the project root
    // is named, and tell two types of one name apart by the file each is in.
    let named = input
        .canonicalize()
        .or_else(|_| std::path::absolute(input))
        .unwrap_or_else(|_| input.to_path_buf());
    // Outside a project there are no registries to build or share, so the
    // file expands on its own and nothing is written.
    let expansion = match project_root {
        Some(root) => {
            super::wrappers::ensure_type_registry_cache(root)?;
            expand_project_file(root, &named, &source, &super::cache::project_registries()?)?
        }
        None => expand_project_file(
            named.parent().unwrap_or_else(|| Path::new(".")),
            &named,
            &source,
            &ProjectRegistries::default(),
        )?,
    };

    // An expansion that changed nothing may still have refused something,
    // as an `@derive` attached to nothing: that is no file without macros.
    if !expansion.changed && error_count(&expansion) == 0 {
        return Ok(None);
    }

    Ok(Some(FileExpansion { source, expansion }))
}

/// Expands a single file and routes its output (used by the single-file path).
///
/// # Returns
///
/// - `Ok(true)` - Macros were found and successfully expanded
/// - `Ok(false)` - No macros were found in the file
/// - `Err(...)` - An error occurred during expansion
pub(crate) fn try_expand_file(
    project_root: Option<&Path>,
    input: PathBuf,
    out: Option<PathBuf>,
    types_out: Option<PathBuf>,
    print: bool,
) -> Result<bool> {
    let Some(FileExpansion { source, expansion }) = expand_file_in_memory(project_root, &input)?
    else {
        if let Some(path) = out {
            prune_generated(&path, false, &[])?;
        }
        if let Some(path) = types_out {
            prune_generated(&path, true, &[])?;
        }
        return Ok(false);
    };

    emit_diagnostics(&expansion.diagnostics, &source, &input);
    // Code a macro reported an error in is not written: like a compile error,
    // it fails the command instead.
    let errors = error_count(&expansion);
    if errors > 0 {
        return Err(anyhow!(
            "{errors} macro error(s) in {}; nothing was written",
            input.display()
        ));
    }
    emit_runtime_output(&expansion, &input, out.as_ref(), print)?;
    emit_type_output(&expansion, &source, &input, types_out.as_ref(), print)?;

    Ok(true)
}

/// How many of an expansion's diagnostics are errors.
fn error_count(expansion: &MacroExpansion) -> usize {
    expansion
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .count()
}

/// Routes one file's expanded runtime code: to `explicit_out` when given,
/// otherwise to stdout. `should_print` also prints it when it went to a file.
fn emit_runtime_output(
    result: &MacroExpansion,
    input: &Path,
    explicit_out: Option<&PathBuf>,
    should_print: bool,
) -> Result<()> {
    let code = &result.code;
    if let Some(out_path) = explicit_out {
        write_expansion(out_path, result, false)?;
        eprintln!(
            "[macroforge] wrote expanded output for {} to {}",
            input.display(),
            out_path.display()
        );
        if !should_print {
            return Ok(());
        }
    }
    println!("// --- {} (expanded) ---", input.display());
    println!("{code}");
    for module in &result.generated_modules {
        println!("// --- {} (generated) ---\n{}", module.path, module.code);
    }
    Ok(())
}

/// Writes the generated type declarations (`.d.ts`) to a file and optionally prints to stdout.
///
/// If no explicit output path is provided and `print` is false, the type output
/// is silently discarded.
///
/// # Arguments
///
/// * `result` - The macro expansion result containing the type declarations
/// * `input` - The original input file path (for display purposes)
/// * `explicit_out` - Optional explicit output path for `.d.ts`
/// * `print` - Whether to print type declarations to stdout
fn emit_type_output(
    result: &MacroExpansion,
    source: &str,
    input: &Path,
    explicit_out: Option<&PathBuf>,
    print: bool,
) -> Result<()> {
    let Some(types) = result.type_output.as_ref() else {
        return Ok(());
    };
    if explicit_out.is_some() || print {
        emit_diagnostics(&result.type_output_diagnostics, source, input);
    }

    if let Some(path) = explicit_out {
        write_expansion(path, result, true)?;
        println!(
            "[macroforge] wrote type output for {} to {}",
            input.display(),
            path.display()
        );
    } else if print {
        println!("// --- {} (.d.ts) ---", input.display());
        println!("{types}");
    }
    Ok(())
}

fn module_header(path: &Path) -> String {
    format!(
        "// Generated by Macroforge for {:?}. Do not edit.",
        path.file_name().unwrap_or_default()
    )
}

fn module_stem(path: &Path, types: bool) -> Result<&str> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stem = if types {
        stem.strip_suffix(".d").unwrap_or(stem)
    } else {
        stem
    };
    if matches!(stem, "" | "." | "..") {
        return Err(anyhow!("invalid module name: {}", path.display()));
    }
    Ok(stem)
}

/// Removing a derive or changing folderCase must not leave another import
/// path for the old API. Look only at the two index levels we write.
fn prune_generated(path: &Path, types: bool, keep: &[PathBuf]) -> Result<()> {
    let dir = path.with_file_name(module_stem(path, types)?);
    if !dir.is_dir() || dir.is_symlink() {
        return Ok(());
    }
    let extension = match path.extension().and_then(|s| s.to_str()) {
        Some("mts") => "mts",
        Some("cts") => "cts",
        _ => "ts",
    };
    let index = format!("index.{}{extension}", if types { "d." } else { "" });
    let header = module_header(path);
    let prune = |directory: &Path| -> Result<()> {
        let file = directory.join(&index);
        if !keep.contains(&file)
            && file.is_file()
            && !file.is_symlink()
            && fs::read(&file)?.starts_with(header.as_bytes())
        {
            fs::remove_file(file)?;
            if directory != dir && fs::read_dir(directory)?.next().transpose()?.is_none() {
                fs::remove_dir(directory)?;
            }
        }
        Ok(())
    };
    prune(&dir)?;
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            prune(&entry.path())?;
        }
    }
    Ok(())
}

/// A single-file `--out` may rename the source. Rebase only the generated
/// specifiers; authored imports are relative to the user's chosen output.
fn write_expansion(path: &Path, result: &MacroExpansion, types: bool) -> Result<()> {
    let mut code = if types {
        result
            .type_output
            .as_deref()
            .context("missing type output")?
    } else {
        &result.code
    }
    .to_owned();
    if fs::metadata(path).is_ok_and(is_stream) {
        return write_file(path, &code);
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = module_stem(path, types)?;
    let header = module_header(path);
    let newline = if code.contains("\r\n") { "\r\n" } else { "\n" };
    let mut outputs = Vec::new();
    for module in &result.generated_modules {
        let (original, subpath) = module.path.split_once('/').context("invalid module path")?;
        let rel = format!("{stem}/{subpath}");
        let target = dir.join(if types { declaration_path(&rel) } else { rel });
        let mut body = module.code.clone();
        if original != stem {
            let js = if subpath.ends_with(".mts") {
                "mjs"
            } else if subpath.ends_with(".cts") {
                "cjs"
            } else {
                "js"
            };
            let (index, _) = subpath
                .rsplit_once('.')
                .context("missing module extension")?;
            let spec =
                |name: &str| format!("from {};", js_string(&format!("./{name}/{index}.{js}")));
            code = code.replace(&spec(original), &spec(stem));
            let prefix = if subpath.contains('/') {
                "../../"
            } else {
                "../"
            };
            let parent = |name: &str| js_string(&format!("{prefix}{name}.{js}"));
            body = body.replace(&parent(original), &parent(stem));
        }
        if target.try_exists()? && !fs::read_to_string(&target)?.starts_with(&header) {
            return Err(anyhow!("refusing to overwrite {}", target.display()));
        }
        outputs.push((target, body));
    }
    // On case-insensitive filesystems, writing Foo/index.ts before pruning
    // foo/index.ts would delete the new file.
    let keep = outputs
        .iter()
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    prune_generated(path, types, &keep)?;
    for (target, body) in outputs {
        write_file(&target, &format!("{header}{newline}{body}"))?;
    }
    write_file(path, &code)
}

/// Writes content to a file atomically, creating parent directories as needed.
///
/// A scan's `--out` tree is consumed by a packager and its `--types-out` tree by
/// a type checker, often while the scan is still running; each file has to
/// appear complete or not at all.
fn write_file(path: &Path, contents: &str) -> Result<()> {
    write_atomic(path, contents.as_bytes())
}

/// Copies a file verbatim, creating parent directories as needed.
///
/// Used when mirroring a scanned tree into an output directory: files with no
/// macros (and non-TypeScript assets) are copied unchanged so the destination is
/// a complete, packager-ready copy of the sources.
fn copy_file(src: &Path, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::copy(src, dest)
        .with_context(|| format!("failed to copy {} to {}", src.display(), dest.display()))?;
    Ok(())
}

/// Prints `diagnostics` (warnings, errors) of `input` to stderr, each with its
/// level, location in `source` and message.
pub(crate) fn emit_diagnostics(diagnostics: &[Diagnostic], source: &str, input: &Path) {
    if diagnostics.is_empty() {
        return;
    }

    let lines = LineIndex::new(source);
    for diagnostic in diagnostics {
        eprintln!("{}", format_diagnostic(diagnostic, source, &lines, input));
        for note in &diagnostic.notes {
            eprintln!("[macroforge]   note: {note}");
        }
        if let Some(help) = &diagnostic.help {
            eprintln!("[macroforge]   help: {help}");
        }
    }
}

/// One diagnostic as the CLI prints it, positioned in `source` as written.
pub(crate) fn format_diagnostic(
    diagnostic: &Diagnostic,
    source: &str,
    lines: &LineIndex,
    input: &Path,
) -> String {
    // Spans are 1-based.
    let (line, col) = diagnostic
        .span
        .map(|span| lines.line_col(source, span.start.saturating_sub(1)))
        .unwrap_or((1, 1));
    format!(
        "[macroforge] {} at {}:{}:{}: {}",
        format!("{:?}", diagnostic.level).to_lowercase(),
        input.display(),
        line,
        col,
        diagnostic.message
    )
}

/// Generate an expanded output path, inserting `.expanded` as the first extension.
/// Examples: `foo.svelte.ts` -> `foo.expanded.svelte.ts`, `foo.ts` -> `foo.expanded.ts`
pub(crate) fn get_expanded_path(input: &Path) -> PathBuf {
    let dir = input.parent().unwrap_or_else(|| Path::new("."));
    let basename = input.file_name().unwrap_or_default().to_string_lossy();

    if let Some(first_dot) = basename.find('.') {
        let name_without_ext = &basename[..first_dot];
        let extensions = &basename[first_dot..];
        dir.join(format!("{}.expanded{}", name_without_ext, extensions))
    } else {
        dir.join(format!("{}.expanded", basename))
    }
}

/// Maps a source-relative path to the path of its generated `.d.ts` type surface,
/// preserving directory structure and any middle extensions.
///
/// Examples: `User.ts` → `User.d.ts`, `types/person-name.svelte.ts` →
/// `types/person-name.svelte.d.ts`, `Button.tsx` → `Button.d.ts`,
/// `User.mts` → `User.d.mts`.
pub(crate) fn type_surface_rel_path(rel: &Path) -> PathBuf {
    let new_name = declaration_path(&rel.file_name().unwrap_or_default().to_string_lossy());

    match rel.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(new_name),
        _ => PathBuf::from(new_name),
    }
}
