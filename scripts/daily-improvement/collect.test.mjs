import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { applyLink, brokenLinks, buildPack, collect, hasFragment, repoFile, utf8Prefix, windowFor } from './collect.mjs';
import { day, file, fixture } from './test-helpers.mjs';

test('window is a strict closed UTC day across DST', () => {
  assert.deepEqual(windowFor('2026-10-25'), { from: '2026-10-25T00:00:00Z', to: '2026-10-26T00:00:00.000Z' });
  assert.throws(() => windowFor('2026-02-30')); assert.throws(() => windowFor('yesterday'));
});
test('link oracle repairs one href, permits contained .. and preserves matching anchor', t => {
  const root = fixture(t); file(join(root, 'docs/operations.md'), 'Before [Guide](old/guide.md#hello) after\n');
  file(join(root, 'docs/new/guide.md'), '# Hello\n');
  const [issue] = brokenLinks(root), patch = applyLink(root, issue, 'r0');
  assert.equal(patch.after, 'Before [Guide](new/guide.md#hello) after\n');
  assert.throws(() => applyLink(root, issue, 'invented'));
  assert.equal(repoFile(root, 'docs/a/../new/guide.md'), join(root, 'docs/new/guide.md'));
  assert.throws(() => repoFile(root, 'docs/../../escape.md'));
  assert.throws(() => repoFile(root, join(root, 'docs/new/guide.md')));
  assert.throws(() => repoFile(root, 'docs/back\\slash.md'));
  assert.throws(() => repoFile(root, 'docs/null\0.md'));
  assert.throws(() => repoFile(root, 'docs/file.txt'));
  assert.throws(() => repoFile(root, null));
  file(join(root, 'docs/operations.md'), 'changed'); assert.throws(() => applyLink(root, issue, 'r0'), /stale/);
});
test('no patch for working links, wrong fragments, duplicate links or fenced examples', t => {
  const root = fixture(t); file(join(root, 'docs/new/guide.md'), '# Correct\n');
  for (const text of ['    [x](old/guide.md)', '\t[x](old/guide.md)', '[x\\](old/guide.md)', ' \t[x](old/guide.md)', '\\[x](old/guide.md)', '[x](new/guide.md)', '[x](old/guide.md#wrong)', '[x](old/guide.md) [x](old/guide.md)', '````\n~~~\n[x](old/guide.md)\n```\n']) {
    file(join(root, 'docs/operations.md'), text); assert.deepEqual(brokenLinks(root), []);
  }
  assert.equal(hasFragment('```\n# Forged\n```\n# Actual', 'forged'), false);
  assert.equal(hasFragment('# Hello\n# Hello', 'hello-1'), true);
  assert.equal(hasFragment('# **Complex**', 'complex'), false);
});
test('symlink destinations are refused', t => {
  const root = fixture(t); file(join(root, 'docs/operations.md'), '[x](old/guide.md)');
  const target = file(join(root, 'private.md'), '# Private'); symlinkSync(target, join(root, 'docs/guide.md'));
  assert.throws(() => repoFile(root, 'docs/guide.md'), /unsafe/);
  assert.throws(() => brokenLinks(root), /symlink/);
});
test('model pack excludes owner/unknown paths and raw trace text; reviews stay unverified', () => {
  const secret = 'ACMECOMPANY_PRIVATE_SENTINEL';
  const report = { roles: { owner_other: { calls: 500, text: secret }, unknown: { calls: 2, cwd: secret }, worker: { calls: 3, totalTokens: 50, weightedUnits20: 9, over150kCalls: 0, output_tokens: 2, private: secret } } };
  const value = buildPack(report, { markedErrors: 1, notMarkedErrors: 2 }, [{ id: 'review-1', text: 'é'.repeat(3000) }], [], windowFor(day));
  assert.equal(JSON.stringify(value).includes(secret), false);
  assert.equal(value.evidence[2].label, 'unverified'); assert.equal(value.evidence[2].truncated, true);
  assert.ok(Buffer.byteLength(value.evidence[2].text) <= 2000);
  assert.equal(utf8Prefix('🐱'.repeat(10), 5), '🐱');
});
test('real collector preserves baseline totals but samples only Fleet flags, including controls', t => {
  const home = fixture(t), repo = join(home, 'repo'), projects = join(home, '.claude/projects');
  file(join(repo, 'docs/operations.md'), '# Operations');
  const at = day + 'T12:00:00Z', cwd = home + '/Library/Application Support/fleet/exchange';
  const assistant = (id, place) => ({ type: 'assistant', timestamp: at, sessionId: id, cwd: place, requestId: id, message: { id, model: 'claude-opus-5-5', usage: { input_tokens: 2, cache_creation_input_tokens: 0, cache_read_input_tokens: 3, output_tokens: 1 }, content: [{ type: 'tool_use', id, name: 'Read', input: { file_path: 'ACMECOMPANY_PRIVATE_SENTINEL' } }] } });
  const result = (id, is_error, place = cwd) => ({ type: 'user', uuid: id + '-result', timestamp: at, cwd: place, message: { content: [{ type: 'tool_result', tool_use_id: id, is_error, content: 'ACMECOMPANY_PRIVATE_SENTINEL' }] } });
  file(join(projects, 'p/a.jsonl'), [assistant('error', cwd), result('error', true), assistant('control', cwd), result('control', false), assistant('private', home + '/work/acmecompany'), result('private', true, home + '/work/acmecompany')].map(JSON.stringify).join('\n') + '\n');
  const data = collect({ home, repo, projects }, day);
  assert.equal(data.report.total.calls, 3); assert.equal(data.report.total.totalTokens, 18);
  assert.equal(data.sample.markedErrors, 1); assert.equal(data.sample.notMarkedErrors, 1);
  assert.equal(JSON.stringify(data.pack).includes('ACMECOMPANY_PRIVATE_SENTINEL'), false);
  assert.equal(data.pack.evidence[0].counts.exchange.calls, 2);
});

test('sampler skips null and non-object JSON records while retaining valid Fleet tool flags', t => {
  const home = fixture(t), repo = join(home, 'repo'), projects = join(home, '.claude/projects');
  file(join(repo, 'docs/operations.md'), '# Operations');
  const timestamp = day + 'T12:00:00Z', cwd = home + '/Library/Application Support/fleet/exchange';
  const rows = [null, false, 0, 'PRIVATE_NONOBJECT_RECORD', [],
    { type: 'assistant', timestamp, sessionId: 's', cwd, requestId: 'r', message: { id: 'm', model: 'claude-opus-5-5', usage: { input_tokens: 1, cache_creation_input_tokens: 0, cache_read_input_tokens: 0, output_tokens: 0 }, content: [{ type: 'tool_use', id: 'tool', name: 'Read', input: {} }] } },
    { type: 'user', timestamp, uuid: 'u', cwd, message: { content: [{ type: 'tool_result', tool_use_id: 'tool', is_error: true, content: 'PRIVATE_RESULT' }] } },
  ];
  file(join(projects, 'p/a.jsonl'), rows.map(JSON.stringify).join('\n') + '\n');
  const value = collect({ home, repo, projects }, day);
  assert.equal(value.report.total.calls, 1); assert.equal(value.sample.skipped, 5);
  assert.equal(value.sample.readCalls, 1); assert.equal(value.sample.markedErrors, 1);
  assert.ok(!JSON.stringify(value.pack).includes('PRIVATE_'));
});
test('D2 only simple paragraphs and real headings qualify, not nested code or HTML', t => {
  const root = fixture(t); file(join(root, 'docs/new/guide.md'), '# Correct\n');
  const examples = ['>     [x](old/guide.md)', '> ```\n> [x](old/guide.md)\n> ```', '- ```\n  [x](old/guide.md)\n  ```', '- ```\n  example\n  ```\n\n```\n\n[x](old/guide.md)\n```', '<pre>\n\n[x](old/guide.md)\n</pre>', '`a\n[x](old/guide.md)\nb`', '-     [x](old/guide.md)'];
  for (const text of examples) { file(join(root, 'docs/operations.md'), text); assert.deepEqual(brokenLinks(root), [], text); }
  assert.equal(hasFragment('- ```\n  # Forged\n  ```', 'forged'), false);
  assert.equal(hasFragment('`a\n# Forged\nb`', 'forged'), false);
  for (const text of ['See [x](old/guide.md).', '- [x](old/guide.md)']) { file(join(root, 'docs/operations.md'), text); assert.equal(brokenLinks(root).length, 1); }
  let eligible = 0;
  for (const path of ['docs/operations.md', 'docs/threads.md', 'docs/agents.md', 'skills/fleet/references/output.md']) {
    file(join(root, path), readFileSync(new URL('../../' + path, import.meta.url), 'utf8') + '\n\nSee [x](old/guide.md).\n');
    eligible += Number(brokenLinks(root).some(issue => issue.path === path && issue.href === 'old/guide.md'));
  }
  assert.ok(eligible > 0, 'the conservative oracle must still qualify ordinary paragraphs in the actual allowlist');
});
test('bare CR cannot hide code blocks; LF and CRLF keep exact href edits', t => {
  const root = fixture(t); file(join(root, 'docs/new/guide.md'), '# Correct\n');
  for (const text of ['Intro\r\r    [x](old/guide.md)\n', 'Intro\r\r\t[x](old/guide.md)\n', 'Intro\r\r>     [x](old/guide.md)\n']) {
    file(join(root, 'docs/operations.md'), text);
    assert.deepEqual(brokenLinks(root), [], 'bare CR must refuse the source before qualification');
  }
  for (const newline of ['\n', '\r\n']) {
    const text = ['Intro', '', 'See [x](old/guide.md).', ''].join(newline);
    file(join(root, 'docs/operations.md'), text);
    const issues = brokenLinks(root); assert.equal(issues.length, 1);
    assert.equal(applyLink(root, issues[0], 'r0').after, text.replace('old/guide.md', 'new/guide.md'));
    assert.equal(hasFragment('# Correct' + newline, 'correct'), true);
  }
  assert.equal(hasFragment('# Correct\rOther text\n', 'correct'), false);
  assert.equal(hasFragment('# Correct\n\nOther\rtext\n', 'correct'), false);
  assert.equal(hasFragment('# One\r# Forged\n', 'one--forged'), false);
});
