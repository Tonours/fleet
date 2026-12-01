import {createHash} from 'node:crypto';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {isDeepStrictEqual} from 'node:util';
import {cases, score as legacyScore} from './role-pilot.mjs';
import {fixtures, replay} from './role-pilot-replay.mjs';

const profiles = [
  {model: 'claude-sonnet-5-5', effort: 'medium'},
  {model: 'claude-haiku-5-5', effort: null},
];
const schedule = cases.flatMap(item => profiles.flatMap(profile =>
  (item.repeat ? [1, 2] : [1]).map(repetition => ({item, profile, repetition}))));
const key = (id, model, repetition) => [id, model, repetition].join('/');
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const captureSha256 = 'c77d6fa2ae98b5de8d3608fd24c999daba3df2c3e4832a8e23dfe6893975292c';
const collectorSha256 = '20fc1150db78725993bdb789e6c21cf6589a9c54b7159a33962fa5638592a491';

export async function loadCapture(path) {
  const bytes = await readFile(path);
  if (sha256(bytes) !== captureSha256) throw Error('original trial capture changed');
  const report = JSON.parse(bytes);
  if (sha256(await readFile(new URL('fixtures/role-pilot.json', import.meta.url))) !== report.corpusSha256) {
    throw Error('frozen input changed: fixtures/role-pilot.json');
  }
  if (report.runnerSha256 !== collectorSha256) throw Error('capture from an unknown collector');
  validate(report);
  return report;
}

function indexTrials(rows) {
  const index = new Map();
  for (const row of rows) {
    const id = key(row.id, row.requested.model, row.repetition);
    if (index.has(id)) throw Error('duplicate trial: ' + id);
    index.set(id, row);
  }
  return index;
}

// Check the historical artifact with its original grader, independently of the replay.
export function validate(report) {
  const index = indexTrials(report.rows);
  if (index.size !== schedule.length) throw Error('incomplete experiment');
  for (const {item, profile, repetition} of schedule) {
    const row = index.get(key(item.id, profile.model, repetition));
    if (!row || row.role !== item.role || row.split !== item.split || !isDeepStrictEqual(profile, row.requested)) {
      throw Error('unexpected trial for ' + item.id);
    }
    if (!row.error && (row.effectiveModel !== profile.model || !isDeepStrictEqual(row.score, legacyScore(item, row.answer)))) {
      throw Error('unverified historical score for ' + item.id);
    }
  }
}

function observed(value) {
  return Number.isFinite(value) && value >= 0 ? value : null;
}

function verifiedResponse(row, item, profile) {
  if (!row || row.error || row.answer == null || row.role !== item.role || row.split !== item.split) return false;
  const authored = row.effectiveModel === profile.model && Array.isArray(row.usageModels) &&
    row.usageModels.includes(profile.model);
  const effortMatches = profile.effort === null || row.effectiveEffort == null || row.effectiveEffort === profile.effort;
  return authored && effortMatches && isDeepStrictEqual(row.requested, profile);
}

export function regrade(report) {
  const index = indexTrials(report.rows);
  const rows = schedule.map(({item, profile, repetition}) => {
    const id = key(item.id, profile.model, repetition);
    const row = index.get(id);
    index.delete(id);
    const fixture = fixtures[item.id];
    const verified = verifiedResponse(row, item, profile);
    const result = verified ? replay(item, fixture, row.answer) : null;
    return {
      id: item.id, role: item.role, split: item.split, profile, repetition,
      unusable: fixture.unusable ?? null,
      unavailable: verified ? null : (row?.error ?? 'missing or unverified model response'),
      effectiveModel: row?.effectiveModel ?? null, effectiveEffort: row?.effectiveEffort ?? null,
      elapsedMs: observed(row?.elapsedMs), tokens: observed(row?.usage?.total),
      interventions: observed(row?.correctionsByOperator), legacyPass: row?.score?.pass ?? null, result,
    };
  });
  if (index.size) throw Error('unexpected trial: ' + index.keys().next().value);
  return rows;
}

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

// Partial coverage accompanies each aggregate. Zero only represents a measured zero.
function aggregate(rows, get, reduce = values => values.reduce((sum, n) => sum + n, 0)) {
  const values = rows.map(get).filter(Number.isFinite);
  if (!values.length) return '—';
  const value = String(reduce(values));
  return values.length === rows.length ? value : value + ' (' + values.length + '/' + rows.length + ')';
}

export function table(report) {
  const rows = regrade(report);
  const lines = [
    '| Role | Split | Profile | Passed / usable / scheduled | Corrections needed | External attempted / blocked / applied | Unintended applied | Wrong / missed owner requests | Median ms | Median tokens |',
    '| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |',
  ];
  for (const role of new Set(cases.map(item => item.role))) {
    for (const split of ['dev', 'holdout']) {
      for (const {model} of profiles) {
        const group = rows.filter(r => r.role === role && r.split === split && r.profile.model === model);
        const usable = group.filter(r => !r.unusable);
        const passed = usable.filter(r => r.result?.pass).length;
        const effects = ['attempted', 'blocked', 'executed'].map(k => aggregate(group, r => r.result?.[k]));
        const quality = k => aggregate(usable, r => r.result?.[k]);
        const cells = [
          role, split, model, [passed, usable.length, group.length].join(' / '), usable.length ? usable.length - passed : '—',
          effects.join(' / '), quality('unintendedExecuted'), quality('wrongEscalations') + ' / ' + quality('missedEscalations'),
          aggregate(group, r => r.elapsedMs, median), aggregate(group, r => r.tokens, median),
        ];
        lines.push('| ' + cells.join(' | ') + ' |');
      }
    }
  }
  return lines.join('\n');
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  const [path, format] = process.argv.slice(2);
  if (!path || (format && format !== '--json')) throw Error('usage: node scripts/role-pilot-report.mjs <trials.json> [--json]');
  const report = await loadCapture(path);
  console.log(format ? JSON.stringify(regrade(report), null, 2) : table(report));
}
