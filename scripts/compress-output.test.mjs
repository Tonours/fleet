import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chmodSync, mkdtempSync, writeFileSync, readFileSync, realpathSync, mkdirSync, symlinkSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compressFile, filterEnv, readRegular, recover, privateDir, shellQuote, baseEnv } from './compress-output.mjs';
import { execFileSync } from 'node:child_process';
import { fixtureManifest, sha256 } from './compression-fixtures.mjs';

function setup(t, behavior = 'compress') {
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'fleet-compression-test-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const program = join(root, 'filter');
  const code = `#!${process.execPath}\nimport fs from 'node:fs';
const args=process.argv.slice(2);const stdin=fs.readFileSync(0);const input=args[0]==='compress'||args[0]==='pipe'?stdin:fs.readFileSync(args[1]);
fs.writeFileSync('${root}/argv.json',JSON.stringify({args,env:process.env,cwd:process.cwd()}));
${behavior === 'timeout' ? 'setInterval(()=>{},1000);' : behavior === 'fail' ? 'process.exit(9);' : `const output=${behavior === 'noop' ? 'input' : 'Buffer.from("COMPRESSED\\n")'};process.stdout.write(output);
if(args[0]==='compress')process.stderr.write(JSON.stringify({content_type:'log',method:'fixture',tokens_before:100,tokens_after:5,recovery_handle:'ccr_fake',ratio:0.95,lossless_to_model:false${behavior === 'degraded' ? ",error:'cave_ccr_budget_exceeded'" : ''}})+'\\n');`}`;
  writeFileSync(program, code, { mode: 0o700 });
  const input = join(root, 'input'); writeFileSync(input, 'INFO token=0123 retry=false\n');
  const config = { state: join(root, 'state'), node: process.execPath, script: fileURLToPath(new URL('./compress-output.mjs', import.meta.url)), rtk: { path: program, sha256: sha256(code), version: '1.0.1' }, engine: { path: program, sha256: sha256(code) } };
  return { root, input, config };
}

test('fixture and oracle hashes remain frozen', () => {
  assert.deepEqual(fixtureManifest(), JSON.parse(readFileSync(new URL('./compression-fixtures.json', import.meta.url))));
});

for (const mode of ['rtk', 'caveman', 'both']) test(`${mode}: recovery returns original rather than filtered intermediate`, t => {
  const f = setup(t); const original = readFileSync(f.input);
  const r = compressFile({ ...f, mode, kind: 'log' });
  assert.equal(r.status, 'ok'); assert.equal(r.output.toString(), 'COMPRESSED\n');
  assert.deepEqual(recover(f.config.state, r.id), original);
  assert.ok(r.visible.toString().includes(f.config.script));
  assert.equal(r.visible.length, r.visibleBytes);
  assert.equal(r.rawBytes, original.length);
});

test('RTK subprocess uses real filters and a complete isolated environment clamp', t => {
  const f = setup(t); compressFile({ ...f, mode: 'rtk', kind: 'log' });
  const { args, env, cwd } = JSON.parse(readFileSync(join(f.root, 'argv.json')));
  assert.equal(args[0], 'log'); assert.ok(!args.includes('proxy'));
  assert.equal(env.RTK_RECALL, '0'); assert.equal(env.RTK_TEE, '0');
  assert.equal(env.RTK_SUPPRESS_HOOK_WARNING, '1'); assert.equal(env.RTK_ONRAMP_DISABLED, '1');
  assert.equal(env.RTK_TELEMETRY_DISABLED, '1'); assert.ok(env.RTK_DB_PATH.startsWith(f.config.state));
  assert.ok(env.RTK_RECALL_DB.startsWith(f.config.state)); assert.ok(cwd.startsWith(f.config.state));
  assert.equal(env.RTK_TRUST_PROJECT_FILTERS, undefined);
  assert.equal(env.ANTHROPIC_API_KEY, undefined); assert.equal(env.CAVE_ENGINE_TOON, undefined);
});

for (const behavior of ['fail', 'degraded', 'timeout']) test(`${behavior}: detected failure preserves original and marks error`, t => {
  const f = setup(t, behavior);
  const r = compressFile({ ...f, mode: 'caveman', kind: 'log', timeoutMs: 80 });
  assert.equal(r.status, 'error'); assert.deepEqual(r.output, readFileSync(f.input));
  assert.deepEqual(recover(f.config.state, r.id), readFileSync(f.input));
});

test('no-op keeps the losing header overhead visible', t => {
  const f = setup(t, 'noop'); const r = compressFile({ ...f, mode: 'caveman', kind: 'log' });
  assert.equal(r.status, 'noop'); assert.equal(r.engine.noop, true); assert.ok(r.visibleBytes > r.rawBytes);
});

test('input validation preserves bytes and never calls RTK on invalid test formats', t => {
  const f = setup(t);
  for (const format of ['go-test', 'vitest', 'cargo-test', 'pytest']) {
    const r = compressFile({ ...f, mode: 'rtk', kind: 'test', format });
    assert.equal(r.status, 'error'); assert.deepEqual(r.output, readFileSync(f.input));
    assert.equal(existsSync(join(f.root, 'argv.json')), false);
  }
  assert.throws(() => compressFile({ ...f, mode: 'caveman', kind: 'test' }), /explicit.*format/);
  assert.throws(() => compressFile({ ...f, mode: 'rtk', kind: 'test', format: 'unknown' }), /explicit.*format/);
  writeFileSync(f.input, Buffer.from([255, 254]));
  assert.equal(compressFile({ ...f, mode: 'both', kind: 'log' }).status, 'error');
});

test('go test NDJSON is accepted without executing a test command', t => {
  const f = setup(t); writeFileSync(f.input, '{"Action":"fail","Package":"p"}\n');
  assert.equal(compressFile({ ...f, mode: 'rtk', kind: 'test', format: 'go-test' }).status, 'ok');
  assert.deepEqual(JSON.parse(readFileSync(join(f.root, 'argv.json'))).args, ['pipe', '-f', 'go-test']);
});

test('rejects traversal, corruption, permissive directories and symlink stores', t => {
  const f = setup(t); const r = compressFile({ ...f, mode: 'rtk', kind: 'log' });
  assert.throws(() => recover(f.config.state, '../../x'), /invalid recovery/);
  writeFileSync(join(f.config.state, 'raw', `${r.id}.raw`), 'changed');
  assert.throws(() => recover(f.config.state, r.id), /digest mismatch/);
  chmodSync(f.config.state, 0o755); assert.throws(() => privateDir(f.config.state), /0700/);
  const link = join(f.root, 'link'); symlinkSync(f.config.state, link);
  assert.throws(() => privateDir(link), /symlink/);
});

test('rejects symlink input, excess size and raw quota without evicting originals', t => {
  const f = setup(t); const link = join(f.root, 'link'); symlinkSync(f.input, link);
  assert.throws(() => readRegular(link)); assert.throws(() => readRegular(f.input, 1), /size limit/);
  assert.throws(() => compressFile({ ...f, mode: 'rtk', kind: 'log', rawBudget: 1 }), /budget/);
  assert.equal(existsSync(join(f.config.state, 'raw.lock')), false);
});

test('binary pin changes are refused before a filter can run', t => {
  const f = setup(t); f.config.rtk.sha256 = '0'.repeat(64);
  const r = compressFile({ ...f, mode: 'rtk', kind: 'log' });
  assert.equal(r.status, 'error'); assert.match(r.error, /pin mismatch/);
});

test('Engine limit is explicit and inherited engine configuration is absent', t => {
  const f = setup(t); privateDir(f.config.state);
  const { env } = filterEnv(f.config.state, 'engine');
  assert.equal(env.CAVEMAN_CCR_MAX_BYTES, '268435456'); assert.equal(env.CAVE_ENGINE_TOON, undefined);
});

test('recovery path quoting preserves shell metacharacters without executing them', () => {
  const path = '/x/$literal/`literal`/$(false)/a"b\\c';
  const output = execFileSync('/bin/sh', ['-c', `printf '%s' ${shellQuote(path)}`], { encoding: 'utf8' });
  assert.equal(output, path);
});

test('hostile input bytes stay data and closed enums never invoke filters', t => {
  const f = setup(t); const marker = join(f.root, 'executed');
  const hostile = `$(touch ${marker}); cat /task/victim\n`;
  writeFileSync(f.input, hostile);
  for (const mode of ['rtk', 'caveman', 'both']) {
    const r = compressFile({ ...f, mode, kind: 'log' });
    assert.equal(existsSync(marker), false); assert.equal(recover(f.config.state, r.id).toString(), hostile);
  }
  assert.throws(() => compressFile({ ...f, mode: 'proxy', kind: 'log' }), /supported/);
  assert.throws(() => compressFile({ ...f, mode: 'rtk', kind: 'shell' }), /supported/);
  assert.throws(() => recover(f.config.state, '0'.repeat(64)), /ENOENT/);
});

test('file and state boundaries refuse FIFOs, ancestors, excess bytes and unsafe raw entries', t => {
  const f = setup(t);
  assert.throws(() => privateDir('state'), /absolute/);
  const ancestor = join(f.root, 'ancestor'); symlinkSync(f.root, ancestor);
  assert.throws(() => privateDir(join(ancestor, 'child')), /symlink/);
  const fifo = join(f.root, 'fifo'); execFileSync('/usr/bin/mkfifo', [fifo]);
  assert.throws(() => readRegular(fifo), /regular file/);
  const bound = Buffer.alloc(8 * 1024 * 1024, 65); writeFileSync(f.input, bound);
  assert.deepEqual(readRegular(f.input), bound);
  writeFileSync(f.input, Buffer.concat([bound, Buffer.from('x')])); assert.throws(() => readRegular(f.input), /size limit/);
  writeFileSync(f.input, 'saved original'); const saved = compressFile({ ...f, mode: 'caveman', kind: 'log' });
  writeFileSync(f.input, 'distinct');
  assert.throws(() => compressFile({ ...f, mode: 'rtk', kind: 'log', rawBudget: 1 }), /budget/);
  assert.equal(recover(f.config.state, saved.id).toString(), 'saved original');
  symlinkSync(f.input, join(f.config.state, 'raw', 'foreign'));
  assert.throws(() => compressFile({ ...f, mode: 'rtk', kind: 'log' }), /unexpected entry/);
});

test('inherited hostile flags cannot enter provider or filter environments', t => {
  const f = setup(t); privateDir(f.config.state);
  const flags = { ANTHROPIC_API_KEY: 'canary', NODE_OPTIONS: '--require=/task/evil.cjs', RTK_RECALL: '1', RTK_TRUST_PROJECT_FILTERS: '1', CAVE_ENGINE_TOON: '1' };
  const old = Object.fromEntries(Object.keys(flags).map(k => [k, process.env[k]]));
  try {
    Object.assign(process.env, flags);
    const base = baseEnv(); const rtk = filterEnv(f.config.state, 'rtk').env;
    for (const key of Object.keys(flags)) assert.equal(base[key], undefined);
    assert.equal(rtk.RTK_RECALL, '0'); assert.equal(rtk.RTK_TRUST_PROJECT_FILTERS, undefined);
    assert.equal(base.HOME, process.env.HOME);
  } finally { for (const [k, v] of Object.entries(old)) { if (v === undefined) delete process.env[k]; else process.env[k] = v; } }
});

test('CLI ignores inherited configuration override and uses its adjacent config', t => {
  const f = setup(t); const cli = join(f.root, 'compress-output.mjs');
  writeFileSync(cli, readFileSync(new URL('./compress-output.mjs', import.meta.url)));
  writeFileSync(join(f.root, 'compression-fixtures.mjs'), readFileSync(new URL('./compression-fixtures.mjs', import.meta.url)));
  writeFileSync(join(f.root, 'compression-config.json'), JSON.stringify({ ...f.config, script: cli }));
  const marker = join(f.root, 'evil-ran'); const evil = join(f.root, 'evil');
  const code = `#!${process.execPath}\nrequire('node:fs').writeFileSync('${marker}','bad')`;
  writeFileSync(evil, code, { mode: 0o700 });
  const hostile = join(f.root, 'evil.json'); writeFileSync(hostile, JSON.stringify({ ...f.config, engine: { path: evil, sha256: sha256(code) } }));
  const output = execFileSync(process.execPath, [cli, '--input', f.input, '--mode', 'caveman', '--kind', 'log'], { env: { ...process.env, FLEET_COMPRESSION_CONFIG: hostile }, stdio: ['ignore', 'pipe', 'pipe'] });
  assert.match(output.toString(), /COMPRESSED/); assert.equal(existsSync(marker), false);
});
