# The Derive System

Use `@derive` on a class, interface, enum or type alias to generate methods and functions from its
declaration.

## Syntax Reference

Macroforge uses JSDoc comments for all macro annotations. This ensures compatibility with standard
TypeScript tooling.

### The @derive Statement

Place `@derive` in a JSDoc comment immediately before the declaration:

Source

TypeScript

```
/** @derive(Debug) */
class MyClass {
  value: string;
}
```

Syntax rules:

- Must be inside a JSDoc comment (`/** */`)
- Multiple macros can be comma-separated: `@derive(A, B, C)`
- Multiple `@derive` statements can be stacked

Source

TypeScript

```
/** @derive(Debug, Clone) */
class User {
  name: string;
  email: string;
}
```

### The import macro Statement

To use macros from external packages, you must declare them with `import macro`:

TypeScript

```
/** import macro { MacroName } from "package-name"; */
```

Syntax rules:

- Must be inside a JSDoc comment (`/** */`)
- Can appear anywhere in the file (typically at the top)
- Multiple macros can be imported: `import macro { A, B } from "pkg";`
- Multiple import statements can be used for different packages

TypeScript

```
/** import macro { JSON, Validate } from "@my/macros"; */
/** import macro { Builder } from "@other/macros"; */

/** @derive(JSON, Validate, Builder) */
class User {
  name: string;
  email: string;
}
```

Built-in macros

Built-in macros (Debug, Clone, Default, Hash, Ord, PartialEq, PartialOrd, Encode, Decode, and the
type-position `$Newtype`) do not require an import statement.

### Field Attributes

Macros can define field-level attributes to customize behavior per field:

Before (Your Code)

```
/** @derive(Debug, Encode) */
class User {
  /** @debug({ rename: "userId" }) */
  /** @endec({ rename: "user_id" }) */
  id: number;

  name: string;

  /** @debug({ skip: true }) */
  /** @endec({ skip: true }) */
  password: string;

  metadata: Record<string, unknown>;
}
```

After (Generated)

```
import { structuralDebug as __mf_structuralDebug, debuggedWithin as __mf_debuggedWithin } from "@macroforge/core/structural";
import { encodedText as __mf_encodedText, encodedTextWithoutMetadata as __mf_encodedTextWithoutMetadata, encodeSelection as __mf_encodeSelection, encodedAs as __mf_encodedAs, encodedReference as __mf_encodedReference, EncodeContext as __mf_EncodeContext, fieldRequirement as __mf_fieldRequirement } from "@macroforge/core/endec";
import type { FieldSelection as __mf_FieldSelection, FieldRequirement as __mf_FieldRequirement } from "@macroforge/core/endec";

class User {
  
  
  id: number;

  name: string;

  
  
  password: string;

  metadata: Record<string, unknown>;

    static toString(value: User): string {
        return __mf_debuggedWithin(value, () => {
            const parts: string[] = [];
        parts.push("userId: " + String(value.id));
        parts.push("name: " + String(value.name));
        parts.push("metadata: " + __mf_structuralDebug(value.metadata));
            return "User { " + parts.join(", ") + " }";
        });
    }

/** @internal Encodes with an existing context for nested/cyclic object graphs. @param value - The value to encode @param ctx - The encoding context  */
static encodeWithContext(value: User, ctx: __mf_EncodeContext): Record<string, unknown> {
    const existingId = ctx.getId(value);
    if (existingId !== undefined) {
        return __mf_encodedReference(ctx, existingId);
    }
    const result = __mf_encodedAs(ctx, ctx.register(value), { "__type": "User" });
    User.#encodeFields(value, ctx, result, undefined);
    return result;
}

/** @internal Encodes the fields a partial value has, with an existing context. @param value - The value to encode @param ctx - The encoding context @param fields - The fields a `Pick` or `Omit` keeps: every field when left out  */
static encodePartialWithContext(value: Partial<User>, ctx: __mf_EncodeContext, fields?: __mf_FieldSelection<keyof User>): Record<string, unknown> {
    return __mf_encodeSelection(ctx, value, () => {
        const result: Record<string, unknown> = { "__type": "User" };
        User.#encodeFields(value as User, ctx, result, fields === undefined ? undefined : __mf_fieldRequirement(fields));
        return result;
    });
}

static #encodeFields(value: User, _ctx: __mf_EncodeContext, result: Record<string, unknown>, __fields: __mf_FieldRequirement | undefined): void {
    for (const __part of [
        () => {
            if (__fields === undefined || __fields.keeps("id")) {
                if (value.id !== undefined) {
                    result["user_id"] = value.id;
                }
            }
        },
        () => {
            if (__fields === undefined || __fields.keeps("name")) {
                if (value.name !== undefined) {
                    result["name"] = value.name;
                }
            }
        },
        () => {
            if (__fields === undefined || __fields.keeps("metadata")) {
                if (value.metadata !== undefined) {
                    result["metadata"] = value.metadata;
                }
            }
        },
    ]) {
        __part();
    }
}

    /** Encodes a value to a JSON string. @param value - The value to encode @param keepMetadata - If true, preserves __type and __id fields in the output @returns JSON string representation  */
    static encode(value: User, keepMetadata?: boolean): string {
        return userEncode(value, keepMetadata);
    }
}

export function userToString(value: User): string {
    return User.toString(value);
}

/** Encodes a value to a JSON string. @param value - The value to encode @param keepMetadata - If true, preserves __type and __id fields in the output @returns JSON string representation  */
export function userEncode(value: User, keepMetadata?: boolean): string {
    const ctx = __mf_EncodeContext.create();
    const __raw = userEncodeWithContext(value, ctx);
    return keepMetadata ? __mf_encodedText(__raw) : __mf_encodedTextWithoutMetadata(__raw, "__type");
}
/** Encodes with an existing context for nested/cyclic object graphs. @param value - The value to encode @param ctx - The encoding context  */
export function userEncodeWithContext(value: User, ctx: __mf_EncodeContext): Record<string, unknown> {
    return User.encodeWithContext(value, ctx);
}

/** Encodes the fields a partial value has, with an existing context. A value encoded this way is written out wherever it is held: no reference stands for it. @param value - The value to encode @param ctx - The encoding context @param fields - The fields a `Pick` or `Omit` keeps: every field when left out  */
export function userEncodePartialWithContext(value: Partial<User>, ctx: __mf_EncodeContext, fields?: __mf_FieldSelection<keyof User>): Record<string, unknown> {
    return User.encodePartialWithContext(value, ctx, fields);
}
```

Syntax rules:

- Must be inside a JSDoc comment immediately before the field
- Options use object literal syntax: `@attr({ key: value })`
- Boolean options: `@attr({ skip: true })`
- String options: `@attr({ rename: "newName" })`
- Multiple attributes can be on separate lines or combined

Common field attributes by macro:

| Macro         | Attribute     | Options                                |
| ------------- | ------------- | -------------------------------------- |
| Debug         | `@debug`      | `skip`, `rename`                       |
| Clone         | `@clone`      | `skip`, `clone_with`                   |
| Encode/Decode | `@endec`      | `skip`, `rename`, `flatten`, `default` |
| Hash          | `@hash`       | `skip`                                 |
| PartialEq/Ord | `@eq`, `@ord` | `skip`                                 |

## How It Works

1. Macroforge finds the `@derive` annotation and parses the declaration.
2. Each named macro receives the declaration and generates code for it.
3. Macroforge adds the generated code to the file and emits any companion modules.

## What Can Be Derived

- **Classes** get methods on the class itself.
- **Interfaces and type aliases** get standalone functions and a companion ES module. For example,
  deriving `Clone` on an interface named `User` lets you call either `userClone(value)` or
  `User.clone(value)`.
- **Enums** get standalone functions and a merged namespace.

See [Configuration](../../docs/integration/configuration) for `User.Type`, direct imports and
standalone functions with `modules: 'none'`.

## Built-in vs Custom Macros

Macroforge comes with built-in macros that work out of the box. You can also create custom macros in
Rust and use them via the `import macro` statement.

| Type     | Import Required | Examples                                                                            |
| -------- | --------------- | ----------------------------------------------------------------------------------- |
| Built-in | No              | Debug, Clone, Default, Hash, Ord, PartialEq, PartialOrd, Encode, Decode, `$Newtype` |
| Custom   | Yes             | Any macro from an external package                                                  |

## Next Steps

- [Explore built-in macros](../../docs/builtin-macros)
- [Create custom macros](../../docs/custom-macros)
