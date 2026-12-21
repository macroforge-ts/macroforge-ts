/**
 * `expandProject` and `watchProject` over a project with a file whose macros
 * fail: the file is reported as failed and the mirror holds nothing for it,
 * where the files beside it are expanded.
 */

import { assert, assertEquals } from '@std/assert';
import { basename, join } from '@std/path';
import { type ExpandFileEvent, expandProject, watchProject } from '../src/project.ts';

const GOOD = '/** @derive(Default) */\nexport interface Good {\n    count: number;\n}\n';
const ENDLESS = '/** @derive(Default) */\nexport interface Good {\n    next: Good;\n}\n';

async function cacheProject(root: string) {
    const written = await new Deno.Command(cli, {
        args: ['cache', root],
        cwd: root
    }).output();
    assert(written.success, new TextDecoder().decode(written.stderr));
}

Deno.test('parent, index and direct imports share one helper; obsolete groups disappear', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir());
    try {
        const source = join(root, 'models.ts');
        await Deno.writeTextFile(source, GOOD.replaceAll('Good', 'UserProfile'));
        await cacheProject(root);
        const options = { root, outDir: 'out', copyPassthrough: true };
        const [event] = await expandProject(options);
        assert(!event.failed, JSON.stringify(event.diagnostics));
        const direct = join(root, 'out/models/user-profile/index.ts');
        const barrel = join(root, 'out/models/index.ts');
        const user = await import(direct);
        const parent = await import(event.dest);
        assertEquals(user.defaultValue(), { count: 0 });
        assert(user.defaultValue === parent.UserProfile.defaultValue);
        assert(user.defaultValue === parent.userProfileDefaultValue);
        assert((await import(barrel)).UserProfile === parent.UserProfile);
        await Deno.writeTextFile(source, 'export interface UserProfile { count: number }');
        await expandProject(options);
        assert(!await isWritten(direct));
        assert(!await isWritten(barrel));
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('a case-only folder change keeps the new module on disk', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir());
    try {
        await Deno.writeTextFile(join(root, 'models.ts'), GOOD);
        await cacheProject(root);
        const options = { root, outDir: 'out' };
        await expandProject(options);
        assert(await isWritten(join(root, 'out/models/good/index.ts')));
        await Deno.writeTextFile(
            join(root, 'macroforge.config.ts'),
            'export default { modules: { folderCase: "PascalCase" } };'
        );
        const events = await expandProject(options);
        assertEquals(events.filter((event) => event.failed), []);
        const entries = await Array.fromAsync(Deno.readDir(join(root, 'out/models')));
        assertEquals(entries.filter((entry) => entry.isDirectory).map((entry) => entry.name), [
            'Good'
        ]);
        assert(await isWritten(join(root, 'out/models/Good/index.ts')));
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

/** Whether a file is at `file`. */
async function isWritten(file: string): Promise<boolean> {
    try {
        await Deno.stat(file);
        return true;
    } catch (error) {
        if (!(error instanceof Deno.errors.NotFound)) throw error;
        return false;
    }
}

/** Waits for `settled` to hold, and says whether it came to. */
async function eventually(settled: () => boolean | Promise<boolean>): Promise<boolean> {
    for (let attempt = 0; attempt < 200; attempt++) {
        if (await settled()) return true;
        await new Promise((resolve) => setTimeout(resolve, 50));
    }
    return false;
}

Deno.test('a file whose expansion reports an error is not written', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir({ prefix: 'macroforge-deno-plugin-' }));
    try {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(join(root, 'good.ts'), GOOD);
        await cacheProject(root);
        await Deno.writeTextFile(
            join(root, 'bad.ts'),
            '/** @derive(Default) */\nexport interface Chain {\n    next: Chain;\n}\n'
        );

        const events = await expandProject({ root, outDir: 'out' });
        const event = (name: string) => {
            const found = events.find((candidate) => candidate.source.endsWith(name));
            assert(found, `no event for ${name}`);
            return found;
        };

        assertEquals(event('good.ts').failed, false);
        assertEquals(event('good.ts').expanded, true);
        assert(
            (await Deno.readTextFile(join(root, 'out', 'good.ts'))).includes('goodDefaultValue')
        );

        assertEquals(event('bad.ts').failed, true);
        assertEquals(event('bad.ts').expanded, false);
        assert(
            event('bad.ts').diagnostics.some((diag) =>
                diag.level === 'error' && diag.message.includes("needs a default of 'Chain' itself")
            )
        );
        assert(!await isWritten(join(root, 'out', 'bad.ts')));
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('every kind of TypeScript module is expanded, and imported as it compiles', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir({ prefix: 'macroforge-deno-plugin-' }));
    try {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(join(root, 'esm.mts'), GOOD.replaceAll('Good', 'Esm'));
        await Deno.writeTextFile(join(root, 'common.cts'), GOOD.replaceAll('Good', 'Common'));
        await Deno.writeTextFile(
            join(root, 'holder.ts'),
            "import type { Esm } from './esm.mjs';\n" +
                "import type { Common } from './common.cjs';\n\n" +
                '/** @derive(Default) */\nexport interface Holder {\n    esm: Esm;\n    common: Common;\n}\n'
        );

        await cacheProject(root);
        const events = await expandProject({ root, outDir: 'out' });
        assertEquals(
            events.map((event) => [basename(event.source), event.expanded]).sort(),
            [['common.cts', true], ['esm.mts', true], ['holder.ts', true]]
        );
        assert((await Deno.readTextFile(join(root, 'out', 'esm.mts'))).includes('esmDefaultValue'));
        assert(
            (await Deno.readTextFile(join(root, 'out', 'common.cts'))).includes(
                'commonDefaultValue'
            )
        );
        const holder = await Deno.readTextFile(join(root, 'out', 'holder.ts'));
        assert(
            /import \{[^}]*esmDefaultValue[^}]*\} from ['"]\.\/esm\.mjs['"]/.test(holder),
            holder
        );
        assert(
            /import \{[^}]*commonDefaultValue[^}]*\} from ['"]\.\/common\.cjs['"]/.test(holder),
            holder
        );
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('a file that stops expanding loses its copy in the mirror', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir({ prefix: 'macroforge-deno-plugin-' }));
    try {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(join(root, 'good.ts'), GOOD);
        await cacheProject(root);
        await expandProject({ root, outDir: 'out' });
        assert(await isWritten(join(root, 'out', 'good.ts')));

        await Deno.writeTextFile(join(root, 'good.ts'), ENDLESS);
        const failing = await expandProject({ root, outDir: 'out' });
        assertEquals(failing.map((event) => event.failed), [true]);
        assertEquals(await isWritten(join(root, 'out', 'good.ts')), false);

        // A file with no macros left has no expansion to keep either.
        await Deno.writeTextFile(join(root, 'good.ts'), GOOD);
        await expandProject({ root, outDir: 'out' });
        await Deno.writeTextFile(join(root, 'good.ts'), 'export const plain = 1;\n');
        const plain = await expandProject({ root, outDir: 'out' });
        assertEquals(plain.map((event) => event.skipped), [true]);
        assertEquals(await isWritten(join(root, 'out', 'good.ts')), false);
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('watching without an event callback still updates the mirror', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir());
    try {
        const source = join(root, 'models.ts');
        await Deno.writeTextFile(source, GOOD);
        await cacheProject(root);
        const stop = await watchProject({ root, outDir: 'out' });
        try {
            await Deno.writeTextFile(source, GOOD.replaceAll('Good', 'Updated'));
            assert(
                await eventually(async () =>
                    (await Deno.readTextFile(join(root, 'out/models.ts'))).includes(
                        'updatedDefaultValue'
                    )
                )
            );
            assert(await eventually(() => isWritten(join(root, 'out/models/updated/index.ts'))));
            assert(
                await eventually(async () =>
                    !await isWritten(join(root, 'out/models/good/index.ts'))
                )
            );
        } finally {
            stop();
        }
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('the watcher reports a change that fails and follows a file that is removed', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir({ prefix: 'macroforge-deno-plugin-' }));
    const events: ExpandFileEvent[] = [];
    const stop = await (async () => {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(join(root, 'good.ts'), GOOD);
        await cacheProject(root);
        return watchProject({ root, outDir: 'out', onFile: (event) => events.push(event) });
    })();
    try {
        const mirrored = join(root, 'out', 'good.ts');
        assert(await isWritten(mirrored), 'the first run fills the mirror');

        await Deno.writeTextFile(join(root, 'good.ts'), ENDLESS);
        assert(
            await eventually(() => events.some((event) => event.failed)),
            'a change that fails is reported as a failed event'
        );
        assert(await eventually(async () => !(await isWritten(mirrored))));

        await Deno.writeTextFile(join(root, 'good.ts'), GOOD);
        assert(
            await eventually(() => isWritten(mirrored)),
            'a change that expands is written again'
        );

        await Deno.remove(join(root, 'good.ts'));
        assert(
            await eventually(async () => !(await isWritten(mirrored))),
            'a removed file takes its copy in the mirror with it'
        );
    } finally {
        stop();
        await Deno.remove(root, { recursive: true });
    }
});

/** The native CLI built from this checkout, which writes a project's registries. */
const cli = Deno.env.get('MACROFORGE_CLI') ??
    new URL('../../../target/debug/macroforge', import.meta.url).pathname;

Deno.test('type-under resolves aliased parent and direct imports across derived files', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir());
    try {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(
            join(root, 'macroforge.config.ts'),
            'export default { modules: { style: "type-under", folderCase: "PascalCase" } };'
        );
        await Deno.writeTextFile(join(root, 'models.ts'), GOOD.replaceAll('Good', 'UserProfile'));
        await Deno.writeTextFile(
            join(root, 'pair.ts'),
            `import * as Direct from "./models/UserProfile/index.ts";
import { UserProfile as Parent } from "./models.ts";
/** @derive(Default) */
export interface Pair {
    first: Direct.Type;
    second: Parent.Type;
}
export const pair: Pair.Type = Pair.defaultValue();
`
        );
        await cacheProject(root);
        const events = await expandProject({ root, outDir: 'out' });
        assertEquals(events.filter((event) => event.failed), []);
        const checked = await new Deno.Command(Deno.execPath(), {
            args: ['run', '--check', 'out/pair.ts'],
            cwd: root
        }).output();
        assert(checked.success, new TextDecoder().decode(checked.stderr));
        const { pair } = await import(join(root, 'out/pair.ts'));
        assertEquals(pair, { first: { count: 0 }, second: { count: 0 } });
    } finally {
        await Deno.remove(root, { recursive: true });
    }
});

Deno.test('a project is expanded with the registry the CLI wrote for it', async () => {
    const root = await Deno.realPath(await Deno.makeTempDir({ prefix: 'macroforge-deno-plugin-' }));
    const warnings: string[] = [];
    const warn = console.warn;
    console.warn = (...said: unknown[]) => warnings.push(said.join(' '));
    try {
        await Deno.writeTextFile(join(root, 'deno.json'), '{}\n');
        await Deno.writeTextFile(
            join(root, 'base.ts'),
            "export class Base {\n    id: string = '';\n}\n"
        );
        await Deno.writeTextFile(
            join(root, 'child.ts'),
            "import { Base } from './base.ts';\n\n/** @derive(Encode) */\nexport class Child extends Base {\n    name: string = '';\n}\n"
        );
        const encodesInherited = async () =>
            (await Deno.readTextFile(join(root, 'out', 'child.ts'))).includes('result["id"]');

        // Without a registry each file is expanded on its own, and it is said.
        await expandProject({ root, outDir: 'out' });
        assertEquals(await encodesInherited(), false);
        assert(warnings.some((said) => said.includes('No type registry')), warnings.join('\n'));

        await cacheProject(root);

        const events = await expandProject({ root, outDir: 'out' });
        assertEquals(events.filter((event) => event.failed), []);
        assertEquals(await encodesInherited(), true, 'the field a class inherits is encoded');
    } finally {
        console.warn = warn;
        await Deno.remove(root, { recursive: true });
    }
});
