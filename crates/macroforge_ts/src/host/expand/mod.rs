//! # Macro Expansion Engine
//!
//! This module provides the core expansion functionality for TypeScript macros.
//! It handles classes, interfaces, enums, and type aliases, runs external
//! macro packages compiled to wasm, and provides source mapping for IDE integration.
//!
//! ## Architecture Overview
//!
//! ```text
//! Source Code + AST
//!        │
//!        ▼
//! ┌──────────────────────────────────────────┐
//! │            MacroExpander                  │
//! │                                           │
//! │  0. Pre-passes, each on the last's output │
//! │     - attributes_prepass(): @cfg etc.     │
//! │     - buildtime_prepass(): @buildtime     │
//! │     - declarative_prepass(): `$name(...)` │
//! │       call macros                         │
//! │                                           │
//! │  1. Lower the AST to IR (ClassIR, etc.)   │
//! │                                           │
//! │  2. collect_macro_patches()               │
//! │     - Find @derive decorators and         │
//! │       attribute-macro annotations         │
//! │     - Dispatch derives, then attribute    │
//! │       macros (which see derive output)    │
//! │     - Collect patches from each macro     │
//! │                                           │
//! │  3. apply_and_finalize_expansion()        │
//! │     - Apply patches to source code        │
//! │     - Generate source mapping             │
//! │     - Optionally strip decorators         │
//! └──────────────────────────────────────────┘
//!        │
//!        ▼
//!  MacroExpansion
//!  (expanded code + diagnostics + source mapping)
//! ```
//!
//! ## Key Types
//!
//! - [`MacroExpander`] - The main expansion engine
//! - [`MacroExpansion`] - Result of expansion with code, diagnostics, mapping
//! - `LoweredItems` - IR representations of TypeScript declarations
//!
//! ## External Macro Loading
//!
//! When a macro is not found in the built-in registry, the expander can
//! load external macros compiled to wasm. This enables:
//!
//! - User-defined macros written in Rust with `#[ts_macro_derive]`
//! - Workspace-local macros in monorepos
//! - npm-published macro packages
//!
//! The CLI finds the package under `node_modules`, instantiates its wasm with
//! wasmtime and calls its `__macroforge_ffi_*` exports. The wasm engine, running
//! in JS, loads the package with `require` from the project root and calls its
//! `__macroforgeGetManifest*` and `__macroforgeRun*` exports instead.
//!
//! ## Usage Example
//!
//! ```rust,no_run
//! use macroforge_ts::host::{MacroExpander, DiagnosticLevel, Result};
//!
//! fn example() -> Result<()> {
//!     let expander = MacroExpander::new()?;
//!
//!     let source = r#"
//!         /** @derive(Debug) */
//!         class User { name: string; }
//!     "#;
//!
//!     // Simple API - handles parsing internally
//!     let expansion = expander.expand_source(source, "file.ts")?;
//!
//!     // Check for errors
//!     for diag in &expansion.diagnostics {
//!         if diag.level == DiagnosticLevel::Error {
//!             eprintln!("Error: {}", diag.message);
//!         }
//!     }
//!
//!     // Use the expanded code
//!     println!("{}", expansion.code);
//!     Ok(())
//! }
//! ```

mod declarations;
mod derive_requirements;
pub(crate) mod derive_scope;
mod derive_targets;
mod external_loader;
mod helpers;
pub mod imports;
mod modules;
mod registration;
#[cfg(test)]
mod tests;
/// Only the native host instantiates wasm; a wasm build reaches macros through
/// its JS callbacks instead.
#[cfg(not(target_arch = "wasm32"))]
mod wasm_loader;

use std::collections::HashMap;
use std::sync::Arc;

use crate::ts_syn::abi::ir::type_registry::{TypeDefinitionIR, TypeRegistryEntry};
use crate::ts_syn::abi::ir::{module_gives_functions, relative_module_specifier};
use crate::ts_syn::abi::{
    ClassIR, DecoratorIR, Diagnostic, DiagnosticLevel, EnumIR, FunctionIR, InterfaceIR,
    MacroContextIR, MacroResult, Patch, SourceMapping, SpanIR, TargetIR, TypeAliasIR,
};
use crate::ts_syn::{
    lower_classes, lower_enums, lower_functions, lower_interfaces, lower_type_aliases,
};

use super::{
    MacroConfig, MacroDispatcher, MacroError, MacroRegistry, PatchCollector, Result, derived,
};

use derive_scope::Declares;
pub(crate) use derive_targets::{
    AttributeTarget, AttributeTargetIR, DeriveTargetIR, SpanKey, collect_attribute_targets,
    collect_derive_targets, diagnostic_span_for_derive, find_macro_name_span,
};
pub(crate) use external_loader::ExternalMacroLoader;
use external_loader::resolve_external_decorator_names;
use helpers::{
    class_body_payload, derive_insert_pos, extract_function_names_from_patches,
    find_macro_comment_span, get_derive_target_name, split_by_markers,
};
use imports::{check_builtin_import_warnings, external_type_function_import_patches};
use registration::register_packages;

/// Default module path for built-in derive macros
const DERIVE_MODULE_PATH: &str = "@macro/derive";

/// Result of macro expansion.
///
/// Contains the expanded source code along with diagnostics, IR representations
/// of all discovered declarations, and an optional source mapping for IDE integration.
#[derive(Debug, Clone)]
pub struct MacroExpansion {
    /// The expanded source code after macro processing.
    pub code: String,
    /// Companion modules to emit beside this file, with relative paths.
    pub generated_modules: Vec<crate::GeneratedModule>,
    /// Diagnostics (errors, warnings, info) generated during expansion, with
    /// spans in the source as written.
    pub diagnostics: Vec<Diagnostic>,
    /// Whether any macros were expanded (i.e., source code was modified).
    pub changed: bool,
    /// The file's `.d.ts` surface, when any macro generated type declarations.
    pub type_output: Option<String>,
    /// Declarations `type_output` could not type exactly, such as an export
    /// whose type is only inferred. Reported where the surface is written.
    pub type_output_diagnostics: Vec<Diagnostic>,
    /// All classes found in the source, lowered to IR.
    pub classes: Vec<ClassIR>,
    /// All interfaces found in the source, lowered to IR.
    pub interfaces: Vec<InterfaceIR>,
    /// All enums found in the source, lowered to IR.
    pub enums: Vec<EnumIR>,
    /// All type aliases found in the source, lowered to IR.
    pub type_aliases: Vec<TypeAliasIR>,
    /// Bidirectional source mapping between original and expanded code positions.
    pub source_mapping: Option<SourceMapping>,
    /// Absolute paths of every file read by `@buildtime` declarations.
    pub buildtime_dependencies: Vec<std::path::PathBuf>,
    /// The type registry lookups the expansion made, when it was asked to
    /// record them. `None` means nothing recorded, not that nothing was read.
    pub registry_reads:
        Option<std::collections::BTreeSet<crate::ts_syn::abi::ir::type_registry::RegistryRead>>,
}

/// Core macro expansion engine
///
/// This struct provides the expansion logic that can be reused by any macro package.
/// Each macro package creates its own instance, which will use that package's
/// local inventory of macros.
///
/// A clone shares the macro registry, the loader and the project registries
/// with the expander it came from, so cloning a built expander is cheap: see
/// [`MacroExpander::pooled`].
#[derive(Clone)]
pub struct MacroExpander {
    pub dispatcher: MacroDispatcher,
    config: MacroConfig,
    /// Whether to keep decorators in emitted output (used only by host integrations that need mapping)
    keep_decorators: bool,
    /// Additional decorator module names from external macros
    external_decorator_modules: Vec<String>,
    external_loader: Option<Arc<ExternalMacroLoader>>,
    /// Project-wide type registry for build-time type awareness.
    /// When set, macros receive type information about all types in the project.
    type_registry: crate::ts_syn::abi::ir::type_registry::TypeRegistry,
    /// Project-wide declarative macro registry for cross-file
    /// `/** import macro */` resolution. Built during the same project
    /// scan as `type_registry`.
    declarative_registry: Option<Arc<crate::host::declarative::ProjectDeclarativeRegistry>>,
    /// Build mode for reverse-monomorphization. Defaults to `Dev`.
    /// Controls whether `ShareOnly` / `ShareAnyway` / `Auto` macros
    /// emit their shared runtime form or inline expand form.
    build_mode: crate::host::declarative::BuildMode,
    /// The project's `macroforge.config.*`, read by the attribute and
    /// `@buildtime` pre-passes.
    project_config: Arc<crate::host::MacroforgeConfig>,
}

/// Expanders built once per process, by project root and configuration.
/// Building one registers every macro package the configuration names, which
/// is work each file of a project would otherwise repeat.
static EXPANDER_BASES: std::sync::LazyLock<
    std::sync::Mutex<HashMap<(std::path::PathBuf, MacroConfig), MacroExpander>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Expansion runs on whichever thread the host picks, including a rayon pool.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MacroExpander>();
};

type ContextFactory = Box<dyn Fn(String, String) -> MacroContextIR>;

/// What the declarative pre-pass produced.
struct DeclarativeOutcome<'a> {
    /// The rewritten source and its mapping back to the input, when a
    /// declarative macro fired.
    rewritten: Option<crate::host::patch_applicator::ApplyResult>,
    diagnostics: Vec<Diagnostic>,
    /// The parse of the unchanged source, for the main pass to reuse; `None`
    /// when the source was rewritten or never parsed.
    parsed: Option<oxc::parser::ParserReturn<'a>>,
}

impl<'a> DeclarativeOutcome<'a> {
    fn unchanged(
        diagnostics: Vec<Diagnostic>,
        parsed: Option<oxc::parser::ParserReturn<'a>>,
    ) -> Self {
        Self {
            rewritten: None,
            diagnostics,
            parsed,
        }
    }
}

/// What a pre-pass produced, with its parse of the source when it left the
/// source unchanged, so the next pass reuses it.
struct PrepassStage<'a, T> {
    output: T,
    parsed: Option<oxc::parser::ParserReturn<'a>>,
}

/// Renders an Oxc parse failure as one line.
fn join_parse_diagnostics(diagnostics: &[oxc::diagnostics::OxcDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic.to_string())
        .collect::<Vec<_>>()
        .join("; ")
}

/// `mapping` followed by the stage that produced `step`, if that stage changed
/// anything.
fn then_mapping(
    mapping: Option<SourceMapping>,
    step: Option<&crate::host::patch_applicator::ApplyResult>,
) -> Option<SourceMapping> {
    match (mapping, step) {
        (Some(mapping), Some(step)) => Some(mapping.compose(&step.mapping)),
        (None, Some(step)) => Some(step.mapping.clone()),
        (mapping, None) => mapping,
    }
}

/// Moves each diagnostic span from a stage's input onto the file as written.
/// A span in generated code lands where that code was inserted.
fn map_diagnostic_spans(diagnostics: &mut [Diagnostic], mapping: Option<&SourceMapping>) {
    let Some(mapping) = mapping else {
        return;
    };
    for span in diagnostics
        .iter_mut()
        .filter_map(|diagnostic| diagnostic.span.as_mut())
    {
        // Spans are 1-based, mappings 0-based.
        let (start, end) =
            mapping.span_to_original(span.start.saturating_sub(1), span.end.saturating_sub(1));
        *span = SpanIR::new(start + 1, end + 1);
    }
}

/// Lowered IR representations of TypeScript declarations
#[derive(Clone)]
pub(crate) struct LoweredItems {
    pub classes: Vec<ClassIR>,
    pub interfaces: Vec<InterfaceIR>,
    pub enums: Vec<EnumIR>,
    pub type_aliases: Vec<TypeAliasIR>,
    pub functions: Vec<FunctionIR>,
    pub imports: crate::host::import_registry::ImportRegistry,
}

impl LoweredItems {
    pub(crate) fn is_empty(&self) -> bool {
        self.classes.is_empty()
            && self.interfaces.is_empty()
            && self.enums.is_empty()
            && self.type_aliases.is_empty()
            && self.functions.is_empty()
    }
}

/// `derive` and every builtin decorator annotation, lowercased: the names
/// every file's lowering recognizes, built once.
static BUILTIN_ANNOTATIONS: std::sync::LazyLock<std::collections::HashSet<String>> =
    std::sync::LazyLock::new(|| {
        std::iter::once("derive")
            .chain(derived::decorator_annotation_names())
            .map(str::to_ascii_lowercase)
            .collect()
    });

impl MacroExpander {
    /// Create a new expander with the local registry populated from inventory.
    ///
    /// Discovers the project configuration by searching upward from the current
    /// directory for a `macroforge.config.*` file, then registers all built-in
    /// macros via the inventory.
    ///
    /// # Errors
    ///
    /// Returns an error if configuration discovery or macro registration fails.
    pub fn new() -> anyhow::Result<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let (config, root_dir) = MacroConfig::find_with_root()
            .map_err(|error| {
                anyhow::Error::from(error).context("failed to discover macro configuration")
            })?
            .unwrap_or_else(|| {
                (
                    MacroConfig::default(),
                    std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
                )
            });

        #[cfg(target_arch = "wasm32")]
        let (config, root_dir) = (MacroConfig::default(), std::path::PathBuf::from("."));

        Self::with_config(config, root_dir)
    }

    /// Create an expander with a specific configuration and project root.
    ///
    /// Use this when you already have a parsed [`MacroConfig`] (e.g., from tests
    /// or when the config was loaded externally).
    ///
    /// # Errors
    ///
    /// Returns an error if macro registration fails.
    pub fn with_config(config: MacroConfig, root_dir: std::path::PathBuf) -> anyhow::Result<Self> {
        let registry = MacroRegistry::new();
        register_packages(&registry)?;

        debug_assert!(
            registry.contains("@macro/derive", "Debug"),
            "Built-in @macro/derive::Debug macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Clone"),
            "Built-in @macro/derive::Clone macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "PartialEq"),
            "Built-in @macro/derive::PartialEq macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Hash"),
            "Built-in @macro/derive::Hash macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "PartialOrd"),
            "Built-in @macro/derive::PartialOrd macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Ord"),
            "Built-in @macro/derive::Ord macro should be registered"
        );
        assert!(
            registry.contains("@macro/derive", "Eq"),
            "Built-in @macro/derive::Eq macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Default"),
            "Built-in @macro/derive::Default macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Encode"),
            "Built-in @macro/derive::Encode macro should be registered"
        );
        debug_assert!(
            registry.contains("@macro/derive", "Decode"),
            "Built-in @macro/derive::Decode macro should be registered"
        );

        let keep_decorators = config.keep_decorators;

        Ok(Self {
            dispatcher: MacroDispatcher::new(registry),
            config,
            keep_decorators,
            external_decorator_modules: Vec::new(),
            external_loader: Some(Arc::new(ExternalMacroLoader::new(root_dir))),
            type_registry: crate::ts_syn::abi::ir::type_registry::TypeRegistry::default(),
            declarative_registry: None,
            build_mode: crate::host::declarative::BuildMode::dev(),
            project_config: Arc::new(crate::host::MacroforgeConfig::default()),
        })
    }

    /// An expander for `config` at `root_dir`, cloned from one this process
    /// built for the same pair, or built now and kept for the next call.
    ///
    /// The clone starts from the built expander's state; settings made on it
    /// (registries, build mode, project config) stay on the clone.
    ///
    /// # Errors
    ///
    /// Returns an error if macro registration fails.
    pub fn pooled(config: MacroConfig, root_dir: std::path::PathBuf) -> anyhow::Result<Self> {
        let key = (root_dir, config);
        let mut bases = EXPANDER_BASES
            .lock()
            .map_err(|err| anyhow::anyhow!("expander pool lock poisoned: {err}"))?;
        if let Some(base) = bases.get(&key) {
            return Ok(base.clone());
        }
        let base = Self::with_config(key.1.clone(), key.0.clone())?;
        bases.insert(key, base.clone());
        Ok(base)
    }

    /// Like [`Self::expand_source`], and records the type registry lookups
    /// the expansion made in [`MacroExpansion::registry_reads`].
    ///
    /// The lookups are recorded on a copy of the registry with a log of its
    /// own, so expansions running at once against one registry each record
    /// only their own.
    pub fn expand_source_recorded(&self, source: &str, file_name: &str) -> Result<MacroExpansion> {
        let mut scoped = self.clone();
        scoped.type_registry = self.type_registry.with_fresh_log();
        scoped.type_registry.start_recording();
        let mut expansion = scoped.expand_source(source, file_name)?;
        // Recording was started just above, so an empty answer cannot happen;
        // if it did, depending on everything is the answer that stays correct.
        expansion.registry_reads =
            Some(scoped.type_registry.finish_recording().unwrap_or_else(|| {
                std::collections::BTreeSet::from([
                    crate::ts_syn::abi::ir::type_registry::RegistryRead::All,
                ])
            }));
        Ok(expansion)
    }

    /// Control whether decorators are preserved in the expanded output.
    pub fn set_keep_decorators(&mut self, keep: bool) {
        self.keep_decorators = keep;
    }

    /// Set additional decorator module names from external macros.
    ///
    /// These are used during decorator stripping to identify Macroforge-specific
    /// decorators that should be removed from the output.
    pub fn set_external_decorator_modules(&mut self, modules: Vec<String>) {
        self.external_decorator_modules = modules;
    }

    /// Set the project-wide type registry for build-time type awareness.
    ///
    /// When set, each macro invocation receives the full registry and
    /// resolved field types in its [`MacroContextIR`].
    pub fn set_type_registry(
        &mut self,
        registry: crate::ts_syn::abi::ir::type_registry::TypeRegistry,
    ) {
        self.type_registry = registry;
    }

    /// The project-wide type registry every macro invocation receives.
    pub fn type_registry(&self) -> &crate::ts_syn::abi::ir::type_registry::TypeRegistry {
        &self.type_registry
    }

    /// Set the project-wide declarative macro registry.
    ///
    /// When set, the declarative pre-pass resolves `/** import macro */`
    /// comments against this registry so definitions in other files are
    /// visible at each call site.
    pub fn set_declarative_registry(
        &mut self,
        registry: Option<crate::host::declarative::ProjectDeclarativeRegistry>,
    ) {
        self.declarative_registry = registry.map(Arc::new);
    }

    /// Set a project-wide declarative macro registry the caller shares with
    /// other expanders.
    pub fn set_declarative_registry_shared(
        &mut self,
        registry: Option<Arc<crate::host::declarative::ProjectDeclarativeRegistry>>,
    ) {
        self.declarative_registry = registry;
    }

    /// Set the reverse-monomorphization build mode.
    pub fn set_build_mode(&mut self, mode: crate::host::declarative::BuildMode) {
        self.build_mode = mode;
    }

    /// Set the project configuration the attribute (`@cfg`, `@deprecated`,
    /// `@mustUse`, `@nonExhaustive`) and `@buildtime` pre-passes read.
    pub fn set_project_config(&mut self, config: Arc<crate::host::MacroforgeConfig>) {
        self.config.modules = config.modules;
        self.config.generate_convenience_const = config.generate_convenience_const;
        self.project_config = config;
    }

    /// Build the complete set of valid annotation names for lowering.
    ///
    /// Includes `"derive"`, all builtin decorator annotation names, any explicitly
    /// configured external decorator modules, and (if the source imports external
    /// macros) decorator names resolved from those packages' manifests.
    fn valid_annotation_names(
        &self,
        macro_imports: &HashMap<String, String>,
    ) -> Result<std::collections::HashSet<String>> {
        let mut set = BUILTIN_ANNOTATIONS.clone();

        // Add explicitly configured external decorator modules
        for module in &self.external_decorator_modules {
            set.insert(module.to_ascii_lowercase());
        }

        // Resolve decorator names from the macros the source imports. A macro
        // the host has in-process dispatches by name whatever package the
        // import names, so it needs no package on disk; only the rest are
        // external packages whose manifests say what they contribute.
        if self.external_decorator_modules.is_empty() {
            let mut external_imports = HashMap::new();
            for (name, module) in macro_imports {
                // Not found is the only failure: the macro is external.
                match self.dispatcher.registry().lookup_by_name(name).ok() {
                    Some(in_process) => {
                        if in_process.kind() == crate::ts_syn::abi::MacroKind::Attribute {
                            set.insert(name.to_ascii_lowercase());
                        }
                    }
                    None => {
                        external_imports.insert(name.clone(), module.clone());
                    }
                }
            }
            for name in
                resolve_external_decorator_names(&external_imports, self.external_loader.as_deref())
                    .map_err(|err| MacroError::InvalidConfig(format!("{err:#}")))?
            {
                set.insert(name.to_ascii_lowercase());
            }
        }

        Ok(set)
    }

    /// Run the declarative macro pre-pass on an OXC-parsed program.
    ///
    /// Discovers `const $name = macroRules\`...\`` definitions in the
    /// current file, resolves cross-file `/** import macro */` comments
    /// against the project-wide declarative registry (if provided), and
    /// matches `$name(...)` call sites against the merged set of arms.
    ///
    /// Leaves `rewritten` empty when no declarative work fires in this file,
    /// and then hands back its parse of the unchanged source, in `allocator`,
    /// for the main pass to reuse. `prior` is an earlier pass's parse of the
    /// same `source`, used instead of parsing again.
    fn declarative_prepass<'a>(
        &self,
        source: &'a str,
        file_name: &str,
        allocator: &'a oxc::allocator::Allocator,
        prior: Option<oxc::parser::ParserReturn<'a>>,
    ) -> Result<DeclarativeOutcome<'a>> {
        use std::path::PathBuf;

        use oxc::parser::Parser;

        // The parse below finds work only through an import of the rules
        // module, an `import macro` comment or a `$name` call, and each leaves
        // its mark in the text; a file with none of them skips the parse.
        if !source.contains(crate::package::RULES)
            && !crate::ts_syn::jsdoc::may_have_macro_import(source)
            && !crate::expand_core::has_dollar_call(source, file_name)
        {
            return Ok(DeclarativeOutcome::unchanged(Vec::new(), prior));
        }

        let parsed = prior.unwrap_or_else(|| {
            Parser::new(allocator, source, crate::source_type::for_path(file_name)).parse()
        });
        if !parsed.diagnostics.is_empty() {
            // The main parse uses the same source type and reports the error.
            return Ok(DeclarativeOutcome::unchanged(Vec::new(), Some(parsed)));
        }

        let discovered = crate::host::declarative::discover(&parsed.program, source)
            .map_err(|e| MacroError::Declarative(e.to_string()))?;

        // Resolve cross-file `/** import macro { $name } from "..." */`
        // comments against the project-wide registry if one was installed.
        let file_path = PathBuf::from(file_name);
        let macro_imports = crate::ts_syn::import_registry::macro_imports_in_comments(
            &parsed.program.comments,
            source,
        );
        let resolved_imports = if let Some(project_registry) = &self.declarative_registry {
            crate::host::declarative::resolve_cross_file_imports(
                &macro_imports,
                &file_path,
                project_registry,
            )
        } else {
            crate::host::declarative::ResolvedImports::default()
        };

        // Fast path: nothing declarative in this file and no proc macro
        // call sites (`$name(...)` patterns in the source).
        if discovered.is_empty()
            && resolved_imports.imported.is_empty()
            && !crate::expand_core::has_dollar_call(source, file_name)
        {
            return Ok(DeclarativeOutcome::unchanged(
                resolved_imports.diagnostics,
                Some(parsed),
            ));
        }

        let mut registry = crate::host::declarative::DeclarativeMacroRegistry::new();
        for dm in &discovered {
            // PR 11: register with the discovered macro's scope
            // span so nested declarations get lexical-shadowing
            // semantics. Top-level declarations have `scope_span`
            // covering the whole program, which matches the
            // pre-PR-11 behaviour of flat registration.
            registry
                .register_scoped(dm.def.clone(), dm.scope_span)
                .map_err(|e| MacroError::Declarative(e.to_string()))?;
        }
        for imported in &resolved_imports.imported {
            // Cross-file imports are always registered at the
            // file-global scope; the import mechanism has no
            // concept of nested scopes.
            registry.register(imported.def.clone()).map_err(|e| {
                MacroError::Declarative(format!(
                    "imported from {}: {}",
                    imported.source_file.display(),
                    e
                ))
            })?;
        }

        // Collect import sources from `/** import macro { $name } from "..." */`
        // comments AND regular `import { $name } from "..."` statements so the
        // rewriter can resolve proc macro call sites. The `$` prefix is reserved
        // for call macros, so any imported `$name` is treated as a macro import.
        let mut macro_import_sources = macro_imports;
        macro_import_sources.extend(crate::host::declarative::collect_dollar_imports(
            &parsed.program,
        ));

        let output = crate::host::declarative::rewrite(
            &parsed.program,
            source,
            &registry,
            &discovered,
            self.build_mode,
            &self.type_registry,
            Some(crate::host::declarative::ProcMacroFallback {
                dispatcher: &self.dispatcher,
                import_sources: &macro_import_sources,
                external_loader: self.external_loader.as_deref(),
            }),
        );

        let mut diagnostics = resolved_imports.diagnostics;
        diagnostics.extend(output.diagnostics);

        if output.patches.is_empty() {
            return Ok(DeclarativeOutcome::unchanged(diagnostics, Some(parsed)));
        }

        let applicator =
            crate::host::patch_applicator::PatchApplicator::new(source, output.patches);

        // Phase H: post-validation. In dev builds, re-parse the
        // applied source and attribute any parse errors back to the
        // originating macro via the applicator's source mapping. In
        // prod builds, skip the extra parse: the downstream lowering
        // parser will catch the error anyway, just with a less
        // targeted message. Tests run under Dev, so they exercise the
        // validation path without extra wiring.
        let validate = self.build_mode.is_dev();
        let jsx = file_name.ends_with(".tsx");
        let file_type = crate::source_type::for_path(file_name);
        let applied = applicator.apply_with_mapping(None)?;
        // Validation and import stripping parse the output the same way, so
        // they share one parse when the source types agree.
        let output_allocator = oxc::allocator::Allocator::default();
        let mut shared_parse = (validate
            && file_type == crate::host::declarative::validation_source_type(jsx))
        .then(|| Parser::new(&output_allocator, &applied.code, file_type).parse());
        match &mut shared_parse {
            Some(reparsed) => diagnostics.extend(crate::host::declarative::attribute_parse_errors(
                std::mem::take(&mut reparsed.diagnostics),
                &applied.mapping,
            )),
            None if validate => {
                diagnostics.extend(crate::host::declarative::validate_expanded_source(
                    &applied.code,
                    &applied.mapping,
                    jsx,
                ))
            }
            None => {}
        }
        // Output that doesn't parse is reported downstream with the
        // attribution validation just produced; only valid output is cleaned.
        let parses = !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.level == DiagnosticLevel::Error);
        let stripped = match (parses, &shared_parse) {
            (false, _) => None,
            (true, Some(reparsed)) => {
                crate::host::declarative::macro_imports::strip_consumed_macro_imports_in(
                    &applied.code,
                    &reparsed.program,
                )
                .map_err(MacroError::Declarative)?
            }
            (true, None) => crate::host::declarative::macro_imports::strip_consumed_macro_imports(
                &applied.code,
                file_name,
            )
            .map_err(MacroError::Declarative)?,
        };
        let rewritten = match stripped {
            Some(stripped) => crate::host::patch_applicator::ApplyResult {
                mapping: applied.mapping.compose(&stripped.mapping),
                code: stripped.code,
            },
            None => applied,
        };
        Ok(DeclarativeOutcome {
            rewritten: Some(rewritten),
            diagnostics,
            parsed: None,
        })
    }

    /// Run the attribute-macro pre-pass (`@cfg`, `@deprecated`, `@mustUse`,
    /// `@nonExhaustive`). The rewritten source is `None` when no tag rewrote
    /// it, and then the pass hands back its parse, if it made one, for the
    /// next pass to reuse.
    fn attributes_prepass<'a>(
        &self,
        source: &'a str,
        file_name: &str,
        allocator: &'a oxc::allocator::Allocator,
    ) -> Result<
        PrepassStage<
            'a,
            (
                Option<crate::host::patch_applicator::ApplyResult>,
                Vec<Diagnostic>,
            ),
        >,
    > {
        let has_any_tag = ["@cfg", "@deprecated", "@mustUse", "@nonExhaustive"]
            .iter()
            .any(|tag| source.contains(tag));
        if !has_any_tag {
            return Ok(PrepassStage {
                output: (None, Vec::new()),
                parsed: None,
            });
        }
        let parsed =
            oxc::parser::Parser::new(allocator, source, crate::source_type::for_path(file_name))
                .parse();
        if !parsed.diagnostics.is_empty() {
            return Err(MacroError::Parse(format!(
                "Parse error (attributes pre-pass): {}",
                join_parse_diagnostics(&parsed.diagnostics)
            )));
        }
        let out =
            crate::host::attributes::run_prepass(&parsed.program, source, &self.project_config);
        let parsed = out.rewritten.is_none().then_some(parsed);
        Ok(PrepassStage {
            output: (out.rewritten, out.diagnostics),
            parsed,
        })
    }

    /// Evaluate every `@buildtime` declaration in its sandbox and splice the
    /// results in as literals. Returns the rewritten source (`None` when
    /// nothing changed), the files the evaluation read, and its diagnostics,
    /// with the parse of an unchanged source for the next pass. `prior` is an
    /// earlier pass's parse of the same `source`.
    fn buildtime_prepass<'a>(
        &self,
        source: &'a str,
        file_name: &str,
        allocator: &'a oxc::allocator::Allocator,
        prior: Option<oxc::parser::ParserReturn<'a>>,
    ) -> Result<PrepassStage<'a, crate::host::buildtime::PrepassOutput>> {
        use crate::host::buildtime::{CapabilitySet, PathPattern, SandboxOptions};

        if !source.contains("@buildtime") {
            return Ok(PrepassStage {
                output: crate::host::buildtime::PrepassOutput::default(),
                parsed: prior,
            });
        }
        let Some(sandbox) = crate::host::buildtime::default_backend() else {
            return Err(MacroError::InvalidConfig(format!(
                "{file_name} uses @buildtime, but this macroforge build has no @buildtime sandbox (the `buildtime-boa` feature)"
            )));
        };
        let parsed = prior.unwrap_or_else(|| {
            oxc::parser::Parser::new(allocator, source, crate::source_type::for_path(file_name))
                .parse()
        });
        if !parsed.diagnostics.is_empty() {
            return Err(MacroError::Parse(format!(
                "Parse error (@buildtime pre-pass): {}",
                join_parse_diagnostics(&parsed.diagnostics)
            )));
        }

        let config = &self.project_config.buildtime;
        let compile_globs = |patterns: &[String]| -> Result<Vec<PathPattern>> {
            patterns
                .iter()
                .map(|pattern| {
                    PathPattern::new(pattern).map_err(|err| {
                        MacroError::InvalidConfig(format!(
                            "invalid buildtime path pattern {pattern:?}: {err}"
                        ))
                    })
                })
                .collect()
        };
        let origin_path = std::path::PathBuf::from(file_name);
        let mut options = SandboxOptions::new(origin_path.clone());
        options.capabilities = CapabilitySet {
            fs_read: compile_globs(&config.fs_read)?,
            env_allow: config.env_allow.clone(),
        };
        options.timeout = std::time::Duration::from_millis(config.timeout_ms);
        options.max_heap = config.max_heap_mb.saturating_mul(1024 * 1024);
        options.flags = config.flags.clone();

        let output = crate::host::buildtime::run_prepass(
            &parsed.program,
            source,
            &origin_path,
            sandbox.as_ref(),
            &options,
        );
        let parsed = output.rewritten.is_none().then_some(parsed);
        Ok(PrepassStage { output, parsed })
    }

    /// Expand all macros in `source`.
    ///
    /// The pre-passes run in a fixed order, each on the previous one's output:
    /// attributes (so `@cfg`-stripped declarations are never evaluated), then
    /// `@buildtime`, then declarative macros, then derives.
    pub fn expand_source(&self, source: &str, file_name: &str) -> Result<MacroExpansion> {
        use oxc::allocator::Allocator;
        use oxc::parser::Parser;

        // One allocator for every parse; a pass that leaves the source as it
        // was hands its parse to the next instead of the next parsing again.
        let allocator = Allocator::default();
        let attributes = self.attributes_prepass(source, file_name, &allocator)?;
        let (attribute_rewritten, mut prepass_diagnostics) = attributes.output;
        let source: &str = attribute_rewritten
            .as_ref()
            .map_or(source, |rewritten| rewritten.code.as_str());

        // From the file as written to the source the next stage sees.
        let mut prepass_mapping = attribute_rewritten
            .as_ref()
            .map(|rewritten| rewritten.mapping.clone());

        let buildtime_stage =
            self.buildtime_prepass(source, file_name, &allocator, attributes.parsed)?;
        let mut buildtime = buildtime_stage.output;
        map_diagnostic_spans(&mut buildtime.diagnostics, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut buildtime.diagnostics);
        let source: &str = buildtime
            .rewritten
            .as_ref()
            .map_or(source, |rewritten| rewritten.code.as_str());
        prepass_mapping = then_mapping(prepass_mapping, buildtime.rewritten.as_ref());

        let mut declarative =
            self.declarative_prepass(source, file_name, &allocator, buildtime_stage.parsed)?;
        map_diagnostic_spans(&mut declarative.diagnostics, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut declarative.diagnostics);
        let source: &str = declarative
            .rewritten
            .as_ref()
            .map_or(source, |rewritten| rewritten.code.as_str());
        prepass_mapping = then_mapping(prepass_mapping, declarative.rewritten.as_ref());
        let changed_by_prepass = prepass_mapping.is_some();

        // An unchanged source was parsed already by the declarative pass.
        let parsed = match declarative.parsed {
            Some(parsed) => parsed,
            None => {
                Parser::new(&allocator, source, crate::source_type::for_path(file_name)).parse()
            }
        };

        if !parsed.diagnostics.is_empty() {
            let context = if changed_by_prepass {
                "Parse error after pre-pass expansion: "
            } else {
                "Parse error: "
            };
            return Err(MacroError::Parse(format!(
                "{context}{}",
                join_parse_diagnostics(&parsed.diagnostics)
            )));
        }

        let mut import_warnings = check_builtin_import_warnings(&parsed.program);
        map_diagnostic_spans(&mut import_warnings, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut import_warnings);

        let valid_annotations = self.valid_annotation_names(
            &crate::ts_syn::import_registry::macro_imports_in_comments(
                &parsed.program.comments,
                source,
            ),
        )?;
        let filter = Some(&valid_annotations);

        let items = LoweredItems {
            classes: lower_classes(&parsed.program, source, filter)
                .map_err(|error| MacroError::Lower(error.to_string()))?,
            interfaces: lower_interfaces(&parsed.program, source, filter)
                .map_err(|error| MacroError::Lower(error.to_string()))?,
            enums: lower_enums(&parsed.program, source, filter)
                .map_err(|error| MacroError::Lower(error.to_string()))?,
            type_aliases: lower_type_aliases(&parsed.program, source)
                .map_err(|error| MacroError::Lower(error.to_string()))?,
            functions: lower_functions(&parsed.program, source, filter)
                .map_err(|error| MacroError::Lower(error.to_string()))?,
            imports: crate::host::import_registry::ImportRegistry::from_program(
                &parsed.program,
                source,
            ),
        };

        let declared: Vec<(SpanIR, &[DecoratorIR])> = items
            .classes
            .iter()
            .map(|class| (class.span, class.decorators.as_slice()))
            .chain(
                items
                    .interfaces
                    .iter()
                    .map(|interface| (interface.span, interface.decorators.as_slice())),
            )
            .chain(
                items
                    .enums
                    .iter()
                    .map(|declared| (declared.span, declared.decorators.as_slice())),
            )
            .chain(
                items
                    .type_aliases
                    .iter()
                    .map(|alias| (alias.span, alias.decorators.as_slice())),
            )
            .chain(
                items
                    .functions
                    .iter()
                    .map(|function| (function.span, function.decorators.as_slice())),
            )
            .collect();
        let mut unattached =
            derive_scope::check_unattached_derives(&parsed.program.comments, source, &declared);
        map_diagnostic_spans(&mut unattached, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut unattached);
        let mut unclosed = derive_scope::check_unclosed_directives(
            &parsed.program.comments,
            source,
            &declared,
            &valid_annotations,
        );
        map_diagnostic_spans(&mut unclosed, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut unclosed);

        if items.is_empty() {
            return Ok(MacroExpansion {
                code: source.to_string(),
                generated_modules: Vec::new(),
                diagnostics: prepass_diagnostics,
                changed: changed_by_prepass,
                type_output: None,
                type_output_diagnostics: Vec::new(),
                classes: Vec::new(),
                interfaces: Vec::new(),
                enums: Vec::new(),
                type_aliases: Vec::new(),
                source_mapping: prepass_mapping,
                buildtime_dependencies: buildtime.dependencies,
                registry_reads: None,
            });
        }

        let items_clone = LoweredItems {
            classes: items.classes.clone(),
            interfaces: items.interfaces.clone(),
            enums: items.enums.clone(),
            type_aliases: items.type_aliases.clone(),
            functions: items.functions.clone(),
            imports: crate::host::import_registry::ImportRegistry::new(),
        };

        let mut modules = modules::Modules::for_file(&parsed.program, file_name, &self.config);
        let (collector, mut diagnostics) =
            self.collect_macro_patches(items, file_name, source, modules.as_mut());
        map_diagnostic_spans(&mut diagnostics, prepass_mapping.as_ref());
        prepass_diagnostics.append(&mut diagnostics);

        let mut result = self.apply_and_finalize_expansion(
            source,
            file_name,
            prepass_mapping.as_ref(),
            collector,
            &mut prepass_diagnostics,
            items_clone,
        )?;
        result.changed |= changed_by_prepass;
        if let Some(modules) = modules {
            result.generated_modules = modules.finish(source);
        }
        result.buildtime_dependencies = buildtime.dependencies;
        Ok(result)
    }

    fn collect_macro_patches(
        &self,
        items: LoweredItems,
        file_name: &str,
        source: &str,
        modules: Option<&mut modules::Modules>,
    ) -> (PatchCollector, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        self.collect_macro_patches_inner(items, file_name, source, &mut diagnostics, modules)
    }

    fn collect_macro_patches_inner(
        &self,
        items: LoweredItems,
        file_name: &str,
        source: &str,
        diagnostics: &mut Vec<Diagnostic>,
        mut modules: Option<&mut modules::Modules>,
    ) -> (PatchCollector, Vec<Diagnostic>) {
        let LoweredItems {
            classes,
            interfaces,
            enums,
            type_aliases,
            functions,
            imports,
        } = items;

        // Install registry into thread-local (replaces 5 separate set_* calls).
        // (foreign_types are stored in a separate thread-local in host/import_registry.rs)
        let registry = imports;
        let entries = registry.source_import_entries();
        let mut trace_logs = Trace::default();

        trace_logs.line(|| {
            format!(
                "install_registry: {} source_imports for {}",
                entries.len(),
                file_name
            )
        });
        for e in &entries {
            trace_logs.line(|| format!("  import '{}' from '{}'", e.local_name, e.source_module));
        }
        crate::host::import_registry::install_registry(registry);

        // Get import sources from the registry (no redundant collect_import_sources call)
        let import_sources = crate::host::import_registry::with_registry(|r| r.source_modules());

        trace_logs.line(|| format!("import_sources for {}: {:?}", file_name, import_sources));

        let mut collector = PatchCollector::new();

        let class_map: HashMap<SpanKey, ClassIR> = classes
            .into_iter()
            .map(|class| (SpanKey::from(class.span), class))
            .collect();

        let interface_map: HashMap<SpanKey, InterfaceIR> = interfaces
            .into_iter()
            .map(|iface| (SpanKey::from(iface.span), iface))
            .collect();

        let enum_map: HashMap<SpanKey, EnumIR> = enums
            .into_iter()
            .map(|e| (SpanKey::from(e.span), e))
            .collect();

        let type_alias_map: HashMap<SpanKey, TypeAliasIR> = type_aliases
            .into_iter()
            .map(|ta| (SpanKey::from(ta.span), ta))
            .collect();

        // A name this file declares is this file's type, whether the scan
        // read the file or not: where it did not, the declaration here
        // answers for it.
        let own_imports =
            crate::host::import_registry::with_registry(|registry| registry.file_import_entries());
        let own_entry = |name: &str, definition: TypeDefinitionIR| TypeRegistryEntry {
            name: name.to_string(),
            file_path: file_name.to_string(),
            is_exported: false,
            exported_as: Vec::new(),
            re_exported: Vec::new(),
            definition,
            file_imports: own_imports.clone(),
        };
        let type_registry = self.type_registry.declaring(
            file_name,
            class_map
                .values()
                .map(|class| own_entry(&class.name, TypeDefinitionIR::Class(class.clone())))
                .chain(interface_map.values().map(|interface| {
                    own_entry(
                        &interface.name,
                        TypeDefinitionIR::Interface(interface.clone()),
                    )
                }))
                .chain(enum_map.values().map(|declared| {
                    own_entry(&declared.name, TypeDefinitionIR::Enum(declared.clone()))
                }))
                .chain(type_alias_map.values().map(|alias| {
                    own_entry(&alias.name, TypeDefinitionIR::TypeAlias(alias.clone()))
                })),
        );

        let function_map: HashMap<SpanKey, FunctionIR> = functions
            .into_iter()
            .map(|f| (SpanKey::from(f.span), f))
            .collect();

        trace_logs.line(|| {
            format!(
                "lowered items: classes={}, interfaces={}, enums={}, type_aliases={}, functions={}",
                class_map.len(),
                interface_map.len(),
                enum_map.len(),
                type_alias_map.len(),
                function_map.len()
            )
        });

        let mut derive_targets = collect_derive_targets(
            &class_map,
            &interface_map,
            &enum_map,
            &type_alias_map,
            source,
        );
        diagnostics.extend(derive_scope::reject_unexpandable(
            &mut derive_targets,
            source,
            file_name,
        ));
        diagnostics.extend(derive_scope::reject_deep_types(&mut derive_targets, source));

        trace_logs.line(|| format!("derive_targets: {}", derive_targets.len()));
        for t in &derive_targets {
            trace_logs.line(|| {
                format!(
                    "  target: macros={:?}, decorator_span={:?}",
                    t.macro_names, t.decorator_span
                )
            });
        }

        diagnostics.extend(derive_requirements::check_derive_requirements(
            &derive_targets,
            source,
        ));
        // What an `import macro` comment brings in names a macro, not a
        // value or a type of the module.
        let module_imports: Vec<_> = crate::host::import_registry::with_registry(|registry| {
            registry
                .source_import_entries()
                .into_iter()
                .filter(|import| !registry.is_macro_import(&import.local_name))
                .collect()
        });
        let module_names = || {
            derive_scope::declared_names(
                class_map.values(),
                Declares::TypeAndValue,
                |class| &class.name,
                |class| class.span,
            )
            .chain(derive_scope::declared_names(
                interface_map.values(),
                Declares::Type,
                |interface| &interface.name,
                |interface| interface.span,
            ))
            .chain(derive_scope::declared_names(
                enum_map.values(),
                Declares::TypeAndValue,
                |declared| &declared.name,
                |declared| declared.span,
            ))
            .chain(derive_scope::declared_names(
                type_alias_map.values(),
                Declares::Type,
                |alias| &alias.name,
                |alias| alias.span,
            ))
            .chain(derive_scope::declared_names(
                function_map.values(),
                Declares::Value,
                |function| &function.name,
                |function| function.span,
            ))
            .chain(derive_scope::imported_names(&module_imports))
        };
        diagnostics.extend(derive_scope::check_shadowed_globals(
            &derive_targets,
            module_names(),
            source,
        ));
        diagnostics.extend(derive_scope::check_generated_names(
            &derive_targets,
            module_names(),
            source,
        ));
        diagnostics.extend(derive_scope::check_unnamed_alias_members(&derive_targets));
        let merging: Vec<(&str, SpanIR)> = class_map
            .values()
            .map(|class| (class.name.as_str(), class.span))
            .chain(
                interface_map
                    .values()
                    .map(|interface| (interface.name.as_str(), interface.span)),
            )
            .chain(
                enum_map
                    .values()
                    .map(|declared| (declared.name.as_str(), declared.span)),
            )
            .collect();
        diagnostics.extend(derive_scope::check_merged_declarations(
            &derive_targets,
            &merging,
            source,
        ));
        diagnostics.extend(derive_scope::check_ambient_enums(&derive_targets, source));
        diagnostics.extend(derive_scope::check_decorator_options(&derive_targets));

        let (attribute_targets, attr_diagnostics) = collect_attribute_targets(
            &function_map,
            &class_map,
            &interface_map,
            &enum_map,
            &type_alias_map,
            source,
            &import_sources,
        );
        diagnostics.extend(attr_diagnostics);
        trace_logs.line(|| format!("attribute_targets: {}", attribute_targets.len()));

        if derive_targets.is_empty() && attribute_targets.is_empty() {
            trace_logs.line(|| "no derive or attribute targets found, returning early".to_string());
            flush_trace(file_name, &trace_logs, diagnostics);
            return (collector, std::mem::take(diagnostics));
        }

        let file_imports =
            crate::host::import_registry::with_registry(|registry| registry.file_import_entries());
        for target in derive_targets {
            if !self.keep_decorators {
                let decorator_removal = Patch::Delete {
                    span: target.decorator_span,
                };
                collector.add_runtime_patches(vec![decorator_removal.clone()]);
                collector.add_type_patches(vec![decorator_removal]);
            }

            // A circular alias has no shape to derive from; macros that follow
            // its references would recurse forever.
            if let DeriveTargetIR::TypeAlias(alias) = &target.target_ir
                && let Some(cycle) =
                    type_registry.alias_cycle(&alias.name, file_name, &file_imports)
            {
                diagnostics.push(Diagnostic {
                    level: DiagnosticLevel::Error,
                    message: format!(
                        "type alias '{}' is circular ({}); nothing can be derived from it",
                        alias.name,
                        cycle.join(" -> ")
                    ),
                    span: Some(target.decorator_span),
                    notes: vec![],
                    help: Some(
                        "Break the cycle so the alias resolves to a concrete type".to_string(),
                    ),
                });
                continue;
            }

            // Process class-specific patches (field decorators and method body stripping)
            if let DeriveTargetIR::Class(class_ir) = &target.target_ir {
                // Remove field decorators when not keeping decorators
                if !self.keep_decorators {
                    for field in &class_ir.fields {
                        for decorator in &field.decorators {
                            let field_dec_removal = Patch::Delete {
                                span: decorator.span,
                            };
                            collector.add_runtime_patches(vec![field_dec_removal.clone()]);
                            collector.add_type_patches(vec![field_dec_removal]);
                        }

                        if let Some(span) = find_macro_comment_span(source, field.span.start) {
                            let removal = Patch::Delete { span };
                            collector.add_runtime_patches(vec![removal.clone()]);
                            collector.add_type_patches(vec![removal]);
                        }
                    }
                }
            }

            // Remove interface field decorators when not keeping decorators
            if !self.keep_decorators
                && let DeriveTargetIR::Interface(interface_ir) = &target.target_ir
            {
                for field in &interface_ir.fields {
                    for decorator in &field.decorators {
                        let field_dec_removal = Patch::Delete {
                            span: decorator.span,
                        };
                        collector.add_runtime_patches(vec![field_dec_removal.clone()]);
                        collector.add_type_patches(vec![field_dec_removal]);
                    }

                    if let Some(span) = find_macro_comment_span(source, field.span.start) {
                        let removal = Patch::Delete { span };
                        collector.add_runtime_patches(vec![removal.clone()]);
                        collector.add_type_patches(vec![removal]);
                    }
                }
            }

            // Extract the source code for this target
            let (_target_span, _target_source, ctx_factory): (SpanIR, String, ContextFactory) =
                match &target.target_ir {
                    DeriveTargetIR::Class(class_ir) => {
                        let span = class_ir.span;
                        let src = source
                            .get(
                                span.start.saturating_sub(1) as usize
                                    ..span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string();
                        let class_ir_clone = class_ir.clone();
                        let decorator_span = target.decorator_span;
                        let file = file_name.to_string();
                        let src_clone = src.clone();
                        (
                            span,
                            src,
                            Box::new(move |macro_name, module_path| {
                                MacroContextIR::new_derive_class(
                                    macro_name,
                                    module_path,
                                    decorator_span,
                                    span,
                                    file.clone(),
                                    class_ir_clone.clone(),
                                    src_clone.clone(),
                                )
                            }),
                        )
                    }
                    DeriveTargetIR::Interface(interface_ir) => {
                        let span = interface_ir.span;
                        let src = source
                            .get(
                                span.start.saturating_sub(1) as usize
                                    ..span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string();
                        let interface_ir_clone = interface_ir.clone();
                        let decorator_span = target.decorator_span;
                        let file = file_name.to_string();
                        let src_clone = src.clone();
                        (
                            span,
                            src,
                            Box::new(move |macro_name, module_path| {
                                MacroContextIR::new_derive_interface(
                                    macro_name,
                                    module_path,
                                    decorator_span,
                                    span,
                                    file.clone(),
                                    interface_ir_clone.clone(),
                                    src_clone.clone(),
                                )
                            }),
                        )
                    }
                    DeriveTargetIR::Enum(enum_ir) => {
                        let span = enum_ir.span;
                        let src = source
                            .get(
                                span.start.saturating_sub(1) as usize
                                    ..span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string();
                        let enum_ir_clone = enum_ir.clone();
                        let decorator_span = target.decorator_span;
                        let file = file_name.to_string();
                        let src_clone = src.clone();
                        (
                            span,
                            src,
                            Box::new(move |macro_name, module_path| {
                                MacroContextIR::new_derive_enum(
                                    macro_name,
                                    module_path,
                                    decorator_span,
                                    span,
                                    file.clone(),
                                    enum_ir_clone.clone(),
                                    src_clone.clone(),
                                )
                            }),
                        )
                    }
                    DeriveTargetIR::TypeAlias(type_alias_ir) => {
                        let span = type_alias_ir.span;
                        let src = source
                            .get(
                                span.start.saturating_sub(1) as usize
                                    ..span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string();
                        let type_alias_ir_clone = type_alias_ir.clone();
                        let decorator_span = target.decorator_span;
                        let file = file_name.to_string();
                        let src_clone = src.clone();
                        (
                            span,
                            src,
                            Box::new(move |macro_name, module_path| {
                                MacroContextIR::new_derive_type_alias(
                                    macro_name,
                                    module_path,
                                    decorator_span,
                                    span,
                                    file.clone(),
                                    type_alias_ir_clone.clone(),
                                    src_clone.clone(),
                                )
                            }),
                        )
                    }
                };

            // A type module only exposes helpers emitted by this target.
            let patches_start = collector.runtime_patches_count();

            // Every macro on the target sees the same fields resolved against
            // the same registry and source imports, so they resolve once.
            let mut target_fields: Option<
                HashMap<String, crate::ts_syn::abi::ir::type_registry::ResolvedTypeRef>,
            > = None;

            for (macro_name, module_path) in target.macro_names {
                trace_logs.line(|| {
                    format!(
                        "dispatching macro '{}' from module '{}'",
                        macro_name, module_path
                    )
                });
                let mut ctx = ctx_factory(macro_name.clone(), module_path.clone());

                // Calculate macro_name_span
                if let Some(macro_name_span) =
                    find_macro_name_span(source, target.decorator_span, &macro_name)
                {
                    ctx = ctx.with_macro_name_span(macro_name_span);
                }

                // Enrich context with project-wide type awareness. The
                // registry is always present (empty when no scan ran) so
                // macros can call `resolve` unconditionally.
                ctx.type_registry = type_registry.clone();
                // The file's imports disambiguate type names that several
                // files declare, for field resolution and for the macros.
                ctx.import_registry = crate::host::import_registry::with_registry(|r| r.clone());
                let resolved_fields = target_fields.get_or_insert_with(|| {
                    let file_imports = ctx.import_registry.file_import_entries();
                    let resolver = crate::host::type_resolver::TypeResolver::new(
                        &type_registry,
                        &ctx.file_name,
                        &file_imports,
                    );
                    crate::host::type_resolver::resolve_target_fields(&ctx.target, &resolver)
                });
                ctx.resolved_fields = Some(resolved_fields.clone());

                // Install the fully-enriched context as the active thread-local
                // so TsStream import-resolution helpers can read it without
                // every consumer plumbing the context through their own builders.
                // The macro and the thread-local share one copy.
                let ctx = Arc::new(ctx);
                crate::ts_syn::context_registry::install_shared_context(Arc::clone(&ctx));

                trace_logs.line(|| {
                    format!(
                        "registered macros: {:?}",
                        self.dispatcher
                            .registry()
                            .all_macros()
                            .iter()
                            .map(|(k, _)| format!("{}::{}", k.module, k.name))
                            .collect::<Vec<_>>()
                    )
                });
                let mut result = self.dispatcher.dispatch_ref(&ctx);
                trace_logs.line(|| {
                    format!(
                        "dispatch result: runtime={}, type={}, tokens={:?}, diags={}",
                        result.runtime_patches.len(),
                        result.type_patches.len(),
                        result.tokens.as_ref().map(|t| t.len()),
                        result.diagnostics.len()
                    )
                });
                for d in &result.diagnostics {
                    trace_logs.line(|| format!("  diag: {:?} - {}", d.level, d.message));
                }

                if is_macro_not_found(&result)
                    && ctx.module_path != DERIVE_MODULE_PATH
                    && ctx.module_path.starts_with('.')
                {
                    let fallback_ctx =
                        ctx_factory(macro_name.clone(), DERIVE_MODULE_PATH.to_string());
                    result = self.dispatcher.dispatch(fallback_ctx);
                }

                if *DEBUG_EXPAND {
                    eprintln!("[DEBUG] Macro '{}' result:", ctx.macro_name);
                    eprintln!(
                        "[DEBUG]   runtime_patches: {}",
                        result.runtime_patches.len()
                    );
                    eprintln!("[DEBUG]   type_patches: {}", result.type_patches.len());
                    eprintln!(
                        "[DEBUG]   tokens: {:?}",
                        result.tokens.as_ref().map(|t: &String| t.len())
                    );
                    if let Some(tokens) = &result.tokens {
                        eprintln!(
                            "[DEBUG]   tokens content (first 500 chars): {:?}",
                            &tokens[..tokens.len().min(500)]
                        );
                        #[cfg(debug_assertions)]
                        if *DEBUG_TOKENS {
                            eprintln!(
                                "[MF_DEBUG_TOKENS] has_validation={}",
                                tokens.contains("valid email")
                            );
                        }
                    }
                }

                // A macro that reported an error produced that error: falling back
                // to the external loader would replace it with the loader's result.
                let no_output = result.runtime_patches.is_empty()
                    && result.type_patches.is_empty()
                    && result.tokens.is_none()
                    && !result
                        .diagnostics
                        .iter()
                        .any(|diagnostic| diagnostic.level == DiagnosticLevel::Error);

                if *DEBUG_EXPAND {
                    eprintln!(
                        "[DEBUG] External loader check for '{}': module_path='{}', no_output={}, is_not_found={}, has_loader={}",
                        ctx.macro_name,
                        ctx.module_path,
                        no_output,
                        is_macro_not_found(&result),
                        self.external_loader.is_some(),
                    );
                }

                trace_logs.line(|| format!("external loader check: module_path='{}', DERIVE_MODULE_PATH='{}', is_not_found={}, no_output={}, has_loader={}", ctx.module_path, DERIVE_MODULE_PATH, is_macro_not_found(&result), no_output, self.external_loader.is_some()));

                if ctx.module_path != DERIVE_MODULE_PATH
                    && (is_macro_not_found(&result) || no_output)
                    && let Some(loader) = &self.external_loader
                {
                    if *DEBUG_EXPAND {
                        eprintln!(
                            "[DEBUG] Invoking external loader for '{}' from '{}'",
                            ctx.macro_name, ctx.module_path
                        );
                    }

                    // Pass the full import registry so external macros have
                    // access to source imports, config imports, and generated
                    // imports, and the macroforge config for foreign types.
                    let mut external_ctx = (*ctx).clone();
                    external_ctx.import_registry =
                        crate::host::import_registry::with_registry(|r| r.clone());
                    external_ctx.config =
                        Some(crate::host::import_registry::with_foreign_types(|ft| {
                            crate::ts_syn::config::MacroforgeConfig {
                                foreign_types: ft.to_vec(),
                                modules: self.config.modules,
                                generate_convenience_const: self.config.generate_convenience_const,
                                ..Default::default()
                            }
                        }));

                    match loader.run_macro(&external_ctx) {
                        Ok(external_result) => {
                            if *DEBUG_EXPAND {
                                eprintln!(
                                    "[DEBUG] External loader success for '{}': runtime={}, type={}, tokens={:?}",
                                    ctx.macro_name,
                                    external_result.runtime_patches.len(),
                                    external_result.type_patches.len(),
                                    external_result.tokens.as_ref().map(|t: &String| t.len()),
                                );
                            }
                            result = external_result;
                        }
                        Err(err) => {
                            if *DEBUG_EXPAND {
                                eprintln!(
                                    "[DEBUG] External loader FAILED for '{}': {}",
                                    ctx.macro_name, err
                                );
                            }
                            result.diagnostics.push(Diagnostic {
                                level: DiagnosticLevel::Error,
                                message: format!(
                                    "Failed to load external macro '{}::{}': {}",
                                    ctx.macro_name, ctx.module_path, err
                                ),
                                span: Some(diagnostic_span_for_derive(ctx.decorator_span, source)),
                                notes: vec![],
                                help: None,
                            });
                        }
                    }
                }

                // Process potential token stream result
                if let Ok((runtime, type_def)) =
                    self.process_macro_output(&mut result, &ctx, source)
                {
                    let mut runtime = runtime;
                    let mut type_def = type_def;

                    if let Some(tokens) = &result.tokens {
                        // A type the expansion brought in from another module
                        // has its functions imported from there, as one the
                        // file imports itself does.
                        let mut import_sources = import_sources.clone();
                        import_sources.extend(crate::host::import_registry::with_registry(
                            |registry| registry.borrowed_modules(),
                        ));
                        // A default import names no particular export. A
                        // direct namespace import provides short helper names.
                        let mut exported_names: HashMap<String, String> =
                            crate::host::import_registry::with_registry(|registry| {
                                registry.aliases()
                            })
                            .into_iter()
                            .filter(|(_, exported)| exported != "default")
                            .collect();
                        // A type the registry holds is the project's own,
                        // by whatever path the file imports it.
                        let file_imports = ctx.import_registry.file_import_entries();
                        let mut project_types = std::collections::HashSet::new();
                        let imported: Vec<String> = import_sources.keys().cloned().collect();
                        for name in imported {
                            if exported_names
                                .get(&name)
                                .is_some_and(|exported| exported == "*")
                            {
                                // The direct module exports the short names itself.
                                continue;
                            }
                            let Some(entry) =
                                type_registry.resolve_in_file(&name, &ctx.file_name, &file_imports)
                            else {
                                continue;
                            };
                            project_types.insert(name.clone());
                            // Its functions carry the name it is declared
                            // under, whatever it is exported or imported as.
                            if entry.name != name {
                                exported_names.insert(name.clone(), entry.name.clone());
                            }
                            // A module that exports the type again by name
                            // exports the type alone: its functions are
                            // imported from where it is declared.
                            if let Some(specifier) = import_sources.get(&name)
                                && !module_gives_functions(entry, &ctx.file_name, specifier)
                                && let Some(declaring) =
                                    relative_module_specifier(&ctx.file_name, &entry.file_path)
                            {
                                import_sources.insert(name, declaring);
                            }
                        }
                        let external_imports = external_type_function_import_patches(
                            tokens,
                            &import_sources,
                            &exported_names,
                            &project_types,
                            &result.cross_module_suffixes,
                            &result.cross_module_type_suffixes,
                        );
                        runtime.extend(external_imports.clone());
                        type_def.extend(external_imports);
                    }

                    result.runtime_patches.extend(runtime);
                    result.type_patches.extend(type_def);
                }

                if !result.diagnostics.is_empty() {
                    for diag in &mut result.diagnostics {
                        if let Some(span) = diag.span {
                            diag.span = Some(diagnostic_span_for_derive(span, source));
                        }
                    }
                    diagnostics.extend(result.diagnostics.clone());
                }

                write_macro_debug(&mut result, &ctx);

                // Merge imports from the MacroResult back into the registry.
                // This is essential for external macros that run in their own wasm instance:
                // their TsStream::add_import() calls write to that instance's registry,
                // and into_result() captures them into MacroResult.imports.
                if !result.imports.is_empty() {
                    crate::host::import_registry::with_registry_mut(|r| {
                        r.merge_imports(result.imports);
                    });
                }

                collector.add_runtime_patches(result.runtime_patches);
                collector.add_type_patches(result.type_patches);

                // Tear down the per-macro thread-local context.
                crate::ts_syn::context_registry::clear_context();
            }

            if let Some(modules) = modules.as_deref_mut()
                && let Some(type_name) = get_derive_target_name(&target.target_ir)
                && !modules.has_value(type_name)
            {
                let new_patches = collector.runtime_patches_slice(patches_start);
                let functions = extract_function_names_from_patches(new_patches, type_name);

                if !functions.is_empty() {
                    modules.add(
                        &target.target_ir,
                        type_name,
                        &functions,
                        &mut collector,
                        diagnostics,
                    );
                }
            }
        }
        // === Attribute macro dispatch ===
        //
        // Run after derives so attribute macros can see derive output.
        // Each attribute macro on a target receives the original source
        // (no chaining; the overlap detector catches conflicts).

        // Group attribute targets by target span for potential chaining.
        use std::collections::BTreeMap;
        let mut grouped_attrs: BTreeMap<(u32, u32), Vec<AttributeTarget>> = BTreeMap::new();
        for attr_target in attribute_targets {
            let key = (
                attr_target.target_ir_span().start,
                attr_target.target_ir_span().end,
            );
            grouped_attrs.entry(key).or_default().push(attr_target);
        }

        for (_target_key, mut group) in grouped_attrs {
            // Sort by decorator source position (outermost first = smallest offset first).
            group.sort_by_key(|t| t.decorator_span.start);

            // For chained rewriting: track the current rewritten source/IR.
            // Each macro in the chain receives the previous macro's output.
            let mut current_source: Option<String> = None;
            let mut accumulated_patches = Vec::new();

            for (chain_idx, attr_target) in group.iter().enumerate() {
                // Remove the decorator JSDoc comment.
                if !self.keep_decorators {
                    let decorator_removal = Patch::Delete {
                        span: attr_target.decorator_span,
                    };
                    collector.add_runtime_patches(vec![decorator_removal.clone()]);
                    collector.add_type_patches(vec![decorator_removal]);
                }

                // Extract target span and source.
                let target_span = attr_target.target_ir_span();
                let target_source = if chain_idx > 0 {
                    // Chained: use the rewritten source from the previous macro.
                    current_source.clone().unwrap_or_else(|| {
                        source
                            .get(
                                target_span.start.saturating_sub(1) as usize
                                    ..target_span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string()
                    })
                } else {
                    source
                        .get(
                            target_span.start.saturating_sub(1) as usize
                                ..target_span.end.saturating_sub(1) as usize,
                        )
                        .unwrap_or("")
                        .to_string()
                };

                // Build the MacroContextIR.
                let mut ctx = match &attr_target.target_ir {
                    AttributeTargetIR::Function(f) => MacroContextIR::new_attribute_function(
                        attr_target.macro_name.clone(),
                        attr_target.module_path.clone(),
                        attr_target.decorator_span,
                        target_span,
                        file_name.to_string(),
                        f.clone(),
                        target_source,
                    ),
                    AttributeTargetIR::Class(c) => MacroContextIR::new_attribute_class(
                        attr_target.macro_name.clone(),
                        attr_target.module_path.clone(),
                        attr_target.decorator_span,
                        target_span,
                        file_name.to_string(),
                        c.clone(),
                        source
                            .get(
                                target_span.start.saturating_sub(1) as usize
                                    ..target_span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string(),
                    ),
                    AttributeTargetIR::Interface(i) => MacroContextIR::new_attribute_interface(
                        attr_target.macro_name.clone(),
                        attr_target.module_path.clone(),
                        attr_target.decorator_span,
                        target_span,
                        file_name.to_string(),
                        i.clone(),
                        source
                            .get(
                                target_span.start.saturating_sub(1) as usize
                                    ..target_span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string(),
                    ),
                    AttributeTargetIR::Enum(e) => MacroContextIR::new_attribute_enum(
                        attr_target.macro_name.clone(),
                        attr_target.module_path.clone(),
                        attr_target.decorator_span,
                        target_span,
                        file_name.to_string(),
                        e.clone(),
                        source
                            .get(
                                target_span.start.saturating_sub(1) as usize
                                    ..target_span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string(),
                    ),
                    AttributeTargetIR::TypeAlias(t) => MacroContextIR::new_attribute_type_alias(
                        attr_target.macro_name.clone(),
                        attr_target.module_path.clone(),
                        attr_target.decorator_span,
                        target_span,
                        file_name.to_string(),
                        t.clone(),
                        source
                            .get(
                                target_span.start.saturating_sub(1) as usize
                                    ..target_span.end.saturating_sub(1) as usize,
                            )
                            .unwrap_or("")
                            .to_string(),
                    ),
                };

                // Calculate macro_name_span for precise error reporting.
                if let Some(macro_name_span) = find_macro_name_span(
                    source,
                    attr_target.decorator_span,
                    &attr_target.macro_name,
                ) {
                    ctx = ctx.with_macro_name_span(macro_name_span);
                }

                // Enrich with type registry (always present; empty when no
                // pre-scan ran so resolve sites stay unconditional).
                ctx.type_registry = type_registry.clone();
                ctx.import_registry = crate::host::import_registry::with_registry(|r| r.clone());
                let file_imports = ctx.import_registry.file_import_entries();
                let resolver = crate::host::type_resolver::TypeResolver::new(
                    &type_registry,
                    &ctx.file_name,
                    &file_imports,
                );
                ctx.resolved_fields = Some(crate::host::type_resolver::resolve_target_fields(
                    &ctx.target,
                    &resolver,
                ));

                let ctx = Arc::new(ctx);
                crate::ts_syn::context_registry::install_shared_context(Arc::clone(&ctx));

                let mut result = self.dispatcher.dispatch_ref(&ctx);

                // External loader fallback.
                if is_macro_not_found(&result)
                    && ctx.module_path != DERIVE_MODULE_PATH
                    && let Some(loader) = &self.external_loader
                {
                    let mut external_ctx = (*ctx).clone();
                    external_ctx.import_registry =
                        crate::host::import_registry::with_registry(|r| r.clone());
                    external_ctx.config =
                        Some(crate::host::import_registry::with_foreign_types(|ft| {
                            crate::ts_syn::config::MacroforgeConfig {
                                foreign_types: ft.to_vec(),
                                modules: self.config.modules,
                                generate_convenience_const: self.config.generate_convenience_const,
                                ..Default::default()
                            }
                        }));
                    match loader.run_macro(&external_ctx) {
                        Ok(external_result) => result = external_result,
                        Err(err) => {
                            result.diagnostics.push(Diagnostic {
                                level: DiagnosticLevel::Error,
                                message: format!(
                                    "Failed to load external attribute macro '{}' from '{}': {}",
                                    ctx.macro_name, ctx.module_path, err
                                ),
                                span: Some(ctx.error_span()),
                                notes: vec![],
                                help: None,
                            });
                        }
                    }
                }

                // For chaining: if this macro produced a Replace patch over the
                // full target span, apply it and feed the result to the next macro.
                if group.len() > 1 && !result.runtime_patches.is_empty() {
                    // Find a Replace patch that covers the target span.
                    for patch in &result.runtime_patches {
                        if let Patch::Replace { span, code, .. } = patch
                            && span.start == target_span.start
                            && span.end == target_span.end
                        {
                            current_source = Some(code.clone());
                        }
                    }
                }

                if !result.diagnostics.is_empty() {
                    diagnostics.extend(result.diagnostics.clone());
                }

                write_macro_debug(&mut result, &ctx);

                if !result.imports.is_empty() {
                    crate::host::import_registry::with_registry_mut(|r| {
                        r.merge_imports(result.imports);
                    });
                }

                accumulated_patches.extend(result.runtime_patches.clone());
                collector.add_runtime_patches(result.runtime_patches);
                collector.add_type_patches(result.type_patches);

                crate::ts_syn::context_registry::clear_context();
            }
        }

        flush_trace(file_name, &trace_logs, diagnostics);
        (collector, std::mem::take(diagnostics))
    }

    /// Convert a macro's raw token output into positioned `(runtime, type)`
    /// patch pairs. Splits the tokens on their position markers and anchors
    /// each chunk at the top or bottom of the file, or relative to the
    /// target's span.
    pub(crate) fn process_macro_output(
        &self,
        result: &mut MacroResult,
        ctx: &MacroContextIR,
        source: &str,
    ) -> anyhow::Result<(Vec<Patch>, Vec<Patch>)> {
        let mut runtime_patches = Vec::new();
        let mut type_patches = Vec::new();

        if let Some(tokens) = &result.tokens
            && ctx.macro_kind == crate::ts_syn::abi::MacroKind::Derive
        {
            let macro_name = Some(ctx.macro_name.clone());
            let (target_start, target_end) = match &ctx.target {
                TargetIR::Class(class_ir) => (class_ir.span.start, class_ir.span.end),
                TargetIR::Interface(interface_ir) => {
                    (interface_ir.span.start, interface_ir.span.end)
                }
                TargetIR::Enum(enum_ir) => (enum_ir.span.start, enum_ir.span.end),
                TargetIR::TypeAlias(type_alias_ir) => {
                    (type_alias_ir.span.start, type_alias_ir.span.end)
                }
                TargetIR::Function(_) | TargetIR::Other => {
                    return Ok((runtime_patches, type_patches));
                }
            };
            let end_of_file = source.len() as u32 + 1;

            for (location, code) in split_by_markers(tokens, result.insert_pos) {
                // A macro that generates nothing, such as `Eq`, leaves no gap.
                if code.trim().is_empty() {
                    continue;
                }
                let (at, code, context) = match (location, &ctx.target) {
                    ("top", _) => (1, format!("{}\n", code.trim()), None),
                    ("above", _) => (target_start, code, None),
                    ("bottom", _) => (end_of_file, format!("\n\n{}", code.trim()), None),
                    // Only a class body takes members; elsewhere body code
                    // goes below the declaration.
                    ("body", TargetIR::Class(class_ir)) => {
                        let at = derive_insert_pos(class_ir, source);
                        (
                            at,
                            class_body_payload(&code, source, at),
                            Some("class body".to_string()),
                        )
                    }
                    _ => (target_end, format!("\n\n{}", code.trim()), None),
                };
                let at = SpanIR { start: at, end: at };
                let patch = match context {
                    Some(context) => Patch::InsertRaw {
                        at,
                        code,
                        context: Some(context),
                        source_macro: macro_name.clone(),
                    },
                    None => Patch::Insert {
                        at,
                        code,
                        source_macro: macro_name.clone(),
                    },
                };
                runtime_patches.push(patch.clone());
                type_patches.push(patch);
            }
        }
        Ok((runtime_patches, type_patches))
    }

    /// Phase 3: apply the collected runtime and type patches, build the
    /// source mapping, optionally strip decorators, and assemble the final
    /// [`MacroExpansion`]. `prepass_mapping` maps the file as written to
    /// `source`, so the final mapping reaches back to what the user wrote.
    pub(crate) fn apply_and_finalize_expansion(
        &self,
        source: &str,
        file_name: &str,
        prepass_mapping: Option<&SourceMapping>,
        collector: PatchCollector,
        diagnostics: &mut Vec<Diagnostic>,
        items: LoweredItems,
    ) -> Result<MacroExpansion> {
        let LoweredItems {
            classes,
            interfaces,
            enums,
            type_aliases,
            ..
        } = items;
        let has_patches = collector.has_patches();
        let (runtime_result, typed_source) = collector.apply(source, None)?;
        let import_block = crate::host::import_registry::with_registry(|registry| {
            registry.emit_generated_imports()
        });
        let import_block = crate::host::patch_applicator::in_line_endings_of(source, &import_block);
        let insert_imports = |text: &mut String| {
            let at = crate::ts_syn::preamble_end(text);
            text.insert_str(at, &import_block);
            at
        };
        // Every consumer reads the type output as a `.d.ts`.
        let (type_output, type_output_diagnostics) = match typed_source {
            Some(mut typed_source) => {
                // Let isolated declarations retain the imports used by signatures.
                insert_imports(&mut typed_source);
                let surface = declarations::declaration_surface(&typed_source, file_name)?;
                let written =
                    crate::host::patch_applicator::in_line_endings_of(source, &surface.code)
                        .into_owned();
                (Some(written), surface.diagnostics)
            }
            None => (None, Vec::new()),
        };

        let mut code = runtime_result.code;
        let imports_at = insert_imports(&mut code);

        let source_mapping = prepass_mapping
            .map_or(runtime_result.mapping.clone(), |mapping| {
                mapping.compose(&runtime_result.mapping)
            })
            .with_insertion(imports_at as u32, import_block.len() as u32, "imports");
        let source_mapping = (!source_mapping.is_empty()).then_some(source_mapping);

        // Derives that read a declaration alike each report what is wrong
        // with it, and once says it.
        let mut reported: Vec<Diagnostic> = Vec::new();
        for diagnostic in std::mem::take(diagnostics) {
            if !reported.contains(&diagnostic) {
                reported.push(diagnostic);
            }
        }

        let mut expansion = MacroExpansion {
            code,
            generated_modules: Vec::new(),
            diagnostics: reported,
            changed: has_patches,
            type_output,
            type_output_diagnostics,
            classes,
            interfaces,
            enums,
            type_aliases,
            source_mapping,
            buildtime_dependencies: Vec::new(),
            registry_reads: None,
        };

        self.enforce_diagnostic_limit(&mut expansion.diagnostics);

        Ok(expansion)
    }

    fn enforce_diagnostic_limit(&self, diagnostics: &mut Vec<Diagnostic>) {
        limit_diagnostics(diagnostics, self.config.max_diagnostics);
    }
}

/// Keeps `max` of an expansion's diagnostics at most, the errors ahead of
/// the rest, and says in the last how many were left out. Whether an
/// expansion failed is never lost to the limit: a notice that stands for an
/// error is one.
pub(crate) fn limit_diagnostics(diagnostics: &mut Vec<Diagnostic>, max: usize) {
    if diagnostics.len() <= max {
        return;
    }
    let (mut kept, others): (Vec<Diagnostic>, Vec<Diagnostic>) = std::mem::take(diagnostics)
        .into_iter()
        .partition(|diagnostic| diagnostic.level == DiagnosticLevel::Error);
    let errors = kept.len();
    kept.extend(others);
    let shown = max.saturating_sub(1);
    let left_out = kept.len() - shown.min(kept.len());
    let errors_left_out = errors.saturating_sub(shown);
    kept.truncate(shown);
    kept.push(Diagnostic {
        level: if errors_left_out > 0 {
            DiagnosticLevel::Error
        } else {
            DiagnosticLevel::Warning
        },
        message: format!(
            "{left_out} more diagnostics are not shown, {errors_left_out} of them errors: an expansion reports {max} at most"
        ),
        span: None,
        notes: vec![],
        help: Some("fix the diagnostics shown, and the rest are shown in their turn".to_string()),
    });
    *diagnostics = kept;
}

impl Default for MacroExpander {
    fn default() -> Self {
        Self::new().expect("Failed to create default MacroExpander")
    }
}

/// Whether `MF_LOG` asks for expansion traces, read once per process.
static TRACE_ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("MF_LOG")
        .ok()
        .is_some_and(|level| matches!(level.as_str(), "trace" | "debug" | "1" | "true"))
});

/// Whether `MF_LOG` asks for expansion traces, read once per process.
pub(crate) fn trace_enabled() -> bool {
    *TRACE_ENABLED
}

/// `MF_DEBUG_EXPAND`, read once rather than on every macro dispatch.
static DEBUG_EXPAND: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("MF_DEBUG_EXPAND").is_some());

/// `MF_DEBUG_TOKENS`, read once.
#[cfg(debug_assertions)]
static DEBUG_TOKENS: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("MF_DEBUG_TOKENS").is_some());

/// An expansion's trace. A line is built only when tracing is on, so an
/// expansion that is not traced formats nothing.
#[derive(Default)]
struct Trace {
    lines: Vec<String>,
}

impl Trace {
    fn line(&mut self, line: impl FnOnce() -> String) {
        if *TRACE_ENABLED {
            self.lines.push(line());
        }
    }
}

/// Writes the lines a macro logged while it ran, carried back on its result,
/// to the debug log of the file it expanded.
fn write_macro_debug(result: &mut crate::ts_syn::MacroResult, ctx: &crate::ts_syn::MacroContextIR) {
    if let Some(debug) = result.debug.take() {
        crate::debug::log_carried_for_file(&ctx.file_name, &debug);
    }
}

/// Records an expansion's trace in the project's debug log and as info
/// diagnostics, only when `MF_LOG` asks for it: written on every file, the
/// log would grow without bound.
fn flush_trace(file_name: &str, trace: &Trace, diagnostics: &mut Vec<Diagnostic>) {
    if !*TRACE_ENABLED {
        return;
    }
    crate::debug::log_for_file(file_name, "expand", &trace.lines);
    diagnostics.extend(trace.lines.iter().map(|message| Diagnostic {
        level: DiagnosticLevel::Info,
        message: format!("[trace] {message}"),
        span: None,
        notes: vec![],
        help: None,
    }));
}

fn is_macro_not_found(result: &MacroResult) -> bool {
    result.diagnostics.iter().any(|d| {
        d.message.contains("Macro")
            && (d.message.contains("not found")
                || d.message.contains("is not a Macroforge built-in"))
    })
}
