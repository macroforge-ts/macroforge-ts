import type { GeneratedModule } from '@macroforge/shared';

/** Adjust compiled-module references for direct execution by Deno. */
export function denoModules(
    code: string,
    filepath: string,
    files: GeneratedModule[]
): string {
    if (!files.length) return code;
    const extension = filepath.match(/\.[cm]?tsx?$/)?.[0] ?? '.ts';
    const specifiers = new Map<string, string>();
    for (const file of files) {
        const emitted = file.path.replace(/ts$/, 'js');
        specifiers.set(JSON.stringify('./' + emitted), JSON.stringify('./' + file.path));
        file.code = file.code.replace(/\.[cm]?js";$/gm, `${extension}";`);
    }
    return code.replace(
        /^(import|export) \* as (\S+) from (".*");$/gm,
        (line, kind, name, specifier) => {
            const path = specifiers.get(specifier);
            if (!path) return line;
            if (kind === 'export') return `export * as ${name} from ${path};`;
            // Deno's TS stripper drops `export { User }` when it sees a
            // same-named interface and namespace import. An explicit TS import
            // alias keeps both sides of the merged binding, including User.Type.
            const alias = `__mf_${name}Module`;
            return `import * as ${alias} from ${path};\nimport ${name} = ${alias};`;
        }
    );
}
