import test from 'node:test';
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { runDay } from './run.mjs';
import { collect } from './collect.mjs';
import { publish } from './prepare.mjs';
import { privateDir, readJson, writeJson } from './state.mjs';
import { action, day, executable, file, fixture, pack } from './test-helpers.mjs';

function adapters(evidence = []) {
  return { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }), collect: () => ({ window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { ...pack, evidence } }), openDrafts: () => [] };
}
test('SSH fetch refusal completes usage and review collection without repository publication', async t => {
  const root = fixture(t), repo = privateDir(join(root, 'repo')), projects = privateDir(join(root, '.claude/projects'));
  const log = join(root, 'git-calls.jsonl');
  file(join(repo, 'sentinel'), 'preserve checkout');
  writeJson(join(root, 'repository.json'), { repository: 'Tonours/fleet', path: repo });
  const git = executable(join(root, 'git'), `const a=process.argv.slice(2);require('fs').appendFileSync(${JSON.stringify(log)},JSON.stringify(a)+'\\n');if(a.includes('config'))console.log('https://github.com/Tonours/fleet.git');else if(a.includes('status')){}else if(a.includes('fetch')){console.error('git@github.com: Permission denied (publickey).\\nfatal: Could not read from remote repository.');process.exit(128);}else process.exit(1);`);
  let reviews = 0, judgments = 0;
  const report = await runDay({ state: root, home: root, repo, projects, git, gh: join(root, 'unused-gh'), mode: 'live' }, day, {
    reviews: () => { reviews++; return { reviews: [{ id: 'review-1', head: 'a'.repeat(40), text: 'Unverified finding' }], coverage: 'fixture' }; },
    collect,
    pi: (_config, pack) => {
      judgments++; assert.equal(pack.linkCoverage, 'repository-unavailable');
      assert.deepEqual(pack.evidence.map(e => e.kind), ['review_quality']);
      return { version: 1, status: 'insufficient_evidence', actions: [], model: null, usage: null };
    },
    openDrafts: () => { throw Error('must not publish'); },
  });
  assert.equal(report.status, 'completed');
  assert.equal(report.coverage.repository, 'command-unavailable');
  assert.equal(report.coverage.reviews, 'fixture'); assert.equal(reviews, 1); assert.equal(judgments, 1);
  assert.equal(report.metrics.total.calls, 0);
  assert.equal(report.publicationStatus, 'repository-unavailable'); assert.equal(report.publication, null);
  assert.equal(readJson(join(root, 'days', day, 'collection.json')).base, null);
  assert.deepEqual(readJson(join(root, 'latest.json')), report);
  assert.equal(readFileSync(join(repo, 'sentinel'), 'utf8'), 'preserve checkout');
  const calls = readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse);
  assert.ok(calls.some(a => a.includes('fetch')));
  assert.ok(!calls.some(a => ['checkout', 'reset', 'clean', 'push'].some(x => a.includes(x))));
});

test('a refused first clone still collects reviews through gh', async t => {
  const root = fixture(t), repo = join(root, 'repo'), projects = privateDir(join(root, '.claude/projects'));
  const log = join(root, 'gh-calls.jsonl');
  const git = executable(join(root, 'git'), `if(process.argv.includes('clone')){console.error('git@github.com: Permission denied (publickey).');process.exit(128);}process.exit(1);`);
  const gh = executable(join(root, 'gh'), `require('fs').appendFileSync(${JSON.stringify(log)},process.cwd()+'\\n');console.log('[]');`);
  const report = await runDay({ state: root, home: root, repo, projects, git, gh, mode: 'live' }, day, {
    collect,
    pi: () => ({ version: 1, status: 'insufficient_evidence', actions: [], model: null, usage: null }),
    openDrafts: () => { throw Error('must not publish'); },
  });
  assert.equal(report.status, 'completed');
  assert.equal(report.coverage.repository, 'command-unavailable');
  assert.equal(report.coverage.reviews, 'listed-current-head-comments');
  assert.equal(report.publicationStatus, 'repository-unavailable');
  assert.equal(existsSync(repo), false);
  assert.deepEqual(readFileSync(log, 'utf8').trim().split('\n'), [root, root]);
});

test('a day cut off by repeated crashes reports a coded reason', async t => {
  const root = fixture(t);
  const crash = `import { runDay } from ${JSON.stringify(new URL('./run.mjs', import.meta.url).href)};
await runDay({ state: ${JSON.stringify(root)}, mode: 'live' }, ${JSON.stringify(day)}, { repository: () => 'a'.repeat(40), reviews: () => process.exit(9) });`;
  for (let run = 0; run < 6 && !existsSync(join(root, 'latest.json')); run++) spawnSync(process.execPath, ['--input-type=module', '-e', crash], { stdio: 'ignore' });
  const report = readJson(join(root, 'latest.json'));
  assert.equal(report.status, 'blocked'); assert.equal(report.stage, 'collect');
  assert.equal(report.reason, 'daily-phase-failed');
});

test('fatal collection failures retain their underlying reason in private status', async t => {
  for (const failure of ['repository-origin', 'command-unavailable', 'sample-source-changed']) {
    const root = fixture(t), hooks = adapters();
    const stage = failure === 'repository-origin' ? 'repository' : failure === 'command-unavailable' ? 'reviews' : 'collect';
    hooks[stage] = () => { throw Error(failure); };
    const report = await runDay({ state: root, mode: 'live' }, day, hooks);
    assert.equal(report.status, 'blocked'); assert.equal(report.stage, 'collect'); assert.equal(report.reason, failure);
    assert.deepEqual(readJson(join(root, 'latest.json')), report);
    assert.equal(existsSync(join(root, 'days', day, 'collection.json')), false);
  }
});

test('a prose phase failure retains a private diagnostic while public status stays coded and retry succeeds', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' }, message = 'Fixture collect failed reading /fixture/private-input.json';
  const report = await runDay(config, day, { ...adapters(), collect: () => { throw Error(message); } });
  assert.deepEqual(report, { version: 1, day, status: 'blocked', stage: 'collect', reason: 'daily-phase-failed' });
  assert.deepEqual(readJson(join(root, 'latest.json')), report);
  const path = join(root, 'durable', day + '.failure.json');
  assert.deepEqual(readJson(path), { day, phase: 'collect', message });
  assert.ok(!JSON.stringify(report).includes(message));
  assert.equal((await runDay(config, day, adapters())).status, 'completed');
  assert.deepEqual(readJson(path), { day, phase: 'collect', message });
  assert.ok(!JSON.stringify(readJson(join(root, 'latest.json'))).includes(message));
});

test('a refused diagnostic leaves the original coded daily status and recovery intact', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' };
  const path = join(root, 'durable', day + '.failure.json');
  file(path, 'unsafe diagnostic target', 0o644);
  const report = await runDay(config, day, { ...adapters(), collect: () => { throw Error('sample-source-changed'); } });
  assert.equal(report.status, 'blocked'); assert.equal(report.reason, 'sample-source-changed');
  assert.deepEqual(readJson(join(root, 'latest.json')), report);
  assert.equal(readFileSync(path, 'utf8'), 'unsafe diagnostic target');
  assert.equal((await runDay(config, day, adapters())).status, 'completed');
});

test('the frozen factory audit reaches the private report only and leaves the judge input unchanged', async t => {
  const state = fixture(t), week = '2026-11-09', date = '2026-11-08';
  const factory = { orders: { delivered: 51, abandoned: 7 }, learning: { activated: 9 } };
  writeJson(join(privateDir(join(state, 'weeks', week)), 'audit.json'), { week, status: 'completed', factory });
  let input;
  const report = await runDay({ state, mode: 'shadow' }, date, {
    ...adapters(pack.evidence),
    pi: (_config, data) => {
      input = data;
      return { version: 1, status: 'insufficient_evidence', actions: [], model: null, usage: null };
    },
  });
  assert.equal(report.status, 'completed');
  assert.deepEqual(report.audit.factory, factory);
  assert.deepEqual(input, pack);
  assert.deepEqual(readJson(join(state, 'days', date, 'judge-input.json')), pack);
});

test('empty day and same day replay spend no model calls', async t => {
  const root = fixture(t), config = { state: root, mode: 'live' }; let calls = 0;
  const hooks = { ...adapters(), pi: () => { calls++; throw Error('must not run'); } };
  const report = await runDay(config, day, hooks);
  assert.equal(report.status, 'completed'); assert.equal(report.model, null);
  const stored = readJson(join(root, 'days', day, 'report.json'));
  assert.deepEqual(stored, report);
  const replay = await runDay(config, day, { ...hooks, repository: () => { throw Error('must not recollect'); }, reviews: () => { throw Error('must not recollect'); }, collect: () => { throw Error('must not recollect'); } });
  assert.deepEqual(replay, stored); assert.deepEqual(readJson(join(root, 'days', day, 'report.json')), stored); assert.equal(calls, 0);
});
test('pending or rejected action suppresses new model work; unknown judge is never called twice', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' }; let calls = 0;
  const hooks = { ...adapters(pack.evidence), pi: () => { calls++; return { version: 1, status: 'actions', actions: [action()], usage: null, model: { id: 'fixture' } }; } };
  assert.equal((await runDay(config, day, hooks)).status, 'completed');
  assert.equal((await runDay(config, '2026-11-08', hooks)).model, null);
  assert.equal(calls, 1);
  assert.deepEqual(readJson(join(root, 'latest.json')).skippedDays, ['2026-11-07']);
  const other = fixture(t), uncertain = { ...hooks, pi: () => { calls++; throw Error('lost response'); } };
  file(join(other, 'days', '2026-10-01', 'collection.json'), 'PRIVATE_FAILED_REVIEW');
  assert.equal((await runDay({ ...config, state: other }, day, uncertain)).status, 'unknown');
  assert.equal(existsSync(join(other, 'days', '2026-10-01', 'collection.json')), false);
  assert.equal((await runDay({ ...config, state: other }, day, uncertain)).status, 'unknown');
  assert.equal(calls, 2);
});
function publisher(t, { changed = false, busy = false, failLookup = false } = {}) {
  const root = fixture(t), log = join(root, 'argv.jsonl'), store = join(root, 'remote.json');
  file(store, JSON.stringify({ pushed: false, pr: false }));
  const commit = 'b'.repeat(40), base = 'a'.repeat(40), branch = 'auto/fleet-improve-20261106-deadbeef';
  const shared = `const fs=require('fs');const args=process.argv.slice(2);fs.appendFileSync(${JSON.stringify(log)},JSON.stringify(args)+'\\n');const p=${JSON.stringify(store)};const state=JSON.parse(fs.readFileSync(p));`;
  const gh = executable(join(root, 'gh'), shared + `if(args[0]==='pr'&&args[1]==='create'){state.pr=true;fs.writeFileSync(p,JSON.stringify(state));process.exit(1);}if(${failLookup})process.exit(1);if(args.includes('--head'))console.log(JSON.stringify(state.pr?[{headRefName:${JSON.stringify(branch)},headRefOid:state.commit??${JSON.stringify(commit)},url:'https://github.com/Tonours/fleet/pull/999',state:'OPEN',isDraft:state.draft??true,isCrossRepository:state.fork??false,headRepositoryOwner:{login:state.owner??'Tonours'},headRepository:{name:'fleet'}}]:[]));else console.log(JSON.stringify(${busy}?[{headRefName:'auto/fleet-improve-existing',isDraft:true,isCrossRepository:false,headRepositoryOwner:{login:'Tonours'},headRepository:{name:'fleet'}}]:[]));`);
  const git = executable(join(root, 'git'), shared + `if(args.includes('push')){state.pushed=true;fs.writeFileSync(p,JSON.stringify(state));}else if(args.includes('ls-remote'))console.log(state.pushed?${JSON.stringify(commit + '\trefs/heads/' + branch)}:'');else if(args.includes('rev-parse'))console.log(${JSON.stringify(changed ? 'c'.repeat(40) : base)});`);
  file(join(root, 'days', day, 'effects/prepare.result.json'), JSON.stringify({value:{branch}}));
  if (busy) file(join(root, 'days', '2026-11-05', 'effects/prepare.result.json'), JSON.stringify({ value: { branch: 'auto/fleet-improve-existing' } }));
  return { config: { gh, git, repo: root, state: root }, root, log, store, prepared: { day, key: 'd'.repeat(64), branch, commit, base, dir: root, path: 'docs/operations.md' } };
}
test('lost PR create response is reconciled without another push/create and never merges', async t => {
  const p = publisher(t);
  await assert.rejects(publish(p.config, p.root, p.prepared));
  assert.equal((await publish(p.config, p.root, p.prepared)).url, 'https://github.com/Tonours/fleet/pull/999');
  assert.equal(readJson(join(p.root, 'effects/create.result.json')).value.url, 'https://github.com/Tonours/fleet/pull/999');
  const calls = readFileSync(p.log, 'utf8').trim().split('\n').map(JSON.parse);
  assert.equal(calls.filter(x => x.includes('push')).length, 1);
  assert.equal(calls.filter(x => x.includes('create')).length, 1);
  assert.ok(calls.find(x => x.includes('create')).includes('--draft'));
  assert.ok(calls.find(x => x.includes('push')).some(x => x.startsWith('--force-with-lease=refs/heads/') && x.endsWith(':')));
  assert.ok(!calls.some(x => x.includes('merge')));
});
test('changed base, existing global draft and failed lookups block publication', async t => {
  for (const options of [{ changed: true }, { busy: true }, { failLookup: true }]) {
    const p = publisher(t, options); await assert.rejects(publish(p.config, p.root, p.prepared));
    const calls = readFileSync(p.log, 'utf8').trim().split('\n').map(JSON.parse);
    assert.ok(!calls.some(x => x.includes('push') || x.includes('create')));
    if (options.changed) assert.equal(existsSync(join(p.root, 'effects/push.intent.json')), false);
  }
});

test('lost create recovery accepts human readiness and head changes only after a bound create intent', async t => {
  for (const changed of [{ draft: false }, { commit: 'c'.repeat(40) }, { draft: false, commit: 'c'.repeat(40) }]) {
    const p = publisher(t);
    await assert.rejects(publish(p.config, p.root, p.prepared));
    writeJson(p.store, { ...readJson(p.store), ...changed });
    const result = await publish(p.config, p.root, p.prepared);
    assert.equal(result.commit, p.prepared.commit);
    assert.equal(result.stale === true, !!changed.commit);
    if (changed.commit) assert.equal(result.latestCommit, changed.commit);
    assert.deepEqual(await publish(p.config, p.root, p.prepared), result);
    const calls = readFileSync(p.log, 'utf8').trim().split('\n').map(JSON.parse);
    assert.equal(calls.filter(x => x.includes('push')).length, 1);
    assert.equal(calls.filter(x => x.includes('create')).length, 1);
  }
});

test('changed heads without a matching create intent and forked PRs are never adopted', async t => {
  for (const mode of ['unclaimed', 'wrong-input', 'fork']) {
    const p = publisher(t);
    if (mode !== 'unclaimed') await assert.rejects(publish(p.config, p.root, p.prepared));
    writeJson(p.store, { ...readJson(p.store), pr: true, draft: false, commit: 'c'.repeat(40), ...(mode === 'fork' ? { fork: true, owner: 'attacker' } : {}) });
    if (mode === 'wrong-input') writeJson(join(p.root, 'effects/create.intent.json'), { inputHash: '0'.repeat(64) });
    await assert.rejects(publish(p.config, p.root, p.prepared), mode === 'wrong-input' ? /effect-input-changed/ : /publication-mismatch|effect-unknown/);
    const calls = readFileSync(p.log, 'utf8').trim().split('\n').map(JSON.parse);
    assert.equal(calls.filter(x => x.includes('push')).length, mode === 'unclaimed' ? 0 : 1);
    assert.equal(calls.filter(x => x.includes('create')).length, mode === 'unclaimed' ? 0 : 1);
  }
});

test('daily report retains original proof and marks a human-changed recovered publication stale', async t => {
  const root = fixture(t), evidence = { id: 'link-real', kind: 'broken_link', target: 'docs/operations.md', replacements: [{ id: 'r0', file: 'docs/target.md' }] };
  const publication = { url: 'https://github.com/Tonours/fleet/pull/123', state: 'OPEN', branch: 'owned', commit: 'a'.repeat(40), latestCommit: 'b'.repeat(40), stale: true };
  const recommendation = action({ category: evidence.kind, target: evidence.target, evidence: [evidence.id], replacementId: 'r0' });
  const report = await runDay({ state: root, mode: 'live' }, day, { ...adapters([evidence]), pi: () => ({ version: 1, status: 'actions', actions: [recommendation], model: null, usage: null }), prepare: () => ({ key: Object.keys(readJson(join(root, 'actions.json')))[0] }), publish: () => publication });
  assert.equal(report.status, 'completed'); assert.equal(report.actionStates[0].stale, true);
  assert.deepEqual(Object.values(readJson(join(root, 'actions.json')))[0].pr, publication);
});

test('a day resumed after a crash reports its own week, not a later global audit', async t => {
  const root = fixture(t), week = (await import('./weekly.mjs')).auditWindowFor(day).to.slice(0, 10);
  const crash = `import { runDay } from ${JSON.stringify(new URL('./run.mjs', import.meta.url).href)};
await runDay({ state: ${JSON.stringify(root)}, mode: 'shadow' }, ${JSON.stringify(day)}, { auditSource: () => [], repository: () => 'a'.repeat(40), reviews: () => process.exit(9) });`;
  spawnSync(process.execPath, ['--input-type=module', '-e', crash], { stdio: 'ignore' });
  const later = await runDay({ state: root, mode: 'shadow' }, '2026-11-22', { ...adapters(), auditSource: () => [] });
  assert.notEqual(later.audit.week, week); assert.equal(readJson(join(root, 'audit.json')).week, later.audit.week);
  const resumed = await runDay({ state: root, mode: 'shadow' }, day, { ...adapters(), auditSource: () => { throw Error('must not reread'); } });
  assert.equal(resumed.status, 'completed'); assert.equal(resumed.audit.week, week);
  assert.equal(readJson(join(root, 'audit.json')).week, later.audit.week);
});

test('a day checkpointed before the audit phase existed still reports its week', async t => {
  const root = fixture(t), week = (await import('./weekly.mjs')).auditWindowFor(day).to.slice(0, 10);
  const crash = `import { runDay } from ${JSON.stringify(new URL('./run.mjs', import.meta.url).href)};
await runDay({ state: ${JSON.stringify(root)}, mode: 'shadow' }, ${JSON.stringify(day)}, { auditSource: () => [], repository: () => 'a'.repeat(40), reviews: () => process.exit(9) });`;
  spawnSync(process.execPath, ['--input-type=module', '-e', crash], { stdio: 'ignore' });
  rmSync(join(root, 'days', day, 'audit.json')); rmSync(join(root, 'weeks'), { recursive: true }); rmSync(join(root, 'audit.json'));
  const resumed = await runDay({ state: root, mode: 'shadow' }, day, { ...adapters(), auditSource: () => [] });
  assert.equal(resumed.status, 'completed'); assert.equal(resumed.audit.week, week);
  assert.equal(readJson(join(root, 'audit.json')).week, week);
});

test('a recovered day keeps its unavailable audit receipt after a later day of the same week succeeds', async t => {
  const root = fixture(t);
  const failed = await runDay({ state: root, mode: 'shadow' }, day, { ...adapters(), auditSource: () => { throw Error('down'); }, reviews: () => { throw Error('reviews-down'); } });
  assert.equal(failed.status, 'blocked'); assert.equal(failed.stage, 'collect');
  assert.equal(readJson(join(root, 'days', day, 'audit.json')).status, 'unavailable');
  const sameWeek = new Date(Date.parse(day + 'T00:00:00Z') + 86400000).toISOString().slice(0, 10);
  const next = await runDay({ state: root, mode: 'shadow' }, sameWeek, { ...adapters(), auditSource: () => [] });
  assert.equal(next.audit.status, 'completed');
  const recovered = await runDay({ state: root, mode: 'shadow' }, day, { ...adapters(), auditSource: () => [] });
  assert.equal(recovered.status, 'completed'); assert.equal(recovered.audit.status, 'unavailable');
});

test('the durable audit phase freezes a weekly sample before collection and attaches it to daily reports', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' }; let reads = 0;
  const hooks = { ...adapters(), auditSource: () => {
    reads++;
    return [{ id: 'question-1', kind: 'automatic-reply', at: '2026-11-03T12:00:00.000Z', by: 'interlocutor', summary: 'Use the repair', source: { table: 'questions', id: '1' } }];
  } };
  const report = await runDay(config, '2026-11-08', hooks);
  assert.equal(report.status, 'completed'); assert.equal(report.audit.decisions.length, 1);
  assert.deepEqual(report.audit, readJson(join(root, 'audit.json')));
  assert.deepEqual(report.audit, readJson(join(root, 'days', '2026-11-08', 'audit.json')));
  const next = await runDay(config, '2026-11-09', { ...hooks, auditSource: () => { throw Error('must not reread'); } });
  assert.deepEqual(next.audit, report.audit); assert.equal(reads, 1);
  assert.equal((await runDay({ state: fixture(t), mode: 'shadow' }, day, adapters())).audit.status, 'unavailable');
});
