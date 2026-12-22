import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./check.sh', import.meta.url));
const root = dirname(dirname(script));

function check(t, { system = 'Darwin', node = '24', without = [], failing = '' } = {}) {
  const bin = mkdtempSync(join(tmpdir(), 'fleet-check-'));
  t.after(() => rmSync(bin, { recursive: true }));
  const log = join(bin, 'log');
  const fakes = {
    uname: `echo ${system}`,
    xcrun: 'exit 0',
    node: `[ "$1" = -p ] && { echo ${node}; exit; }\nrecord "$@"`,
    cargo: 'record "$@"',
    npm: 'record "$@"',
    npx: 'record "$@"',
  };
  for (const [name, body] of Object.entries(fakes).filter(([name]) => !without.includes(name))) {
    const record = `record() { line="$PWD: ${name} $*"; echo "$line" >> "${log}"; [ "${name} $*" != "${failing}" ]; }`;
    writeFileSync(join(bin, name), `#!/bin/sh\n${record}\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  }
  for (const name of ['sh', 'dirname']) {
    const real = ['/bin', '/usr/bin'].map(folder => join(folder, name)).find(existsSync);
    writeFileSync(join(bin, name), `#!/bin/sh\nexec ${real} "$@"\n`);
    chmodSync(join(bin, name), 0o755);
  }
  const { status, stdout, stderr } = spawnSync('/bin/sh', [script], { env: { PATH: bin }, encoding: 'utf8' });
  const commands = existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n') : [];
  return {
    status,
    stdout,
    stderr,
    commands: commands.map(line => {
      const [folder, command] = line.split(/: (.*)/s);
      return `${relative(root, folder) || '.'}: ${command}`;
    }),
  };
}

test('on macOS it runs the whole of CI', t => {
  const { status, stdout, commands } = check(t);
  assert.equal(status, 0);
  assert.match(stdout, /check: passed\n$/);
  for (const command of [
    '.: cargo fmt --check',
    '.: cargo clippy --locked --all-targets -- -D warnings',
    '.: cargo test --locked --no-fail-fast',
    'app/desktop: npm run check',
    'app/desktop: npm test',
    'app/desktop/src-tauri: cargo clippy --locked --all-targets -- -D warnings',
    'app/desktop/src-tauri: cargo test --locked',
  ]) assert.ok(commands.includes(command), command);
  const helpers = commands.find(command => command.startsWith('.: node --test'));
  assert.match(helpers, /scripts\/check\.test\.mjs/);
  assert.match(helpers, /scripts\/daily-improvement\/\S+\.test\.mjs/);
});

test('elsewhere it says which suites did not run', t => {
  const { status, stdout, commands } = check(t, { system: 'Linux', without: ['xcrun'] });
  assert.equal(status, 0);
  assert.match(stdout, /without the daemon suite and the native window: they need macOS/);
  assert.ok(!commands.includes('.: cargo test --locked --no-fail-fast'));
});

test('a failure stops the run and names the command to repeat', t => {
  const { status, stderr, commands } = check(t, { failing: 'npm run check' });
  assert.equal(status, 1);
  assert.equal(commands.at(-1), 'app/desktop: npm run check');
  assert.match(stderr, /failed: npm run check\n.*\(cd app\/desktop && npm run check\)/);
});

for (const [name, options, expected] of [
  ['cargo is missing', { without: ['cargo'] }, /cargo is missing\n.*rustup\.rs/],
  ['node is missing', { without: ['node'] }, /node is missing\n.*nodejs\.org/],
  ['node is older than in CI', { node: '22' }, /node 22 is not the version CI runs\n.*Node 24: https:\/\/nodejs\.org/],
  ['node is newer than in CI', { node: '26' }, /node 26 is not the version CI runs\n.*Node 24: https:\/\/nodejs\.org/],
  ['the Command Line Tools are missing', { without: ['xcrun'] }, /Command Line Tools are missing\n.*xcode-select --install/],
]) {
  test(`${name}: nothing runs and the message says what to install`, t => {
    const { status, stderr, commands } = check(t, options);
    assert.equal(status, 1);
    assert.match(stderr, expected);
    assert.deepEqual(commands, []);
  });
}
