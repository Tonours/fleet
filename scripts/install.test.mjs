import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./install', import.meta.url));

function install(t, fakes, prepare = () => {}) {
  const home = mkdtempSync(join(tmpdir(), 'fleet-install-'));
  t.after(() => rmSync(home, { recursive: true }));
  for (const [name, body] of Object.entries(fakes)) writeFileSync(join(home, name), `#!/bin/sh\n${body}\n`, { mode: 0o755 });
  const lock = join(home, '.install.lock');
  const stopped = String(spawnSync('/bin/sh', ['-c', 'exit']).pid);
  symlinkSync(stopped, lock);
  prepare(lock);
  const env = { HOME: home, FLEET_SOURCE: join(home, 'source'), HERDR_BIN_PATH: join(home, 'herdr'), PATH: `${home}:${process.env.PATH}` };
  const { status, stderr } = spawnSync('/bin/sh', [script], { env, encoding: 'utf8' });
  return { home, lock, stopped, status, stderr };
}

const herdr = 'echo "[]"';
const git = 'echo "$1" >> "$HOME/ran"; exit 1';

test('takes over the lock of a stopped install', t => {
  const run = install(t, { herdr, git });
  assert.match(run.stderr, new RegExp(`took ${run.lock} over from the stopped install ${run.stopped}\n.*cannot clone`));
  assert.equal(run.status, 1);
  assert.deepEqual(readdirSync(run.home).sort(), ['git', 'herdr', 'ran']);
});

test('leaves that lock to another install, even where mkdir accepts a folder that exists', t => {
  const run = install(t, { herdr, git, mkdir: 'exit 0' }, lock => writeFileSync(`${lock}.takeover`, ''));
  assert.match(run.stderr, /another install is taking .* over/);
  assert.equal(run.status, 1);
  assert.equal(readlinkSync(run.lock), run.stopped);
  assert.ok(!readdirSync(run.home).includes('ran'));
});
