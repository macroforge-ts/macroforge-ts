## Use Cases

### CI/CD Type Checking

Use `macroforge tsc` in your CI pipeline to type-check with macro expansion:

JSON

```
{
  "scripts": {
    "typecheck": "macroforge tsc"
  }
}
```

### Debugging Macro Output

Use `macroforge expand` to inspect what code your macros generate:

Bash

```
macroforge expand src/models/user.ts --print | less
```

### Build Pipeline

Preserve the directory structure under `src` and write the expanded sources and declarations to
separate trees:

Bash

```
macroforge expand --scan src --out expanded --types-out types
```
