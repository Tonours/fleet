import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { shards, testTargets } from './test-shard.mjs';

const script = fileURLToPath(new URL('./test-shard.mjs', import.meta.url));
const root = fileURLToPath(new URL('..', import.meta.url));
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });

test('three shards run every target of cargo test exactly once', () => {
  const args = ['1', '2', '3'].flatMap(shard => run(shard, '3').stdout.trim().split(' '));
  const crate = args.indexOf('--lib');
  assert.deepEqual(args.splice(crate, 2), ['--lib', '--bins']);
  const covered = args.flatMap((flag, i) => (i % 2 ? [] : [`${flag} ${args[i + 1]}`])).toSorted();
  assert.deepEqual(covered, testTargets(root).map(({ flag, name }) => `${flag} ${name}`).toSorted());
});

test('a new test file joins a shard without being declared', () => {
  const spread = shards([{ flag: '--test', name: 'linear' }, { flag: '--test', name: 'brand_new' }], 2);
  assert.deepEqual(spread, [['--test', 'linear'], ['--lib', '--bins', '--test', 'brand_new']]);
});

test('the targets that cargo test would choose are found, whatever their file or feature', t => {
  const root = mkdtempSync(join(tmpdir(), 'test-shard-'));
  t.after(() => rmSync(root, { recursive: true }));
  for (const folder of ['src', 'tests/in_folder', 'elsewhere', 'examples']) mkdirSync(join(root, folder), { recursive: true });
  for (const file of ['src/lib.rs', 'tests/plain.rs', 'tests/in_folder/main.rs', 'elsewhere/declared.rs', 'examples/tested.rs', 'examples/built.rs']) writeFileSync(join(root, file), '');
  writeFileSync(join(root, 'Cargo.toml'), '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2024"\n[[test]]\nname = "declared"\npath = "elsewhere/declared.rs"\n[[test]]\nname = "wanted"\npath = "elsewhere/declared.rs"\nrequired-features = ["inner"]\n[[test]]\nname = "left_out"\npath = "elsewhere/declared.rs"\nrequired-features = ["inner", "extra"]\n[features]\ndefault = ["outer"]\nouter = ["inner"]\ninner = []\nextra = []\n[[example]]\nname = "tested"\ntest = true\n');
  writeFileSync(join(root, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "probe"\nversion = "0.0.0"\n');
  assert.deepEqual(testTargets(root), [
    { flag: '--test', name: 'declared' },
    { flag: '--test', name: 'in_folder' },
    { flag: '--test', name: 'plain' },
    { flag: '--example', name: 'tested' },
    { flag: '--test', name: 'wanted' },
  ]);
});

test('a target that needs a feature of a dependency is refused, since cargo may run it', t => {
  const root = mkdtempSync(join(tmpdir(), 'test-shard-'));
  t.after(() => rmSync(root, { recursive: true }));
  for (const folder of ['src', 'tests', 'bar/src']) mkdirSync(join(root, folder), { recursive: true });
  for (const file of ['src/lib.rs', 'tests/wanted.rs', 'bar/src/lib.rs']) writeFileSync(join(root, file), '');
  writeFileSync(join(root, 'bar/Cargo.toml'), '[package]\nname = "bar"\nversion = "0.0.0"\nedition = "2024"\n[features]\na = []\n');
  writeFileSync(join(root, 'Cargo.toml'), '[package]\nname = "probe"\nversion = "0.0.0"\nedition = "2024"\n[dependencies]\nbar = { path = "bar", features = ["a"] }\n[[test]]\nname = "wanted"\nrequired-features = ["bar/a"]\n');
  writeFileSync(join(root, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "bar"\nversion = "0.0.0"\n\n[[package]]\nname = "probe"\nversion = "0.0.0"\ndependencies = [\n "bar",\n]\n');
  assert.throws(() => testTargets(root), /wanted requires bar\/a, .*required-features/);
});

test('a shard without a target is refused, since cargo would run everything', () => {
  assert.throws(() => shards([{ flag: '--test', name: 'only' }], 3), /2 groups of tests cannot fill 3 shards/);
});

for (const args of [[], ['0', '3'], ['4', '3'], ['one', '3']]) {
  test(`refuses shard ${args.join(' of ') || 'without a number'}`, () => {
    const result = run(...args);
    assert.equal(result.status, 1);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, /node scripts\/test-shard\.mjs 1 3/);
  });
}
