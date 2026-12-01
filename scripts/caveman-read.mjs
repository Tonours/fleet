import { isUtf8 } from 'node:buffer';
import { mkdtempSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { engineView, loadConfig, privateDir, readRegular, recover, saveRaw, shellQuote } from './compress-output.mjs';
import { sha256 } from './compression-fixtures.mjs';

export const MIN_INPUT_BYTES = 16 * 1024;
export const MAX_VISIBLE_BYTES = 3500;
const MAX_LINES = 1000;
export const NOTICE = '[Lossy diagnostic view. Recover original before relying on missing or exact facts.]\n';
const withinBounds = bytes => bytes.length <= MAX_VISIBLE_BYTES && bytes.toString().split('\n').length <= MAX_LINES;
const refused = (reason, rawBytes = 0) => ({ status: 'refused', reason, rawBytes, output: Buffer.alloc(0) });

export function selectView(rawBytes, visible) {
  return withinBounds(visible) && 5 * (rawBytes - visible.length) >= rawBytes;
}

export function readDiagnostic({ input, kind, config, timeoutMs, rawBudget }) {
  if (!['log', 'json'].includes(kind)) throw new Error('usage');
  let original;
  try { original = readRegular(input); } catch { return refused('unsafe-or-oversize-input'); }
  if (!isUtf8(original) || original.includes(0)) return refused('binary-input', original.length);
  if (original.length < MIN_INPUT_BYTES) return withinBounds(original)
    ? { status: 'raw', rawBytes: original.length, output: original }
    : refused('use-targeted-read', original.length);
  if (kind === 'json') {
    try { JSON.parse(original.toString()); } catch { return refused('invalid-json-use-targeted-read', original.length); }
  }
  const id = sha256(original);
  let temporary;
  try {
    config ??= loadConfig();
    const parent = privateDir(join(privateDir(config.state), 'temporary'));
    temporary = mkdtempSync(join(parent, 'view-'));
    const view = engineView(original, kind, { ...config, state: temporary }, timeoutMs);
    const recovery = `/usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin ${shellQuote(config.node)} ${shellQuote(config.script)} recover ${id}`;
    const visible = Buffer.concat([Buffer.from(`${NOTICE}[Original recovery: ${recovery}]\n`), view.output]);
    if (view.engine.noop || !isUtf8(visible) || visible.includes(0) || !selectView(original.length, visible)) return refused('view-not-useful-use-targeted-read', original.length);
    saveRaw(config.state, original, rawBudget);
    return { status: 'compressed', id, rawBytes: original.length, output: visible };
  } catch {
    return refused('engine-or-storage-unavailable-use-targeted-read', original.length);
  } finally { if (temporary) rmSync(temporary, { recursive: true, force: true }); }
}

export function recoveryPage(config, id, offset = 0) {
  const original = recover(config.state, id);
  if (!isUtf8(original) || original.includes(0)) throw new Error('binary recovery requires an exact file read');
  if (!Number.isSafeInteger(offset) || offset < 0 || offset > original.length || (offset < original.length && (original[offset] & 0xc0) === 0x80)) throw new Error('invalid byte offset');
  let end = Math.min(offset + MAX_VISIBLE_BYTES, original.length);
  while (!isUtf8(original.subarray(offset, end))) end--;
  let lines = 1;
  for (let at = offset; at < end; at++) if (original[at] === 10 && ++lines > MAX_LINES) { end = at; break; }
  return { status: 'page', totalBytes: original.length, offset, nextOffset: end < original.length ? end : null, output: original.subarray(offset, end) };
}

export function main(args) {
  let result;
  try {
    if (args[0] === 'recover') {
      if (args.length !== 2 && !(args.length === 4 && args[2] === '--offset' && /^(0|[1-9]\d*)$/.test(args[3]))) throw new Error('usage');
      result = recoveryPage(loadConfig(), args[1], args[3] === undefined ? 0 : Number(args[3]));
    } else {
      if (args.length !== 4) throw new Error('usage');
      const options = {};
      for (let at = 0; at < args.length; at += 2) {
        if (!['--input', '--kind'].includes(args[at]) || options[args[at]] !== undefined || !args[at + 1]) throw new Error('usage');
        options[args[at]] = args[at + 1];
      }
      if (!options['--input'] || !['log', 'json'].includes(options['--kind'])) throw new Error('usage');
      result = readDiagnostic({ input: resolve(options['--input']), kind: options['--kind'] });
    }
  } catch (error) {
    result = refused(error.message === 'usage' ? 'usage: --input <file> --kind log|json OR recover <sha256> [--offset <bytes>]' : 'recovery-unavailable-use-targeted-read');
    process.exitCode = error.message === 'usage' ? 2 : 1;
  }
  const { output, ...metadata } = result;
  process.stdout.write(output);
  process.stderr.write(`${JSON.stringify(metadata)}\n`);
  if (result.status === 'refused' && !process.exitCode) process.exitCode = 1;
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) main(process.argv.slice(2));
