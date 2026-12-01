import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';
import { runDurable } from './durable.mjs';
import { runDay } from './run.mjs';
import { brokenLinks, buildPack } from './collect.mjs';
import { ensureRepository, lookupPr } from './prepare.mjs';
import { disposition, fingerprint, privateDir, readJson, writeJson } from './state.mjs';
import { action, day, executable, file, fixture, source } from './test-helpers.mjs';

const hooks = () => ({ repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }), collect: () => ({ window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence: [] } }) });

test('review: failed Durable tasks reconcile on a later invocation and stop after three recoveries', async t => {
  for (const recover of [true, false]) {
    const root = fixture(t); let collect = 0, published = 0;
    const handlers = { audit: () => {}, collect: () => { collect++; if (!recover || collect === 1) throw Error('temporary'); }, judge: () => {}, prepare: () => {}, publish: () => published++ };
    assert.equal((await runDurable(root, day, 'pin', handlers)).status, 'failed');
    for (let i = 0; i < 5; i++) assert.equal((await runDurable(root, day, 'pin', handlers)).status, recover ? 'completed' : 'failed');
    assert.equal(collect, recover ? 2 : 4); assert.equal(published, recover ? 1 : 0);
  }
});

test('review: an interrupted stage publishes no partial root and a fresh attempt succeeds', t => {
  const home = fixture(t), module = new URL('./install.mjs', import.meta.url).href;
  const binaries = Object.fromEntries(['node', 'pi', 'gh', 'git', 'shell'].map(k => [k, realpathSync.native(process.execPath)]));
  const code = `import fs from 'node:fs'; import {syncBuiltinESMExports} from 'node:module'; import assert from 'node:assert/strict';
    const {stage,verify}=await import(${JSON.stringify(module)}); const original=fs.writeFileSync; let writes=0;
    fs.writeFileSync=(...args)=>{if(++writes===3)throw Object.assign(Error('ENOSPC'),{code:'ENOSPC'});return original(...args);}; syncBuiltinESMExports();
    try{await assert.rejects(stage(${JSON.stringify(source)},${JSON.stringify(home)},${JSON.stringify(binaries)},'shadow'),/ENOSPC/);}finally{fs.writeFileSync=original;syncBuiltinESMExports();}
    const versions=${JSON.stringify(join(home, '.local/share/fleet-improvement/versions'))}; assert.deepEqual(fs.readdirSync(versions),[]);
    fs.mkdirSync(versions+'/.stage-interrupted',{mode:0o700});
    const result=await stage(${JSON.stringify(source)},${JSON.stringify(home)},${JSON.stringify(binaries)},'shadow'); assert.equal(verify(result.root).mode,'shadow');
    assert.equal((await stage(${JSON.stringify(source)},${JSON.stringify(home)},${JSON.stringify(binaries)},'shadow')).root,result.root);`;
  const result = spawnSync(process.execPath, ['--input-type=module', '-e', code], { encoding: 'utf8' });
  assert.equal(result.status, 0, result.stderr);
});

test('review: merged and closed PRs reconcile without a live branch; a missing PR blocks with a private report', async t => {
  for (const state of ['MERGED', 'CLOSED', 'MISSING']) {
    const root = fixture(t), branch = 'auto/fleet-improve-deleted', commit = 'a'.repeat(40), key = fingerprint('broken_link', 'docs/operations.md');
    const row = { headRefName: branch, headRefOid: commit, url: 'https://github.com/Tonours/fleet/pull/123', state, isDraft: false, isCrossRepository: false, headRepositoryOwner: { login: 'Tonours' }, headRepository: { name: 'fleet' } };
    const gh = executable(join(root, 'gh'), `const args=process.argv.slice(2);if(!args.includes('--state')||!args.includes('all'))process.exit(1);console.log(${JSON.stringify(JSON.stringify(state === 'MISSING' ? [] : [row]))});`);
    writeJson(join(root, 'actions.json'), { [key]: { state: 'prepared', category: 'broken_link', target: 'docs/operations.md', label: 'unverified', pr: { branch, commit } } });
    const config = { state: root, repo: root, gh, mode: 'shadow' };
    const report = await runDay(config, day, { ...hooks(), lookup: (config, branch) => lookupPr(config, branch) });
    assert.equal(report.status, state === 'MISSING' ? 'blocked' : 'completed');
    assert.equal(readJson(join(root, 'actions.json'))[key].state, state === 'MERGED' ? 'merged' : state === 'CLOSED' ? 'rejected' : 'prepared');
    assert.deepEqual(readJson(join(root, 'latest.json')), report);
  }
});

test('review: expired no-effect days release capacity while uncertain and preparation receipts survive', async t => {
  const root = fixture(t), days = privateDir(join(root, 'days'));
  for (let n = 0; n < 1000; n++) {
    const date = new Date(Date.UTC(2020, 0, 1) + n * 86400000).toISOString().slice(0, 10);
    const dir = privateDir(join(days, date));
    if (n === 0) file(join(dir, 'effects/judge.intent.json'), '{}');
    else if (n === 1) file(join(dir, 'effects/prepare.result.json'), '{"value":{"branch":"owned"}}');
    else file(join(dir, 'prepared.json'), '{"skipped":true,"reason":"no-qualifying-action"}');
  }
  const result = await runDay({ state: root, mode: 'shadow' }, day, hooks());
  assert.equal(result.status, 'completed'); assert.equal(readdirSync(days).length, 3);
  assert.equal(existsSync(join(days, '2020-01-01/effects/judge.intent.json')), true);
  assert.equal(readJson(join(days, '2020-01-02/effects/prepare.result.json')).value.branch, 'owned');
});

test('review: rejected link evidence is suppressed unchanged but a changed link becomes eligible', async t => {
  const root = fixture(t); let calls = 0;
  const path = join(root, 'docs/operations.md'); file(path, '[Guide](gone/guide.md)\n'); file(join(root, 'docs/new/guide.md'), '# Guide\n');
  const adapters = { ...hooks(), collect: () => { const links = brokenLinks(root); return { window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links, pack: buildPack({ roles: {} }, {}, [], links, {}) }; }, pi: (_config, pack) => { calls++; const e = pack.evidence[0]; return { version: 1, status: 'actions', actions: [action({ category: e.kind, target: e.target, evidence: [e.id], replacementId: 'r0' })], usage: null, model: { id: 'fixture' } }; } };
  const config = { state: root, mode: 'shadow' }, key = fingerprint('broken_link', 'docs/operations.md');
  await runDay(config, day, adapters);
  const before = readJson(join(root, 'actions.json'))[key]; assert.ok(before.evidenceId); assert.equal(before.sourceHead, null);
  disposition(root, key, 'rejected', 'refuted');
  assert.equal((await runDay(config, '2026-11-07', adapters)).model, null); assert.equal(calls, 1);
  file(path, '[Changed guide](gone/guide.md)\n');
  await runDay(config, '2026-11-08', adapters); assert.equal(calls, 2);
  const after = readJson(join(root, 'actions.json'))[key]; assert.notEqual(after.evidenceId, before.evidenceId); assert.equal(after.history[0].state, 'rejected');
});

test('review: expired completed days never replay and a full uncertain register refuses without eviction', async t => {
  const root = fixture(t); let collections = 0;
  const adapters = hooks(), collect = adapters.collect;
  adapters.collect = () => { collections++; return collect(); };
  const config = { state: root, mode: 'shadow' };
  await runDay(config, day, adapters); await runDay(config, '2027-02-06', adapters);
  assert.equal(existsSync(join(root, 'days', day)), false);
  assert.equal((await runDay(config, day, adapters)).status, 'expired'); assert.equal(collections, 2);
  const other = fixture(t);
  for (let n = 0; n < 1000; n++) {
    const date = new Date(Date.UTC(2020, 0, 1) + n * 86400000).toISOString().slice(0, 10);
    file(join(other, 'days', date, 'effects/create.intent.json'), '{}');
  }
  await assert.rejects(runDay({ state: other, mode: 'shadow' }, day, hooks()), /daily-register-full/);
  assert.equal(readdirSync(join(other, 'days')).length, 1000);
  assert.equal(existsSync(join(other, 'days', '2020-01-01/effects/create.intent.json')), true);
});

test('review: origin identity uses the stored URL while the documented SSH rewrite stays effective', t => {
  const root = fixture(t), repo = privateDir(join(root, 'repo'));
  const env = { PATH: process.env.PATH, HOME: root, GIT_CONFIG_NOSYSTEM: '1' };
  const git = args => { const result = spawnSync('/usr/bin/git', ['-c', 'core.hooksPath=/dev/null', ...args], { cwd: repo, env, encoding: 'utf8' }); assert.equal(result.status, 0, result.stderr); return result.stdout.trim(); };
  git(['init', '--quiet']); git(['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '--allow-empty', '-m', 'fixture']);
  git(['remote', 'add', 'origin', 'https://github.com/Tonours/fleet.git']);
  git(['config', 'url.git@github.com:Tonours/fleet.insteadOf', 'https://github.com/Tonours/fleet']);
  const base = git(['rev-parse', 'HEAD']); git(['update-ref', 'refs/remotes/origin/main', base]);
  assert.equal(git(['remote', 'get-url', 'origin']), 'git@github.com:Tonours/fleet.git');
  // Identity uses the stored URL; the transport rewrite applies only when Git resolves it.
  assert.equal(git(['config', '--get', 'remote.origin.url']), 'https://github.com/Tonours/fleet.git');
  writeJson(join(root, 'repository.json'), { repository: 'Tonours/fleet', path: repo });
  const wrapper = executable(join(root, 'git'), `const {spawnSync}=require('child_process');const args=process.argv.slice(2);if(args.includes('fetch'))process.exit(0);const r=spawnSync('/usr/bin/git',args,{env:{...process.env,HOME:${JSON.stringify(root)},GIT_CONFIG_NOSYSTEM:'1'},encoding:'utf8'});process.stdout.write(r.stdout);process.stderr.write(r.stderr);process.exit(r.status??1);`);
  const config = { state: root, repo, git: wrapper, gh: join(root, 'unused-gh') };
  assert.equal(ensureRepository(config), base);
  git(['config', 'remote.origin.url', 'https://github.com/attacker/fleet.git']);
  assert.throws(() => ensureRepository(config), /repository-origin/);
});

test('first managed clone and fetch honor a native insteadOf transport rewrite without network access', t => {
  const root = fixture(t), originRepo = privateDir(join(root, 'origin')), repo = join(root, 'managed');
  const env = { PATH: process.env.PATH, HOME: root, GIT_CONFIG_NOSYSTEM: '1' };
  const realGit = (args, cwd = originRepo) => { const r = spawnSync('/usr/bin/git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', ...args], { cwd, env, encoding: 'utf8' }); assert.equal(r.status, 0, r.stderr); return r.stdout.trim(); };
  realGit(['init', '--quiet', '--initial-branch=main']);
  realGit(['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '--quiet', '--allow-empty', '-m', 'fixture']);
  const base = realGit(['rev-parse', 'HEAD']);
  const rewrite = 'url.' + pathToFileURL(originRepo).href + '.insteadOf=https://github.com/Tonours/fleet.git';
  const wrapper = executable(join(root, 'git'), `const r=require('child_process').spawnSync('/usr/bin/git',['-c','protocol.file.allow=always','-c',${JSON.stringify(rewrite)},...process.argv.slice(2)],{env:{...process.env,HOME:${JSON.stringify(root)},GIT_CONFIG_NOSYSTEM:'1'},encoding:'utf8'});process.stdout.write(r.stdout);process.stderr.write(r.stderr);process.exit(r.status??1);`);
  assert.equal(ensureRepository({ state: root, repo, git: wrapper, gh: join(root, 'unused-gh') }), base);
  assert.equal(realGit(['config', '--get', 'remote.origin.url'], repo), 'https://github.com/Tonours/fleet.git');
  assert.equal(realGit(['-c', rewrite, 'remote', 'get-url', 'origin'], repo), pathToFileURL(originRepo).href);
});
