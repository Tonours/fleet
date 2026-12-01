import { constants, closeSync, existsSync, fstatSync, fsyncSync, lstatSync, mkdirSync, openSync, readSync, readdirSync, realpathSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { isUtf8 } from 'node:buffer';
import { randomUUID } from 'node:crypto';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { spawnSync } from 'node:child_process';
import { sha256 } from './compression-fixtures.mjs';

export const PIN = '4bf8898b31c93326a5e5d90999241a1c15b52ed2';
export const shellQuote = (text) => `"${text.replace(/[\\"$`]/g, '\\$&')}"`;
const MAX_INPUT = 8 * 1024 * 1024;
const RAW_BUDGET = 256 * 1024 * 1024;
const NOFOLLOW = constants.O_NOFOLLOW;

export function privateDir(path) {
  if (!isAbsolute(path)) throw new Error('state path must be absolute');
  // Reject symlink ancestors instead of resolving them into an unexpected store.
  for (let at = path; at !== dirname(at); at = dirname(at)) {
    if (existsSync(at) && lstatSync(at).isSymbolicLink()) throw new Error('symlink in state path');
  }
  mkdirSync(path, { recursive: true, mode: 0o700 });
  const st = lstatSync(path);
  if (!st.isDirectory() || (st.mode & 0o077) !== 0 || st.uid !== process.getuid()) throw new Error('state directory must be owned and mode 0700');
  return path;
}

export function readRegular(path, limit = MAX_INPUT) {
  const fd = openSync(path, constants.O_RDONLY | NOFOLLOW | constants.O_NONBLOCK);
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.size > limit) throw new Error('input must be a regular file within its size limit');
    const chunks = [];
    let total = 0;
    while (total <= limit) {
      const chunk = Buffer.alloc(Math.min(64 * 1024, limit + 1 - total));
      const count = readSync(fd, chunk);
      if (!count) return Buffer.concat(chunks, total);
      total += count; chunks.push(chunk.subarray(0, count));
    }
    throw new Error('input grew past its size limit');
  } finally { closeSync(fd); }
}

export function saveRaw(state, bytes, budget = RAW_BUDGET) {
  if (!Buffer.isBuffer(bytes) || bytes.length > MAX_INPUT) throw new Error('raw input exceeds limit');
  const raw = privateDir(join(privateDir(state), 'raw'));
  const lock = join(state, 'raw.lock');
  const fd = openSync(lock, constants.O_CREAT | constants.O_EXCL | constants.O_WRONLY | NOFOLLOW, 0o600);
  const id = sha256(bytes);
  try {
    const dest = join(raw, `${id}.raw`);
    if (existsSync(dest)) {
      if (sha256(readRegular(dest)) !== id) throw new Error('existing recovery is corrupt');
      return id;
    }
    let used = 0;
    for (const name of readdirSync(raw)) {
      const st = lstatSync(join(raw, name));
      if (!st.isFile() || st.isSymbolicLink()) throw new Error('unexpected entry in raw store');
      used += st.size;
    }
    if (used + bytes.length > budget) throw new Error('raw recovery budget exceeded');
    const temp = join(raw, `${randomUUID()}.tmp`);
    try {
      const out = openSync(temp, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | NOFOLLOW, 0o600);
      try { writeFileSync(out, bytes); fsyncSync(out); } finally { closeSync(out); }
      renameSync(temp, dest);
    } finally { if (existsSync(temp)) unlinkSync(temp); }
    return id;
  } finally { closeSync(fd); unlinkSync(lock); }
}

export function recover(state, id) {
  if (!/^[a-f0-9]{64}$/.test(id)) throw new Error('invalid recovery id');
  privateDir(state);
  privateDir(join(state, 'raw'));
  const bytes = readRegular(join(state, 'raw', `${id}.raw`));
  if (sha256(bytes) !== id) throw new Error('recovery digest mismatch');
  return bytes;
}

export function baseEnv() {
  return Object.fromEntries(['HOME', 'USER', 'LOGNAME', 'TMPDIR', 'LANG', 'LC_ALL', 'TERM'].filter(k => process.env[k] !== undefined).map(k => [k, process.env[k]]).concat([['PATH', '/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin']]));
}

export function filterEnv(state, kind) {
  const cwd = privateDir(join(state, 'work'));
  const env = baseEnv();
  if (kind === 'rtk') Object.assign(env, {
    RTK_DB_PATH: join(state, 'rtk-history.db'), RTK_TEE_DIR: privateDir(join(state, 'tee')),
    RTK_RECALL_DB: join(state, 'rtk-recall.db'), RTK_CONFIG_DIR: privateDir(join(state, 'rtk-config')),
    RTK_TELEMETRY_DISABLED: '1', RTK_RECALL: '0', RTK_TEE: '0',
    RTK_SUPPRESS_HOOK_WARNING: '1', RTK_ONRAMP_DISABLED: '1',
  });
  else Object.assign(env, { CAVEMAN_HOME: privateDir(join(state, 'engine')), CAVEMAN_CCR_DB: join(state, 'engine', 'ccr.db'), CAVEMAN_CCR_MAX_BYTES: '268435456' });
  return { cwd, env };
}

function validateFormat(bytes, kind, format) {
  if (!isUtf8(bytes)) throw new Error('RTK expects UTF-8 text');
  if (kind !== 'test') return;
  const text = bytes.toString();
  if (format === 'go-test') {
    const lines = text.trim().split('\n').map(line => JSON.parse(line));
    if (!lines.length || !lines.every(x => typeof x.Action === 'string')) throw new Error('go-test requires go test -json NDJSON events');
  } else if (format === 'vitest') {
    const value = JSON.parse(text);
    if (!Array.isArray(value.testResults) || typeof value.numTotalTests !== 'number') throw new Error('vitest requires JSON reporter');
  } else if (format === 'cargo-test') {
    if (!/running \d+ tests?/.test(text) || !/test result: (ok|FAILED)\./.test(text)) throw new Error('cargo-test requires complete cargo test output');
  } else if (format === 'pytest') {
    if (!/={2,}.*(?:test session starts|\d+ (?:passed|failed))/.test(text)) throw new Error('pytest requires complete pytest text');
  } else throw new Error('explicit supported test format required');
}

function checkedBinary(binary) {
  if (!binary || !isAbsolute(binary.path) || !/^[a-f0-9]{64}$/.test(binary.sha256)) throw new Error('absolute pinned binary required');
  const real = realpathSync(binary.path);
  if (real !== binary.path || sha256(readRegular(real, 200 * 1024 * 1024)) !== binary.sha256) throw new Error('binary pin mismatch');
  return real;
}

function runFilter(binary, args, input, settings, timeoutMs) {
  const result = spawnSync(checkedBinary(binary), args, { ...settings, input, timeout: timeoutMs, maxBuffer: 24 * 1024 * 1024 });
  if (result.error || result.signal || result.status !== 0) throw new Error(`filter failed: ${result.error?.code ?? result.signal ?? result.status}`);
  if (result.stdout.length > MAX_INPUT) throw new Error('filter output exceeds limit');
  return result;
}

export function engineView(input, kind, config, timeoutMs = 30_000) {
  if (!Buffer.isBuffer(input) || input.length > MAX_INPUT) throw new Error('Engine input exceeds limit');
  const run = runFilter(config.engine, ['compress', '--type', kind === 'test' ? 'auto' : kind], input, filterEnv(config.state, 'engine'), timeoutMs);
  const lines = run.stderr.toString().trim().split('\n');
  if (lines.length !== 1) throw new Error('invalid Engine report framing');
  const report = JSON.parse(lines[0]);
  if (typeof report.content_type !== 'string' || !Number.isFinite(report.tokens_before) || !Number.isFinite(report.tokens_after) || report.tokens_before < 0 || report.tokens_after < 0 || report.tokens_after > report.tokens_before) throw new Error('invalid Engine report');
  const engine = { contentType: report.content_type, method: report.method ?? null, recoveryHandle: report.recovery_handle ?? null, ratio: report.ratio ?? 0, losslessToModel: report.lossless_to_model ?? null, error: report.error ?? null, tokensBefore: report.tokens_before, tokensAfter: report.tokens_after };
  if (report.error) throw Object.assign(new Error(`Engine degraded: ${report.error}`), { engine });
  if (!run.stdout.equals(input) && !report.recovery_handle && report.lossless_to_model !== true) throw Object.assign(new Error('lossy Engine output has no recovery handle'), { engine });
  engine.noop = run.stdout.equals(input);
  return { output: run.stdout, engine };
}

export function compressFile({ input, mode, kind, format, config, timeoutMs = 30_000, rawBudget = RAW_BUDGET }) {
  if (!['rtk', 'caveman', 'both'].includes(mode) || !['log', 'test', 'json'].includes(kind)) throw new Error('explicit supported mode and kind required');
  if (kind === 'test' && !['pytest', 'cargo-test', 'go-test', 'vitest'].includes(format)) throw new Error('explicit supported test format required');
  const state = privateDir(config.state);
  const original = readRegular(input);
  const id = saveRaw(state, original, rawBudget);
  const recovery = `${shellQuote(config.node)} ${shellQuote(config.script)} recover ${id}`;
  const result = { id, mode, kind, format, rawBytes: original.length, recovery, status: 'ok', rtk: null, engine: null };
  let output = original;
  try {
    if (mode !== 'caveman') {
      if (config.rtk.version !== '1.0.1') throw new Error('real RTK requires pinned verified 1.0.1');
      validateFormat(original, kind, format);
      const args = kind === 'test' ? ['pipe', '-f', format] : [kind === 'json' ? 'json' : 'log', join(state, 'raw', `${id}.raw`)];
      const run = runFilter(config.rtk, args, kind === 'test' ? original : undefined, filterEnv(state, 'rtk'), timeoutMs);
      const warnings = run.stderr.toString();
      result.rtk = { warnings, outputBytes: run.stdout.length, version: config.rtk.version, sha256: config.rtk.sha256 };
      if (/rtk recall [a-f0-9]{8,}|\[full output:/.test(run.stdout.toString() + warnings)) throw new Error('unexpected native RTK recovery hint');
      output = run.stdout;
    }
    if (mode !== 'rtk') {
      const view = engineView(output, kind, config, timeoutMs);
      result.engine = view.engine;
      output = view.output;
    }
    result.status = output.equals(original) ? 'noop' : 'ok';
  } catch (error) {
    if (error.engine) result.engine = error.engine;
    result.status = 'error'; result.error = error.message; output = original;
  }
  const header = Buffer.from(`[Original recovery: ${recovery}]\n`);
  result.visible = Buffer.concat([header, output]);
  result.visibleBytes = result.visible.length;
  result.output = output;
  return result;
}

export function loadConfig() {
  const path = join(dirname(fileURLToPath(import.meta.url)), 'compression-config.json');
  return JSON.parse(readRegular(path, 64 * 1024));
}

export function main(args) {
  const config = loadConfig();
  if (args[0] === 'recover') {
    if (args.length !== 2) throw new Error('usage: recover <sha256>');
    process.stdout.write(recover(config.state, args[1])); return;
  }
  const values = {};
  for (let i = 0; i < args.length; i += 2) {
    if (!['--input', '--mode', '--kind', '--format'].includes(args[i]) || !args[i + 1] || values[args[i].slice(2)] !== undefined) throw new Error('usage: --input <file> --mode rtk|caveman|both --kind log|test|json [--format <framework>]');
    values[args[i].slice(2)] = args[i + 1];
  }
  if (!values.input) throw new Error('--input required');
  const result = compressFile({ ...values, input: resolve(values.input), config });
  process.stdout.write(result.visible);
  const { output, visible, ...metadata } = result;
  process.stderr.write(`${JSON.stringify(metadata)}\n`);
  if (result.status === 'error') process.exitCode = 1;
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  try { main(process.argv.slice(2)); } catch (error) { process.stderr.write(`fleet-compress: ${error.message}\n`); process.exitCode = 1; }
}
