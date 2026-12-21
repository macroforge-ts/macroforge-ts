use super::expand_test;
use crate::host::MacroExpansion;
use crate::ts_syn::abi::DiagnosticLevel;

fn expand_inline(source: &str) -> MacroExpansion {
    let result = expand_test(source);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.level == DiagnosticLevel::Error),
        "{:?}",
        result.diagnostics
    );
    result
}

#[test]
fn test_inline_jsdoc_with_export_interface() {
    let result = expand_inline(
        "/** @derive(Decode) */ export interface User { name: string; age: number; }",
    );
    assert!(result.code.contains("export function userDecode("));
    assert!(result.generated_modules.iter().any(|file| {
        file.path == "test/user/index.ts" && file.code.contains("userDecode as decode,")
    }));
}

#[test]
fn test_inline_jsdoc_with_export_class() {
    let result = expand_inline("/** @derive(Debug) */ export class User { name: string; }");
    assert!(result.code.contains("toString"));
    assert!(result.generated_modules.is_empty());
}

#[test]
fn test_inline_jsdoc_with_export_enum() {
    let result = expand_inline("/** @derive(Debug) */ export enum Status { Active, Inactive }");
    assert!(result.code.contains("export namespace Status"));
    assert!(
        result
            .code
            .contains("export const toString: typeof statusToString")
    );
    assert!(result.generated_modules.is_empty());
}

#[test]
fn test_inline_jsdoc_with_export_type() {
    let result =
        expand_inline("/** @derive(Debug) */ export type Point = { x: number; y: number; }");
    assert!(result.code.contains("export function pointToString("));
    assert!(result.generated_modules.iter().any(|file| {
        file.path == "test/point/index.ts" && file.code.contains("pointToString as toString")
    }));
}
