import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./macos-from-linux.sh', import.meta.url));

for (const [name, system, env] of [
  ['a workstation', 'Linux', {}],
  ['a Mac of GitHub', 'Darwin', { GITHUB_ACTIONS: 'true' }],
]) {
  test(`on ${name} it refuses to replace the tools of the system`, t => {
    const folder = mkdtempSync(join(tmpdir(), 'macos-from-linux-'));
    t.after(() => rmSync(folder, { recursive: true }));
    for (const [tool, body] of [['uname', `echo ${system}`], ['sudo', `: > "${folder}/used"`]]) {
      writeFileSync(join(folder, tool), `#!/bin/sh\n${body}\n`);
      chmodSync(join(folder, tool), 0o755);
    }
    const { status, stdout, stderr } = spawnSync('/bin/sh', [script], { env: { PATH: `${folder}:/usr/bin:/bin`, RUNNER_TEMP: folder, ...env }, encoding: 'utf8' });
    assert.deepEqual([status, stdout, existsSync(join(folder, 'used'))], [1, '', false]);
    assert.match(stderr, /only runs on a Linux runner of GitHub Actions/);
  });
}
