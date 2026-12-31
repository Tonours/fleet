import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./mac-scope.sh', import.meta.url));

function repository(t, event) {
  const folder = mkdtempSync(join(tmpdir(), 'mac-scope-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const env = { PATH: process.env.PATH, HOME: folder, GIT_CONFIG_NOSYSTEM: '1', GITHUB_EVENT_NAME: event };
  const run = (command, ...args) => execFileSync(command, args, { cwd: folder, env, encoding: 'utf8', stdio: 'pipe' });
  const commit = message => {
    run('git', 'add', '--all');
    run('git', '-c', 'user.name=test', '-c', 'user.email=test@example.invalid', 'commit', '--quiet', '--allow-empty', '-m', message);
  };
  const write = path => {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), path);
  };
  run('git', 'init', '--quiet', '--initial-branch=main');
  ['crates/old.rs', 'crates/kept.rs', 'app/desktop/old.ts', 'docs/old.md'].forEach(path => write(path));
  commit('base');
  return { folder, run, commit, write };
}

// Runs the script on the merge commit of a pull request. Its base received a change of everything meanwhile.
function scope(t, change, event = 'pull_request') {
  const { folder, run, commit, write } = repository(t, event);
  run('git', 'switch', '--quiet', '--create', 'change');
  if (Array.isArray(change)) change.forEach(path => write(path));
  else change(folder);
  commit('change');
  run('git', 'switch', '--quiet', 'main');
  ['crates/new.rs', 'app/desktop/new.ts', 'docs/new.md', 'scripts/new.sh'].forEach(path => write(path));
  commit('meanwhile');
  run('git', '-c', 'user.name=test', '-c', 'user.email=test@example.invalid', 'merge', '--quiet', '--no-ff', '-m', 'merge', 'change');
  return run('sh', script);
}

const both = 'daemon=true\nwindow=true\n';
const daemon = 'daemon=true\nwindow=false\n';
const window = 'daemon=false\nwindow=true\n';
const neither = 'daemon=false\nwindow=false\n';

for (const [name, change, expected] of [
  ['the window', ['app/desktop/src/App.tsx', 'app/desktop/README.md'], window],
  ['the window and its words', ['app/desktop/src/App.tsx', 'docs/desktop.md', 'README.md'], window],
  ['the daemon', ['crates/fleet/src/lib.rs', 'crates/README.md'], daemon],
  ['the daemon and its words', ['Cargo.lock', 'Cargo.toml', 'plugin/fleet.sh', 'skills/fleet/SKILL.md', 'docs/cli.md', 'README.md'], daemon],
  ['both', ['app/desktop/src/App.tsx', 'crates/fleet/src/lib.rs'], both],
  ['words', ['docs/cli.md', 'docs/adr/0001-a.md', 'README.md'], neither],
  ['a workflow', ['.github/workflows/ci.yml'], both],
  ['a script', ['scripts/check.sh', 'app/desktop/src/App.tsx'], both],
  ['words outside docs', ['scripts/README.md'], both],
  ['a file at the root', ['LICENSE'], both],
  ['a file that has the name of a revision', ['HEAD', 'app/desktop/src/App.tsx'], both],
  ['the notification app, which the build of the daemon takes in', ['app/notifications/main.swift'], both],
  ['a folder that ends like one of them', ['other/crates/lib.rs', 'other/app/desktop/App.tsx'], both],
  ['a file whose name git quotes', ['app/desktop/tests/é.ts'], both],
  ['a file that left the daemon for the window', folder => renameSync(join(folder, 'crates/old.rs'), join(folder, 'app/desktop/old.rs')), both],
  ['a file that is gone from the window', folder => rmSync(join(folder, 'app/desktop/old.ts')), window],
  ['nothing', [], both],
]) {
  test(`a pull request that changes ${name}`, t => assert.equal(scope(t, change), expected));
}

test('without the commit before, it fails and answers nothing', t => {
  const { run } = repository(t, 'pull_request');
  assert.throws(() => run('sh', script), ({ status, stdout }) => status > 0 && stdout === '');
});

test('a push to main needs a Mac for everything', t => assert.equal(scope(t, ['docs/cli.md'], 'push'), both));
