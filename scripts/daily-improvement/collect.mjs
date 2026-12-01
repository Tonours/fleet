import { constants, closeSync, existsSync, fstatSync, lstatSync, openSync, readSync, readdirSync } from 'node:fs';
import { dirname, extname, isAbsolute, join, relative, resolve } from 'node:path';
import { isUtf8 } from 'node:buffer';
import { analyze, roleOf, toolOf, utc } from '../token-usage.mjs';
import { fail, hash, readRegular, TARGETS } from './state.mjs';

export const FLEET = ['worker', 'linear_coordinator', 'project_coordinator', 'discussion', 'exchange', 'council'];
export function windowFor(day) {
  if (!/^\d{4}-\d\d-\d\d$/.test(day) || utc(day + 'T00:00:00Z') === null) fail('invalid-day');
  const from = day + 'T00:00:00Z';
  return { from, to: new Date(Date.parse(from) + 86400000).toISOString() };
}

export function repoFile(repo, path) {
  if (typeof path !== 'string' || isAbsolute(path) || /[\u0000-\u001f\u007f\\]/.test(path)) fail('unsafe-repo-path');
  const full = resolve(repo, path), rel = relative(repo, full);
  if (!/^(?:docs\/|skills\/fleet\/references\/)/.test(rel) || extname(full) !== '.md') fail('unsafe-repo-path');
  for (let at = full; at !== repo; at = dirname(at)) {
    if (at === dirname(at) || (existsSync(at) && lstatSync(at).isSymbolicLink())) fail('unsafe-repo-path');
  }
  return full;
}

function markdownFiles(repo) {
  const files = []; let entries = 0;
  function walk(dir, depth) {
    if (depth > 8) fail('documentation-depth-limit');
    if (!existsSync(dir)) return;
    for (const name of readdirSync(dir).sort()) {
      if (++entries > 2000) fail('documentation-entry-limit');
      const path = join(dir, name), st = lstatSync(path);
      if (st.isSymbolicLink()) fail('documentation-symlink');
      if (st.isDirectory()) walk(path, depth + 1);
      else if (st.isFile() && name.endsWith('.md') && !/[\u0000-\u001f\u007f]/.test(relative(repo, path))) {
        files.push(relative(repo, path));
        if (files.length > 1000) fail('documentation-file-limit');
      }
    }
  }
  walk(join(repo, 'docs'), 0); walk(join(repo, 'skills/fleet/references'), 0);
  return files;
}

function document(path) {
  const bytes = readRegular(path, 128 * 1024);
  if (!isUtf8(bytes)) fail('document-encoding');
  return bytes.toString();
}

const unsupportedMarkdown = text => /\r(?!\n)/.test(text) || text.includes('$$') || text.split('\n').some(line =>
  /^ {0,3}<[A-Za-z/?!]/.test(line) || (/(`{3,}|~{3,})/.test(line) && !/^(`{3,}|~{3,})/.test(line)));
function simpleParagraphs(text) {
  const lines = text.split('\n'), allowed = Array(lines.length).fill(false);
  for (let start = 0; start < lines.length;) {
    let end = start; while (end < lines.length && lines[end].trim()) end++;
    allowed.fill(!/[`<\\]/.test(lines.slice(start, end).join('\n')), start, end); start = end + 1;
  }
  return allowed;
}

export function hasFragment(text, fragment) {
  if (!fragment) return true;
  if (unsupportedMarkdown(text) || /<[A-Za-z!/]/.test(text)) return false;
  const seen = new Map(); let fence = null;
  const allowed = simpleParagraphs(text);
  for (const [index, line] of text.split('\n').entries()) {
    const mark = line.match(/^(`{3,}|~{3,})(.*)$/);
    if (mark) {
      if (!fence) fence = mark[1];
      else if (mark[1][0] === fence[0] && mark[1].length >= fence.length && !mark[2].trim()) fence = null;
      continue;
    }
    if (fence || !allowed[index]) continue;
    const heading = line.match(/^#{1,6}\s+(.+?)(?:\s+#+)?\s*$/);
    if (!heading) continue;
    // Complex inline Markdown is outside this deliberately conservative oracle.
    if (/[`*_[\]<>\\]/.test(heading[1])) continue;
    const slug = heading[1].toLowerCase().replace(/[^\p{L}\p{N}_\-\s]/gu, '').replace(/\s/g, '-');
    const count = seen.get(slug) ?? 0; seen.set(slug, count + 1);
    if (slug + (count ? '-' + count : '') === fragment) return true;
  }
  return false;
}

export function brokenLinks(repo) {
  const files = markdownFiles(repo), issues = [];
  for (const path of TARGETS) {
    const full = repoFile(repo, path);
    if (!existsSync(full)) continue;
    const text = document(full);
    if (unsupportedMarkdown(text)) continue;
    const allowed = simpleParagraphs(text);
    let fence = null, offset = 0, comment = false;
    for (const [index, line] of text.split('\n').entries()) {
      if (comment || line.includes('<!--')) {
        comment = line.lastIndexOf('<!--') > line.lastIndexOf('-->') || (comment && !line.includes('-->'));
        offset += line.length + 1; continue;
      }
      const mark = line.match(/^(`{3,}|~{3,})/);
      if (mark) {
        if (!fence) fence = mark[1];
        else if (mark[1][0] === fence[0] && mark[1].length >= fence.length && !line.slice(mark[0].length).trim()) fence = null;
        offset += line.length + 1; continue;
      }
      const plain = line.replace(/^(?:[-*+]|\d{1,9}[.)]) /, '');
      if (!fence && allowed[index] && /^[^\s>]/.test(plain) && !/^(?:[-*+]|\d{1,9}[.)])\s/.test(plain)) {
        for (const match of line.matchAll(/(?<!!)\[[^\]\n]+\]\(([^()\s]+\.md(?:#[\p{L}\p{N}_-]+)?)\)/gu)) {
          const href = match[1];
          if (/^[a-z][a-z\d+.-]*:/i.test(href) || href.startsWith('/')) continue;
          const [destination, fragment] = href.split('#');
          let old;
          try { old = repoFile(repo, relative(repo, resolve(dirname(full), destination))); } catch { continue; }
          if (existsSync(old)) continue;
          const original = match[0];
          if (text.split(original).length !== 2) continue;
          const candidates = files.filter(f => f !== path && f.split('/').pop() === destination.split('/').pop())
            .filter(f => hasFragment(document(repoFile(repo, f)), fragment)).slice(0, 8);
          if (!candidates.length) continue;
          const id = 'link-' + hash([path, original]).slice(0, 16);
          issues.push({ id, path, original, href, sourceHash: hash(text), offset: offset + match.index,
            candidates: candidates.map((file, index) => ({ id: 'r' + index, file })),
            context: utf8Prefix(line.slice(Math.max(0, match.index - 160), match.index + original.length + 160), 1000) });
        }
      }
      offset += line.length + 1;
    }
  }
  return issues;
}

export function applyLink(repo, issue, replacementId) {
  if (!TARGETS.includes(issue.path)) fail('patch-target');
  const current = brokenLinks(repo).find(x => x.id === issue.id && x.path === issue.path);
  if (!current || current.sourceHash !== issue.sourceHash) fail('stale-link-evidence');
  const candidate = current.candidates.find(x => x.id === replacementId);
  if (!candidate) fail('unknown-replacement');
  const full = repoFile(repo, issue.path), text = document(full);
  let target = relative(dirname(full), repoFile(repo, candidate.file)).split('/').map(part => encodeURIComponent(part).replace(/[!'()*]/g, char => '%' + char.charCodeAt(0).toString(16))).join('/');
  const fragment = issue.href.split('#')[1];
  if (fragment) target += '#' + fragment;
  if (/[\s()<>\\]/.test(target) || /^[a-z][a-z\d+.-]*:/i.test(target) || hash(text) !== current.sourceHash) fail('unsafe-generated-link');
  const updated = current.original.slice(0, -current.href.length - 1) + target + ')';
  if (text.slice(current.offset, current.offset + current.original.length) !== current.original) fail('link-offset-changed');
  const output = text.slice(0, current.offset) + updated + text.slice(current.offset + current.original.length);
  if (output === text) fail('empty-link-patch');
  return { path: issue.path, before: text, after: output };
}

export function sampledTools(projects, manifest, home, window) {
  const counts = { markedErrors: 0, notMarkedErrors: 0, readCalls: 0, files: 0, skipped: 0, bytes: 0 };
  const tools = new Map(), results = new Map();
  const chosen = manifest.files.map(file => ({ ...file, full: join(projects, file.relative) }))
    .filter(file => { try { return lstatSync(file.full).mtimeMs >= Date.parse(window.from); } catch { counts.skipped++; return false; } })
    .sort((a, b) => hash(a.relative).localeCompare(hash(b.relative))).slice(0, 8);
  for (const file of chosen) {
    if (file.bytes > 8 * 1024 ** 2) { counts.skipped++; continue; }
    const fd = openSync(file.full, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    let data;
    try {
      const st = fstatSync(fd);
      if (!st.isFile() || st.size < file.bytes) fail('sample-source-changed');
      data = Buffer.alloc(file.bytes); let used = 0;
      while (used < data.length) { const n = readSync(fd, data, used, data.length - used, used); if (!n) fail('short-sample'); used += n; }
      if (hash(data) !== file.sha256) fail('sample-source-changed');
    } finally { closeSync(fd); }
    counts.files++; counts.bytes += data.length;
    for (const line of data.toString().split('\n')) {
      if (!line) continue;
      let entry; try { entry = JSON.parse(line); } catch { counts.skipped++; continue; }
      if (!entry || typeof entry !== 'object' || Array.isArray(entry)) { counts.skipped++; continue; }
      const at = utc(entry.timestamp);
      if (at === null || at < Date.parse(window.from) || at >= Date.parse(window.to)) continue;
      if (!FLEET.includes(roleOf(entry.cwd, home).role)) continue;
      for (const block of Array.isArray(entry.message?.content) ? entry.message.content : []) {
        if (block?.type === 'tool_use' && typeof block.id === 'string') tools.set(block.id, toolOf(block.name, block.input).category);
        if (block?.type === 'tool_result' && typeof block.tool_use_id === 'string') results.set(block.tool_use_id, block.is_error === true);
        if (tools.size + results.size > 10000) fail('sample-identity-limit');
      }
    }
  }
  for (const [id, error] of results) if (tools.has(id)) counts[error ? 'markedErrors' : 'notMarkedErrors']++;
  counts.readCalls = [...tools.values()].filter(x => x === 'read' || x === 'search').length;
  return { ...counts, policy: 'at most eight mtime-eligible files ordered by path hash; sampled flags are not confirmed defects' };
}

export function utf8Prefix(text, limit) {
  let end = Math.min(text.length, limit);
  while (Buffer.byteLength(text.slice(0, end)) > limit || (end && /[\uD800-\uDBFF]/.test(text[end - 1]))) end--;
  return text.slice(0, end);
}

export function buildPack(report, sample, reviews, links, window, linkCoverage = 'bounded-scan') {
  const roles = Object.fromEntries(FLEET.filter(k => report.roles[k]).map(k => [k, Object.fromEntries(
    ['calls', 'totalTokens', 'weightedUnits20', 'over150kCalls', 'output_tokens'].map(field => [field, report.roles[k][field]]))]));
  const evidence = [];
  if (Object.values(roles).some(x => x.calls)) evidence.push({ id: 'usage', kind: 'context_growth', counts: roles });
  if (sample.readCalls) evidence.push({ id: 'reads', kind: 'repeated_reads', counts: { sampledReadCalls: sample.readCalls } });
  if (sample.markedErrors || sample.notMarkedErrors) evidence.push({ id: 'sample', kind: 'tool_failures', counts: sample });
  for (const review of reviews.slice(0, 6)) evidence.push({ id: review.id, kind: 'review_quality', head: review.head, label: 'unverified', text: utf8Prefix(review.text, 2000), truncated: Buffer.byteLength(review.text) > 2000 });
  for (const link of links.slice(0, 4)) evidence.push({ id: link.id, kind: 'broken_link', target: link.path, context: link.context,
    replacements: link.candidates.map(x => ({ id: x.id, file: x.file })) });
  const pack = { version: 1, rubric: 'rubric-1', window, coverage: 'Claude location-proxy metrics; sampled tool flags; Pi/Codex usage unmeasured', linkCoverage, evidence: evidence.slice(0, 12) };
  if (Buffer.byteLength(JSON.stringify(pack)) > 32 * 1024) fail('pack-limit');
  return pack;
}

export function collect(config, day, reviews = [], linksAvailable = true) {
  const window = windowFor(day);
  const { report, manifest } = analyze({ home: config.home, projects: config.projects, ...window });
  const sample = sampledTools(config.projects, manifest, config.home, window);
  let links = [], linkCoverage = linksAvailable ? 'bounded-scan' : 'repository-unavailable';
  if (linksAvailable) try {
    const found = brokenLinks(config.repo); links = found.slice(0, 4);
    if (found.length > links.length) linkCoverage = 'bounded-partial';
  } catch { linkCoverage = 'unavailable'; }
  return { day, window, report, manifest, sample, links, reviews, linkCoverage, pack: buildPack(report, sample, reviews, links, window, linkCoverage) };
}
