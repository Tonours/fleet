import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { brokenLinks } from './collect.mjs';
import { prepareLink } from './prepare.mjs';
import { runDay } from './run.mjs';
import { privateDir, readJson, registerActions, writeJson } from './state.mjs';
import { action, day, fixture, file, pack } from './test-helpers.mjs';

test('real Git preparation preserves LF/CRLF and still refuses genuine trailing whitespace', async t => {
  for (const ending of ['\n', '\r\n', '  \r\n']) {
    const root = fixture(t), repo = privateDir(join(root, 'repo'));
    const git = args => { const r = spawnSync('/usr/bin/git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }); assert.equal(r.status, 0, r.stderr); return r.stdout.trim(); };
    git(['init', '--quiet']); git(['config', 'user.name', 'Fixture']); git(['config', 'user.email', 'fixture@example.invalid']);
    git(['config', 'core.autocrlf', 'false']); git(['config', 'core.whitespace', 'blank-at-eol,blank-at-eof,space-before-tab']);
    file(join(repo, 'docs/operations.md'), 'See [Guide](gone/guide.md).' + ending); file(join(repo, 'docs/new/guide.md'), '# Guide\n');
    git(['add', '.']); git(['commit', '--quiet', '-m', 'fixture']); const base = git(['rev-parse', 'HEAD']);
    const links = brokenLinks(repo), recommendation = action({ category: 'broken_link', target: links[0].path, evidence: [links[0].id], replacementId: 'r0' });
    const prepared = prepareLink({ state: root, repo, git: '/usr/bin/git', gh: join(root, 'unused-gh') }, privateDir(join(root, 'days', day)), day, base, { links }, recommendation);
    if (ending.startsWith(' ')) { await assert.rejects(prepared, /command-unavailable/); continue; }
    const result = await prepared;
    assert.equal(readFileSync(join(result.dir, 'docs/operations.md'), 'utf8'), 'See [Guide](new/guide.md).' + ending);
  }
});

test('a claimed judge with expired or empty input stays unknown even when no evidence is eligible', async t => {
  const root = fixture(t), config = { state: root, mode: 'shadow' }; let calls = 0;
  const adapters = { repository: () => 'a'.repeat(40), reviews: () => ({ reviews: [], coverage: 'fixture' }),
    collect: () => ({ window: {}, report: { coverage: { status: 'fixture' } }, sample: {}, links: [], pack }),
    pi: () => { calls++; throw Error('lost response'); },
  };
  assert.equal((await runDay(config, day, adapters)).status, 'unknown');
  const dir = join(root, 'days', day), intent = readJson(join(dir, 'effects/judge.intent.json'));
  registerActions(root, '2026-11-07', [action()], 'fixture', pack.evidence);
  assert.equal((await runDay(config, '2026-12-08', adapters)).status, 'completed');
  assert.equal(existsSync(join(dir, 'judge-input.json')), false);
  assert.equal((await runDay(config, day, adapters)).status, 'unknown');
  assert.equal(existsSync(join(dir, 'judge-input.json')), false);
  writeJson(join(dir, 'judge-input.json'), { ...pack, evidence: [] });
  assert.equal((await runDay(config, day, adapters)).status, 'unknown');
  assert.equal(calls, 1); assert.deepEqual(readJson(join(dir, 'effects/judge.intent.json')), intent);
  assert.equal(existsSync(join(dir, 'effects/judge.result.json')), false);
  assert.equal(existsSync(join(dir, 'report.json')), false);
});
