import test from 'node:test';
import assert from 'node:assert/strict';
import { fork } from 'node:child_process';
import { once } from 'node:events';
import { join } from 'node:path';
import { brokenLinks, applyLink, hasFragment, sampledTools, windowFor } from './collect.mjs';
import { analyze } from '../token-usage.mjs';
import { runDurable } from './durable.mjs';
import { validateAnswer } from './pi.mjs';
import { runDay } from './run.mjs';
import { openDrafts, lookupPr } from './prepare.mjs';
import { reviewsFor } from './commands.mjs';
import { evidenceEligible, hash, readJson, registerActions, writeJson } from './state.mjs';
import { action, day, executable, file, fixture, pack } from './test-helpers.mjs';

test('T1 unsafe Markdown filenames never become multiline patches or scheme URLs', t => {
  for (const path of ['x)\nINJECTED\n(/target.md', 'https:/attacker.example/target.md', 'new/target.md']) {
    const root = fixture(t); file(join(root, 'docs/operations.md'), '[link](gone/target.md)\n'); file(join(root, 'docs', path), '# Target\n');
    const issues = brokenLinks(root);
    if (path.includes('\n')) { assert.deepEqual(issues, []); continue; }
    const patch = applyLink(root, issues[0], 'r0');
    assert.equal(patch.after.split('\n').length, 2);
    const href = patch.after.match(/\]\(([^)]+)\)/)[1];
    assert.equal(new URL(href, 'https://github.com/Tonours/fleet/docs/').origin, 'https://github.com');
  }
});
test('T1 literal dollar replacement syntax in a label stays unchanged', t => {
  const root = fixture(t); file(join(root, 'docs/operations.md'), '[label $&](gone/target.md)\n'); file(join(root, 'docs/new/target.md'), '# Target');
  assert.equal(applyLink(root, brokenLinks(root)[0], 'r0').after, '[label $&](new/target.md)\n');
});
test('T1 action category must match referenced evidence kind and judgment status is explicit', () => {
  assert.throws(() => validateAnswer({ version: 1, status: 'actions', actions: [action({ category: 'tool_failures' })] }, pack));
  assert.equal(validateAnswer({ version: 1, status: 'insufficient_evidence', actions: [] }, pack).status, 'insufficient_evidence');
  assert.throws(() => validateAnswer({ version: 1, status: 'no_action', actions: [action()] }, pack));
});
test('T1 prior-day surviving tasks cannot execute current-day handlers', { timeout: 15000 }, async t => {
  const root = fixture(t), module = new URL('./durable.mjs', import.meta.url).href, path = join(root, 'child.mjs');
  file(path, `import{runDurable}from${JSON.stringify(module)};await runDurable(${JSON.stringify(root)},'2026-11-05','a',{audit:async()=>{},collect:async()=>{process.send('collect');await new Promise(()=>{});},judge:async()=>{},prepare:async()=>{},publish:async()=>{}});`);
  const child = fork(path, [], { execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'] }); t.after(() => child.kill('SIGKILL'));
  await Promise.race([once(child, 'message'), once(child, 'exit').then(() => { throw Error('helper failed'); })]);
  const exit = once(child, 'exit'); child.kill('SIGKILL'); await exit;
  const seen = [];
  assert.equal((await runDurable(root, day, 'b', Object.fromEntries(['audit', 'collect', 'judge', 'prepare', 'publish'].map(p => [p, () => seen.push(p)])))).status, 'completed');
  assert.deepEqual(seen, ['audit', 'collect', 'judge', 'prepare', 'publish']);
});
test('T1 retained daily report includes metrics after raw evidence expires', async t => {
  const root = fixture(t), hooks = { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }), collect: () => ({ window: {}, report: { total: { calls: 7 }, coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence: [] } }) };
  const report = await runDay({ state: root, mode: 'shadow' }, day, hooks);
  assert.equal(report.metrics.total.calls, 7);
});
test('T1 unrelated prefixed PR is not job-owned', t => {
  const root = fixture(t), row = { headRefName: 'auto/fleet-improve-block', isDraft: false, isCrossRepository: true, headRepositoryOwner: { login: 'someone' }, headRepository: { name: 'fleet' }, url: 'https://github.com/Tonours/fleet/pull/999' };
  const gh = executable(join(root, 'gh'), 'console.log(' + JSON.stringify(JSON.stringify([row])) + ')');
  assert.deepEqual(openDrafts({ repo: root, state: root, gh }), []);
});
test('T1 owned receipts bind same-repository PRs; tracking permits a human-updated head', t => {
  const root = fixture(t), branch = 'auto/fleet-improve-owned', head = 'b'.repeat(40);
  const row = { headRefName: branch, headRefOid: head, isDraft: true, state: 'OPEN', isCrossRepository: false, headRepositoryOwner: { login: 'Tonours' }, headRepository: { name: 'fleet' }, url: 'https://github.com/Tonours/fleet/pull/123' };
  const gh = executable(join(root, 'gh'), 'console.log(' + JSON.stringify(JSON.stringify([row])) + ')');
  const config = { repo: root, state: root, gh };
  assert.deepEqual(openDrafts(config), []);
  file(join(root, 'days', day, 'effects/prepare.result.json'), JSON.stringify({ value: { branch } }));
  assert.equal(openDrafts(config).length, 1);
  assert.equal(lookupPr(config, branch).commit, head);
  assert.throws(() => lookupPr(config, branch, 'a'.repeat(40)), /mismatch/);
  file(gh, '#!' + process.execPath + '\nconsole.log(' + JSON.stringify(JSON.stringify([{ ...row, isCrossRepository: true, headRepositoryOwner: { login: 'attacker' } }])) + ')', 0o700);
  assert.equal(lookupPr(config, branch), undefined);
});
test('T1 lifecycle suppression preserves pending work but invalidates new review evidence and verified results', t => {
  const root = fixture(t), evidence = { id: 'review-1', head: 'a'.repeat(40), kind: 'review_quality', text: 'first' };
  const recommendation = action({ category: 'review_quality', evidence: [evidence.id] });
  let records = registerActions(root, day, [recommendation], 'config', [evidence]), key = Object.keys(records)[0];
  assert.equal(evidenceEligible(evidence, records[key]), false);
  const updated = { ...evidence, head: 'b'.repeat(40) };
  assert.equal(evidenceEligible(updated, records[key]), true);
  records = registerActions(root, '2026-11-07', [recommendation], 'config', [updated]);
  assert.equal(records[key].sourceHead, updated.head); assert.equal(records[key].history.length, 1);
  records[key].state = 'verified'; assert.equal(evidenceEligible(updated, records[key]), false);
  assert.equal(evidenceEligible({ ...updated, text: 'new finding' }, records[key]), true);
  records[key].state = 'prepared'; assert.equal(evidenceEligible({ ...updated, id: 'review-2' }, records[key]), false);
});
test('T1 metrics outlive raw collection at 30 days and expire at 90 days', async t => {
  const root = fixture(t); let evidence = pack.evidence;
  const hooks = { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }), collect: () => ({ window: {}, report: { total: { calls: 7 }, coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence } }), pi: () => ({ version: 1, status: 'actions', actions: [action()], model: null, usage: null }) };
  file(join(root, 'days', '2026-11-04', 'collection.json'), 'PRIVATE_FAILED_REVIEW');
  await runDay({ state: root, mode: 'shadow' }, day, hooks); evidence = [];
  await runDay({ state: root, mode: 'shadow' }, '2026-12-08', hooks);
  assert.equal(readJson(join(root, 'days', day, 'report.json')).metrics.total.calls, 7);
  assert.equal((await import('node:fs')).existsSync(join(root, 'days', '2026-11-04', 'collection.json')), false);
  assert.equal((await import('node:fs')).existsSync(join(root, 'days', day, 'collection.json')), false);
  assert.equal(readJson(join(root, 'days', day, 'effects/judge.result.json')).value.expired, true);
  await runDay({ state: root, mode: 'shadow' }, '2027-02-06', hooks);
  assert.equal((await import('node:fs')).existsSync(join(root, 'days', day, 'report.json')), false);
});
test('T1 pending link preparation resumes on another day without another judge; unknown publication holds it', async t => {
  for (const unresolved of [false, true]) {
    const root = fixture(t), evidence = { id: 'link-real', kind: 'broken_link', target: 'docs/operations.md', context: 'context', replacements: [{ id: 'r0', file: 'docs/target.md' }] };
    const recommendation = action({ category: 'broken_link', target: evidence.target, evidence: [evidence.id], replacementId: 'r0' }); let calls = 0, busy = true;
    const hooks = { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }), collect: () => ({ window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence: [evidence] } }), pi: () => { calls++; return { version: 1, status: 'actions', actions: [recommendation], model: null, usage: null }; }, openDrafts: () => busy ? [{}] : [], prepare: () => ({ key: Object.keys(readJson(join(root, 'actions.json')))[0], branch: 'fixture', commit: 'a'.repeat(40) }), publish: () => ({ url: 'https://github.com/Tonours/fleet/pull/123' }) };
    await runDay({ state: root, mode: 'live' }, day, hooks); busy = false;
    file(join(root, 'days', day, 'effects/create.intent.json'), '{}');
    if (!unresolved) file(join(root, 'days', day, 'effects/create.result.json'), '{}');
    const report = await runDay({ state: root, mode: 'live' }, '2026-11-07', hooks);
    assert.equal(calls, 1);
    assert.equal(report.publicationStatus, unresolved ? 'prior-publication-unknown' : 'prepared');
  }
});
test('T1 malformed document bytes and commented fragments cannot authorize a patch', t => {
  assert.equal(hasFragment('<!--\n# Forged\n-->\n# Real', 'forged'), false);
  const root = fixture(t); file(join(root, 'docs/operations.md'), '<!--\n[x](gone/target.md)\n-->'); file(join(root, 'docs/new/target.md'), '# Target');
  assert.deepEqual(brokenLinks(root), []);
  file(join(root, 'docs/operations.md'), Buffer.from([0xff, 0x0a])); assert.throws(() => brokenLinks(root), /encoding/);
});
test('T1 snapshot mismatch refuses sampled evidence and stale review commits are omitted', t => {
  const root = fixture(t), projects = join(root, '.claude/projects'), path = file(join(projects, 'p/a.jsonl'), JSON.stringify({ type: 'user', timestamp: day + 'T12:00:00Z', uuid: 'u', message: { content: [] } }) + '\n');
  const { manifest } = analyze({ home: root, projects, ...windowFor(day) }); file(path, 'X'.repeat(manifest.files[0].bytes));
  assert.throws(() => sampledTools(projects, manifest, root, windowFor(day)), /source-changed/);
  const head = 'a'.repeat(40), comments = [{ id: 1, pull_request_url: 'https://api.github.com/repos/Tonours/fleet/pulls/3', created_at: day + 'T12:00:00Z', commit_id: 'b'.repeat(40), body: 'PRIVATE_SENTINEL' }, { id: 2, pull_request_url: 'https://api.github.com/repos/Tonours/fleet/pulls/3', created_at: day + 'T12:00:00Z', commit_id: head, body: 'control' }];
  const gh = executable(join(root, 'gh'), `console.log(process.argv[3].includes('comments?')?${JSON.stringify(JSON.stringify(comments))}:${JSON.stringify(JSON.stringify([{ number: 3, head: { sha: head } }]))})`);
  const result = reviewsFor({ gh, repo: root }, windowFor(day)); assert.deepEqual(result.reviews.map(x => x.id), ['review-2']);
});
test('D1 judge receipt survives a crash after registering actions', { timeout: 15000 }, async t => {
  const root = fixture(t), script = join(root, 'gap.mjs'), s = new URL('./state.mjs', import.meta.url).href, d = new URL('./durable.mjs', import.meta.url).href;
  const result = { version: 1, status: 'actions', actions: [action()], model: { id: 'fixture' }, usage: { input: 123 } };
  const data = { window: windowFor(day), report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack };
  file(script, `import{withOwner,writeJson,effectOnce,registerActions,hash}from${JSON.stringify(s)};import{runDurable}from${JSON.stringify(d)};
    const root=${JSON.stringify(root)},day=${JSON.stringify(day)},data=${JSON.stringify(data)},result=${JSON.stringify(result)};await withOwner(root,()=>runDurable(root,day,hash({day,mode:'shadow',rubric:'rubric-1'}),{audit:()=>{},collect:()=>{writeJson(root+'/days/'+day+'/collection.json',data);writeJson(root+'/days/'+day+'/judge-input.json',data.pack);},judge:async()=>{await effectOnce(root+'/days/'+day+'/effects','judge',data.pack,()=>result);registerActions(root,day,result.actions,'fixture',data.pack.evidence);process.send('gap');await new Promise(()=>{});},prepare:()=>{},publish:()=>{}}));`);
  const child = fork(script, [], { execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'] }); t.after(() => child.kill('SIGKILL'));
  await Promise.race([once(child, 'message'), once(child, 'exit').then(() => { throw Error('helper exited early'); })]);
  const exit = once(child, 'exit'); child.kill('SIGKILL'); await exit;
  let calls = 0;
  const report = await runDay({ state: root, mode: 'shadow' }, day, { pi: () => { calls++; throw Error('must not retry'); } });
  assert.deepEqual([report.status, calls, report.model, report.overheadUsage, report.actions.length], ['completed', 0, { id: 'fixture' }, { input: 123 }, 1]);
});
