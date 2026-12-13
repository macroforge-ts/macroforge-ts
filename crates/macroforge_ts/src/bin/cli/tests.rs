use std::path::{Path, PathBuf};

use crate::atomic_fs::{sibling_with_suffix, swap_dir, write_atomic};
use crate::build::mark_snippets_as_modules;
use crate::cache::{
    CacheEntry, CacheManifest, compute_external_macro_hash, content_hash, normalized_content_hash,
    warm_cache,
};
use crate::expand::{format_diagnostic, get_expanded_path, type_surface_rel_path};
use crate::hash_cache::HashCache;
use crate::lock::{ProjectLock, resolve_project_root};
use crate::package_state::{
    FileStamp, PackageInputs, PackageState, Resolutions, ResolvedPackageConfig, declarative_hash,
    diff_files, output_fingerprint, project_hash, scan_input, state_dir,
};
use crate::wrappers::registries_for_check;
use macroforge_ts::ts_syn::abi::SpanIR;
use macroforge_ts::ts_syn::abi::ir::InterfaceIR;
use macroforge_ts::ts_syn::abi::ir::type_registry::{
    RegistryRead, TypeDefinitionIR, TypeRegistry, TypeRegistryEntry,
};

// =========================================================================
// get_expanded_path tests
// =========================================================================

#[test]
fn test_get_expanded_path_simple_ts() {
    let input = Path::new("src/User.ts");
    let result = get_expanded_path(input);
    assert_eq!(result, PathBuf::from("src/User.expanded.ts"));
}

#[test]
fn test_get_expanded_path_svelte_ts() {
    let input = Path::new("src/lib/demo/types/appointment.svelte.ts");
    let result = get_expanded_path(input);
    assert_eq!(
        result,
        PathBuf::from("src/lib/demo/types/appointment.expanded.svelte.ts")
    );
}

#[test]
fn test_get_expanded_path_tsx() {
    let input = Path::new("components/Button.tsx");
    let result = get_expanded_path(input);
    assert_eq!(result, PathBuf::from("components/Button.expanded.tsx"));
}

#[test]
fn test_get_expanded_path_no_extension() {
    let input = Path::new("src/Makefile");
    let result = get_expanded_path(input);
    assert_eq!(result, PathBuf::from("src/Makefile.expanded"));
}

#[test]
fn test_get_expanded_path_multiple_dots() {
    let input = Path::new("lib/config.test.spec.ts");
    let result = get_expanded_path(input);
    assert_eq!(result, PathBuf::from("lib/config.expanded.test.spec.ts"));
}

#[test]
fn test_get_expanded_path_root_file() {
    let input = Path::new("index.ts");
    let result = get_expanded_path(input);
    assert_eq!(result, PathBuf::from("index.expanded.ts"));
}

// =========================================================================
// type_surface_rel_path tests
// =========================================================================

#[test]
fn test_type_surface_rel_path_simple_ts() {
    let rel = Path::new("User.ts");
    assert_eq!(type_surface_rel_path(rel), PathBuf::from("User.d.ts"));
}

#[test]
fn test_type_surface_rel_path_svelte_ts() {
    let rel = Path::new("types/person-name.svelte.ts");
    assert_eq!(
        type_surface_rel_path(rel),
        PathBuf::from("types/person-name.svelte.d.ts")
    );
}

#[test]
fn test_type_surface_rel_path_tsx() {
    let rel = Path::new("components/Button.tsx");
    assert_eq!(
        type_surface_rel_path(rel),
        PathBuf::from("components/Button.d.ts")
    );
}

#[test]
fn test_type_surface_rel_path_module_kinds() {
    assert_eq!(
        type_surface_rel_path(Path::new("models/user.mts")),
        PathBuf::from("models/user.d.mts")
    );
    assert_eq!(
        type_surface_rel_path(Path::new("models/user.cts")),
        PathBuf::from("models/user.d.cts")
    );
}

#[test]
fn test_type_surface_rel_path_nested() {
    let rel = Path::new("a/b/c/config.ts");
    assert_eq!(
        type_surface_rel_path(rel),
        PathBuf::from("a/b/c/config.d.ts")
    );
}

#[test]
fn test_type_surface_rel_path_root_file() {
    let rel = Path::new("index.ts");
    assert_eq!(type_surface_rel_path(rel), PathBuf::from("index.d.ts"));
}

// =========================================================================
// format_diagnostic tests
// =========================================================================

#[test]
fn diagnostics_print_the_position_as_written() {
    let source = "/** @cfg({ feature: 'never' }) */\nexport const gone = 1;\ntype Pair = $Newtype<string, number>;\n";
    let expansion = macroforge_ts::host::MacroExpander::new()
        .unwrap()
        .expand_source(source, "probe.ts")
        .unwrap();
    let lines = macroforge_ts::line_index::LineIndex::new(source);
    let printed: Vec<String> = expansion
        .diagnostics
        .iter()
        .map(|diagnostic| format_diagnostic(diagnostic, source, &lines, Path::new("probe.ts")))
        .collect();
    assert!(
        printed
            .iter()
            .any(|line| line.starts_with("[macroforge] error at probe.ts:3:13: ")),
        "{printed:?}"
    );
}

// =========================================================================
// ImportRegistry tests
// =========================================================================

/// Parse code and build its ImportRegistry.
fn registry_from_code(code: &str) -> macroforge_ts_syn::ImportRegistry {
    let allocator = macroforge_ts_syn::oxc::allocator::Allocator::default();
    let program = macroforge_ts_syn::parse_program(&allocator, code).expect("failed to parse");
    macroforge_ts_syn::ImportRegistry::from_program(&program, code)
}

#[test]
fn test_extract_imports_named() {
    let code = r#"import { DateTime } from 'effect';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
}

#[test]
fn test_extract_imports_multiple_named() {
    let code = r#"import { DateTime, Duration } from 'effect';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
    assert_eq!(imports.get("Duration"), Some(&"effect".to_string()));
}

#[test]
fn test_extract_imports_type_import() {
    let code = r#"import type { DateTime } from 'effect';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
}

#[test]
fn test_extract_imports_default() {
    let code = r#"import React from 'react';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("React"), Some(&"react".to_string()));
}

#[test]
fn test_extract_imports_namespace() {
    let code = r#"import * as Effect from 'effect';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("Effect"), Some(&"effect".to_string()));
}

#[test]
fn test_extract_imports_scoped_package() {
    let code = r#"import { Schema } from '@effect/schema';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("Schema"), Some(&"@effect/schema".to_string()));
}

#[test]
fn test_extract_imports_subpath() {
    let code = r#"import { DateTime } from 'effect/DateTime';"#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(
        imports.get("DateTime"),
        Some(&"effect/DateTime".to_string())
    );
}

#[test]
fn test_extract_imports_multiple_statements() {
    let code = r#"
            import { DateTime } from 'effect';
            import { ZonedDateTime } from '@internationalized/date';
            import type { Site } from './site.svelte';
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
    assert_eq!(
        imports.get("ZonedDateTime"),
        Some(&"@internationalized/date".to_string())
    );
    assert_eq!(imports.get("Site"), Some(&"./site.svelte".to_string()));
}

#[test]
fn test_extract_imports_tsx_file() {
    // Note: parse_ts_module uses tsx mode by default in macroforge_ts_syn
    let code = r#"
            import React from 'react';
            import { useState } from 'react';
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("React"), Some(&"react".to_string()));
    assert_eq!(imports.get("useState"), Some(&"react".to_string()));
}

#[test]
fn test_extract_imports_empty_code() {
    let code = "export {};";
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert!(imports.is_empty());
}

#[test]
fn test_extract_imports_no_imports() {
    let code = r#"
            const x = 1;
            export function foo() { return x; }
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert!(imports.is_empty());
}

#[test]
fn test_extract_imports_with_jsdoc_decorators() {
    let code = r#"
            import type { DateTime } from 'effect';

            /** @derive(Encode) */
            interface Event {
                /** @endec({ validate: ["nonEmpty"] }) */
                name: string;
                begins: DateTime.DateTime;
            }
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
}

#[test]
fn test_extract_imports_with_real_decorators() {
    let code = r#"
            import type { DateTime } from 'effect';
            import { Component } from '@angular/core';

            @Component({ selector: 'app-root' })
            class AppComponent {
                begins: DateTime.DateTime;
            }
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    assert_eq!(imports.get("DateTime"), Some(&"effect".to_string()));
    assert_eq!(imports.get("Component"), Some(&"@angular/core".to_string()));
}

#[test]
fn test_extract_imports_with_alias() {
    let code = r#"
            import type { Option as EffectOption } from 'effect/Option';
            import { DateTime as EffectDateTime } from 'effect';
        "#;
    let r = registry_from_code(code);
    let imports = r.source_modules();
    let aliases = r.aliases();

    assert_eq!(
        imports.get("EffectOption"),
        Some(&"effect/Option".to_string())
    );
    assert_eq!(imports.get("EffectDateTime"), Some(&"effect".to_string()));

    assert_eq!(aliases.get("EffectOption"), Some(&"Option".to_string()));
    assert_eq!(aliases.get("EffectDateTime"), Some(&"DateTime".to_string()));
}

// =========================================================================
// normalized_content_hash tests
// =========================================================================

#[test]
fn test_normalized_hash_trailing_whitespace() {
    let a = "fn foo() {\n    bar();\n}\n";
    let b = "fn foo() {   \n    bar();   \n}   \n";
    assert_eq!(normalized_content_hash(a), normalized_content_hash(b));
}

#[test]
fn test_normalized_hash_blank_lines() {
    let a = "import { x } from 'y';\n\nexport class Foo {}\n";
    let b = "import { x } from 'y';\n\n\n\nexport class Foo {}\n";
    assert_eq!(normalized_content_hash(a), normalized_content_hash(b));
}

#[test]
fn test_normalized_hash_trailing_newlines() {
    let a = "const x = 1;\n";
    let b = "const x = 1;\n\n\n";
    assert_eq!(normalized_content_hash(a), normalized_content_hash(b));
}

#[test]
fn test_normalized_hash_real_change_differs() {
    let a = "const x = 1;\n";
    let b = "const x = 2;\n";
    assert_ne!(normalized_content_hash(a), normalized_content_hash(b));
}

#[test]
fn test_normalized_hash_indentation_change_differs() {
    let a = "  const x = 1;\n";
    let b = "    const x = 1;\n";
    // Leading indentation IS significant
    assert_ne!(normalized_content_hash(a), normalized_content_hash(b));
}

// =========================================================================
// warm_cache normalized_hash backfill test
// =========================================================================

#[test]
fn test_warm_cache_backfills_normalized_hash() {
    // Simulate a manifest entry from before the normalized_hash feature:
    // source_hash matches the file on disk, but normalized_hash is empty.
    // warm_cache should backfill the normalized_hash without re-expanding.

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cache_dir = root.join(".macroforge").join("cache");
    std::fs::create_dir_all(&cache_dir).unwrap();

    // Write a source file
    let src_dir = root.join("src");
    std::fs::create_dir_all(&src_dir).unwrap();
    let src_file = src_dir.join("test.ts");
    let source = "const x = 1;\n";
    std::fs::write(&src_file, source).unwrap();

    // Create a manifest with an entry that has a matching source_hash
    // but an empty normalized_hash (simulating an old manifest)
    let source_hash = content_hash(source.as_bytes());
    let mut manifest = CacheManifest::new(
        env!("CARGO_PKG_VERSION").to_string(),
        "none".to_string(),
        "none".to_string(),
        "none".to_string(),
    );
    manifest.entries.insert(
        "src/test.ts".to_string(),
        CacheEntry {
            generated_modules: vec![],
            source_hash: source_hash.clone(),
            has_macros: false,
            normalized_hash: String::new(), // empty = old manifest
        },
    );

    // warm_cache should skip re-expansion (source_hash matches)
    // but backfill the normalized_hash
    warm_cache("test", root, &cache_dir, &mut manifest).unwrap();

    let entry = manifest.entries.get("src/test.ts").unwrap();
    assert_eq!(entry.source_hash, source_hash);
    assert!(
        !entry.normalized_hash.is_empty(),
        "normalized_hash should be backfilled"
    );
    assert_eq!(entry.normalized_hash, normalized_content_hash(source));
}

/// The manifest of a project is written the same however its files came to
/// be expanded: its entries in the order of their paths.
#[test]
fn test_manifest_entries_are_written_in_path_order() {
    let mut manifest = CacheManifest::new(
        env!("CARGO_PKG_VERSION").to_string(),
        "none".to_string(),
        "none".to_string(),
        "none".to_string(),
    );
    for path in [
        "src/zeta.ts",
        "src/alpha.ts",
        "src/models/user.ts",
        "src/beta.ts",
    ] {
        manifest.entries.insert(
            path.to_string(),
            CacheEntry {
                generated_modules: vec![],
                source_hash: path.to_string(),
                has_macros: true,
                normalized_hash: path.to_string(),
            },
        );
    }

    let written = serde_json::to_string(&manifest).unwrap();
    let positions: Vec<usize> = [
        "src/alpha.ts",
        "src/beta.ts",
        "src/models/user.ts",
        "src/zeta.ts",
    ]
    .iter()
    .map(|path| written.find(&format!("\"{path}\":")).unwrap())
    .collect();
    assert!(positions.is_sorted(), "{written}");
}

// =========================================================================
// write_atomic tests
// =========================================================================

#[test]
fn test_write_atomic_creates_missing_parents() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("deeply").join("nested").join("out.json");

    write_atomic(&target, b"{}").unwrap();

    assert_eq!(std::fs::read_to_string(&target).unwrap(), "{}");
}

#[test]
fn test_write_atomic_replaces_existing_content() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("registry.json");
    std::fs::write(&target, "old and considerably longer contents").unwrap();

    write_atomic(&target, b"new").unwrap();

    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
}

/// A device is written to, and stays the device it was.
#[cfg(unix)]
#[test]
fn test_write_atomic_writes_through_to_a_device() {
    use std::os::unix::fs::FileTypeExt;

    let null = std::path::Path::new("/dev/null");
    write_atomic(null, b"discarded").unwrap();

    assert!(
        std::fs::metadata(null)
            .unwrap()
            .file_type()
            .is_char_device()
    );
}

/// A link to a file is replaced by the file written, and what it pointed at
/// is left as it was: only a stream is written through.
#[cfg(unix)]
#[test]
fn test_write_atomic_does_not_write_through_a_link_to_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let pointed_at = dir.path().join("kept.txt");
    std::fs::write(&pointed_at, "kept as it was").unwrap();
    let link = dir.path().join("out.txt");
    std::os::unix::fs::symlink(&pointed_at, &link).unwrap();

    write_atomic(&link, b"new").unwrap();

    assert_eq!(
        std::fs::read_to_string(&pointed_at).unwrap(),
        "kept as it was"
    );
    assert_eq!(std::fs::read_to_string(&link).unwrap(), "new");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_file());
}

#[test]
fn test_write_atomic_leaves_no_temp_files_behind() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.txt");

    write_atomic(&target, b"contents").unwrap();

    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name != "out.txt")
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files should not survive a successful write: {leftovers:?}"
    );
}

// =========================================================================
// swap_dir tests
// =========================================================================

/// Creates `dir/marker.txt` containing `marker`, creating `dir` if needed.
fn populate_dir(dir: &Path, marker: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("marker.txt"), marker).unwrap();
}

#[test]
fn test_swap_dir_replaces_a_populated_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dist");
    let staging = sibling_with_suffix(&dest, "macroforge-staging");
    populate_dir(&dest, "old");
    populate_dir(&staging, "new");
    // A file only the old tree had must not survive the swap.
    std::fs::write(dest.join("stale.txt"), "stale").unwrap();

    swap_dir(&staging, &dest).unwrap();

    assert_eq!(
        std::fs::read_to_string(dest.join("marker.txt")).unwrap(),
        "new"
    );
    assert!(
        !dest.join("stale.txt").exists(),
        "the swap must replace the destination, not merge into it"
    );
    assert!(!staging.exists(), "staging should have been consumed");
}

#[test]
fn test_swap_dir_creates_a_missing_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dist");
    let staging = sibling_with_suffix(&dest, "macroforge-staging");
    populate_dir(&staging, "new");

    swap_dir(&staging, &dest).unwrap();

    assert_eq!(
        std::fs::read_to_string(dest.join("marker.txt")).unwrap(),
        "new"
    );
}

#[test]
fn test_swap_dir_leaves_the_destination_intact_when_staging_is_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dist");
    let staging = sibling_with_suffix(&dest, "macroforge-staging");
    populate_dir(&dest, "old");

    let err = swap_dir(&staging, &dest).unwrap_err();

    assert!(
        err.to_string().contains("does not exist"),
        "unexpected error: {err}"
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("marker.txt")).unwrap(),
        "old",
        "a failed swap must not disturb the existing output"
    );
}

#[test]
fn test_sibling_with_suffix_stays_at_the_same_depth() {
    // svelte-package writes .d.ts.map `sources` relative to the output
    // directory, so a staging path at a different depth would bake the wrong
    // number of `../` segments into the published sourcemaps.
    let dest = Path::new("packages/lib/dist");
    let staging = sibling_with_suffix(dest, "macroforge-staging");

    assert_eq!(staging.parent(), dest.parent());
    assert_eq!(
        staging.components().count(),
        dest.components().count(),
        "staging must sit at the same depth as the destination"
    );
}

// =========================================================================
// ProjectLock tests
// =========================================================================

#[test]
fn test_project_lock_is_reentrant_within_a_process() {
    // A second flock on a different descriptor would deadlock against the
    // first, so nested acquisitions have to be refcounted rather than
    // re-locked. This test hangs rather than fails if that regresses.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let outer = ProjectLock::acquire(root, "cache", false).unwrap();
    let inner = ProjectLock::acquire(root, "cache", false).unwrap();

    assert!(root.join(".macroforge").join(".lock").exists());

    drop(inner);
    drop(outer);

    // Fully released, so a fresh acquisition succeeds immediately.
    drop(ProjectLock::acquire(root, "cache", false).unwrap());
}

#[test]
fn test_project_lock_records_its_holder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let lock = ProjectLock::acquire(root, "svelte-package", false).unwrap();

    let record = std::fs::read_to_string(root.join(".macroforge").join(".lock")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&record).unwrap();
    assert_eq!(
        parsed["pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    assert_eq!(parsed["command"].as_str().unwrap(), "svelte-package");

    drop(lock);
}

#[test]
fn test_a_released_lock_names_no_holder() {
    // The lock file outlives the lock; a record left in it would name a
    // process that no longer holds anything.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    drop(ProjectLock::acquire(root, "cache", false).unwrap());

    let record = std::fs::read_to_string(root.join(".macroforge").join(".lock")).unwrap();
    assert_eq!(record, "");
}

#[test]
fn test_checking_a_project_without_macros_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join("plain.ts"),
        "export interface Plain { id: string }\n",
    )
    .unwrap();

    assert!(registries_for_check(root, "tsc").unwrap().is_none());
    assert!(!root.join(".macroforge").exists());
}

#[test]
fn test_checking_a_project_with_macros_writes_its_registries() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join("user.ts"),
        "/** @derive(Debug) */\nexport class User { id: string }\n",
    )
    .unwrap();

    let paths = registries_for_check(root, "tsc").unwrap();
    assert!(paths.is_some_and(|paths| paths.types.is_file() && paths.declarative.is_file()));
    let record = std::fs::read_to_string(root.join(".macroforge").join(".lock")).unwrap();
    assert_eq!(
        record, "",
        "the lock is released once the registries are written"
    );
}

#[test]
fn test_a_checker_project_root_is_its_config_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("app")).unwrap();

    assert_eq!(
        crate::config_dir(&root.join("app").join("tsconfig.json")),
        root.join("app")
    );
    assert_eq!(crate::config_dir(&root.join("app")), root.join("app"));
    assert_eq!(
        crate::config_dir(Path::new("tsconfig.json")),
        PathBuf::from(".")
    );
}

#[test]
fn test_resolve_project_root_canonicalizes_equivalent_paths() {
    // Two spellings of one project must produce one lock key, or the lock
    // silently stops excluding anything.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src")).unwrap();

    let direct = resolve_project_root(Some(root), root);
    let indirect = resolve_project_root(Some(&root.join("src").join("..")), root);

    assert_eq!(direct, indirect);
}

#[test]
fn test_resolve_project_root_keeps_a_path_that_does_not_exist_yet() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("not-created-yet");

    assert_eq!(
        resolve_project_root(Some(&missing), tmp.path()),
        Some(missing)
    );
}

#[test]
fn test_resolve_project_root_walks_up_to_the_nearest_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("deno.json"), "{}").unwrap();
    let file = app.join("src").join("user.ts");
    std::fs::write(&file, "export {};\n").unwrap();

    assert_eq!(
        resolve_project_root(None, &file),
        Some(app.canonicalize().unwrap())
    );
}

#[test]
fn test_resolve_project_root_prefers_a_nested_project_over_its_parent() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("package.json"), "{}").unwrap();
    let nested = tmp.path().join("packages").join("lib");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("macroforge.config.ts"), "export default {};\n").unwrap();

    assert_eq!(
        resolve_project_root(None, &nested),
        Some(nested.canonicalize().unwrap())
    );
}

// =========================================================================
// svelte-package build state tests
// =========================================================================

fn no_extensions() -> Vec<String> {
    Vec::new()
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
}

#[test]
fn test_scan_input_sees_every_file_the_packager_does() {
    // `@sveltejs/package` walks the input directory with a plain readdir: no
    // gitignore, no extension filter, dotfiles included. Anything this scan
    // hides is a file whose change would go unnoticed.
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("lib");

    write(&input.join(".npmignore"), "x\n");
    write(&input.join("logo.svg"), "<svg/>\n");
    write(&input.join("nested/a.ts"), "export const a = 1;\n");
    write(&tmp.path().join(".gitignore"), "lib/nested\n");

    let stamps = scan_input(&input, &no_extensions(), None).unwrap();
    let found: Vec<&str> = stamps.keys().map(String::as_str).collect();

    assert_eq!(found, vec![".npmignore", "logo.svg", "nested/a.ts"]);
}

#[test]
fn test_scan_input_ignores_formatting_in_code_but_not_in_data() {
    // A `.ts` file is transpiled on the way into the package, so its layout is
    // discarded anyway. A `.json` file is copied through byte for byte.
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("lib");

    write(&input.join("a.ts"), "const x = 1;\n");
    write(&input.join("a.json"), "{\"x\":1}\n");
    let before = scan_input(&input, &no_extensions(), None).unwrap();

    write(&input.join("a.ts"), "const x = 1;   \n\n\n");
    write(&input.join("a.json"), "{\"x\":1}   \n\n\n");
    let after = scan_input(&input, &no_extensions(), None).unwrap();

    let changes = diff_files(&before, &after);
    assert_eq!(changes.changed, vec!["a.json"]);
    assert!(changes.removed.is_empty());
}

#[test]
fn test_configured_component_extensions_ignore_formatting_too() {
    // `config.extensions` can name something other than `.svelte`, and those
    // files are components rather than data.
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("lib");
    let extensions = vec![".svx".to_string()];

    write(&input.join("a.svx"), "# title\n");
    write(&input.join("b.txt"), "title\n");
    let before = scan_input(&input, &extensions, None).unwrap();

    write(&input.join("a.svx"), "# title   \n\n");
    write(&input.join("b.txt"), "title   \n\n");
    let after = scan_input(&input, &extensions, None).unwrap();

    let changes = diff_files(&before, &after);
    assert_eq!(changes.changed, vec!["b.txt"]);
}

#[test]
fn test_diff_files_reports_additions_and_removals() {
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("lib");

    write(&input.join("keep.ts"), "const keep = 1;\n");
    write(&input.join("gone.ts"), "const gone = 1;\n");
    let before = scan_input(&input, &no_extensions(), None).unwrap();

    std::fs::remove_file(input.join("gone.ts")).unwrap();
    write(&input.join("added.ts"), "const added = 1;\n");
    let after = scan_input(&input, &no_extensions(), None).unwrap();

    let changes = diff_files(&before, &after);
    assert_eq!(changes.changed, vec!["added.ts"]);
    assert_eq!(changes.removed, vec!["gone.ts"]);
}

#[test]
fn test_output_fingerprint_reports_a_missing_directory() {
    let tmp = tempfile::tempdir().unwrap();

    assert_eq!(
        output_fingerprint(&tmp.path().join("dist")).unwrap(),
        "missing"
    );
}

#[test]
fn test_output_fingerprint_tracks_content_size_not_mtime() {
    let tmp = tempfile::tempdir().unwrap();
    let dist = tmp.path().join("dist");

    write(&dist.join("index.js"), "export const a = 1;\n");
    let original = output_fingerprint(&dist).unwrap();

    // Rewriting identical bytes moves the mtime and nothing else; a rebuild
    // triggered by that alone would make every `touch` a full repackage.
    write(&dist.join("index.js"), "export const a = 1;\n");
    assert_eq!(output_fingerprint(&dist).unwrap(), original);

    write(&dist.join("index.js"), "export const a = 12;\n");
    assert_ne!(output_fingerprint(&dist).unwrap(), original);
}

#[test]
fn test_output_fingerprint_notices_a_deleted_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dist = tmp.path().join("dist");

    write(&dist.join("index.js"), "export const a = 1;\n");
    write(&dist.join("types/user.js"), "export const b = 2;\n");
    let original = output_fingerprint(&dist).unwrap();

    std::fs::remove_file(dist.join("types/user.js")).unwrap();
    assert_ne!(output_fingerprint(&dist).unwrap(), original);
}

#[test]
fn test_declarative_hash_notices_a_changed_macro() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(".macroforge/declarative-registry.json");

    write(&path, r#"{"by_file":{"a.ts":{"n":1}}}"#);
    let original = declarative_hash(tmp.path()).unwrap();

    write(&path, r#"{"by_file":{"a.ts":{"n":2}}}"#);
    assert_ne!(declarative_hash(tmp.path()).unwrap(), original);
}

#[test]
fn test_declarative_hash_requires_the_scanned_registry() {
    // The scan writes the registry before the hash is taken, so a missing one
    // means the scan failed; hashing a placeholder would hide that.
    let tmp = tempfile::tempdir().unwrap();
    assert!(declarative_hash(tmp.path()).is_err());
}

#[test]
fn test_project_hash_skips_dependencies_and_the_output_directory() {
    // The output directory is a build's own product. Counting it as an input
    // would make every successful run invalidate the next one.
    let tmp = tempfile::tempdir().unwrap();
    let dist = tmp.path().join("dist");

    write(&tmp.path().join("src/lib/a.ts"), "export const a = 1;\n");
    write(&dist.join("a.js"), "export const a = 1;\n");
    let original = project_hash(tmp.path(), &dist, &mut HashCache::default()).unwrap();

    write(&dist.join("a.js"), "export const a = 999;\n");
    write(&dist.join("a.ts"), "export const a = 999;\n");
    write(
        &tmp.path().join("node_modules/dep/index.ts"),
        "export {};\n",
    );
    assert_eq!(
        project_hash(tmp.path(), &dist, &mut HashCache::default()).unwrap(),
        original
    );

    write(&tmp.path().join("src/lib/a.ts"), "export const a = 2;\n");
    assert_ne!(
        project_hash(tmp.path(), &dist, &mut HashCache::default()).unwrap(),
        original
    );
}

#[test]
fn test_project_hash_ignores_formatting() {
    let tmp = tempfile::tempdir().unwrap();
    let dist = tmp.path().join("dist");

    write(&tmp.path().join("src/a.ts"), "export const a = 1;\n");
    let original = project_hash(tmp.path(), &dist, &mut HashCache::default()).unwrap();

    write(&tmp.path().join("src/a.ts"), "export const a = 1;   \n\n\n");
    assert_eq!(
        project_hash(tmp.path(), &dist, &mut HashCache::default()).unwrap(),
        original
    );
}

#[test]
fn test_unreadable_state_is_treated_as_a_first_run() {
    // State is a cache, not a source of truth. A file truncated by a crash or
    // written by a future version has to degrade into a full rebuild, because
    // failing the build over it would leave no way to recover except by hand.
    let tmp = tempfile::tempdir().unwrap();

    write(&state_dir(tmp.path()).join("state.json"), "{ not json");
    assert!(PackageState::load(tmp.path()).is_none());

    write(
        &state_dir(tmp.path()).join("state.json"),
        r#"{"inputs":{"version":"0.0.0"}}"#,
    );
    assert!(PackageState::load(tmp.path()).is_none());
}

#[test]
fn test_external_macro_hash_finds_a_workspace_root_package() {
    // A workspace installs the macro package once, at the repository root, so a
    // package building from `apps/web` has no `node_modules` of its own. Missing
    // it pins the hash at "none", and a rebuilt macro then invalidates nothing :
    // every consumer silently keeps serving the previous build's expansions.
    let tmp = tempfile::tempdir().unwrap();
    let workspace = tmp.path();
    let project = workspace.join("apps/web");
    std::fs::create_dir_all(&project).unwrap();

    let macros = workspace.join("node_modules/@acme/macros");
    write(
        &macros.join("pkg/macros.js"),
        "export function __macroforgeRunThing() {}",
    );
    write(&macros.join("pkg/macros_bg.wasm"), "binary");

    let found = compute_external_macro_hash(&project, &mut HashCache::default());
    assert_ne!(
        found, "none",
        "a macro package at the workspace root should be found from a nested project"
    );

    // And rebuilding it has to move the hash, or nothing downstream reruns.
    write(&macros.join("pkg/macros_bg.wasm"), "a different binary");
    assert_ne!(
        compute_external_macro_hash(&project, &mut HashCache::default()),
        found,
        "a rebuilt macro artifact should invalidate the cache"
    );
}

#[test]
fn test_external_macro_hash_ignores_packages_without_the_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("apps/web");
    std::fs::create_dir_all(&project).unwrap();

    let plain = tmp.path().join("node_modules/left-pad");
    write(&plain.join("index.js"), "module.exports = () => {};");

    assert_eq!(
        compute_external_macro_hash(&project, &mut HashCache::default()),
        "none"
    );
}

// =========================================================================
// expanded-tree reuse tests
// =========================================================================

/// A state recording one macro module, with every hash at a known value.
fn recorded_state(files: &[&str]) -> PackageState {
    PackageState {
        inputs: PackageInputs {
            version: "1.0.0".to_string(),
            engine_hash: "engine-a".to_string(),
            config_hash: "config-a".to_string(),
            external_macro_hash: "macros-a".to_string(),
            resolver_hash: "resolver-a".to_string(),
            project_hash: "project-a".to_string(),
            tool_hashes: [("tsconfig".to_string(), "tsconfig-a".to_string())]
                .into_iter()
                .collect(),
            files: files
                .iter()
                .map(|rel| {
                    (
                        (*rel).to_string(),
                        FileStamp {
                            source_hash: format!("{rel}-source"),
                            normalized_hash: format!("{rel}-normalized"),
                            stat: None,
                        },
                    )
                })
                .collect(),
            output_fingerprint: "output-a".to_string(),
        },
        resolved: ResolvedPackageConfig {
            input: PathBuf::from("/project/src/lib"),
            extensions: vec![".svelte".to_string()],
        },
        declarative_hash: "declarative-a".to_string(),
        module_reads: Default::default(),
        expanded_entries: files.iter().map(|rel| (*rel).to_string()).collect(),
        generated_modules: Default::default(),
    }
}

#[test]
fn test_a_rebuilt_cli_re_expands_every_artifact() {
    // The built-in derives are linked into the CLI, so one built from a
    // checkout generates different code at the version the tree was expanded
    // by. No source file moves, and neither does the version.
    let state = recorded_state(&["types/person-name.ts"]);
    let mut current = state.inputs.clone();
    current.engine_hash = "engine-b".to_string();

    assert_eq!(
        state.stale_reason(&current).as_deref(),
        Some("the macroforge CLI was rebuilt"),
        "a rebuilt CLI must trigger a run at all"
    );
    assert_eq!(
        state.expansion_stale_reason(&current, &state.declarative_hash),
        Some("the macroforge CLI was rebuilt"),
        "and that run must produce every expansion again, not reuse the tree"
    );
}

#[test]
fn test_a_rebuilt_macro_binary_re_expands_every_artifact() {
    // The reported defect: rebuilding a macro package moves no source file, so
    // the change comparison finds nothing to do and the packager is handed the
    // previous binary's expansions. The run reports a rebuild and publishes a
    // package the new macro never produced.
    let state = recorded_state(&["types/person-name.ts"]);
    let mut current = state.inputs.clone();
    current.external_macro_hash = "macros-b".to_string();

    assert_eq!(
        state.stale_reason(&current).as_deref(),
        Some("external macro binary changed"),
        "a rebuilt macro binary must trigger a run at all"
    );
    assert_eq!(
        state.expansion_stale_reason(&current, &state.declarative_hash),
        Some("the external macro binary changed"),
        "and that run must produce every expansion again, not reuse the tree"
    );
}

#[test]
fn test_an_upgraded_macroforge_re_expands_every_artifact() {
    // The expanded tree outlives an upgrade (it is persisted under
    // `.macroforge/`), so a new engine that generates different code would
    // otherwise republish the previous one's output verbatim.
    let state = recorded_state(&["types/person-name.ts"]);
    let mut current = state.inputs.clone();
    current.version = "1.0.1".to_string();

    assert_eq!(
        state.expansion_stale_reason(&current, &state.declarative_hash),
        Some("the macroforge version changed")
    );
}

#[test]
fn test_a_changed_macroforge_config_re_expands_every_artifact() {
    // `foreignTypes` and the `cfg` flags feed straight into generated code.
    let state = recorded_state(&["types/person-name.ts"]);
    let mut current = state.inputs.clone();
    current.config_hash = "config-b".to_string();

    assert_eq!(
        state.expansion_stale_reason(&current, &state.declarative_hash),
        Some("the macroforge config changed")
    );
}

#[test]
fn test_a_changed_declarative_macro_re_expands_every_artifact() {
    // A declarative macro can expand anywhere, so no lookup names its users.
    let state = recorded_state(&["types/person-name.ts"]);

    assert_eq!(
        state.expansion_stale_reason(&state.inputs, "declarative-b"),
        Some("the project's declarative macros changed")
    );
}

/// A registry holding one interface per `(name, is_exported)`.
fn registry_of(types: &[(&str, bool)]) -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    for (name, is_exported) in types {
        registry.insert(
            TypeRegistryEntry {
                name: (*name).to_string(),
                file_path: format!("/project/src/{name}.ts"),
                is_exported: *is_exported,
                exported_as: Vec::new(),
                re_exported: Vec::new(),
                definition: TypeDefinitionIR::Interface(InterfaceIR {
                    name: (*name).to_string(),
                    span: SpanIR::new(0, 0),
                    body_span: SpanIR::new(0, 0),
                    type_params: vec![],
                    heritage: vec![],
                    decorators: vec![],
                    fields: vec![],
                    methods: vec![],
                }),
                file_imports: vec![],
            },
            "/project",
        );
    }
    registry
}

#[test]
fn test_a_changed_type_re_expands_only_the_modules_that_read_it() {
    let before = registry_of(&[("User", true), ("Order", true)]);
    let mut resolutions = Resolutions::new(&before);
    let mut state = recorded_state(&["user-form.ts", "order-form.ts"]);
    for (module, name) in [("user-form.ts", "User"), ("order-form.ts", "Order")] {
        let reads = [RegistryRead::Name(name.to_string())].into_iter().collect();
        state
            .module_reads
            .insert(module.to_string(), resolutions.stamps(&reads).unwrap());
    }

    let unchanged = registry_of(&[("User", true), ("Order", true)]);
    assert!(
        state
            .stale_readers(&mut Resolutions::new(&unchanged))
            .unwrap()
            .is_empty()
    );

    let after = registry_of(&[("User", false), ("Order", true)]);
    assert_eq!(
        state.stale_readers(&mut Resolutions::new(&after)).unwrap(),
        vec!["user-form.ts".to_string()]
    );
}

#[test]
fn test_a_module_with_no_recorded_lookups_is_re_expanded() {
    // Nothing recorded means nothing is known about what it read.
    let registry = registry_of(&[("User", true)]);
    let state = recorded_state(&["user-form.ts"]);
    assert_eq!(
        state
            .stale_readers(&mut Resolutions::new(&registry))
            .unwrap(),
        vec!["user-form.ts".to_string()]
    );
}

#[test]
fn test_repackaging_alone_keeps_the_expanded_tree() {
    // The counterweight: everything that changes how sources are *packaged*
    // leaves the expansions correct, and re-expanding a whole library over a
    // deleted `dist` would give back the cost the incremental path exists for.
    let state = recorded_state(&["types/person-name.ts"]);
    let mut current = state.inputs.clone();
    current.output_fingerprint = crate::package_state::MISSING_OUTPUT.to_string();
    current
        .tool_hashes
        .insert("tsconfig".to_string(), "tsconfig-b".to_string());

    assert!(state.stale_reason(&current).is_some());
    assert_eq!(
        state.expansion_stale_reason(&current, &state.declarative_hash),
        None
    );
}

// =========================================================================
// macroforge build output
// =========================================================================

#[test]
fn snippets_are_marked_as_modules() -> anyhow::Result<()> {
    let pkg = tempfile::tempdir()?;
    std::fs::create_dir_all(pkg.path().join("snippets/macroforge_ts-0"))?;

    mark_snippets_as_modules(pkg.path())?;

    let manifest = std::fs::read_to_string(pkg.path().join("snippets/package.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;
    assert_eq!(parsed["type"], "module");
    Ok(())
}

#[test]
fn a_package_without_snippets_gets_no_marker() -> anyhow::Result<()> {
    let pkg = tempfile::tempdir()?;

    mark_snippets_as_modules(pkg.path())?;

    assert!(!pkg.path().join("snippets").exists());
    Ok(())
}
