// macOS integration check: start only throwaway daemons with no configured projects.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { setTimeout as sleep } from 'node:timers/promises';

const daemon = '../../target/debug/fleet-daemon';
const probe = 'src-tauri/target/debug/probe';
assert.equal(process.platform, 'darwin', 'Run on the macOS daemon host');
assert.ok(existsSync(daemon) && existsSync(probe), 'Build fleet-daemon and probe first');
const home = mkdtempSync('/tmp/fleet-l0-');
const config = home + '/config';
const data = home + '/data';
const env = { HOME: home, PATH: '/usr/bin:/bin', FLEET_CONFIG_DIR: config, FLEET_DATA_DIR: data };
mkdirSync(config);
writeFileSync(config + '/fleet.toml', `timezone = "Europe/Paris"
[binaries]
node = ${JSON.stringify(process.execPath)}
herdr = "/usr/bin/false"
claude = "/usr/bin/false"
`);

function read() {
  const result = spawnSync(probe, ['local'], { env, encoding: 'utf8', timeout: 30000 });
  if (result.error) throw result.error;
  return result;
}

async function cycle() {
  const child = spawn(daemon, [], { env, stdio: ['ignore', 'ignore', 'inherit'] });
  const exit = once(child, 'exit');
  try {
    for (let attempt = 0; attempt < 100; attempt++) {
      assert.equal(child.exitCode, null, 'Test daemon stopped before responding');
      if (existsSync(data + '/fleet.sock')) {
        const response = read();
        if (response.status === 0) {
          console.log(response.stdout.trim());
          return response.stdout.match(/at=(\S+)/)[1];
        }
        assert.match(response.stderr, /Offline/);
      }
      await sleep(100);
    }
    assert.fail('Timed out waiting for isolated daemon');
  } finally {
    child.kill('SIGTERM');
    const emergency = setTimeout(() => child.kill('SIGKILL'), 15000);
    const [code] = await exit;
    clearTimeout(emergency);
    assert.equal(code, 0);
  }
}

try {
  const before = await cycle();
  const stopped = read();
  assert.equal(stopped.status, 1);
  assert.match(stopped.stderr, /Offline/);
  console.log('Offline');
  const after = await cycle();
  assert.ok(Date.parse(after) > Date.parse(before));
  console.log('Fresh snapshot after restart');
} finally {
  rmSync(home, { recursive: true, force: true });
}
