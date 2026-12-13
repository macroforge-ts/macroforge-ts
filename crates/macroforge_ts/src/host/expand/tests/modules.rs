use crate::host::{MacroConfig, MacroExpander};
use crate::ts_syn::config::{FolderCase, ModuleOptions, ModuleStyle, ModulesConfig};

const SOURCE: &str = r#"
/** @derive(Clone, Debug) */
export interface UserProfile { name: string }
/** @derive(Clone) */
export type Item = { id: number };
/** @derive(Clone) */
export enum Status { Ready }
/** @derive(Clone) */
export class Client { id = 1 }
"#;

#[test]
fn modules_group_only_their_own_functions_and_preserve_declarations() -> anyhow::Result<()> {
    let expansion = MacroExpander::new()?.expand_source(SOURCE, "src/models.ts")?;
    assert_eq!(expansion.generated_modules.len(), 3, "{}", expansion.code);
    let user = &expansion.generated_modules[0];
    assert_eq!(user.path, "models/user-profile/index.ts");
    assert!(user.code.contains("UserProfile as Type"));
    assert!(user.code.contains("userProfileClone as clone"));
    assert!(user.code.contains("userProfileToString as toString"));
    assert!(!user.code.contains("itemClone"));
    assert!(expansion.code.contains("export namespace Status"));
    assert!(expansion.code.contains("export class Client"));
    for text in [&expansion.code, &expansion.type_output.unwrap()] {
        assert!(text.contains("import * as UserProfile"), "{text}");
        assert!(text.contains("interface UserProfile"), "{text}");
        assert!(text.contains("export { UserProfile }"), "{text}");
        assert!(!text.contains("const UserProfile"), "{text}");
        assert!(text.contains("function itemClone"), "{text}");
    }
    Ok(())
}

#[test]
fn embedded_script_declarations_keep_the_helper_signatures() -> anyhow::Result<()> {
    let expansion = MacroExpander::new()?.expand_source(
        "/** @derive(Default) */\nexport interface Item { id: number }",
        "Card.svelte",
    )?;
    assert!(expansion.generated_modules.is_empty());
    assert!(
        expansion
            .type_output
            .unwrap()
            .contains("readonly defaultValue: typeof itemDefaultValue")
    );
    Ok(())
}

#[test]
fn default_later_and_private_exports_keep_their_visibility() -> anyhow::Result<()> {
    let expansion = MacroExpander::new()?.expand_source(
        "/** @derive(Clone) */\nexport default interface Primary { id: number }\n\
         /** @derive(Clone) */\ninterface Later { id: number }\nexport { Later };\n\
         /** @derive(Clone) */\ntype Local = { id: number };",
        "models.svelte.ts",
    )?;
    assert!(
        expansion.code.contains("export { Primary as default }"),
        "{}",
        expansion.code
    );
    assert_eq!(expansion.code.matches("export { Later }").count(), 1);
    assert!(!expansion.code.contains("export { Local }"));
    assert!(
        expansion
            .generated_modules
            .iter()
            .any(|file| file.code.contains("default as Type"))
    );
    assert!(
        expansion
            .generated_modules
            .iter()
            .any(|file| file.path == "models.svelte/index.ts"
                && file.code == "export { Later } from \"../models.svelte.js\";\n")
    );
    Ok(())
}

#[test]
fn type_under_preserves_the_module_kind_and_generic_type() -> anyhow::Result<()> {
    let config = MacroConfig {
        modules: ModulesConfig::Enabled(ModuleOptions {
            style: ModuleStyle::TypeUnder,
            folder_case: FolderCase::PascalCase,
        }),
        ..Default::default()
    };
    let expansion = MacroExpander::with_config(config, ".".into())?.expand_source(
        "/** @derive(Clone) */\nexport type ItemBox<T> = { value: T };",
        "models.mts",
    )?;
    assert!(
        expansion
            .code
            .contains("export * as ItemBox from \"./models/ItemBox/index.mjs\";"),
        "{}",
        expansion.code
    );
    let item = &expansion.generated_modules[0];
    assert_eq!(item.path, "models/ItemBox/index.mts");
    assert!(item.code.contains("as Type } from \"../../models.mjs\""));
    Ok(())
}

#[test]
fn standalone_helpers_need_no_group_in_runtime_or_declarations() -> anyhow::Result<()> {
    let config = MacroConfig {
        modules: ModulesConfig::None,
        ..Default::default()
    };
    let expander = MacroExpander::with_config(config, ".".into())?;
    for file in ["models.ts", "Card.svelte"] {
        let result = expander.expand_source(SOURCE, file)?;
        assert!(result.generated_modules.is_empty());
        for text in [&result.code, &result.type_output.unwrap()] {
            assert!(text.contains("export interface UserProfile"), "{text}");
            assert!(text.contains("export type Item"), "{text}");
            for helper in ["userProfileClone", "itemClone", "statusClone"] {
                assert!(text.contains(&format!("function {helper}(")), "{text}");
            }
            assert!(!text.contains("namespace Status"), "{text}");
            assert!(!text.contains("const UserProfile"), "{text}");
            assert!(!text.contains("import * as UserProfile"), "{text}");
            assert!(
                text.contains("static clone(value: Client): Client"),
                "{text}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_legacy_opt_out_or_existing_value_prevents_grouping() -> anyhow::Result<()> {
    for (enabled, extra) in [(false, ""), (true, "export const User = 42;")] {
        let config = MacroConfig {
            generate_convenience_const: enabled,
            ..Default::default()
        };
        let expansion = MacroExpander::with_config(config, ".".into())?.expand_source(
            &format!("/** @derive(Clone) */\nexport interface User {{ id: number }}\n{extra}"),
            "models.ts",
        )?;
        assert!(expansion.generated_modules.is_empty());
        assert!(expansion.code.contains("export interface User"));
        assert!(expansion.code.contains("export function userClone"));
    }
    Ok(())
}
