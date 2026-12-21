use crate::host::MacroExpander;

#[test]
fn only_top_level_value_bindings_prevent_a_generated_import() -> anyhow::Result<()> {
    let expander = MacroExpander::new()?;
    for (source, bound) in [
        (
            "export const FooBar = 1;\nexport const Foo = { a: 1 };",
            true,
        ),
        ("export namespace Foo {}", true),
        ("namespace Foo {}", true),
        ("const Foo: number = 1;", true),
        ("export const\n Foo = 1;", true),
        ("let { Foo } = obj;", true),
        ("function Foo() {}", true),
        ("// const Foo = 1;", false),
        ("function demo() { const Foo = 1; }", false),
        ("let value: Foo; const FooBar = 1;", false),
    ] {
        let expansion = expander.expand_source(
            &format!("/** @derive(Clone) */\nexport interface Foo {{ id: number }}\n{source}"),
            "models.ts",
        )?;
        assert_eq!(expansion.generated_modules.is_empty(), bound, "{source}");
        assert!(expansion.code.contains("function fooClone"));
    }
    Ok(())
}
