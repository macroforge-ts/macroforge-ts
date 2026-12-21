# Built-in Macros

Macroforge comes with built-in derive macros that cover the most common code generation needs. All
macros work with classes, interfaces, enums, and type aliases.

## Overview

| Macro                                              | Generates                                                                                                                | Description                                                          |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| [`Debug`](../docs/builtin-macros/debug)            | `static toString(value: T): string`                                                                                      | Human-readable string representation                                 |
| [`Clone`](../docs/builtin-macros/clone)            | `static clone(value: T): T`                                                                                              | Creates a deep copy of the object                                    |
| [`Default`](../docs/builtin-macros/default)        | `static defaultValue(): T`                                                                                               | Creates an instance with default values                              |
| [`Hash`](../docs/builtin-macros/hash)              | `static hashCode(value: T): number`                                                                                      | Generates a hash code for the object                                 |
| [`PartialEq`](../docs/builtin-macros/partial-eq)   | `static equals(a: T, b: T): boolean`                                                                                     | Value equality comparison                                            |
| [`Eq`](../docs/builtin-macros/eq)                  | None                                                                                                                     | Marks equality as total; requires `PartialEq`                        |
| [`Ord`](../docs/builtin-macros/ord)                | `static compare(a: T, b: T): number`                                                                                     | Total ordering comparison (-1, 0, 1); requires `Eq` and `PartialOrd` |
| [`PartialOrd`](../docs/builtin-macros/partial-ord) | `static partialCompare(a: T, b: T): number &#124; null`                                                                  | Partial ordering comparison; requires `PartialEq`                    |
| [`Encode`](../docs/builtin-macros/encode)          | `static encode(value: T, keepMetadata?: boolean): string`                                                                | JSON encoding with type handling                                     |
| [`Decode`](../docs/builtin-macros/decode)          | `static decode(input, opts?): &lbrace; success: true; value: T &rbrace; &#124; &lbrace; success: false; errors &rbrace;` | JSON decoding with validation                                        |

## Type-Position Macros

One built-in macro is written where a type goes rather than in `@derive`:

| Macro                                           | Expands To                                     | Description                                        |
| ----------------------------------------------- | ---------------------------------------------- | -------------------------------------------------- |
| [`$Newtype<T>`](../docs/builtin-macros/newtype) | `T & &lbrace; readonly [brand]: true &rbrace;` | Nominal brand backed by a per-site `unique symbol` |

## Using Built-in Macros

Built-in macros don't require imports. Just use them with `@derive`:

TypeScript

```
/** @derive(Debug, Clone, PartialEq) */
class User {
  name: string;
  age: number;

  constructor(name: string, age: number) {
    this.name = name;
    this.age = age;
  }
}
```

## Interface Support

All built-in macros work with interfaces. Interfaces have no class to attach statics to, so they get
standalone functions such as `pointClone` that take the value as the first parameter. A generated ES
module also exposes the same functions by short name. The default `class-like` style lets one import
name both the type and the module:

TypeScript

```
/** @derive(Debug, Clone, PartialEq) */
export interface Point {
  x: number;
  y: number;
}

// Generated standalone functions:
// export function pointToString(value: Point): string { ... }
// export function pointClone(value: Point): Point { ... }
// export function pointEquals(a: Point, b: Point): boolean { ... }

const point: Point = { x: 10, y: 20 };

console.log(pointToString(point));      // "Point { x: 10, y: 20 }"
const copy = pointClone(point);         // { x: 10, y: 20 }
console.log(pointEquals(point, copy));  // true

// …or via the generated module
console.log(Point.toString(point));
```

Set `modules: 'none'` in `macroforge.config.ts` to generate only the standalone functions for
interfaces, type aliases and enums. In the example above, use `pointToString(point)` instead of
`Point.toString(point)`.

In a Svelte component, the preprocessor keeps helpers local to the script because the script has no
import path of its own. Put a shared type in a `.ts` or `.svelte.ts` module to import its generated
helpers elsewhere.

## Enum Support

All built-in macros work with enums. By default, a namespace with the enum's name also exposes the
standalone functions by their short names:

TypeScript

```
/** @derive(Debug, Clone, PartialEq, Encode, Decode) */
enum Status {
  Active = "active",
  Inactive = "inactive",
  Pending = "pending",
}

// Generated standalone functions:
// export function statusToString(value: Status): string { ... }
// export function statusClone(value: Status): Status { ... }
// export function statusEquals(a: Status, b: Status): boolean { ... }
// export function statusEncode(value: Status): string { ... }
// export function statusDecode(input: unknown): Status { ... }

// Enums use namespace merging for the convenience names:
// namespace Status {
//   export const toString = statusToString;
//   export const encode = statusEncode;
// }

console.log(statusToString(Status.Active));                // "Status.Active"
console.log(statusEquals(Status.Active, Status.Active));   // true
const json = statusEncode(Status.Pending);              // "pending"
// Note: enum decode throws on invalid input rather than
// returning a success/errors union.
const parsed = statusDecode("active");                // Status.Active
```

## Type Alias Support

Object type aliases get field-aware standalone functions and the same ES module as interfaces. For
example, `Point.clone` and `pointClone` refer to the same function:

TypeScript

```
/** @derive(Debug, Clone, PartialEq, Encode, Decode) */
export type Point = {
  x: number;
  y: number;
};

// Generated standalone functions:
// export function pointToString(value: Point): string { ... }
// export function pointClone(value: Point): Point { ... }
// export function pointEquals(a: Point, b: Point): boolean { ... }
// export function pointEncode(value: Point, keepMetadata?: boolean): string { ... }
// export function pointDecode(input: unknown, opts?): { success: true; value: Point }
//                                                        | { success: false; errors } { ... }

const point: Point = { x: 10, y: 20 };
console.log(pointToString(point));      // "Point { x: 10, y: 20 }"
const copy = Point.clone(point);        // { x: 10, y: 20 }
console.log(pointEquals(point, copy));  // true
```

A union of string literals compares by value:

TypeScript

```
/** @derive(Debug, PartialEq) */
type ApiStatus = "loading" | "success" | "error";

const status: ApiStatus = "success";
console.log(ApiStatus.toString(status)); // "ApiStatus(success)"
console.log(ApiStatus.equals("success", "success")); // true
```

## Combining Macros

All macros can be used together. They don't conflict and each generates independent methods:

TypeScript

```
const user = new User("Alice", 30);

// Debug
console.log(User.toString(user));
// "User { name: Alice, age: 30 }"

// Clone
const copy = User.clone(user);
console.log(copy.name); // "Alice"

// PartialEq
console.log(User.equals(user, copy)); // true
```

## Detailed Documentation

Each macro has its own options and behaviors:

- [**Debug**](../docs/builtin-macros/debug) - Customizable field renaming and skipping
- [**Clone**](../docs/builtin-macros/clone) - Deep copying for all field types
- [**Default**](../docs/builtin-macros/default) - Default value generation with field attributes
- [**Hash**](../docs/builtin-macros/hash) - Hash code generation for use in maps and sets
- [**PartialEq**](../docs/builtin-macros/partial-eq) - Value-based equality comparison
- [**Eq**](../docs/builtin-macros/eq) - Marks equality as total, as Rust's `Eq`
- [**Ord**](../docs/builtin-macros/ord) - Total ordering for sorting
- [**PartialOrd**](../docs/builtin-macros/partial-ord) - Partial ordering comparison
- [**Encode**](../docs/builtin-macros/encode) - JSON encoding with endec-style options
- [**Decode**](../docs/builtin-macros/decode) - JSON decoding with validation
- [**$Newtype**](../docs/builtin-macros/newtype) - Nominal brands, constructed through `Decode`
