import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./check.sh', import.meta.url));
const root = dirname(dirname(script));

// The commands one workflow runs on one system, as "folder: command".
function workflow(file, system, folder, jobs) {
  const text = readFileSync(join(root, '.github/workflows', file), 'utf8');
  const commands = [];
  for (const job of text.slice(text.indexOf('\njobs:\n')).split(/^ {2}(?=[\w-]+:\n)/m).slice(1)) {
    if (jobs && !jobs.includes(job.slice(0, job.indexOf(':')))) continue;
    for (const step of job.slice(job.indexOf('    steps:\n')).split(/^ {6}- /m)) {
      const only = step.match(/if: runner\.os == '(\w+)'/)?.[1];
      if ((only && only !== system) || /apt-get|install-nextest/.test(step)) continue;
      const run = step.match(/^ *run: \|\n([^]*)|^ *run: (.+)/m);
      if (!run) continue;
      const where = step.match(/working-directory: (\S+)/)?.[1] ?? folder;
      for (const line of (run[1] ?? run[2]).split('\n').map(line => line.trim())) {
        if (/^(cargo|node|npm|npx|sh|swift) /.test(line)) commands.push(`${where}: ${line}`);
      }
    }
  }
  return commands;
}

// Two jobs prepare their own machine and run their half of the interface tests. The script does all of it once.
const desktopWorkflow = system => [...new Set(workflow('desktop.yml', system, 'app/desktop', ['interface', 'native']).map(command => command.replace(/ -- --shard=.*/, '')))];
const helpers = '.: node --test scripts/*.test.mjs scripts/daily-improvement/*.test.mjs';

function check(t, { system = 'Darwin', macos = '14.0', node = '24', without = [], failing = '', env = {} } = {}) {
  const bin = mkdtempSync(join(tmpdir(), 'fleet-check-'));
  t.after(() => rmSync(bin, { recursive: true }));
  const log = join(bin, 'log');
  const stop = failing.replace(/^[^:]*/, folder => join(root, folder));
  const fakes = {
    uname: `echo ${system}`,
    sw_vers: `echo ${macos}`,
    xcrun: 'exit 0',
    jq: 'exit 0',
    'pkg-config': 'exit 0',
    'dpkg-deb': 'exit 0',
    bwrap: 'exit 0',
    'cargo-nextest': 'exit 0',
    swift: 'record "$@"',
    node: `[ "$1" = -p ] && { echo ${node}; exit; }\nrecord "$@"`,
    cargo: '[ -z "${CARGO_TARGET_DIR-}${CARGO_BUILD_TARGET_DIR-}" ] && record "$@"',
    npm: 'record "$@"',
    npx: 'record "$@"',
  };
  for (const [name, body] of Object.entries(fakes).filter(([name]) => !without.includes(name))) {
    const record = `record() { line="$PWD: ${name} $*"; echo "$line" >> "${log}"; [ "$line" != "${stop}" ]; }`;
    writeFileSync(join(bin, name), `#!/bin/sh\n${record}\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  }
  for (const name of ['sh', 'dirname']) {
    const real = ['/bin', '/usr/bin'].map(folder => join(folder, name)).find(existsSync);
    const note = name === 'sh' ? `[ "$1" = -c ] || { line="$PWD: sh $*"; echo "$line" >> "${log}"; [ "$line" != "${stop}" ]; exit; }\n` : '';
    writeFileSync(join(bin, name), `#!/bin/sh\n${note}exec ${real} "$@"\n`);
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

const linux = { system: 'Linux', without: ['sw_vers', 'xcrun', 'swift'] };

for (const system of ['macOS', 'Linux']) {
  test(`on ${system} it runs the desktop workflow, in its order and nothing of the other system`, t => {
    const { status, commands } = check(t, system === 'macOS' ? {} : linux);
    assert.equal(status, 0);
    const [expected, other] = [desktopWorkflow(system), desktopWorkflow(system === 'macOS' ? 'Linux' : 'macOS')];
    assert.ok(expected.includes('app/desktop: node package.mjs'));
    assert.ok(expected.includes('app/desktop: node tests/restart.mjs'));
    assert.equal(expected.includes('app/desktop: swift tests/layout.swift'), system === 'macOS');
    assert.equal(expected.includes('app/desktop: sh tests/deb.sh'), system === 'Linux');
    // The format comes first here: it is the cheapest step.
    const format = 'app/desktop/src-tauri: cargo fmt --check';
    assert.ok(commands.includes(format));
    assert.deepEqual(commands.filter(command => expected.includes(command) && command !== format), expected.filter(command => command !== format));
    assert.deepEqual(commands.filter(command => other.includes(command) && !expected.includes(command)), []);
  });

  test(`on ${system} it runs the Rust and helper commands of ci.yml as they are written there`, t => {
    const { commands } = check(t, system === 'macOS' ? {} : linux);
    // The macOS jobs make the same checks through Linux, which a Mac does not need.
    const expected = workflow('ci.yml', system, '.', ['node', 'format', 'linux-lint', 'linux-tests'])
    // A machine of CI compiles the tests in a few crates and runs its share. Here Cargo's own targets hold them all.
      .map(command => command.replace(/ \$targets .*/, ''));
    assert.ok(expected.includes(helpers));
    assert.ok(expected.includes('.: cargo nextest run --config .github/cargo.toml --locked --no-fail-fast'));
    assert.deepEqual(expected.filter(command => command !== helpers && !commands.includes(command)), []);
    const ran = commands.find(command => command.startsWith('.: node --test '));
    const files = ['scripts', 'scripts/daily-improvement'].flatMap(folder =>
      readdirSync(join(root, folder)).filter(name => name.endsWith('.test.mjs')).map(name => `${folder}/${name}`));
    assert.deepEqual(ran.split(' ').slice(3).sort(), files.sort());
  });
}

test('the two desktop jobs run every interface test between them', () => {
  for (const system of ['macOS', 'Linux']) {
    const halves = workflow('desktop.yml', system, 'app/desktop').filter(command => command.includes('test:built'));
    assert.deepEqual(halves.map(command => command.match(/ --shard=(\S+)/)?.[1]), ['1/2', '2/2']);
  }
});

test('a Mac takes the daemon that Linux compiles, or compiles it', () => {
  const file = name => readFileSync(join(root, '.github/workflows', name), 'utf8');
  const jobs = file('desktop.yml').split(/^ {2}(?=[\w-]+:\n)/m);
  const [daemon, native] = ['daemon', 'native'].map(name => jobs.find(job => job.startsWith(`${name}:\n`)));
  const steps = native.split(/^ {6}- /m);
  const at = text => steps.findIndex(step => step.includes(text));
  // Whatever becomes of the job on Linux, the Mac neither waits for a machine nor fails.
  assert.doesNotMatch(native, /^ {4}needs:/m);
  assert.match(daemon, /^ {4}continue-on-error: true$/m);
  assert.match(steps[at('gh run download')], /id: daemon\n +if: runner\.os == 'macOS'\n +background: true\n +continue-on-error: true\n +timeout-minutes: \d\n/);
  // Restoring the cache of another Cargo.lock deletes the programs of target/debug.
  assert.ok(at('uses: Swatinem/rust-cache@') < at('gh run download'));
  const build = at('name: Build the daemon');
  assert.equal(at('wait: daemon'), build - 1);
  assert.match(steps[build], /\n +if: steps\.daemon\.outcome != 'success'\n +run: cargo build /);
  const programs = text => text.match(/--bin [\w-]+/g);
  assert.deepEqual(programs(daemon), programs(steps[build]));
  // ci.yml records what Linux needs under this key.
  const record = workflow => workflow.match(/restore-keys: (apple-files-.+)/)?.[1];
  assert.ok(record(daemon));
  assert.equal(record(daemon), record(file('ci.yml')));
});

// crates/fleet/tests/ci.rs holds what this rule means: a push replaces the runs of its pull request, and each commit of main keeps its own.
test('a push cancels the desktop workflows by the rule of ci.yml, each in its own group', () => {
  const rule = file => readFileSync(join(root, '.github/workflows', file), 'utf8')
    .match(/^concurrency:\n {2}group: ([\w-]+)-(\$\{\{.+\}\})\n {2}cancel-in-progress: (.+)$/m)?.slice(1);
  const [, group, cancel] = rule('ci.yml');
  assert.deepEqual(rule('desktop.yml'), ['desktop', group, cancel]);
  assert.deepEqual(rule('desktop-visual.yml'), ['desktop-visual', group, cancel]);
});

test('it says what it leaves to CI', t => {
  assert.match(check(t).stdout, /check: passed.*\n.*left to CI, which has Linux: the daemon suite and the build of the desktop app there\n.*left to CI on every machine: the secret scan and the visual comparison\n$/);
  const { stdout } = check(t, linux);
  assert.match(stdout, /check: passed.*\n.*left to CI, which has macOS: the daemon suite there and the layout in WKWebView\n.*left to CI on every machine: the secret scan and the visual comparison\n$/);
});

test('without the window libraries it says so and where to find them', t => {
  const { status, stdout, commands } = check(t, { ...linux, without: [...linux.without, 'pkg-config'] });
  assert.equal(status, 0);
  assert.match(stdout, /not run: the native window, its demo, the daemon restart and the package\. .*desktop\.yml/);
  assert.ok(!commands.some(command => command.startsWith('app/desktop/src-tauri: cargo clippy')));
});

test('without dpkg-deb it says that the package was not read', t => {
  const { status, stdout, commands } = check(t, { ...linux, without: [...linux.without, 'dpkg-deb'] });
  assert.equal(status, 0);
  assert.match(stdout, /not run: the reading of the package by dpkg-deb/);
  assert.ok(!commands.includes('app/desktop: sh tests/deb.sh'));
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

// The demo and the restart test look for the binaries where Cargo puts them by default.
test('a build folder chosen in the environment is left aside', t => {
  for (const name of ['CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET_DIR']) {
    assert.equal(check(t, { env: { [name]: '/elsewhere' } }).status, 0);
  }
});

for (const [system, options] of [['macOS', {}], ['Linux', linux]]) {
  test(`on ${system} the failure of any command stops the run`, t => {
    for (const command of check(t, options).commands) {
      const { status, commands } = check(t, { ...options, failing: command });
      assert.deepEqual([status, commands.at(-1)], [1, command]);
    }
  });
}

test('a failure names the command to repeat', t => {
  const { status, stderr, commands } = check(t, { failing: 'app/desktop: npm run check' });
  assert.equal(status, 1);
  assert.equal(commands.at(-1), 'app/desktop: npm run check');
  assert.match(stderr, /failed: npm run check\n.*\(cd \.\/app\/desktop && npm run check\)/);
});

for (const [name, options, expected] of [
  ['cargo is missing', { without: ['cargo'] }, /cargo is missing\n.*rustup\.rs/],
  ['node is missing', { without: ['node'] }, /node is missing\n.*nodejs\.org/],
  ['npm is missing', { without: ['npm'] }, /npm is missing\n.*Node 24.*nodejs\.org/],
  ['jq is missing', { without: ['jq'] }, /jq is missing\n.*jqlang\.org/],
  ['cargo-nextest is missing', { without: ['cargo-nextest'] }, /cargo-nextest is missing\n.*sh scripts\/install-nextest\.sh/],
  ['macOS is too old for the browser', { macos: '13.7.8' }, /macOS 13\.7\.8 has no Chromium.*\n.*macOS 14 or later/],
  ['node is older than in CI', { node: '22' }, /node 22 is not the version CI runs\n.*Node 24: https:\/\/nodejs\.org/],
  ['node is newer than in CI', { node: '26' }, /node 26 is not the version CI runs\n.*Node 24: https:\/\/nodejs\.org/],
  ['bubblewrap is missing on Linux', { ...linux, without: [...linux.without, 'bwrap'] }, /bubblewrap is missing\n.*bwrap/],
  ['the Command Line Tools are missing', { without: ['xcrun'] }, /Command Line Tools are missing\n.*xcode-select --install/],
]) {
  test(`${name}: nothing runs and the message says what to install`, t => {
    const { status, stderr, commands } = check(t, options);
    assert.equal(status, 1);
    assert.match(stderr, expected);
    assert.deepEqual(commands, []);
  });
}
