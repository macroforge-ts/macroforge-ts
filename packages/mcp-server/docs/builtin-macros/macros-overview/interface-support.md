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
