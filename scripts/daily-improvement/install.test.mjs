import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readlinkSync, realpathSync, symlinkSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { activate, calendar, locations, rollback, stage, verify } from './install.mjs';
import { readJson } from './state.mjs';
import { file, fixture, printedJob, serviceFixture, source } from './test-helpers.mjs';

const binaries = Object.fromEntries(['node', 'pi', 'gh', 'git', 'shell'].map(key => [key, realpathSync.native(process.execPath)]));
process.env.TZ = 'Europe/Paris';
test('versioned stage pins source/config/binaries and rejects modified files', async t => {
  const home = fixture(t), result = await stage(source, home, binaries, 'shadow');
  assert.equal(verify(result.root).mode, 'shadow');
  assert.equal((await stage(source, home, binaries, 'shadow')).root, result.root);
  file(join(result.root, 'scripts/daily-improvement/pi.mjs'), '// changed');
  assert.throws(() => verify(result.root), /source-pin/);
});
test('09:00 calendar, activate, guarded rollback and reactivation retain state', async t => {
  const home = fixture(t), result = await stage(source, home, binaries), manage = serviceFixture();
  await activate(result.root, manage);
  assert.equal(readlinkSync(result.entry), join(result.root, 'launcher.sh'));
  assert.match(calendar(result.entry, result.state), /<integer>9<\/integer>.*<integer>0<\/integer>/);
  await rollback(home, manage); assert.equal(existsSync(result.entry), false); assert.equal(existsSync(result.plist), false);
  assert.ok(existsSync(join(result.root, 'config.json')));
  await activate(result.root, manage); assert.equal(readJson(join(result.state, 'active.json')).active, true);
  assert.deepEqual(manage.calls, ['load', 'unload', 'load']);
});
test('foreign entry and edited managed plist are never overwritten', async t => {
  const home = fixture(t), result = await stage(source, home, binaries);
  file(result.entry, 'foreign', 0o700); await assert.rejects(activate(result.root, serviceFixture()), /foreign/);
  const other = fixture(t), next = await stage(source, other, binaries); await activate(next.root, serviceFixture());
  file(next.plist, 'changed'); await assert.rejects(rollback(other, serviceFixture()), /target-changed/);
  assert.equal(locations(other).state, next.state);
});
test('installed launcher clears interpreter flags; status/report never open a writable Harness', async t => {
  const home = fixture(t), result = await stage(source, home, binaries, 'shadow');
  // SDK resolution reuses this test's exact installed package; this is not clean-install proof.
  symlinkSync(join(source, 'scripts/daily-improvement/node_modules'), join(result.root, 'scripts/daily-improvement/node_modules'));
  await activate(result.root, serviceFixture());
  const marker = join(home, 'injected'), preload = file(join(home, 'preload.cjs'), `require('fs').writeFileSync(${JSON.stringify(marker)},'wrong')`);
  const before = readdirSync(result.state).sort();
  for (const verb of ['status', 'report']) {
    const run = spawnSync(result.entry, [verb], { encoding: 'utf8', env: { ...process.env, NODE_OPTIONS: '--require=' + preload, NODE_DEBUG: 'fs', NODE_V8_COVERAGE: join(home, 'coverage') } });
    assert.equal(run.status, 0, run.stderr); assert.deepEqual(JSON.parse(run.stdout), { status: 'never-run' });
  }
  assert.equal(existsSync(marker), false); assert.equal(existsSync(join(home, 'coverage')), false);
  assert.deepEqual(readdirSync(result.state).sort(), before);
});

test('native activation preflight refuses missing dependencies before changing launcher or plist', async t => {
  const home = fixture(t), result = await stage(source, home, binaries, 'shadow');
  await assert.rejects(activate(result.root), /command-unavailable/);
  assert.equal(existsSync(result.entry), false); assert.equal(existsSync(result.plist), false);
  assert.equal(existsSync(join(result.state, 'active.json')), false);
});

test('native activation preflight ignores a blocked or unknown prior day', async t => {
  for (const status of ['blocked', 'unknown']) {
    const home = fixture(t), result = await stage(source, home, binaries, 'shadow');
    symlinkSync(join(source, 'scripts/daily-improvement/node_modules'), join(result.root, 'scripts/daily-improvement/node_modules'));
    file(join(result.state, 'latest.json'), JSON.stringify({ status, reason: 'fixture' }));
    const code = `import cp from 'node:child_process';import{syncBuiltinESMExports}from'node:module';import assert from'node:assert/strict';
      import{activate}from${JSON.stringify(new URL('./install.mjs', import.meta.url).href)};
      Object.defineProperty(process,'platform',{value:'darwin'});const original=cp.spawnSync;let loaded=false,launches=0;cp.spawnSync=(p,a,o)=>{if(p==='/bin/launchctl'){launches++;if(a[0]==='bootstrap')loaded=true;return{status:loaded?0:1,stdout:loaded?${JSON.stringify(printedJob(result, {slots:[{weekday:null,hour:9,minute:0}]}))}:'',stderr:loaded?'':'Could not find service'};}return original(p,a,o);};syncBuiltinESMExports();
      assert.equal((await activate(${JSON.stringify(result.root)})).status,'active');assert.equal(launches,3);`;
    const child = spawnSync(process.execPath, ['--input-type=module', '-e', code], { encoding: 'utf8' });
    assert.equal(child.status, 0, child.stderr);
    assert.equal(readJson(join(result.state, 'latest.json')).status, status);
  }
});
