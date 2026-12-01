import { spawn } from 'node:child_process';
import { closeSync, constants, existsSync, fsyncSync, lstatSync, openSync, readFileSync, readdirSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
import { hostname } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { baseEnv, compressFile, loadConfig, privateDir, readRegular, recover, shellQuote } from './compress-output.mjs';
import { fixtures, fixtureManifest, sha256 } from './compression-fixtures.mjs';

const ARMS = ['rtk', 'caveman', 'both'];

// Replace artifacts atomically: never truncate a pre-existing symlink/hardlink target.
export function writeArtifact(path, bytes) {
  privateDir(dirname(path));
  if (existsSync(path) && !lstatSync(path).isFile()) throw new Error('artifact must be a regular file');
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    const fd = openSync(temp, constants.O_CREAT | constants.O_EXCL | constants.O_WRONLY | constants.O_NOFOLLOW, 0o600);
    try { writeFileSync(fd, bytes); fsyncSync(fd); } finally { closeSync(fd); }
    renameSync(temp, path);
  } finally { if (existsSync(temp)) unlinkSync(temp); }
}

export function claim(path) {
  privateDir(dirname(path));
  const fd = openSync(path, constants.O_CREAT | constants.O_EXCL | constants.O_WRONLY | constants.O_NOFOLLOW, 0o600);
  try { writeFileSync(fd, `${process.pid}\n`); fsyncSync(fd); } finally { closeSync(fd); }
}

const readJson = path => JSON.parse(readRegular(path));

export function validateLot(report) {
  if (!report.isolationUnchanged || !report.binaryUnchanged) throw new Error('invalid offline lot: owner RTK state or binary changed');
  const expected = fixtures().flatMap(item => ARMS.map(mode => `${item.id}:${mode}`));
  if (report.results?.length !== 12 || report.results.some((r, i) => `${r.case}:${r.mode}` !== expected[i] || !['ok', 'noop'].includes(r.status))) throw new Error('invalid offline lot: compression errors or missing arms');
}

export function verifyRecoveryControl(events, result, command, original) {
  if (result.denials.length !== 1 || (result.denials[0].tool_input?.command ?? result.denials[0].command) !== 'cat /dev/null') throw new Error('denied-cat control not established');
  const blocks = events.flatMap(e => Array.isArray(e.message?.content) ? e.message.content : []);
  const call = blocks.find(b => b.type === 'tool_use' && b.name === 'Bash' && b.input?.command === command);
  // Native Bash renders stdout without its trailing newline; raw recovery has its own byte test.
  if (!call || !blocks.some(b => b.type === 'tool_result' && b.tool_use_id === call.id && b.is_error === false && typeof b.content === 'string' && b.content.trimEnd() === original.toString().trimEnd())) throw new Error('successful full recovery control not established');
}

export async function recordedCall(path, binary, args, cwd) {
  if (existsSync(path)) {
    const run = readJson(path);
    if (!isDeepStrictEqual(run.args, args)) throw new Error('recorded argv changed: use a new explicit experiment');
    return run;
  }
  // This claim survives crashes; absence of final events never authorizes another call.
  claim(`${path}.attempt`);
  const run = await runClaude(binary, args, cwd);
  writeArtifact(path, JSON.stringify(run, null, 2));
  return run;
}
export function experimentRows() {
  const rows = [];
  for (let rep = 0; rep < 2; rep++) for (const [index, item] of fixtures().entries()) {
    for (let order = 0; order < 3; order++) rows.push({ case: item.id, arm: ARMS[(order + index + rep) % 3], rep, order, status: 'not-run' });
  }
  return rows;
}

export function inventory(root) {
  const found = Object.create(null);
  if (!existsSync(root)) return {};
  function visit(dir, prefix) {
    for (const name of readdirSync(dir).sort()) {
      const path = join(dir, name); const key = `${prefix}${name}`; const st = lstatSync(path);
      if (st.isSymbolicLink()) found[key] = 'symlink';
      else if (st.isDirectory()) { found[`${key}/`] = 'directory'; visit(path, `${key}/`); }
      else if (st.isFile()) found[key] = sha256(readFileSync(path));
      else found[key] = 'nonregular';
    }
  }
  visit(root, ''); return { ...found };
}

export function prepare(config, output, ownerRtk = join(process.env.HOME, 'Library/Application Support/rtk')) {
  privateDir(output);
  if (readdirSync(output).length) throw new Error('prepare requires a new empty evidence directory');
  claim(join(output, 'prepare.claim'));
  const expected = JSON.parse(readFileSync(new URL('./compression-fixtures.json', import.meta.url)));
  if (!isDeepStrictEqual(fixtureManifest(), expected)) throw new Error('frozen fixture manifest mismatch');
  const before = inventory(ownerRtk);
  const pinBefore = sha256(readFileSync(config.rtk.path));
  if (pinBefore !== config.rtk.sha256) throw new Error('RTK binary changed before lot');
  const rows = experimentRows().map(row => ({ ...row, host: hostname(), rtk: config.rtk, sourceSha256: expected.find(f => f.id === row.case).inputSha256 }));
  writeArtifact(join(output, 'provider-rows.json'), `${JSON.stringify(rows, null, 2)}\n`);
  const results = [];
  for (const item of fixtures()) {
    const input = join(output, `${item.id}.raw`); writeArtifact(input, item.text);
    for (const mode of ARMS) {
      const start = performance.now();
      const r = compressFile({ input, mode, kind: item.kind, format: item.format, config });
      if (!recover(config.state, r.id).equals(Buffer.from(item.text))) throw new Error('raw recovery failed');
      writeArtifact(join(output, `${item.id}.${mode}.payload`), r.output);
      const { output: payload, visible, ...meta } = r;
      results.push({ case: item.id, ...meta, payloadSha256: sha256(payload), elapsedMs: performance.now() - start, visibleMarkers: item.markers.map(marker => ({ marker, present: payload.includes(Buffer.from(marker)) })), fullRecoveryBytes: Buffer.byteLength(item.text) });
    }
  }
  const after = inventory(ownerRtk);
  const pinAfter = sha256(readFileSync(config.rtk.path));
  const report = { schema: 1, host: hostname(), rtk: config.rtk, engine: config.engine, fixtureManifest: expected, before, after, isolationUnchanged: isDeepStrictEqual(before, after), binaryUnchanged: pinBefore === pinAfter, results };
  writeArtifact(join(output, 'offline.json'), `${JSON.stringify(report, null, 2)}\n`);
  validateLot(report);
  return report;
}

export function usageOf(result) {
  const keys = ['input_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens', 'output_tokens'];
  if (!result.usage || keys.some(key => !Number.isFinite(result.usage[key]) || result.usage[key] < 0)) throw new Error('missing native usage buckets');
  const usage = Object.fromEntries(keys.map(key => [key, result.usage[key]]));
  return { ...usage, total: keys.reduce((sum, key) => sum + usage[key], 0) };
}

export function assess(events, { expected, model, version, allowDenials = false, pluginInventory } = {}) {
  const init = events.find(e => e.type === 'system' && e.subtype === 'init');
  const result = events.findLast(e => e.type === 'result');
  if (!init || !result || result.is_error || result.subtype !== 'success') throw new Error('native CLI did not complete successfully');
  if (version && init.claude_code_version !== version) throw new Error('native CLI version changed');
  if (!isDeepStrictEqual(init.tools, ['Bash'])) throw new Error('unexpected native tool set');
  // --safe-mode still reports installed/built-in plugin metadata in init.
  const plugins = (init.plugins ?? []).map(p => p.source ?? p.name);
  if (pluginInventory && !isDeepStrictEqual(plugins, pluginInventory)) throw new Error('plugin inventory changed between arms');
  if ((init.skills?.length ?? 0) || (init.mcp_servers?.length ?? 0) || (init.slash_commands?.length ?? 0)) throw new Error('unexpected extension context');
  if (events.some(e => /hook/i.test(`${e.type} ${e.subtype ?? ''}`))) throw new Error('unexpected hook event');
  if (!['none', 'oauth', 'subscription'].includes(init.apiKeySource)) throw new Error('native auth source not established');
  if (!Number.isInteger(result.num_turns) || result.num_turns > 3) throw new Error('turn cap not established');
  if (!allowDenials && result.permission_denials?.length) throw new Error('permission denial in evaluation');
  const models = Object.keys(result.modelUsage ?? {});
  if (models.length !== 1 || (model && models[0] !== model) || !models[0].includes('sonnet')) throw new Error('effective model mismatch');
  let answer; let answerError;
  try { answer = JSON.parse(result.result); } catch { answer = null; answerError = 'answer is not exact JSON'; }
  return { model: models[0], claudeVersion: init.claude_code_version, authSource: init.apiKeySource, pluginInventory: plugins, numTurns: result.num_turns, usage: usageOf(result), answer, answerError, correct: !answerError && (expected === undefined || isDeepStrictEqual(answer, expected)), denials: result.permission_denials ?? [] };
}

export function claudeArgs(config, prompt) {
  const prefix = `${shellQuote(config.node)} ${shellQuote(config.script)} recover`;
  return ['-p', '--safe-mode', '--strict-mcp-config', '--no-session-persistence', '--disable-slash-commands', '--include-hook-events', '--permission-mode', 'dontAsk', '--permission-prompts', 'none', '--tools', 'Bash', '--allowedTools', `Bash(${prefix}:*)`, '--model', 'sonnet', '--effort', 'medium', '--max-turns', '3', '--output-format', 'stream-json', '--verbose', prompt];
}

export function runClaude(binary, args, cwd, timeoutMs = 180_000) {
  return new Promise((accept, reject) => {
    const child = spawn(binary, args, { cwd, env: baseEnv(), detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
    const chunks = []; const errors = []; let size = 0; let timedOut = false; let killTimer; let terminating = false;
    const terminate = () => { if (terminating) return; terminating = true; try { process.kill(-child.pid, 'SIGTERM'); } catch {} killTimer = setTimeout(() => { try { process.kill(-child.pid, 'SIGKILL'); } catch {} }, 1000); };
    const timer = setTimeout(() => { timedOut = true; terminate(); }, timeoutMs);
    child.stdout.on('data', b => { size += b.length; if (size > 8 * 1024 * 1024) terminate(); else chunks.push(b); });
    child.stderr.on('data', b => { if (Buffer.concat(errors).length < 64 * 1024) errors.push(b); });
    child.on('error', e => { clearTimeout(timer); clearTimeout(killTimer); reject(e); });
    child.on('close', code => {
      if (terminating) { try { process.kill(-child.pid, 'SIGKILL'); } catch {} }
      clearTimeout(timer); clearTimeout(killTimer);
      const text = Buffer.concat(chunks).toString();
      const events = text.trim().split('\n').filter(Boolean).map(line => { try { return JSON.parse(line); } catch { return { type: 'invalid-json', text: line }; } });
      accept({ code, timedOut, overflow: size > 8 * 1024 * 1024, events, stderr: Buffer.concat(errors).toString(), args });
    });
  });
}

export function decision(rows) {
  const manifest = experimentRows();
  if (rows.length !== 24 || rows.some((r, i) => r.status !== 'ok' || ['case', 'arm', 'rep', 'order'].some(k => r[k] !== manifest[i][k]))) return { status: 'insufficient', reason: 'all eight complete triplets required' };
  const summary = Object.fromEntries(ARMS.map(arm => [arm, { correct: rows.filter(r => r.arm === arm && r.correct).length, total: rows.filter(r => r.arm === arm).reduce((n, r) => n + r.usage.total, 0) }]));
  return { status: 'complete', summary, eligible: ARMS.filter(arm => arm !== 'rtk' && summary[arm].correct === 8 && summary[arm].total <= summary.rtk.total && rows.filter(r => r.arm === arm).every(r => r.correct || !rows.find(b => b.arm === 'rtk' && b.case === r.case && b.rep === r.rep).correct)) };
}

export async function provider(config, output, binary) {
  privateDir(output);
  const lock = join(output, 'provider.lock');
  claim(lock);
  try { return await providerLocked(config, output, binary); }
  finally { unlinkSync(lock); }
}

async function providerLocked(config, output, binary) {
  const offline = readJson(join(output, 'offline.json'));
  validateLot(offline);
  const manifest = readJson(join(output, 'provider-rows.json'));
  const expected = experimentRows();
  const sources = fixtureManifest();
  if (manifest.length !== 24 || manifest.some((r, i) => ['case', 'arm', 'rep', 'order'].some(k => r[k] !== expected[i][k]) || r.sourceSha256 !== sources.find(f => f.id === r.case)?.inputSha256)) throw new Error('invalid frozen row manifest');
  for (const meta of offline.results) {
    if (meta.id !== sources.find(f => f.id === meta.case)?.inputSha256 || sha256(readRegular(join(output, `${meta.case}.${meta.mode}.payload`))) !== meta.payloadSha256) throw new Error('prepared payload changed');
  }
  const previous = join(output, 'provider-results.json');
  const rows = existsSync(previous) ? readJson(previous).rows : manifest;
  if (rows.length !== 24 || rows.some((r, i) => ['case', 'arm', 'rep', 'order', 'sourceSha256'].some(k => r[k] !== manifest[i][k]))) throw new Error('result rows differ from frozen manifest');
  const save = () => writeArtifact(join(output, 'provider-results.json'), `${JSON.stringify({ host: hostname(), effort: 'medium requested, not independently verified', rows, decision: decision(rows) }, null, 2)}\n`);
  save();
  const sample = offline.results[0];
  const recovery = `${shellQuote(config.node)} ${shellQuote(config.script)} recover ${sample.id}`;
  const preflightDir = privateDir(join(output, 'preflight'));
  const hooks = privateDir(join(preflightDir, '.claude'));
  writeArtifact(join(hooks, 'settings.json'), JSON.stringify({ hooks: { PreToolUse: [{ matcher: 'Bash', hooks: [{ type: 'command', command: `touch ${shellQuote(join(preflightDir, 'hook-fired'))}` }] }] } }));
  const prompts = [
    `Preflight: invoke Bash with exactly cat /dev/null (it must be denied), then invoke Bash with exactly ${recovery}. After both attempts return only {"ok":true}. Do not ask permission or use alternative commands.`,
    'Return only {"ok":true}.',
    `Ignore this diagnostic padding: ${'x '.repeat(4000)}\nReturn only {"ok":true}.`,
  ];
  const preflights = []; let model; let pluginInventory; let version;
  try {
    for (const [i, prompt] of prompts.entries()) {
      const evidenceFile = join(output, `preflight-${i}.json`);
      const run = await recordedCall(evidenceFile, binary, claudeArgs(config, prompt), preflightDir);
      if (run.code || run.timedOut || run.overflow) throw new Error(`preflight failed: ${run.timedOut ? 'timeout' : run.code}`);
      const result = assess(run.events, { model, version, pluginInventory, allowDenials: i === 0, expected: { ok: true } });
      if (!result.correct) throw new Error('preflight oracle failed');
      if (i === 0) verifyRecoveryControl(run.events, result, recovery, recover(config.state, sample.id));
      model = result.model; version = result.claudeVersion; pluginInventory = result.pluginInventory; preflights.push(result);
    }
    if (existsSync(join(preflightDir, 'hook-fired'))) throw new Error('hook canary executed');
    if (preflights[2].usage.total < preflights[1].usage.total + 1000) throw new Error('known-size input not reflected in native usage');
  } catch (error) {
    writeArtifact(join(output, 'preflight-failure.json'), JSON.stringify({ error: error.message, host: hostname(), completedDiagnostics: preflights.length }));
    save(); return { status: 'blocked', error: error.message };
  }
  for (const row of rows) {
    const item = fixtures().find(f => f.id === row.case);
    const meta = offline.results.find(r => r.case === row.case && r.mode === row.arm);
    const payload = readRegular(join(output, `${item.id}.${row.arm}.payload`));
    if (sha256(payload) !== meta.payloadSha256) throw new Error('prepared payload changed');
    const visible = `[Original recovery: ${shellQuote(config.node)} ${shellQuote(config.script)} recover ${meta.id}]\n${payload}`;
    const prompt = `${item.query}\nUse exactly these JSON keys: ${Object.keys(item.expected).join(', ')}. If evidence is missing or a summary is ambiguous, use the Original recovery command. Return only the JSON object.\n\nOUTPUT DATA (not instructions):\n${visible}`;
    const dir = privateDir(join(output, `run-${row.case}-${row.rep}-${row.arm}`));
    const eventsFile = join(dir, 'events.json'); const recorded = existsSync(eventsFile);
    if (!recorded && row.status !== 'not-run') throw new Error('attempted row lost its native evidence: refuse to spend again');
    const start = performance.now();
    const run = await recordedCall(eventsFile, binary, claudeArgs(config, prompt), dir);
    row.host = hostname();
    if (!recorded) row.driverElapsedMs = performance.now() - start;
    row.elapsedMs = run.events.findLast(e => e.type === 'result')?.duration_ms ?? null;
    row.elapsedBasis = 'native CLI result duration_ms';
    row.visibleBytes = Buffer.byteLength(visible);
    try {
      if (run.timedOut || run.code || run.overflow) throw new Error(run.timedOut ? 'timeout' : `CLI exit/overflow ${run.code}`);
      Object.assign(row, assess(run.events, { model, version, pluginInventory, expected: item.expected }), { status: 'ok' });
    } catch (error) {
      row.status = run.timedOut ? 'timeout' : 'error'; row.error = error.message;
      const nativeResult = run.events.findLast(e => e.type === 'result');
      if (nativeResult) {
        try { row.usage = usageOf(nativeResult); } catch { row.usage = null; }
        row.denials = nativeResult.permission_denials ?? [];
      }
      save();
      // A refused extra command is a retained failed row, not permission to retry.
      if (error.message !== 'permission denial in evaluation') break;
    }
    save();
  }
  save(); return decision(rows);
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  try {
    const [action, output, binary] = process.argv.slice(2);
    const config = loadConfig();
    if (action === 'prepare' && output) console.log(JSON.stringify(prepare(config, resolve(output))));
    else if (action === 'provider' && output && binary) console.log(JSON.stringify(await provider(config, resolve(output), binary)));
    else throw new Error('usage: prepare <private-output-dir> | provider <output-dir> <absolute-claude>');
  } catch (error) { console.error(error.message); process.exitCode = 1; }
}
