/**
 * `macroforge expand --types-out` writes a declaration file: every
 * declaration of the expanded source, without a body or an initializer,
 * which `tsc` accepts as an ambient module.
 */

import { assertEquals, assertStringIncludes } from '@std/assert';
import fs from 'node:fs';
import path from 'node:path';
import { runCli, vanillaRoot, withProjectFiles } from './test-utils.mjs';

Deno.test('tsc: a direct import discovers its owner outside the root files', () => {
    withProjectFiles(
        vanillaRoot,
        {
            'src/derived-models.ts':
                '/** @derive(Default, Clone, Encode, Decode) */\nexport interface UserProfile { id: number }',
            'src/derived-consumer.ts': `
                import * as Direct from './derived-models/user-profile/index.js';
                import { UserProfile } from './derived-models.js';
                export const user: UserProfile = Direct.defaultValue();
                export const copy: Direct.Type = UserProfile.defaultValue();

                /** @derive(Clone, Encode, Decode) */
                export interface Envelope { profile: Direct.Type }
                export const envelope: Envelope = Envelope.clone({ profile: copy });
                export const decoded = Envelope.decode(Envelope.encode(envelope));
            `,
            'tsconfig.derived.json': JSON.stringify({
                extends: './tsconfig.json',
                files: ['src/derived-consumer.ts'],
                include: []
            })
        },
        () => {
            const checked = runCli(['tsc', '-p', './tsconfig.derived.json'], { cwd: vanillaRoot });
            assertEquals(checked.success, true, `${checked.stdout}\n${checked.stderr}`);
            assertEquals(fs.existsSync(path.join(vanillaRoot, 'src/derived-models')), false);
        }
    );
});

Deno.test('expand --types-out: the declaration file type-checks', () => {
    const probe = [
        '/** @derive(Debug, Clone, PartialEq, Hash, Default, Encode, Decode) */',
        'export class Account {',
        '    name: string = "";',
        '    balance: number = 0;',
        '',
        '    deposit(amount: number): void {',
        '        this.balance += amount;',
        '    }',
        '}',
        '',
        '/** @derive(Debug, Clone, PartialEq, Default, Encode, Decode) */',
        'export interface Point {',
        '    x: number;',
        '    y: number;',
        '}',
        ''
    ].join('\n');
    const output = fs.mkdtempSync(path.join(vanillaRoot, 'types-out-'));
    const declarations = path.relative(vanillaRoot, path.join(output, 'models.d.ts'));
    const consumer = path.relative(vanillaRoot, path.join(output, 'consumer.ts'));
    try {
        withProjectFiles(
            vanillaRoot,
            {
                'src/types-out-probe.ts': probe,
                [consumer]: `
                    import { Point } from './models.js';
                    import * as Direct from './models/point/index.js';
                    export const value: Point = Direct.defaultValue();
                    export const copy: Direct.Type = Point.clone(value);
                `,
                'tsconfig.types-out.json': JSON.stringify({
                    extends: './tsconfig.json',
                    compilerOptions: { skipLibCheck: false },
                    files: [consumer],
                    include: []
                })
            },
            () => {
                const expanded = runCli(
                    ['expand', 'src/types-out-probe.ts', '--types-out', declarations],
                    { cwd: vanillaRoot }
                );
                assertEquals(
                    expanded.success,
                    true,
                    `expand failed:\n${expanded.stdout}\n${expanded.stderr}`
                );
                const surface = fs.readFileSync(path.join(vanillaRoot, declarations), 'utf8');
                assertStringIncludes(surface, 'deposit(amount: number): void;');
                assertStringIncludes(surface, 'pointDefaultValue');
                assertStringIncludes(surface, './models/point/index.js');

                const checked = runCli(['tsc', '-p', './tsconfig.types-out.json'], {
                    cwd: vanillaRoot
                });
                assertEquals(
                    checked.success,
                    true,
                    `type check failed:\n${checked.stdout}\n${checked.stderr}`
                );
            }
        );
    } finally {
        fs.rmSync(output, { recursive: true });
    }
});
