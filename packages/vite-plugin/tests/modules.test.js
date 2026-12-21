import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { build, createServer } from 'vite';
import ts from 'typescript';
import { expandSync, loadConfig } from '@macroforge/core';
import macroforge from '../src/index.js';
import {
    cleanupTempDir,
    cliBinary,
    createAndInitializePlugin,
    createTempDir,
    invokeTransform,
    writeTestFile
} from './test-utils.js';

const source = `/** @derive(Clone, Debug) */
export interface UserProfile { name: string }
/** @derive(Clone) */
export type ItemBox<T> = { value: T };`;

test("modules: 'none' keeps the standalone API of the deprecated opt-out", (context) => {
    const root = createTempDir();
    context.after(() => cleanupTempDir(root));
    const configPath = path.join(root, 'macroforge.config.ts');
    const expand = () => expandSync(source, path.join(root, 'models.ts'), { configPath });
    loadConfig('export default { generateConvenienceConst: false };', configPath);
    const legacy = expand();
    const config = loadConfig("export default { modules: 'none' };", configPath);
    assert.equal(config.modules, 'none');
    const standalone = expand();
    assert.deepEqual(standalone.generatedModules, []);
    assert.match(standalone.code, /export function userProfileClone\(/);
    assert.match(standalone.types, /export declare function itemBoxClone</);
    assert.equal(standalone.code, legacy.code);
    assert.equal(standalone.types, legacy.types);
});

test('Vite serves a direct import before the parent has been transformed', async (context) => {
    const root = fs.realpathSync(createTempDir());
    context.after(() => cleanupTempDir(root));
    writeTestFile(
        root,
        'macroforge.config.ts',
        'export default { modules: { style: "type-under", folderCase: "PascalCase" } };'
    );
    writeTestFile(
        root,
        'models.ts',
        '/** @derive(Default) */\nexport interface ItemBox { id: number }'
    );
    writeTestFile(
        root,
        'main.ts',
        'import * as ItemBox from "./models/ItemBox/index.js"; console.log(ItemBox.defaultValue());'
    );
    execFileSync(cliBinary(), ['sync'], { cwd: root });
    const server = await createServer({
        root,
        configFile: false,
        plugins: [await macroforge()],
        server: { middlewareMode: true, watch: null },
        optimizeDeps: { noDiscovery: true }
    });
    try {
        const main = await server.transformRequest('/main.ts');
        assert.match(main.code, /models\/ItemBox\/index\.ts/);
        const direct = await server.transformRequest('/models/ItemBox/index.ts');
        assert.match(direct.code, /itemBoxDefaultValue as defaultValue/);
        assert.match(direct.code, /from ["']\/models\.ts/);
    } finally {
        await server.close();
    }
});

test('Vite drops unused operations through the parent and a direct-first import', async (context) => {
    const root = fs.realpathSync(createTempDir());
    context.after(() => cleanupTempDir(root));
    writeTestFile(root, 'package.json', JSON.stringify({ type: 'module' }));
    writeTestFile(root, 'models.ts', source);
    execFileSync(cliBinary(), ['sync'], { cwd: root });
    for (
        const statement of [
            'import * as UserProfile from "./models/user-profile/index.js";',
            'import { UserProfile } from "./models";'
        ]
    ) {
        writeTestFile(
            root,
            'main.ts',
            `${statement}\nconsole.log(UserProfile.clone({name:"Jo"}));`
        );
        const result = await build({
            root,
            configFile: false,
            plugins: [await macroforge()],
            logLevel: 'silent',
            build: {
                write: false,
                minify: false,
                rollupOptions: {
                    input: path.join(root, 'main.ts'),
                    external: ['@macroforge/core/structural']
                }
            }
        });
        const code = result.output.map((chunk) => chunk.code).join('\n');
        assert.match(code, /clonedWith/);
        assert.doesNotMatch(code, /debuggedWithin|userProfileToString|itemBoxClone/);
    }
});

test('a fresh build prunes only declarations generated for the source', async (context) => {
    const root = createTempDir();
    context.after(() => cleanupTempDir(root));
    const owner = path.join(root, 'models.ts');
    const dir = path.join(root, '.macroforge/types/models');
    writeTestFile(dir, 'other/index.d.ts', 'export type Other = number;');
    for (const folder of ['user', 'User', null]) {
        if (folder === 'User') {
            writeTestFile(
                root,
                'macroforge.config.ts',
                'export default { modules: { folderCase: "PascalCase" } };'
            );
        }
        const text = `${
            folder ? '/** @derive(Default) */\n' : ''
        }export interface User { name: string }`;
        writeTestFile(root, 'models.ts', text);
        const plugin = await createAndInitializePlugin(macroforge, root);
        const { error } = await invokeTransform(plugin, text, owner);
        assert.ifError(error);
        const expected = folder ? [folder, 'index.d.ts', 'other'] : ['other'];
        assert.deepEqual(fs.readdirSync(dir).sort(), expected.sort());
        if (folder) assert.ok(fs.existsSync(path.join(dir, folder, 'index.d.ts')));
        assert.equal(
            fs.readFileSync(path.join(dir, 'other/index.d.ts'), 'utf8'),
            'export type Other = number;'
        );
    }
});

test('generated declarations support parent, barrel, direct and generic type imports', (context) => {
    for (const [style, folder] of [['class-like', 'user-profile'], ['type-under', 'UserProfile']]) {
        const root = createTempDir();
        context.after(() => cleanupTempDir(root));
        const configPath = path.join(root, 'macroforge.config.ts');
        const config = style === 'class-like'
            ? 'export default {};'
            : 'export default { modules: { style: "type-under", folderCase: "PascalCase" } };';
        loadConfig(config, configPath);
        const result = expandSync(source, path.join(root, 'models.ts'), { configPath });
        writeTestFile(root, 'models.d.ts', result.types);
        for (const file of result.generatedModules) {
            writeTestFile(root, file.path.replace(/\.ts$/, '.d.ts'), file.code);
        }
        const suffix = style === 'class-like' ? '' : '.Type';
        writeTestFile(
            root,
            'main.ts',
            `
            import { UserProfile, userProfileClone } from "./models.js";
            import { ItemBox } from "./models/index.js";
            import * as Direct from "./models/${folder}/index.js";
            const user: UserProfile${suffix} = UserProfile.clone({name: "Jo"});
            const copy: Direct.Type = Direct.clone(userProfileClone(user));
            const box: ItemBox${suffix}<Direct.Type> = ItemBox.clone({value: copy});
            Direct.clone({ name: 3 });
        `
        );
        const program = ts.createProgram([path.join(root, 'main.ts')], {
            module: ts.ModuleKind.ESNext,
            moduleResolution: ts.ModuleResolutionKind.Bundler,
            target: ts.ScriptTarget.ESNext,
            strict: true,
            verbatimModuleSyntax: true,
            types: []
        });
        const diagnostics = ts.getPreEmitDiagnostics(program);
        assert.deepEqual(
            diagnostics.map((diagnostic) => diagnostic.code),
            [2322],
            ts.formatDiagnostics(diagnostics, ts.createCompilerHost(program.getCompilerOptions()))
        );
        assert.match(diagnostics[0].messageText, /number.*string/);
    }
});
