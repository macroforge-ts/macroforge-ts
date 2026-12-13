use super::*;

/// The config parsed from `content`, without the files it was built from.
fn parse(content: &str, filepath: &str) -> crate::host::Result<MacroforgeConfig> {
    MacroforgeConfigLoader::from_config_file_with_dependencies(content, filepath)
        .map(|(config, _)| config)
}

#[test]
fn modules_select_the_public_type_and_directory_spelling() -> anyhow::Result<()> {
    use crate::ts_syn::config::{FolderCase, ModuleOptions, ModuleStyle, ModulesConfig};
    let config = parse(
        r#"export default { modules: { style: "type-under", folderCase: "PascalCase" } }"#,
        "macroforge.config.ts",
    )?;
    assert_eq!(
        config.modules,
        ModulesConfig::Enabled(ModuleOptions {
            style: ModuleStyle::TypeUnder,
            folder_case: FolderCase::PascalCase,
        })
    );
    let standalone = parse("export default { modules: 'none' }", "macroforge.config.ts")?;
    assert_eq!(standalone.modules, ModulesConfig::None);
    assert_eq!(serde_json::to_string(&standalone.modules)?, r#""none""#);
    for settings in [config, standalone] {
        let decoded: MacroforgeConfig = serde_json::from_str(&serde_json::to_string(&settings)?)?;
        assert_eq!(decoded.modules, settings.modules);
    }
    assert!(parse("export default { modules: 'unknown' }", "bad.ts").is_err());
    assert!(parse("export default { modules: { style: 'none' } }", "bad.ts").is_err());
    assert!(parse("export default { modules: { style: 'unknown' } }", "bad.ts").is_err());
    assert!(parse("export default { modules: { style: choose() } }", "bad.ts").is_err());
    assert!(
        parse(
            "export default { modules: { folder: 'PascalCase' } }",
            "bad.ts"
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn test_parse_simple_config() {
    let content = r#"
            export default {
                keepDecorators: true,
                generateConvenienceConst: false
            }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    assert!(config.keep_decorators);
    assert!(!config.generate_convenience_const);
}

#[test]
fn test_parse_config_with_foreign_types() {
    let content = r#"
            export default {
                foreignTypes: {
                    DateTime: {
                        from: ["effect"],
                        encode: (v, ctx) => v.toJSON(),
                        decode: (raw, ctx) => DateTime.fromJSON(raw)
                    }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    assert_eq!(config.foreign_types.len(), 1);

    let dt = &config.foreign_types[0];
    assert_eq!(dt.name, "DateTime");
    assert_eq!(dt.from, vec!["effect"]);
    assert!(dt.encode_expr.is_some());
    assert!(dt.decode_expr.is_some());
}

/// The handlers of a foreign type are exported under names made of its own,
/// so a key that is no name is refused where the config is read.
#[test]
fn a_foreign_type_goes_by_a_name() {
    let config = |key: &str| {
        format!("export default {{ foreignTypes: {{ {key}: {{ from: [\"effect\"] }} }} }}")
    };
    for name in ["DateTime", "'DateTime.DateTime'", "'$Id'", "'Ünïcode'"] {
        assert!(
            parse(&config(name), "macroforge.config.js").is_ok(),
            "{name}"
        );
    }
    for key in [
        "'Map<string, Decimal>'",
        "'my-type'",
        "'Date Time'",
        "''",
        "'DateTime.'",
        "'2D'",
    ] {
        let message = match parse(&config(key), "macroforge.config.js") {
            Ok(_) => panic!("{key} was read as a name"),
            Err(error) => error.to_string(),
        };
        assert!(
            message.contains("is no name a foreign type can go by"),
            "{key}: {message}"
        );
    }
}

#[test]
fn test_parse_config_with_multiple_sources() {
    let content = r#"
            export default {
                foreignTypes: {
                    DateTime: {
                        from: ["effect", "@effect/schema"]
                    }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    let dt = &config.foreign_types[0];
    assert_eq!(dt.from, vec!["effect", "@effect/schema"]);
}

#[test]
fn test_parse_typescript_config() {
    let content = r#"
            import { DateTime } from "effect";

            export default {
                foreignTypes: {
                    DateTime: {
                        from: ["effect"],
                        encode: (v: DateTime, ctx: unknown) => v.toJSON(),
                    }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.ts").unwrap();
    assert_eq!(config.foreign_types.len(), 1);
}

#[test]
fn test_default_values() {
    let content = "export default {}";
    let config = parse(content, "macroforge.config.js").unwrap();

    assert!(!config.keep_decorators);
    assert!(config.generate_convenience_const);
    assert!(config.foreign_types.is_empty());
}

#[test]
fn test_legacy_macro_config_conversion() {
    let mf_config = MacroforgeConfig {
        keep_decorators: true,
        generate_convenience_const: false,
        foreign_types: vec![],
        ..Default::default()
    };

    let legacy: MacroConfig = mf_config.into();
    assert!(legacy.keep_decorators);
    assert!(!legacy.generate_convenience_const);
}

#[test]
fn test_parse_buildtime_block() {
    let content = r#"
            export default {
                buildtime: {
                    timeout: 1500,
                    maxHeap: 64,
                    filesystem: { read: ["src/**"] },
                    env: ["HOME", "CI"],
                    flags: { RELEASE: "1", DEBUG: false }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    let bt = &config.buildtime;
    assert_eq!(bt.timeout_ms, 1500);
    assert_eq!(bt.max_heap_mb, 64);
    assert_eq!(bt.fs_read, vec!["src/**".to_string()]);
    assert_eq!(bt.env_allow, vec!["HOME".to_string(), "CI".to_string()]);
    assert_eq!(bt.flags.get("RELEASE").map(String::as_str), Some("1"));
    // Non-string scalars are stringified rather than dropped.
    assert_eq!(bt.flags.get("DEBUG").map(String::as_str), Some("false"));
}

#[test]
fn test_buildtime_rejects_writes_and_network() {
    for block in [
        "filesystem: { write: [\"out/**\"] }",
        "network: true",
        "capabilities: { network: false }",
    ] {
        let content = format!("export default {{ buildtime: {{ {block} }} }}");
        assert!(
            matches!(
                parse(&content, "macroforge.config.js"),
                Err(crate::host::MacroError::InvalidConfig(_))
            ),
            "`{block}` must be rejected"
        );
    }
}

#[test]
fn a_foreign_type_rejects_what_it_cannot_read() {
    for entry in [
        "serialize: (v) => v.toString()",
        "...shared",
        "get encode() { return (v) => v; }",
    ] {
        let content = format!(
            "const shared = {{ from: [\"effect\"] }};\n\
             export default {{ foreignTypes: {{ DateTime: {{ {entry} }} }} }}"
        );
        assert!(
            matches!(
                parse(&content, "macroforge.config.js"),
                Err(crate::host::MacroError::InvalidConfig(_))
            ),
            "`{entry}` must be rejected"
        );
    }
}

#[test]
fn test_buildtime_block_defaults_when_absent() {
    let content = r#"
            export default { keepDecorators: true }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    let bt = &config.buildtime;
    assert_eq!(bt.timeout_ms, 5_000);
    assert_eq!(bt.max_heap_mb, 256);
    assert_eq!(bt.fs_read, vec!["**".to_string()]);
    assert!(bt.env_allow.is_empty());
    assert!(bt.flags.is_empty());
}

#[test]
fn test_parse_buildtime_capabilities_nesting() {
    // The nested form is what every sandbox diagnostic tells users to edit.
    let content = r#"
            export default {
                buildtime: {
                    capabilities: {
                        timeout: 250,
                        filesystem: { read: ["assets/**"] },
                        env: ["HOME"]
                    },
                    flags: { MODE: "fast" }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.js").unwrap();
    let bt = &config.buildtime;
    assert_eq!(bt.timeout_ms, 250);
    assert_eq!(bt.fs_read, vec!["assets/**".to_string()]);
    assert_eq!(bt.env_allow, vec!["HOME".to_string()]);
    assert_eq!(bt.flags.get("MODE").map(String::as_str), Some("fast"));
    // Unspecified capability keeps its default.
    assert_eq!(bt.max_heap_mb, 256);
}

#[test]
fn edited_config_is_reparsed_under_the_same_path() {
    let path = "/tmp/edited/macroforge.config.js";
    CONFIG_CACHE.remove(path);
    let first =
        MacroforgeConfigLoader::load_and_cache("export default { keepDecorators: true }", path)
            .unwrap();
    assert!(first.keep_decorators);
    let edited =
        MacroforgeConfigLoader::load_and_cache("export default { keepDecorators: false }", path)
            .unwrap();
    assert!(
        !edited.keep_decorators,
        "a changed file must not be served from the cache"
    );
    assert_eq!(
        CONFIG_CACHE
            .get(path)
            .map(|cached| cached.config.keep_decorators),
        Some(false)
    );
    CONFIG_CACHE.remove(path);
}

/// Every function a built-in derive generates for a type can be configured
/// for a foreign type, each under its handler's key.
#[test]
fn a_foreign_type_configures_every_handler() {
    let content = r#"
            export default {
                foreignTypes: {
                    Money: {
                        from: ["money"],
                        encode: (v) => v.toString(),
                        decode: (raw) => Money.parse(raw),
                        default: () => Money.zero(),
                        hasShape: (v) => typeof v === "string",
                        is: (v) => v instanceof Money,
                        clone: (v) => v.copy(),
                        toString: (v) => v.toString(),
                        equals: (a, b) => a.equals(b),
                        hashCode: (v) => v.hash(),
                        partialCompare: (a, b) => a.compare(b),
                        compare: (a, b) => a.compare(b)
                    }
                }
            }
        "#;

    let config = parse(content, "macroforge.config.js").expect("the config parses");
    let money = config.foreign_types.first().expect("one foreign type");
    for handler in crate::ts_syn::config::ForeignHandler::ALL {
        let mut configured = money.clone();
        assert!(
            configured.handler_expr_mut(handler).is_some(),
            "`{}` is read from the config",
            handler.key()
        );
    }
    assert_eq!(money.is_expr.as_deref(), Some("(v) => v instanceof Money"));
    assert_eq!(
        money.compare_expr.as_deref(),
        Some("(a, b) => a.compare(b)")
    );
}
