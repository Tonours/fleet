import { constants, openSync, closeSync, readSync, fstatSync, lstatSync, statSync, realpathSync, opendirSync, mkdirSync, readdirSync, writeFileSync, fsyncSync, renameSync, unlinkSync } from 'node:fs';
import { createHash, randomUUID } from 'node:crypto';
import { isUtf8 } from 'node:buffer';
import { resolve, join, dirname, relative, isAbsolute, basename, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

export const LIMITS = Object.freeze({ files: 20000, bytes: 4 * 1024 ** 3, fileBytes: 64 * 1024 ** 2, lineBytes: 8 * 1024 ** 2, identities: 1000000, depth: 8 });
export const BUCKETS = ['input_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens', 'output_tokens'];
const MODELS = new Set(['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5', 'claude-fable-5-1']);
const FLEET_ROLES = new Set(['worker', 'linear_coordinator', 'project_coordinator', 'discussion', 'exchange', 'council']);
const digest = value => createHash('sha256').update(value).digest('hex');
const object = value => value !== null && typeof value === 'object' && !Array.isArray(value);
const id = value => typeof value === 'string' && value.length > 0 && value.length <= 256 ? value : null;
const fail = code => { throw new Error(code); };
const CONTEXT_LABELS = Object.freeze({ 'System prompt': 'systemPrompt', 'System tools': 'systemTools',
  'MCP tools': 'mcpTools', 'MCP server instructions': 'mcpInstructions', 'Custom agents': 'agents',
  'Memory files': 'memory', Skills: 'skills', Messages: 'messages', 'Autocompact buffer': 'autoCompactBuffer' });
const CONTEXT_PATTERNS = Object.entries(CONTEXT_LABELS).map(([label, key]) => [key, new RegExp(label + ':\\s*(\\d+(?:\\.\\d+)?[km]?)\\s+tokens\\b', 'gi')]);
function contextSnapshot(content) {
  if (typeof content !== 'string') return null;
  const text = content.replace(/\x1b\[[0-9;]*m/g, '');
  const amount = value => {
    const m = /^(\d+(?:\.\d+)?)([km]?)$/i.exec(value);
    if (!m) return null;
    const [whole, fraction = ''] = m[1].split('.'), places = ({ k: 3, m: 6 }[m[2].toLowerCase()] ?? 0);
    if (/[1-9]/.test(fraction.slice(places))) return null;
    const n = Number(whole + fraction.slice(0, places).padEnd(places, '0'));
    return Number.isSafeInteger(n) && n >= 0 ? n : null;
  };
  const total = /\b(\d+(?:\.\d+)?[km]?)\s*\/\s*(\d+(?:\.\d+)?[km]?)\s+tokens\b/i.exec(text);
  if (!total) return null;
  const totalRoundedTokens = amount(total[1]), windowTokens = amount(total[2]);
  if (totalRoundedTokens === null || !windowTokens || totalRoundedTokens > windowTokens) return null;
  const categories = {};
  for (const [key, pattern] of CONTEXT_PATTERNS) {
    pattern.lastIndex = 0;
    const match = pattern.exec(text);
    if (!match || pattern.exec(text)) return null;
    const n = amount(match[1]);
    if (n === null || n > windowTokens) return null;
    categories[key] = n;
  }
  const compact = /Auto-compact window:\s*(\d+(?:\.\d+)?[km]?)\s+tokens\b/i.exec(text);
  const autoCompactWindow = compact ? amount(compact[1]) : null;
  if (compact && !autoCompactWindow) return null;
  return { totalRoundedTokens, windowTokens, categories, autoCompactWindow };
}

export function utc(value) {
  if (typeof value !== 'string' || !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{3})?Z$/.test(value)) return null;
  const ms = Date.parse(value);
  return Number.isFinite(ms) && new Date(ms).toISOString().replace('.000Z', 'Z') === value.replace('.000Z', 'Z') ? ms : null;
}
export function add(a, b) {
  const result = a + b;
  if (!Number.isSafeInteger(result) || result < 0) fail('count-overflow');
  return result;
}
const counters = () => ({ calls: 0, input_tokens: 0, cache_creation_input_tokens: 0, cache_read_input_tokens: 0, output_tokens: 0, totalTokens: 0, weightedUnits20: 0, weightedScore: 0, over150kCalls: 0, over150kUnits20: 0 });
function record(group, call) {
  group.calls++;
  BUCKETS.forEach((key, at) => { group[key] = add(group[key], call.usage[at]); });
  const total = call.usage.reduce(add, 0);
  const score = call.usage.reduce((sum, n, at) => add(sum, n * [20, 25, 2, 100][at]), 0);
  group.totalTokens = add(group.totalTokens, total);
  group.weightedUnits20 = add(group.weightedUnits20, score);
  group.weightedScore = group.weightedUnits20 / 20;
  if (total > 150000) { group.over150kCalls++; group.over150kUnits20 = add(group.over150kUnits20, score); }
  return { total, score };
}

export function roleOf(cwd, home) {
  if (typeof cwd !== 'string' || !cwd) return { role: 'unknown', root: 'unknown' };
  const path = cwd.replace(/\\/g, '/');
  if (path.split('/').some(part => /^pr-council-.+/.test(part))) return { role: 'council', root: 'historical_council' };
  const roots = [
    ['default_macos', home + '/Library/Application Support/fleet'],
    ['shared_threads', home + '/.local/share/fleet'],
    ['historical_home_fleet', home + '/fleet'],
    ['historical_dot_fleet', home + '/.fleet'],
  ];
  for (const [root, prefix] of roots) {
    if (path !== prefix && !path.startsWith(prefix + '/')) continue;
    const suffix = path.slice(prefix.length);
    let role = 'unknown';
    if (root === 'shared_threads' && /^\/threads\/[^/]+\/[^/]+(?:\/|$)/.test(suffix)) role = 'worker';
    else if (/^\/projects\/linear\/threads\/[^/]+(?:\/|$)/.test(suffix)) role = 'linear_coordinator';
    else if (/^\/projects\/[^/]+\/threads\/[^/]+(?:\/|$)/.test(suffix)) role = 'project_coordinator';
    else if (/^\/projects\/[^/]+\/discussions\/[^/]+(?:\/|$)/.test(suffix)) role = 'discussion';
    else if (/^\/exchange(?:\/|$)/.test(suffix)) role = 'exchange';
    return { role, root };
  }
  return { role: /\/(?:threads|discussions)\/[^/]+(?:\/|$)/.test(path) ? 'unknown' : 'owner_other', root: 'other' };
}

export function toolOf(name, input) {
  const marks = [];
  if (['Read', 'read'].includes(name)) return { category: 'read', marks };
  if (['Grep', 'Glob', 'grep', 'glob'].includes(name)) return { category: 'search', marks };
  if (name === 'Monitor') marks.push('monitor');
  if (name === 'CronCreate') marks.push('cron');
  if (!['Bash', 'bash', 'shell'].includes(name)) return { category: 'other', marks };
  const command = typeof input?.command === 'string' ? input.command : '';
  if (/\bgh\s+pr\s+checks\b[\s\S]*--watch\b/.test(command)) marks.push('watch_candidate');
  if (/\b(?:until|while)\b[\s\S]*\bsleep\b/.test(command)) marks.push('polling_loop_candidate');
  let text = command.trim().replace(/^cd\s+(?:"[^"]*"|'[^']*'|[^\s;&|]+)\s*&&\s*/, '');
  // Recognize a deliberately small lexical prefix grammar; never evaluate shell text.
  const assignment = /^(?:[A-Za-z_][A-Za-z0-9_]*=(?:"[^"]*"|'[^']*'|[^\s;&|]+)\s+)/;
  for (let at = 0; at < 8; at++) {
    const next = text.replace(assignment, '').replace(/^(?:\/usr\/bin\/)?env\s+(?:-i\s+)?/, '').replace(/^(?:\S*\/)?rtk\s+(?:proxy\s+)?/, '');
    if (next === text) break;
    text = next;
  }
  const words = text.match(/^(?:"([^"]+)"|'([^']+)'|([^\s;&|]+))(?:\s+([^\s;&|]+))?/);
  const executable = (words?.[1] ?? words?.[2] ?? words?.[3] ?? '').split('/').pop();
  const subcommand = words?.[4];
  if (executable === 'sleep') marks.push('wait_candidate');
  let category = 'other';
  if (['cat', 'head', 'tail', 'sed'].includes(executable)) category = 'read';
  else if (['rg', 'grep', 'find'].includes(executable)) category = 'search';
  else if (executable === 'gh') category = 'gh';
  else if (executable === 'cargo') category = 'cargo';
  else if (executable === 'git' && subcommand === 'diff') category = 'diff';
  else if (executable === 'fleet' && ['context', 'status'].includes(subcommand)) category = 'context';
  else if (['fleet-caveman', 'fleet-compress'].includes(executable)) category = subcommand === 'recover' ? 'recover' : 'caveman';
  return { category, marks };
}

function loadJson(path) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.size > 16 * 1024 ** 2) fail('unsafe-manifest');
    const bytes = Buffer.alloc(st.size); let used = 0;
    while (used < bytes.length) { const n = readSync(fd, bytes, used, bytes.length - used, used); if (!n) fail('short-manifest'); used += n; }
    return JSON.parse(bytes.toString());
  } finally { closeSync(fd); }
}

function sourceRoot(path) {
  if (!isAbsolute(path)) fail('unsafe-root');
  const root = resolve(path), st = lstatSync(root);
  if (!st.isDirectory() || st.isSymbolicLink()) fail('unsafe-root');
  return realpathSync.native(root);
}
function pathIn(root, name) {
  if (typeof name !== 'string' || isAbsolute(name) || name.split('/').some(p => !p || p === '.' || p === '..') || !name.endsWith('.jsonl')) fail('unsafe-replay-path');
  const path = join(root, name);
  for (let at = dirname(path); at !== root; at = dirname(at)) {
    if (at === dirname(at) || lstatSync(at).isSymbolicLink()) fail('unsafe-replay-path');
  }
  return path;
}
function discover(root, limits, issue) {
  const found = []; let entries = 0;
  function visit(dir, depth) {
    const handle = opendirSync(dir); const names = [];
    try {
      let entry;
      while ((entry = handle.readSync())) {
        if (++entries > limits.files * 4) { issue('directoryLimit'); break; }
        names.push(entry.name);
      }
    } finally { handle.closeSync(); }
    for (const name of names.sort()) {
      const path = join(dir, name); const st = lstatSync(path);
      if (st.isSymbolicLink()) { issue('symlinkSkipped'); continue; }
      if (st.isDirectory()) {
        if (depth >= limits.depth) issue('depthLimit'); else visit(path, depth + 1);
      } else if (name.endsWith('.jsonl')) {
        if (!st.isFile()) issue('nonregularSkipped');
        else if (found.length >= limits.files) issue('fileLimit');
        else found.push({ relative: relative(root, path).split(sep).join('/'), path });
      }
    }
  }
  visit(root, 1); return found;
}

function validateSnapshot(value, limits) {
  if (!object(value) || !Number.isSafeInteger(value.bytes) || value.bytes < 0 || value.bytes > limits.fileBytes ||
      !Number.isSafeInteger(value.initialBytes) || value.initialBytes < value.bytes || value.initialBytes > limits.fileBytes ||
      !Number.isSafeInteger(value.tailBytesExcluded) || value.tailBytesExcluded !== value.initialBytes - value.bytes ||
      typeof value.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(value.sha256)) fail('invalid-replay-snapshot');
}
function snapshot(path, expected, limits, onLine, issue) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const st = fstatSync(fd); const size = expected?.bytes ?? st.size;
    if (!st.isFile() || st.size < size || size > limits.fileBytes || (expected && (!Number.isSafeInteger(size) || size < 0))) fail('unsafe-source');
    const hash = createHash('sha256'); const chunk = Buffer.alloc(64 * 1024);
    let position = 0, prefixBytes = 0, pending = [], pendingLen = 0, oversized = false, lineStart = 0;
    while (position < size) {
      const n = readSync(fd, chunk, 0, Math.min(chunk.length, size - position), position);
      if (!n) fail('short-source');
      const part = chunk.subarray(0, n); position += n;
      let start = 0, at;
      while ((at = part.indexOf(10, start)) !== -1) {
        const piece = part.subarray(start, at + 1);
        if (pending.length) { for (const b of pending) hash.update(b); }
        if (!oversized && pendingLen + piece.length <= limits.lineBytes) {
          const line = pending.length ? Buffer.concat([...pending, piece], pendingLen + piece.length) : piece;
          onLine(line, lineStart);
        } else issue('lineLimit');
        prefixBytes = position - n + at + 1; lineStart = prefixBytes;
        pending = []; pendingLen = 0; oversized = false; start = at + 1;
      }
      if (start > 0) hash.update(part.subarray(0, start));
      const rest = part.subarray(start);
      if (rest.length > 0) {
        if (oversized || pendingLen + rest.length > limits.lineBytes) {
          // Keep hashing an oversized line without retaining it.
          for (const b of pending) hash.update(b);
          hash.update(rest); pending = []; pendingLen = 0; oversized = true;
        } else { pending.push(Buffer.from(rest)); pendingLen += rest.length; }
      }
    }
    if (oversized) fail('oversized-incomplete-tail');
    const sha256 = hash.digest('hex');
    if (expected && (prefixBytes !== size || sha256 !== expected.sha256)) fail('replay-digest-mismatch');
    const after = fstatSync(fd); const current = statSync(path);
    if (after.size < st.size || current.ino !== st.ino || current.dev !== st.dev) fail('source-changed');
    return expected ?? { bytes: prefixBytes, sha256, initialBytes: st.size, tailBytesExcluded: st.size - prefixBytes };
  } finally { closeSync(fd); }
}

export function analyze(options) {
  const from = utc(options.from), to = utc(options.to);
  if (from === null || to === null || from >= to) fail('usage');
  const limits = { ...LIMITS, ...options.limits };
  for (const key of Object.keys(limits)) if (!Number.isSafeInteger(limits[key]) || limits[key] < 1 || limits[key] > LIMITS[key]) fail('usage');
  const home = sourceRoot(options.home), root = sourceRoot(options.projects);
  const replay = options.replay === undefined ? null : loadJson(options.replay);
  if (options.replay !== undefined && !object(replay)) fail('invalid-replay');
  if (replay) {
    if (!Array.isArray(replay.files) || new Set(replay.files.map(f => f.relative)).size !== replay.files.length) fail('invalid-replay');
    for (const file of replay.files) {
      validateSnapshot(file, limits);
      if (typeof file.relative !== 'string' || file.relative.split('/').length > limits.depth) fail('unsafe-replay-path');
    }
    if (replay.log !== undefined) validateSnapshot(replay.log, limits);
  }
  if (replay && (replay.version !== 1 || replay.home !== home || replay.root !== root || replay.from !== options.from || replay.to !== options.to || !Array.isArray(replay.files) || replay.files.length > limits.files)) fail('invalid-replay');
  const diagnostics = Object.create(null);
  const issue = key => { diagnostics[key] = add(diagnostics[key] ?? 0, 1); };
  const calls = new Map(), tools = new Map(), results = new Map(), notifications = new Map();
  const contexts = new Map(), contextDiagnostics = { invalid: 0, limit: 0, conflicts: 0 };
  const types = { assistant: 0, user: 0, other: 0 };
  function put(map, key, value) {
    if (map.size >= limits.identities && !map.has(key)) { issue('identityLimit'); return false; }
    map.set(key, value); return true;
  }
  function parse(bytes, order) {
    if (!isUtf8(bytes)) { issue('invalidUtf8'); return; }
    let entry;
    try { entry = JSON.parse(bytes.toString()); } catch { issue('malformedRecord'); return; }
    if (!object(entry)) { issue('nonobjectRecord'); return; }
    if (entry.type === 'system' && entry.subtype === 'local_command' && typeof entry.content === 'string' && /System prompt:/.test(entry.content)) {
      const at = utc(entry.timestamp);
      if (at !== null && at >= from && at < to) {
        const key = id(entry.uuid), parsed = contextSnapshot(entry.content);
        if (!key || !parsed) contextDiagnostics.invalid++;
        else if (!contexts.has(key) && contexts.size >= Math.min(1000, limits.identities)) contextDiagnostics.limit++;
        else {
          const value = { at: entry.timestamp, session: id(entry.sessionId ?? entry.session_id), role: roleOf(entry.cwd, home).role, ...parsed };
          const old = contexts.get(key);
          if (old && JSON.stringify(old) !== JSON.stringify(value)) { old.conflict = true; contextDiagnostics.conflicts++; }
          else if (!old) contexts.set(key, value);
        }
      }
    }
    const type = ['assistant', 'user'].includes(entry.type) ? entry.type : 'other';
    types[type]++;
    if (type === 'other') return;
    const at = utc(entry.timestamp);
    if (at === null) { issue('invalidTimestamp'); return; }
    const message = entry.message;
    if (!object(message)) { issue('missingMessage'); return; }
    if (type === 'assistant') {
      if (message.model === '<synthetic>') { if (at >= from && at < to) issue('syntheticExcluded'); return; }
      const key = id(message.id);
      if (!key) { if (at >= from && at < to) issue('missingMessageId'); return; }
      const metadata = { ...roleOf(entry.cwd, home), session: id(entry.sessionId ?? entry.session_id), sidechain: entry.isSidechain === true };
      const prior = calls.get(key);
      const earlier = !prior || at < prior.at || (at === prior.at && order < prior.order);
      const call = prior ?? { at, order, metadata, usage: null, request: null, model: null, conflict: false, snapshots: 0 };
      if (prior) {
        if (prior.metadata.role !== metadata.role || prior.metadata.root !== metadata.root || prior.metadata.sidechain !== metadata.sidechain || prior.metadata.session !== metadata.session) issue('metadataDivergence');
        if (earlier) Object.assign(call, { at, order, metadata });
      }
      if (at < to) {
        const request = id(entry.requestId);
        if (entry.requestId !== undefined && entry.requestId !== null && !request) { call.conflict = true; issue('invalidRequestId'); }
        if (request && call.request && request !== call.request) call.conflict = true;
        if (request) call.request = request;
        const model = typeof message.model === 'string'
          ? (message.model.length <= 128 ? 'r:' + message.model.toWellFormed() : 'h:' + digest(message.model))
          : null;
        if (model === null || (call.model !== null && call.model !== model)) call.conflict = true;
        call.model = model;
        call.modelName = MODELS.has(message.model) ? message.model : 'other';
        const usage = object(message.usage) ? BUCKETS.map(k => message.usage[k]) : [];
        if (usage.length !== 4 || usage.some(n => !Number.isSafeInteger(n) || n < 0)) issue('invalidUsageRecord');
        else {
          if (call.usage && usage.slice(0, 3).some((n, i) => n !== call.usage[i])) call.conflict = true;
          if (!call.usage || usage[3] > call.usage[3]) call.usage = usage;
        }
        call.snapshots++;
      }
      if (!put(calls, key, call)) return;
      if (at >= to) return;
      for (const block of Array.isArray(message.content) ? message.content : []) {
        if (block?.type !== 'tool_use') continue;
        const toolId = id(block.id);
        if (!toolId) { issue('missingToolId'); continue; }
        const info = { ...toolOf(block.name, block.input), parent: key, conflict: false };
        const old = tools.get(toolId);
        if (old) {
          if (old.parent !== key || old.category !== info.category || old.marks.length !== info.marks.length || old.marks.some((m, i) => m !== info.marks[i])) old.conflict = true;
        } else put(tools, toolId, info);
      }
    } else if (at < to) {
      for (const block of Array.isArray(message.content) ? message.content : []) {
        if (block?.type === 'tool_result') {
          const toolId = id(block.tool_use_id);
          if (!toolId) { issue('missingResultId'); continue; }
          const serialized = typeof block.content === 'string' ? block.content : JSON.stringify(block.content ?? null);
          const buf = Buffer.from(serialized);
          const value = { bytes: buf.length, hash: digest(buf), conflict: false };
          const old = results.get(toolId);
          if (old) { if (old.hash !== value.hash) old.conflict = true; } else put(results, toolId, value);
        }
      }
      const texts = typeof message.content === 'string' ? message.content : Array.isArray(message.content) ? message.content.filter(b => b?.type === 'text' && typeof b.text === 'string').map(b => b.text).join('\n') : '';
      const category = texts.startsWith('<task-notification>') ? 'task_notification' : texts.startsWith('fleet: worker update') ? 'worker_update' : null;
      if (category && at >= from) {
        const event = id(entry.uuid);
        if (event) {
          if (!notifications.has(event)) put(notifications, event, category);
          else if (notifications.get(event) !== category) { put(notifications, event, 'conflict'); issue('notificationConflict'); }
        } else issue('notificationMissingId');
      }
    }
  }
  const enumeration = Object.create(null);
  const list = replay ? replay.files.map(file => ({ ...file, path: pathIn(root, file.relative) })) : discover(root, limits, key => { enumeration[key] = (enumeration[key] ?? 0) + 1; });
  if (replay) {
    if (!object(replay.enumeration) || Object.keys(replay.enumeration).some(k => !['directoryLimit', 'symlinkSkipped', 'depthLimit', 'nonregularSkipped', 'fileLimit', 'sourceTooLarge', 'byteLimit'].includes(k) || !Number.isSafeInteger(replay.enumeration[k]) || replay.enumeration[k] < 0)) fail('invalid-replay');
    Object.assign(enumeration, replay.enumeration);
  }
  const manifest = { version: 1, home, root, from: options.from, to: options.to, enumeration, files: [] };
  let scanned = 0;
  for (const file of list) {
    const path = file.path;
    const fileSize = replay ? file.bytes : lstatSync(path).size;
    if (scanned + fileSize > limits.bytes) {
      if (replay) fail('replay-byte-limit');
      enumeration.byteLimit = (enumeration.byteLimit ?? 0) + 1; continue;
    }
    if (!replay && fileSize > limits.fileBytes) { enumeration.sourceTooLarge = (enumeration.sourceTooLarge ?? 0) + 1; continue; }
    // Mid-read failure aborts: parsed records must never survive without their pinned source.
    const value = snapshot(path, replay ? file : null, { ...limits, fileBytes: Math.min(limits.fileBytes, limits.bytes - scanned) }, (bytes, offset) => parse(bytes, file.relative + '\u0000' + String(offset).padStart(16, '0')), issue);
    scanned += replay ? file.bytes : value.initialBytes;
    const { path: ignored, ...plain } = value;
    manifest.files.push({ ...plain, relative: file.relative });
  }
  const events = { wakes: 0, rotationsCompleted: 0, rotationsStarted: 0, sleeps: 0, unparseableLines: 0 };
  if (replay && (replay.log !== undefined) !== (options.daemonLog !== undefined)) fail('replay-log-cohort-changed');
  if (replay?.log && (!options.daemonLog || realpathSync(options.daemonLog) !== replay.log.path)) fail('unapproved-replay-log');
  if (options.daemonLog !== undefined) {
    if (!lstatSync(options.daemonLog).isFile() || lstatSync(options.daemonLog).isSymbolicLink()) fail('unsafe-log');
    const logPath = realpathSync(options.daemonLog);
    if (scanned + (replay?.log?.bytes ?? statSync(logPath).size) > limits.bytes) fail('log-byte-limit');
    const expected = replay?.log ?? null;
    const value = snapshot(logPath, expected, { ...limits, fileBytes: Math.min(limits.fileBytes, limits.bytes - scanned) }, bytes => {
      const match = bytes.toString().match(/^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z) fleet: (.*)\n$/);
      const at = match ? utc(match[1]) : null;
      if (at === null) { events.unparseableLines++; return; }
      if (at < from || at >= to) return;
      if (match[2].includes('woken:')) events.wakes++;
      if (match[2].includes('rotated (')) events.rotationsCompleted++;
      if (match[2].includes('rotates:')) events.rotationsStarted++;
      if (match[2].includes('sleeping:')) events.sleeps++;
    }, issue);
    manifest.log = { ...value, path: logPath };
  }
  const sessions = new Map();
  for (const call of calls.values()) {
    const session = call.metadata.session;
    if (!session) continue;
    const old = sessions.get(session);
    if (!old || call.at < old.at || (call.at === old.at && call.order < old.order)) put(sessions, session, call);
  }
  const report = {
    version: 1, window: { from: options.from, to: options.to }, scope: 'claude-retained-complete-prefixes',
    total: { ...counters(), sessions: 0 }, roles: {}, models: {}, days: {}, chains: { main: counters(), sidechain: counters() }, rootMatches: {},
    coverage: { status: 'complete_prefixes', diagnostics, enumeration: { ...enumeration }, sourceFiles: manifest.files.length, prefixBytes: 0, tailBytesExcluded: 0, depth: {} },
    identities: { observed: calls.size, inWindow: 0, conflictsExcluded: 0, usageUnknown: 0, weakRequestIdentity: 0, missingSession: 0, duplicateSnapshots: 0 },
    sessions: { firstObservedInWindow: 0, firstInputContext: 0, firstRotationComparableContext: 0, continuedWriteWithoutReadProxy: 0 },
    tools: {}, patterns: {}, notifications: { task_notification: 0, worker_update: 0 }, daemon: options.daemonLog !== undefined ? events : null,
    limitations: ['Claude only; other harness usage unmeasured', 'Roles are path-location proxies', 'Weighted score is not currency, quota or cross-model price', 'First observed in window is not session startup', 'Tool bytes and lexical patterns are not causal token savings', 'Quality and comparable post-change window unmeasured'],
  };
  for (const file of manifest.files) {
    report.coverage.prefixBytes += file.bytes;
    report.coverage.tailBytesExcluded += file.tailBytesExcluded;
    const depth = String(file.relative.split('/').length);
    report.coverage.depth[depth] = (report.coverage.depth[depth] ?? 0) + 1;
  }
  if (manifest.log) report.coverage.tailBytesExcluded += manifest.log.tailBytesExcluded;
  const eligible = new Map();
  const ordered = [...calls.entries()].filter(([, c]) => c.at >= from && c.at < to).sort((a, b) => a[1].at - b[1].at || (a[1].order < b[1].order ? -1 : a[1].order > b[1].order ? 1 : 0));
  const windowSessions = new Set();
  const previous = new Set([...calls.values()].filter(c => c.at < from && !c.conflict && c.usage).map(c => c.metadata.session).filter(Boolean));
  for (const [key, call] of ordered) {
    report.identities.inWindow++;
    report.identities.duplicateSnapshots += Math.max(0, call.snapshots - 1);
    if (call.conflict) { report.identities.conflictsExcluded++; continue; }
    if (!call.usage) { report.identities.usageUnknown++; continue; }
    if (!call.request) report.identities.weakRequestIdentity++;
    if (!call.metadata.session) report.identities.missingSession++;
    const anchor = sessions.get(call.metadata.session) ?? call;
    const role = anchor.metadata.role;
    const group = report.roles[role] ??= { ...counters(), sessions: 0, fleetLocationProxy: FLEET_ROLES.has(role), models: {} };
    const model = report.models[call.modelName] ??= counters();
    const day = report.days[new Date(call.at).toISOString().slice(0, 10)] ??= counters();
    const { total, score } = record(report.total, call);
    call.score = score; call.attributedRole = role;
    record(group, call); record(group.models[call.modelName] ??= counters(), call); record(model, call); record(day, call); record(report.chains[call.metadata.sidechain ? 'sidechain' : 'main'], call);
    report.rootMatches[anchor.metadata.root] = (report.rootMatches[anchor.metadata.root] ?? 0) + 1;
    const session = call.metadata.session;
    if (session && !windowSessions.has(session)) {
      windowSessions.add(session); report.sessions.firstObservedInWindow++;
      report.sessions.firstInputContext = add(report.sessions.firstInputContext, total - call.usage[3]);
      report.sessions.firstRotationComparableContext = add(report.sessions.firstRotationComparableContext, total);
      group.sessions++;
      const first = group.firstObserved ??= { sessions: 0, inputContext: 0, rotationComparableContext: 0, possiblyResumed: true };
      first.sessions++;
      first.inputContext = add(first.inputContext, total - call.usage[3]);
      first.rotationComparableContext = add(first.rotationComparableContext, total);
    }
    if (session && previous.has(session) && call.usage[1] > 0 && call.usage[2] === 0) report.sessions.continuedWriteWithoutReadProxy++;
    if (session) previous.add(session);
    eligible.set(key, call);
  }
  report.total.sessions = windowSessions.size;
  report.context = { snapshots: 0, roles: {}, diagnostics: contextDiagnostics,
    interpretation: 'Rounded native local-command observations, not authenticated startup or quota; first observed calls may be resumes' };
  for (const snapshot of contexts.values()) {
    if (snapshot.conflict) continue;
    const role = sessions.get(snapshot.session)?.metadata.role ?? snapshot.role;
    const group = report.context.roles[role] ??= { snapshots: 0, latest: null };
    group.snapshots++; report.context.snapshots++;
    const { session: ignoredSession, role: ignoredRole, ...publicValue } = snapshot;
    if (!group.latest || utc(publicValue.at) > utc(group.latest.at)) group.latest = publicValue;
  }
  for (const group of Object.values(report.roles)) {
    group.weightedShare = report.total.weightedUnits20 ? group.weightedUnits20 / report.total.weightedUnits20 : null;
    group.over150kWeightedShare = group.weightedUnits20 ? group.over150kUnits20 / group.weightedUnits20 : null;
    for (const model of Object.values(group.models)) {
      model.rawTokenShare = group.totalTokens ? model.totalTokens / group.totalTokens : null;
      model.weightedShare = group.weightedUnits20 ? model.weightedUnits20 / group.weightedUnits20 : null;
    }
  }
  for (const model of Object.values(report.models)) {
    model.rawTokenShare = report.total.totalTokens ? model.totalTokens / report.total.totalTokens : null;
    model.weightedShare = report.total.weightedUnits20 ? model.weightedUnits20 / report.total.weightedUnits20 : null;
  }
  const issuers = new Map();
  for (const [toolId, tool] of tools) {
    if (!eligible.has(tool.parent)) continue;
    if (tool.conflict) { issue('toolConflict'); continue; }
    const category = report.tools[tool.category] ??= { calls: 0, results: 0, serializedContentBytes: 0, issuerCalls: 0, associatedUnits20: 0, fleetAssociatedUnits20: 0 };
    category.calls++;
    const seen = issuers.get(tool.category) ?? new Set(); issuers.set(tool.category, seen);
    if (!seen.has(tool.parent)) {
      seen.add(tool.parent); category.issuerCalls++;
      const parent = eligible.get(tool.parent);
      category.associatedUnits20 = add(category.associatedUnits20, parent.score);
      if (FLEET_ROLES.has(parent.attributedRole)) category.fleetAssociatedUnits20 = add(category.fleetAssociatedUnits20, parent.score);
    }
    tool.marks.forEach(mark => { report.patterns[mark] = (report.patterns[mark] ?? 0) + 1; });
    const result = results.get(toolId);
    if (!result) { issue('toolResultMissing'); continue; }
    if (result.conflict) { issue('resultConflict'); continue; }
    category.results++; category.serializedContentBytes = add(category.serializedContentBytes, result.bytes);
  }
  for (const key of results.keys()) if (!tools.has(key)) issue('unmatchedResult');
  for (const category of notifications.values()) if (category !== 'conflict') report.notifications[category]++;
  if (Object.keys(enumeration).length || Object.keys(diagnostics).length || report.identities.conflictsExcluded || report.identities.usageUnknown || report.identities.weakRequestIdentity || report.coverage.tailBytesExcluded) report.coverage.status = 'partial';
  return { report, manifest };
}

function outputDirectory(path, projects) {
  if (!isAbsolute(path) || !basename(path) || ['.', '..'].includes(basename(path))) fail('unsafe-output');
  const parent = realpathSync.native(dirname(path));
  const final = join(parent, basename(path));
  const existing = lstatSync(final, { throwIfNoEntry: false });
  if (existing && (!existing.isDirectory() || existing.isSymbolicLink() || existing.uid !== process.getuid() || (existing.mode & 0o077) || readdirSync(final).length)) fail('unsafe-output');
  const source = statSync(realpathSync.native(projects));
  // Filesystem identity also catches case aliases and macOS firmlinks.
  for (let at = existing ? final : parent; ; at = dirname(at)) {
    const current = statSync(at);
    if (current.dev === source.dev && current.ino === source.ino) fail('output-inside-source');
    if (lstatSync(join(at, '.git'), { throwIfNoEntry: false })) fail('output-inside-git');
    if (at === dirname(at)) break;
  }
  if (!existing) mkdirSync(final, { mode: 0o700 });
  return final;
}
function atomicJson(path, value) {
  const temp = join(dirname(path), '.token-usage-' + randomUUID());
  const fd = openSync(temp, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, 0o600);
  try {
    try { writeFileSync(fd, JSON.stringify(value, null, 2) + '\n'); fsyncSync(fd); } finally { closeSync(fd); }
    renameSync(temp, path);
  } finally { if (lstatSync(temp, { throwIfNoEntry: false })) unlinkSync(temp); }
}
export function main(args) {
  let out, lock;
  try {
    const options = {};
    for (let at = 0; at < args.length; at += 2) {
      const flags = new Map([['--home', 'home'], ['--projects', 'projects'], ['--from', 'from'], ['--to', 'to'], ['--out', 'out'], ['--daemon-log', 'daemonLog'], ['--replay', 'replay']]);
      const key = flags.get(args[at]);
      if (!key || !args[at + 1] || options[key] !== undefined) fail('usage');
      options[key] = args[at + 1];
    }
    if (!['home', 'projects', 'from', 'to', 'out'].every(k => options[k]) || utc(options.from) === null || utc(options.to) === null || utc(options.from) >= utc(options.to)) fail('usage');
    out = outputDirectory(options.out, options.projects);
    const candidate = join(out, '.run-lock');
    const fd = openSync(candidate, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, 0o600); closeSync(fd);
    lock = candidate;
    const { report, manifest } = analyze(options);
    atomicJson(join(out, 'manifest.json'), manifest); atomicJson(join(out, 'report.json'), report);
    process.stdout.write(JSON.stringify({ status: report.coverage.status, calls: report.total.calls, weightedScore: report.total.weightedScore }) + '\n');
    if (report.coverage.status === 'partial') process.exitCode = 1;
  } catch (error) {
    process.stderr.write(error.message === 'usage' ? 'token-usage: invalid arguments; require --home --projects --from --to --out [--daemon-log] [--replay]\n' : 'token-usage: analysis refused; inspect source bounds, permissions, replay and a new private output directory\n');
    process.exitCode = error.message === 'usage' ? 2 : 1;
  } finally { if (lock) { try { unlinkSync(lock); } catch {} } }
}
if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) main(process.argv.slice(2));
