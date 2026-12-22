import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./check.sh', import.meta.url));
const root = dirname(dirname(script));

// What desktop.yml runs on one system. The .deb check is left out: package.mjs already makes it.
function desktopWorkflow(system) {
  const workflow = readFileSync(join(root, '.github/workflows/desktop.yml'), 'utf8');
  const commands = [];
  for (const step of workflow.slice(workflow.indexOf('    steps:\n')).split(/^ {6}- /m)) {
    const only = step.match(/if: runner\.os == '(\w+)'/)?.[1];
    if (only && only !== system) continue;
    if (/apt-get|dpkg-deb/.test(step)) continue;
    const folder = step.match(/working-directory: (\S+)/)?.[1] ?? 'app/desktop';
    const run = step.match(/^ *run: \|\n([^]*)|^ *run: (.+)/m);
    if (!run) continue;
    for (const line of (run[1] ?? run[2]).split('\n').map(line => line.trim()).filter(Boolean)) {
      commands.push(`${folder}: ${line}`);
    }
  }
  return commands;
}

function check(t, { system = 'Darwin', node = '24', without = [], failing = '', env = {} } = {}) {
  const bin = mkdtempSync(join(tmpdir(), 'fleet-check-'));
  t.after(() => rmSync(bin, { recursive: true }));
  const log = join(bin, 'log');
  const fakes = {
    uname: `echo ${system}`,
    xcrun: 'exit 0',
    'pkg-config': 'exit 0',
    swift: 'record "$@"',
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
  const { status, stdout, stderr } = spawnSync('/bin/sh', [script], { env: { PATH: bin, ...env }, encoding: 'utf8' });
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

for (const system of ['macOS', 'Linux']) {
  test(`on ${system} it runs every command of the desktop workflow`, t => {
    const { status, commands } = check(t, system === 'macOS' ? {} : { system, without: ['xcrun', 'swift'] });
    assert.equal(status, 0);
    const expected = desktopWorkflow(system);
    assert.ok(expected.includes('app/desktop: npm run package'));
    assert.equal(expected.includes('app/desktop: swift tests/layout.swift'), system === 'macOS');
    assert.deepEqual(expected.filter(command => !commands.includes(command)), []);
  });
}

test('on macOS it lints, tests the helpers and runs the whole Rust suite', t => {
  const { stdout, commands } = check(t);
  assert.match(stdout, /check: passed\n$/);
  for (const command of [
    '.: cargo fmt --check',
    '.: cargo clippy --locked --all-targets -- -D warnings',
    '.: cargo test --locked --no-fail-fast',
  ]) assert.ok(commands.includes(command), command);
  const helpers = commands.find(command => command.startsWith('.: node --test'));
  assert.match(helpers, /scripts\/check\.test\.mjs/);
  assert.match(helpers, /scripts\/daily-improvement\/\S+\.test\.mjs/);
});

test('elsewhere it says that the daemon suite did not run', t => {
  const { status, stdout, commands } = check(t, { system: 'Linux', without: ['xcrun', 'swift'] });
  assert.equal(status, 0);
  assert.match(stdout, /without the daemon suite: it needs macOS/);
  assert.ok(!commands.includes('.: cargo test --locked --no-fail-fast'));
});

test('without the window libraries it says so and where to find them', t => {
  const { status, stdout, commands } = check(t, { system: 'Linux', without: ['xcrun', 'swift', 'pkg-config'] });
  assert.equal(status, 0);
  assert.match(stdout, /nor the native window: .*\n.*desktop\.yml/);
  assert.ok(!commands.some(command => command.startsWith('app/desktop/src-tauri: cargo clippy')));
});

test('an exported CDPATH does not send it to another project', t => {
  const elsewhere = mkdtempSync(join(tmpdir(), 'fleet-cdpath-'));
  t.after(() => rmSync(elsewhere, { recursive: true }));
  mkdirSync(join(elsewhere, 'app/desktop/src-tauri'), { recursive: true });
  const usual = check(t);
  const { status, commands } = check(t, { env: { CDPATH: elsewhere } });
  assert.equal(status, 0);
  assert.deepEqual(commands, usual.commands);
});

test('a failure stops the run and names the command to repeat', t => {
  const { status, stderr, commands } = check(t, { failing: 'npm run check' });
  assert.equal(status, 1);
  assert.equal(commands.at(-1), 'app/desktop: npm run check');
  assert.match(stderr, /failed: npm run check\n.*\(cd \.\/app\/desktop && npm run check\)/);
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
