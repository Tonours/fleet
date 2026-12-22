import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { shards } from './test-shard.mjs';

const script = fileURLToPath(new URL('./test-shard.mjs', import.meta.url));
const files = readdirSync(fileURLToPath(new URL('../crates/fleet/tests', import.meta.url)))
  .filter(name => name.endsWith('.rs'))
  .map(name => name.slice(0, -3));
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });

test('three shards run every target of cargo test exactly once', () => {
  const args = ['1', '2', '3'].flatMap(shard => run(shard, '3').stdout.trim().split(' '));
  const named = args.filter((_, i) => args[i - 1] === '--test');
  assert.deepEqual(named.toSorted(), files.toSorted());
  assert.deepEqual(args.filter((arg, i) => arg !== '--test' && args[i - 1] !== '--test'), ['--lib', '--bins', '--examples']);
});

test('a new test file joins a shard without being declared', () => {
  const spread = shards(['linear', 'brand_new'], 2);
  assert.deepEqual(spread, [['--test', 'linear'], ['--lib', '--bins', '--examples', '--test', 'brand_new']]);
});

for (const args of [[], ['0', '3'], ['4', '3'], ['one', '3']]) {
  test(`refuses shard ${args.join(' of ') || 'without a number'}`, () => {
    const result = run(...args);
    assert.equal(result.status, 1);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, /node scripts\/test-shard\.mjs 1 3/);
  });
}
