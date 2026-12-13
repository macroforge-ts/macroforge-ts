//! Clippy diagnostic runner

use super::{DiagnosticLevel, DiagnosticTool, UnifiedDiagnostic};
use crate::core::manifests::excluded_crates;
use crate::core::shell;
use anyhow::{Result, bail};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
struct CargoMessage {
    reason: String,
    #[serde(default)]
    message: Option<ClippyDiagnostic>,
}

#[derive(Debug, Deserialize)]
struct ClippyDiagnostic {
    #[serde(default)]
    level: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    code: Option<ClippyCode>,
    #[serde(default)]
    spans: Vec<ClippySpan>,
}

#[derive(Debug, Deserialize)]
struct ClippyCode {
    code: String,
}

#[derive(Debug, Deserialize)]
struct ClippySpan {
    file_name: String,
    line_start: u32,
    column_start: u32,
    is_primary: bool,
}

/// Applies clippy's machine-applicable fixes to the workspace and each excluded
/// crate.
pub fn fix(root: &Path) -> Result<()> {
    shell::cargo::clippy_fix_workspace(root)?;
    for crate_dir in excluded_crates(root)? {
        shell::cargo::clippy_fix(&crate_dir)?;
    }
    Ok(())
}

/// Runs clippy over the whole workspace with every feature and target, then
/// over each excluded crate, and collects the diagnostics.
pub fn run(root: &Path) -> Result<Vec<UnifiedDiagnostic>> {
    let mut all_diagnostics = Vec::new();

    eprintln!("  Checking the workspace...");
    let workspace = shell::cargo::clippy_workspace_json(root)?;
    collect(root, root, &workspace, &mut all_diagnostics)?;

    for crate_dir in excluded_crates(root)? {
        eprintln!(
            "  Checking {}...",
            crate_dir.strip_prefix(root).unwrap_or(&crate_dir).display()
        );
        let result = shell::cargo::clippy_json(&crate_dir)?;
        collect(root, &crate_dir, &result, &mut all_diagnostics)?;
    }

    Ok(all_diagnostics)
}

/// Parses one clippy run's JSON messages into `out`. A failed run that
/// reported nothing parseable is an error, not a clean result.
fn collect(
    root: &Path,
    project_dir: &Path,
    result: &shell::CommandResult,
    out: &mut Vec<UnifiedDiagnostic>,
) -> Result<()> {
    let found_before = out.len();

    for line in result.stdout.lines() {
        // Cargo interleaves non-JSON progress lines with its messages.
        let Ok(msg) = serde_json::from_str::<CargoMessage>(line) else {
            continue;
        };
        if msg.reason != "compiler-message" {
            continue;
        }
        let Some(diag) = msg.message else {
            continue;
        };

        let level = match diag.level.as_str() {
            "error" => DiagnosticLevel::Error,
            "warning" => DiagnosticLevel::Warning,
            _ => continue,
        };

        let Some(span) = diag.spans.iter().find(|span| span.is_primary) else {
            continue;
        };
        // Skip external crates (paths outside root)
        if span.file_name.starts_with('/')
            && !span.file_name.contains(root.to_string_lossy().as_ref())
        {
            continue;
        }

        let code = diag
            .code
            .map(|code| code.code)
            .unwrap_or_else(|| "clippy".to_string());

        out.push(UnifiedDiagnostic {
            file: span.file_name.clone(),
            line: span.line_start,
            column: span.column_start,
            code,
            message: diag.message.clone(),
            raw: diag.message,
            tool: DiagnosticTool::Clippy,
            level,
        });
    }

    if !result.success && out.len() == found_before {
        bail!(
            "clippy failed in {} without reporting diagnostics:\n{}",
            project_dir.display(),
            result.transcript()
        );
    }
    Ok(())
}
