import assert from 'node:assert/strict';
import { test } from 'node:test';
import { existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { isUtf8 } from 'node:buffer';
import { sha256 } from './compression-fixtures.mjs';
import { recover, saveRaw } from './compress-output.mjs';
import { readDiagnostic, recoveryPage, selectView, MAX_VISIBLE_BYTES, MIN_INPUT_BYTES, NOTICE } from './caveman-read.mjs';

function fixture(t, behavior = 'compressed') {
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'fleet-cave-read-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const binary = join(root, 'engine');
  const code = `#!${process.execPath}\nconst fs=require('node:fs');const input=fs.readFileSync(0);fs.writeFileSync('${root}/called','yes');
${behavior === 'replace' ? `fs.writeFileSync('${root}/input','REPLACED');` : ''}
${behavior === 'timeout' ? 'setInterval(()=>{},1000);' : `
const output=${behavior === 'noop' ? 'input' : behavior === 'nearbound' ? 'Buffer.alloc(3500,65)' : behavior === 'grow' ? 'Buffer.alloc(input.length+1,65)' : behavior === 'overflow' ? 'Buffer.alloc(8*1024*1024+1,65)' : behavior === 'binary' ? 'Buffer.from([255])' : 'Buffer.from("INFO id=17 retry=false ms=481\\n")'};
process.stdout.write(output);const report={content_type:'log',tokens_before:100,tokens_after:${behavior === 'contradict' ? '101' : '5'},recovery_handle:${behavior === 'nohandle' ? 'null' : "'ccr_test'"},lossless_to_model:false${behavior === 'budget' ? ",error:'cave_ccr_budget_exceeded'" : ''}};
process.stderr.write(${behavior === 'multiline' ? "'noise\\n'+" : ''}JSON.stringify(report)+'\\n');`}`;
  writeFileSync(binary, code, { mode: 0o700 });
  const input = join(root, 'input'); writeFileSync(input, 'INFO stable heartbeat\n'.repeat(1000));
  const config = { state: join(root, 'state'), node: process.execPath, script: join(root, 'caveman-read.mjs'), engine: { path: binary, sha256: sha256(code) } };
  Object.defineProperty(config, 'rtk', { get() { throw new Error('RTK must never be read'); } });
  return { root, input, config };
}

test('small text is exact without Engine, state creation or recovery header', t => {
  const f = fixture(t); writeFileSync(f.input, 'small\n');
  const r = readDiagnostic({ ...f, kind: 'log' });
  assert.equal(r.status, 'raw'); assert.equal(r.output.toString(), 'small\n');
  assert.equal(existsSync(join(f.root, 'called')), false); assert.equal(existsSync(f.config.state), false);
});

test('selected view includes notice and raw recovery, with separate ephemeral CCR', t => {
  const f = fixture(t); const original = readFileSync(f.input);
  const r = readDiagnostic({ ...f, kind: 'log' });
  assert.equal(r.status, 'compressed'); assert.ok(r.output.toString().startsWith(NOTICE));
  assert.ok(r.output.length <= MAX_VISIBLE_BYTES); assert.equal(r.rawBytes, original.length);
  assert.deepEqual(recover(f.config.state, r.id), original);
  assert.deepEqual(readdirSync(join(f.config.state, 'temporary')), []);
});

for (const behavior of ['noop', 'nearbound', 'grow', 'overflow', 'binary', 'multiline', 'contradict', 'nohandle', 'budget', 'timeout']) test(`${behavior}: refuses large unusable view without persisting raw`, t => {
  const f = fixture(t, behavior); const r = readDiagnostic({ ...f, kind: 'log', timeoutMs: 80 });
  assert.equal(r.status, 'refused'); assert.equal(r.output.length, 0);
  assert.equal(existsSync(join(f.config.state, 'raw')), false);
  assert.deepEqual(readdirSync(join(f.config.state, 'temporary')), []);
});

test('captured snapshot survives source replacement during Engine execution', t => {
  const f = fixture(t, 'replace'); const original = readFileSync(f.input);
  const r = readDiagnostic({ ...f, kind: 'log' });
  assert.equal(r.id, sha256(original)); assert.equal(readFileSync(f.input, 'utf8'), 'REPLACED');
  assert.deepEqual(recover(f.config.state, r.id), original);
});

test('input and consumer boundaries reject unsafe or unhelpful input before Engine', t => {
  const f = fixture(t);
  for (const bytes of [Buffer.from([255, 254]), Buffer.from([0]), Buffer.alloc(MAX_VISIBLE_BYTES + 1, 65), Buffer.alloc(MIN_INPUT_BYTES - 1, 65), Buffer.from('\n'.repeat(1000)), Buffer.alloc(8 * 1024 * 1024 + 1, 65)]) {
    writeFileSync(f.input, bytes); const r = readDiagnostic({ ...f, kind: 'log' });
    assert.equal(r.status, 'refused'); assert.equal(r.output.length, 0);
  }
  writeFileSync(f.input, Buffer.alloc(MIN_INPUT_BYTES, 65));
  assert.equal(readDiagnostic({ ...f, kind: 'json' }).status, 'refused');
  assert.equal(existsSync(join(f.root, 'called')), false);
});

test('view byte and line bounds include the complete visible view', () => {
  assert.equal(selectView(20_000, Buffer.alloc(MAX_VISIBLE_BYTES, 65)), true);
  assert.equal(selectView(20_000, Buffer.alloc(MAX_VISIBLE_BYTES + 1, 65)), false);
  assert.equal(selectView(20_000, Buffer.from('\n'.repeat(1000))), false);
});

test('full budget, live lock and stale lock refuse without changing saved originals', t => {
  const f = fixture(t); const old = Buffer.from('KEEP'); saveRaw(f.config.state, old);
  const r = readDiagnostic({ ...f, kind: 'log', rawBudget: 4 });
  assert.equal(r.status, 'refused'); assert.deepEqual(recover(f.config.state, sha256(old)), old);
  writeFileSync(join(f.config.state, 'raw.lock'), 'live-or-stale');
  for (let i = 0; i < 2; i++) assert.equal(readDiagnostic({ ...f, kind: 'log' }).status, 'refused');
  assert.equal(readFileSync(join(f.config.state, 'raw.lock'), 'utf8'), 'live-or-stale');
});

test('paged Unicode recovery preserves byte boundaries and reconstructs the original', t => {
  const f = fixture(t); const bytes = Buffer.from(('漢🙂é\n').repeat(1000));
  const id = saveRaw(f.config.state, bytes); const chunks = []; let offset = 0;
  do {
    const p = recoveryPage(f.config, id, offset); chunks.push(p.output);
    assert.ok(p.output.length <= MAX_VISIBLE_BYTES); assert.ok(p.output.toString().split('\n').length <= 1000);
    assert.equal(isUtf8(p.output), true); assert.ok(p.nextOffset === null || p.nextOffset > offset);
    offset = p.nextOffset;
  } while (offset !== null);
  assert.deepEqual(Buffer.concat(chunks), bytes);
  assert.throws(() => recoveryPage(f.config, id, 1), /offset/);
  assert.throws(() => recoveryPage(f.config, id, -1), /offset/);
  assert.throws(() => recoveryPage(f.config, id, bytes.length + 1), /offset/);
  assert.throws(() => recoveryPage(f.config, '../../x', 0));
  writeFileSync(join(f.config.state, 'raw', `${id}.raw`), 'changed'); assert.throws(() => recoveryPage(f.config, id, 0), /digest/);
});

test('newline-heavy recovery pages advance without crossing the consumer line cap', t => {
  const f = fixture(t); const bytes = Buffer.from('\n'.repeat(5000));
  const id = saveRaw(f.config.state, bytes); const chunks = []; let offset = 0;
  do {
    const p = recoveryPage(f.config, id, offset); chunks.push(p.output);
    assert.ok(p.output.toString().split('\n').length <= 1000);
    assert.ok(p.nextOffset === null || p.nextOffset > offset); offset = p.nextOffset;
  } while (offset !== null);
  assert.deepEqual(Buffer.concat(chunks), bytes);
});

test('empty input and exact legacy binary storage remain recoverable', t => {
  const f = fixture(t); writeFileSync(f.input, '');
  assert.equal(readDiagnostic({ ...f, kind: 'json' }).status, 'raw');
  for (const bytes of [Buffer.alloc(0), Buffer.from([255, 254]), Buffer.from('é🙂')]) {
    const id = saveRaw(f.config.state, bytes); assert.deepEqual(recover(f.config.state, id), bytes);
  }
  for (const bytes of [Buffer.from([255]), Buffer.from([0])]) assert.throws(() => recoveryPage(f.config, saveRaw(f.config.state, bytes)), /binary/);
  assert.throws(() => saveRaw(f.config.state, 'not bytes'), /input/);
  assert.throws(() => saveRaw(f.config.state, Buffer.alloc(8 * 1024 * 1024 + 1)), /limit/);
});

test('CLI exit contract and total stdout/stderr bounds hold for raw, compressed, page and refusals', t => {
  const f = fixture(t);
  for (const name of ['caveman-read.mjs', 'compress-output.mjs', 'compression-fixtures.mjs']) writeFileSync(join(f.root, name), readFileSync(new URL(name, import.meta.url)));
  writeFileSync(join(f.root, 'compression-config.json'), JSON.stringify(f.config));
  const call = args => {
    const r = spawnSync(process.execPath, [join(f.root, 'caveman-read.mjs'), ...args]);
    assert.ok(r.stdout.length <= 3500); assert.ok(r.stderr.length <= 480);
    assert.equal(r.stderr.toString().trim().split('\n').length, 1);
    return { ...r, meta: JSON.parse(r.stderr) };
  };
  let r = call(['--input', f.input, '--kind', 'log']); assert.equal(r.status, 0); assert.equal(r.meta.status, 'compressed');
  r = call(['recover', r.meta.id]); assert.equal(r.status, 0); assert.equal(r.meta.status, 'page'); assert.ok(r.meta.nextOffset > 0);
  writeFileSync(f.input, 'small'); r = call(['--input', f.input, '--kind', 'log']); assert.equal(r.status, 0); assert.equal(r.stdout.toString(), 'small');
  writeFileSync(f.input, Buffer.from([255])); r = call(['--input', f.input, '--kind', 'log']); assert.equal(r.status, 1); assert.equal(r.stdout.length, 0);
  r = call(['--input', f.input, '--kind', 'test']); assert.equal(r.status, 2); assert.equal(r.stdout.length, 0);
  r = call(['recover', '0'.repeat(64), '--offset', '1e3']); assert.equal(r.status, 2); assert.equal(r.stdout.length, 0);
});

test('valid large JSON reaches only the pinned Engine json filter', t => {
  const f = fixture(t); writeFileSync(f.input, JSON.stringify({ payload: 'a'.repeat(MIN_INPUT_BYTES), enabled: false }));
  const r = readDiagnostic({ ...f, kind: 'json' }); assert.equal(r.status, 'compressed');
  assert.deepEqual(recover(f.config.state, r.id), readFileSync(f.input));
});

test('printed recovery sanitizes Node preloads before the interpreter starts', t => {
  const f = fixture(t);
  for (const name of ['caveman-read.mjs', 'compress-output.mjs', 'compression-fixtures.mjs']) writeFileSync(join(f.root, name), readFileSync(new URL(name, import.meta.url)));
  writeFileSync(join(f.root, 'compression-config.json'), JSON.stringify(f.config));
  const view = readDiagnostic({ ...f, kind: 'log' });
  const line = view.output.toString().split('\n').find(s => s.startsWith('[Original recovery: '));
  const command = line.slice('[Original recovery: '.length, -1);
  const preload = join(f.root, 'preload.cjs'); const marker = join(f.root, 'preloaded');
  writeFileSync(preload, `require('node:fs').writeFileSync(${JSON.stringify(marker)},'executed');`);
  const coverage = join(f.root, 'coverage');
  const r = spawnSync('/bin/sh', ['-c', command], { env: { ...process.env, NODE_OPTIONS: `--require=${preload}`, NODE_PATH: '/untrusted', NODE_DEBUG: 'esm', NODE_V8_COVERAGE: coverage } });
  assert.equal(r.status, 0); assert.deepEqual(r.stdout, recoveryPage(f.config, view.id).output);
  assert.equal(existsSync(marker), false);
  assert.ok(r.stderr.length <= 480); assert.equal(r.stderr.toString().trim().split('\n').length, 1); assert.equal(existsSync(coverage), false);
});
