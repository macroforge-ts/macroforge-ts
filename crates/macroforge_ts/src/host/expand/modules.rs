//! Group a derive's existing named exports through ESM live bindings.
//! The implementations stay in the defining scope: they can close over
//! private values and mutually recursive types. Nothing in a companion
//! module reads a binding during evaluation.

use super::helpers::{get_derive_target_end_span, get_derive_target_start_span};
use super::{
    DeriveTargetIR, Diagnostic, DiagnosticLevel, MacroConfig, Patch, PatchCollector, SpanIR,
};
use crate::GeneratedModule;
use crate::builtin::derive::common::js_string;
use crate::ts_syn::config::{ModuleOptions, ModuleStyle, ModulesConfig};
use crate::ts_syn::source_path::strip_source_extension;
use oxc::ast::ast::{Program, Statement};
use oxc::span::GetSpan;
use std::collections::{HashMap, HashSet};

pub(super) struct Modules {
    config: ModuleOptions,
    stem: String,
    extension: &'static str,
    js: &'static str,
    exports: HashMap<u32, (SpanIR, bool)>,
    named: HashSet<String>,
    values: HashSet<String>,
    embedded: bool,
    files: Vec<GeneratedModule>,
    public: Vec<String>,
}

impl Modules {
    pub(super) fn for_file(
        program: &Program<'_>,
        file: &str,
        settings: &MacroConfig,
    ) -> Option<Self> {
        let (true, ModulesConfig::Enabled(config)) =
            (settings.generate_convenience_const, settings.modules)
        else {
            return None;
        };
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        let (extension, js) = if name.ends_with(".mts") {
            ("mts", "mjs")
        } else if name.ends_with(".cts") {
            ("cts", "cjs")
        } else {
            ("ts", "js")
        };
        // OXC is zero-based, the macro ABI is one-based. Only remove the
        // keyword itself, leaving comments and declaration mappings intact.
        let mut exports = HashMap::new();
        let mut named = HashSet::new();
        for stmt in &program.body {
            let (start, declaration, default) = match stmt {
                Statement::ExportDeclaration(export) => {
                    (export.span.start, export.declaration.span().start, false)
                }
                Statement::ExportDefaultDeclaration(export) => {
                    (export.span.start, export.declaration.span().start, true)
                }
                Statement::ExportNamedDeclaration(export) => {
                    for specifier in &export.specifiers {
                        if specifier.local.name() == specifier.exported.name()
                            && !export.export_kind.is_type()
                            && !specifier.export_kind.is_type()
                        {
                            named.insert(specifier.local.name().to_string());
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            let mut end = if default { declaration } else { start + 6 };
            if end < declaration && program.source_text.as_bytes().get(end as usize) == Some(&b' ')
            {
                end += 1;
            }
            exports.insert(declaration + 1, (SpanIR::new(start + 1, end + 1), default));
        }
        Some(Self {
            config,
            stem: strip_source_extension(name).to_string(),
            extension,
            js,
            exports,
            named,
            values: crate::host::config::top_level_names(program)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            embedded: name.ends_with(".svelte"),
            files: Vec::new(),
            public: Vec::new(),
        })
    }

    pub(super) fn has_value(&self, name: &str) -> bool {
        self.values.contains(name)
    }

    pub(super) fn add(
        &mut self,
        target: &DeriveTargetIR,
        name: &str,
        functions: &[(String, String)],
        collector: &mut PatchCollector,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let start = get_derive_target_start_span(target);
        let end = get_derive_target_end_span(target);
        let export = self.exports.get(&start).copied();
        let mut patches = Vec::new();
        let code = if matches!(target, DeriveTargetIR::Enum(_)) {
            let keyword = if export.is_some() { "export " } else { "" };
            let entries = functions
                .iter()
                .map(|(full, short)| format!("  export const {short}: typeof {full} = {full};"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("{keyword}namespace {name} {{\n{entries}\n}}")
        } else if self.embedded {
            // Component instances have no importable module. Svelte can erase
            // annotations, but rejects TypeScript namespaces with runtime code.
            let keyword = if export.is_some() { "export " } else { "" };
            let members = functions
                .iter()
                .map(|(full, short)| format!("  readonly {short}: typeof {full};"))
                .collect::<Vec<_>>()
                .join("\n");
            let entries = functions
                .iter()
                .map(|(full, short)| format!("  {short}: {full}"))
                .collect::<Vec<_>>()
                .join(",\n");
            format!("{keyword}const {name}: {{\n{members}\n}} = {{\n{entries}\n}};")
        } else {
            let folder = self.config.folder_case.directory(name);
            let dir = format!("{}/{folder}", self.stem);
            let path = format!("{dir}/index.{}", self.extension);
            if matches!(self.stem.as_str(), "" | "." | "..")
                || folder.is_empty()
                || self
                    .files
                    .iter()
                    .any(|file| file.path.eq_ignore_ascii_case(&path))
            {
                diagnostics.push(Diagnostic {
                    level: DiagnosticLevel::Error,
                    message: format!("cannot generate a unique module at {path} for {name}"),
                    span: Some(SpanIR::new(start, end)),
                    notes: vec![],
                    help: None,
                });
                return;
            }
            let from = js_string(&format!("./{dir}/index.{}", self.js));
            let mut binding = format!("import * as {name} from {from};");
            let default = export.is_some_and(|(_, default)| default);
            let named = self.named.contains(name);
            if let Some((span, _)) = export {
                // TypeScript merges an import and a local type only when
                // both are local. Export the merged binding afterwards.
                patches.push(Patch::Delete { span });
            }
            if named || (export.is_some() && !default) {
                self.public.push(name.to_owned());
            }
            let public_name = if default { "default" } else { name };
            let type_name =
                if named || (export.is_some() && self.config.style == ModuleStyle::ClassLike) {
                    if default {
                        binding.push_str(&format!("\nexport {{ {name} as default }};"));
                    } else if !named {
                        binding.push_str(&format!("\nexport {{ {name} }};"));
                    }
                    public_name.to_owned()
                } else {
                    // A type-only alias preserves generic constraints and defaults
                    // without copying the original declaration into another scope.
                    let alias = format!("__mf_{name}Type");
                    binding.push_str(&format!("\nexport type {{ {name} as {alias} }};"));
                    if export.is_some() {
                        binding.push_str(&format!("\nexport * as {public_name} from {from};"));
                    }
                    alias
                };
            let parent = js_string(&format!("../../{}.{}", self.stem, self.js));
            let entries = functions
                .iter()
                .map(|(full, short)| format!("  {full} as {short}"))
                .collect::<Vec<_>>()
                .join(",\n");
            self.files.push(GeneratedModule {
                path,
                code: format!("export type {{ {type_name} as Type }} from {parent};\nexport {{\n{entries}\n}} from {parent};\n"),
            });
            binding
        };
        patches.push(Patch::Insert {
            at: SpanIR::new(end, end),
            code: format!("\n\n{code}"),
            source_macro: Some(
                if self.embedded || matches!(target, DeriveTargetIR::Enum(_)) {
                    "__convenience_const"
                } else {
                    "__module"
                }
                .to_string(),
            ),
        });
        collector.add_runtime_patches(patches.clone());
        collector.add_type_patches(patches);
    }

    pub(super) fn finish(mut self, source: &str) -> Vec<GeneratedModule> {
        if !self.public.is_empty() {
            let parent = js_string(&format!("../{}.{}", self.stem, self.js));
            let names = self.public.join(", ");
            self.files.push(GeneratedModule {
                path: format!("{}/index.{}", self.stem, self.extension),
                code: format!("export {{ {names} }} from {parent};\n"),
            });
        }
        for file in &mut self.files {
            if let std::borrow::Cow::Owned(code) =
                crate::host::patch_applicator::in_line_endings_of(source, &file.code)
            {
                file.code = code;
            }
        }
        self.files
    }
}
