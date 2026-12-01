import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { brokenLinks, buildPack, collect } from './collect.mjs';
import { git } from './commands.mjs';
import { ensureRepository, prepareLink } from './prepare.mjs';
import { runDay } from './run.mjs';
import { hash, privateDir, readJson, registerActions, writeJson } from './state.mjs';
import { action, day, executable, file, fixture } from './test-helpers.mjs';

test('optional link-oracle refusal remains visible without blocking bounded usage/review collection', async t => {
  for (const bytes of [Buffer.from([255]), 'x'.repeat(128 * 1024 + 1)]) {
    const root = fixture(t), projects = privateDir(join(root, '.claude/projects')), repo = privateDir(join(root, 'repo'));
    file(join(repo, 'docs/operations.md'), bytes);
    const reviews = [{ id: 'review-1', head: 'a'.repeat(40), text: 'Unverified finding' }]; let calls = 0;
    const report = await runDay({ state: root, home: root, projects, repo, mode: 'shadow' }, day, {
      repository: () => 'a'.repeat(40), reviews: () => ({ reviews, coverage: 'fixture' }), collect,
      pi: (_config, pack) => { calls++; assert.equal(pack.linkCoverage, 'unavailable'); assert.ok(!pack.evidence.some(e => e.kind === 'broken_link')); return { version: 1, status: 'insufficient_evidence', actions: [], model: null, usage: null }; },
    });
    assert.equal(report.status, 'completed'); assert.equal(calls, 1); assert.equal(report.coverage.links, 'unavailable');
  }
});

test('a bounded 20000-file manifest is hashed rather than persisted in collection artifacts', async t => {
  const root = fixture(t), manifest = { files: Array.from({ length: 20000 }, (_, i) => ({ relative: 'p/PRIVATE_MANIFEST_PATH_' + 'x'.repeat(128) + '/' + i + '.jsonl', bytes: 0, initialBytes: 0, tailBytesExcluded: 0, sha256: 'a'.repeat(64) })) };
  assert.ok(Buffer.byteLength(JSON.stringify(manifest)) > 4 * 1024 ** 2);
  const report = await runDay({ state: root, mode: 'shadow' }, day, {
    repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }),
    collect: () => ({ manifest, reviews: ['PRIVATE_UNUSED_REVIEW'], window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence: [] } }),
  });
  assert.equal(report.status, 'completed'); assert.equal(report.manifestHash, hash(manifest));
  const bytes = readFileSync(join(root, 'days', day, 'collection.json'), 'utf8');
  assert.ok(bytes.length < 4096); assert.ok(!/PRIVATE_MANIFEST_PATH|PRIVATE_UNUSED_REVIEW/.test(bytes));
});

function repositoryFixture(t) {
  const root = fixture(t), counter = join(root, 'clone-count.json'); writeJson(counter, { calls: 0 });
  const git = executable(join(root, 'git'), `const fs=require('fs'),a=process.argv.slice(2),p=${JSON.stringify(counter)};if(a.includes('clone')){const x=JSON.parse(fs.readFileSync(p));x.calls++;fs.writeFileSync(p,JSON.stringify(x));fs.mkdirSync(a.at(-1),{recursive:true,mode:0o700});if(x.calls===1)process.exit(1);}else if(a.includes('config'))console.log('https://github.com/Tonours/fleet.git');else if(a.includes('rev-parse'))console.log('a'.repeat(40));`);
  return { config: { state: root, repo: join(root, 'repo'), git, gh: join(root, 'unused-gh') }, counter, root };
}

test('an interrupted first clone never publishes a partial analysis repository and a later clone succeeds', t => {
  const { config, counter, root } = repositoryFixture(t);
  assert.throws(() => ensureRepository(config), /command-unavailable/);
  assert.equal(existsSync(config.repo), false);
  assert.equal(ensureRepository(config), 'a'.repeat(40)); assert.equal(readJson(counter).calls, 2);
  assert.deepEqual(readJson(join(root, 'repository.json')), { repository: 'Tonours/fleet', path: config.repo });
});

test('a completed clone promotion resumes from its owned receipt; foreign and symlinked staging paths refuse', t => {
  for (const mode of ['owned', 'foreign', 'symlink', 'missing', 'promoted']) {
    const { config, root, counter } = repositoryFixture(t), staged = join(root, mode === 'foreign' ? 'foreign' : '.clone-fixture');
    const victim = privateDir(join(root, 'victim')); file(join(victim, 'sentinel'), 'unchanged');
    if (mode === 'symlink') symlinkSync(victim, staged);
    else if (mode === 'promoted') privateDir(config.repo);
    else if (mode !== 'missing') privateDir(staged);
    writeJson(join(root, 'repository.json'), { repository: 'Tonours/fleet', path: config.repo, staged });
    if (mode === 'owned' || mode === 'promoted') { assert.equal(ensureRepository(config), 'a'.repeat(40)); assert.equal(existsSync(staged), false); }
    else { assert.throws(() => ensureRepository(config)); assert.equal(existsSync(config.repo), false); }
    assert.equal(readJson(counter).calls, 0); assert.equal(readFileSync(join(victim, 'sentinel'), 'utf8'), 'unchanged');
  }
});

test('Git credential helper quotes spaces, apostrophes and shell metacharacters in the pinned gh path', t => {
  const root = fixture(t), marker = join(root, 'called.json');
  const gh = executable(join(root, "gh 'quoted'; touch injected; #"), `require('fs').writeFileSync(${JSON.stringify(marker)},JSON.stringify(process.argv.slice(2)));console.log('username=fixture\\npassword=fixture');`);
  const wrapper = executable(join(root, 'git'), `const r=require('child_process').spawnSync('/usr/bin/git',process.argv.slice(2),{input:'protocol=https\\nhost=example.invalid\\n\\n',env:{...process.env,HOME:${JSON.stringify(root)},GIT_CONFIG_NOSYSTEM:'1'},encoding:'utf8'});process.stdout.write(r.stdout);process.stderr.write(r.stderr);process.exit(r.status??1);`);
  const result = git({ git: wrapper, gh, repo: root }, ['credential', 'fill']);
  assert.match(result, /username=fixture/); assert.deepEqual(readJson(marker), ['auth', 'git-credential', 'get']);
  assert.equal(existsSync(join(root, 'injected')), false);
});

test('dirty and locked managed clones preserve data while metrics/review analysis proceeds without Git patches', async t => {
  for (const state of ['dirty', 'locked', 'foreign']) {
    const root = fixture(t), repo = privateDir(join(root, 'repo')), projects = privateDir(join(root, '.claude/projects')), log = join(root, 'git-calls.jsonl');
    const sentinel = file(join(repo, 'docs/operations.md'), 'PRIVATE_UNFINISHED_CHECKOUT');
    if (state === 'locked') file(join(repo, '.git/index.lock'), 'PRIVATE_LOCK');
    writeJson(join(root, 'repository.json'), { repository: 'Tonours/fleet', path: repo });
    const git = executable(join(root, 'git'), `const fs=require('fs'),a=process.argv.slice(2);fs.appendFileSync(${JSON.stringify(log)},JSON.stringify(a)+'\\n');if(a.includes('config'))console.log(${JSON.stringify(state === 'foreign' ? 'https://github.com/attacker/fleet.git' : 'https://github.com/Tonours/fleet.git')});else if(a.includes('status'))console.log(' M docs/operations.md');else process.exit(1);`);
    let calls = 0;
    const report = await runDay({ state: root, home: root, repo, projects, git, gh: join(root, 'unused-gh'), mode: 'live' }, day, {
      reviews: () => ({ reviews: [{ id: 'review-1', head: 'a'.repeat(40), text: 'Unverified finding' }], coverage: 'fixture' }), collect,
      pi: (_config, pack) => { calls++; assert.equal(pack.linkCoverage, 'repository-unavailable'); assert.ok(!pack.evidence.some(e => e.kind === 'broken_link')); return { version: 1, status: 'insufficient_evidence', actions: [], model: null, usage: null }; },
      openDrafts: () => { throw Error('must not publish'); },
    });
    assert.equal(report.status, state === 'foreign' ? 'blocked' : 'completed');
    assert.equal(calls, state === 'foreign' ? 0 : 1);
    if (state !== 'foreign') { assert.equal(report.coverage.repository, state + '-analysis-repository'); assert.equal(report.publicationStatus, 'repository-unavailable'); }
    assert.equal(readFileSync(sentinel, 'utf8'), 'PRIVATE_UNFINISHED_CHECKOUT');
    if (state === 'locked') assert.equal(readFileSync(join(repo, '.git/index.lock'), 'utf8'), 'PRIVATE_LOCK');
    const argv = readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse);
    assert.ok(!argv.some(a => ['reset', 'clean', 'checkout', 'fetch'].some(x => a.includes(x))));
  }
});

test('a full revision history gates before another model call and preserves all retained proof', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' };
  const recommendation = action({ category: 'review_quality', evidence: ['review-1'] });
  let records;
  for (let i = 0; i <= 100; i++) records = registerActions(root, day, [recommendation], 'fixture', [{ kind: 'review_quality', id: 'review-1', head: i.toString(16).padStart(40, '0') }]);
  const key = Object.keys(records)[0], before = readFileSync(join(root, 'actions.json'), 'utf8');
  assert.equal(records[key].history.length, 100);
  const intent = file(join(root, 'days', '2026-11-05', 'effects/create.intent.json'), 'PRIVATE_UNCERTAIN_EFFECT');
  // A crash before claiming a paid call may leave an old input; it must be gated again.
  writeJson(join(root, 'days', day, 'judge-input.json'), { version: 1, evidence: [{ id: 'review-1', kind: 'review_quality', head: 'f'.repeat(40) }] });
  let calls = 0;
  const report = await runDay(config, day, {
    repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }),
    collect: () => ({ window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack: { version: 1, evidence: [{ id: 'review-1', kind: 'review_quality', head: 'f'.repeat(40) }] } }),
    pi: () => { calls++; return { version: 1, status: 'actions', actions: [recommendation], model: null, usage: null }; },
  });
  assert.equal(report.status, 'completed'); assert.equal(calls, 0); assert.equal(report.actionStates[0].historyFull, true);
  assert.equal(readFileSync(join(root, 'actions.json'), 'utf8'), before);
  assert.equal(readFileSync(intent, 'utf8'), 'PRIVATE_UNCERTAIN_EFFECT');
});

test('interrupted worktree creation stays unknown that day and a pending link resumes next day without another judge', async t => {
  const root = fixture(t), repo = privateDir(join(root, 'repo')), log = join(root, 'git.jsonl'), counter = join(root, 'attempts.json');
  const original = '[Guide](gone/guide.md)\n'; file(join(repo, 'docs/operations.md'), original); file(join(repo, 'docs/new/guide.md'), '# Guide\n'); writeJson(counter, { attempts: 0 });
  const git = executable(join(root, 'git'), `const fs=require('fs'),a=process.argv.slice(2);fs.appendFileSync(${JSON.stringify(log)},JSON.stringify(a)+'\\n');if(a.includes('worktree')){const at=a.indexOf('worktree'),dir=a[at+4],p=${JSON.stringify(counter)},state=JSON.parse(fs.readFileSync(p));state.attempts++;fs.writeFileSync(p,JSON.stringify(state));fs.mkdirSync(dir+'/docs',{recursive:true,mode:0o700});if(state.attempts===1){fs.writeFileSync(dir+'/partial','PRIVATE_PARTIAL');process.exit(1);}}else if(a.includes('--name-only'))console.log('docs/operations.md');else if(a.includes('show'))process.stdout.write(${JSON.stringify(original)});else if(a.includes('rev-parse'))console.log('b'.repeat(40));`);
  const config = { state: root, repo, git, gh: join(root, 'unused-gh'), mode: 'live' }; let calls = 0;
  const adapters = { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }),
    collect: () => { const links = brokenLinks(repo); return { window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links, pack: buildPack({ roles: {} }, {}, [], links, {}) }; },
    pi: (_config, pack) => { calls++; const e = pack.evidence[0]; return { version: 1, status: 'actions', actions: [action({ category: 'broken_link', target: e.target, evidence: [e.id], replacementId: 'r0' })], model: null, usage: null }; },
    openDrafts: () => [], prepare: prepareLink, publish: (_config, _dir, prepared) => ({ url: 'https://github.com/Tonours/fleet/pull/123', state: 'OPEN', branch: prepared.branch, commit: prepared.commit }),
  };
  assert.equal((await runDay(config, day, adapters)).status, 'unknown');
  const first = readFileSync(log, 'utf8');
  assert.equal((await runDay(config, day, adapters)).status, 'unknown');
  assert.equal(readFileSync(log, 'utf8'), first); assert.equal(readJson(counter).attempts, 1);
  const next = await runDay(config, '2026-11-07', adapters);
  assert.equal(next.status, 'completed'); assert.equal(next.publicationStatus, 'prepared');
  assert.equal(calls, 1); assert.equal(readJson(counter).attempts, 2);
  const adds = readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse).filter(a => a.includes('worktree'));
  const firstDir = adds[0][adds[0].indexOf('worktree') + 4];
  assert.equal(readFileSync(join(firstDir, 'partial'), 'utf8'), 'PRIVATE_PARTIAL');
  assert.notEqual(adds[0][adds[0].indexOf('worktree') + 3], adds[1][adds[1].indexOf('worktree') + 3]);
  assert.ok(!readFileSync(log, 'utf8').includes('remove'));
});
