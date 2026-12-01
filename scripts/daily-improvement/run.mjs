import { existsSync, lstatSync, readdirSync, rmdirSync, rmSync } from 'node:fs';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { collect, windowFor } from './collect.mjs';
import { reviewsFor } from './commands.mjs';
import { runDurable } from './durable.mjs';
import { runWeekly } from './weekly.mjs';
import { invokePi, validateAnswer } from './pi.mjs';
import { ensureRepository, lookupPr, openDrafts, prepareLink, publish } from './prepare.mjs';
import { coded, disposition, effectOnce, evidenceEligible, fail, fingerprint, hash, HISTORY_LIMIT, privateDir, readJson, readRegular, registerActions, withOwner, writeJson } from './state.mjs';
import { recorded } from './routine.mjs';

export const LEGACY_SOURCES = ['scripts/token-usage.mjs', 'scripts/compress-output.mjs', 'scripts/compression-fixtures.mjs', ...['package.json', 'package-lock.json', 'state.mjs', 'collect.mjs', 'commands.mjs', 'weekly.mjs', 'durable.mjs', 'pi.mjs', 'prepare.mjs', 'run.mjs', 'install.mjs'].map(x => 'scripts/daily-improvement/' + x)];

export const SOURCES = [...LEGACY_SOURCES, ...['routine', 'launchd', 'editor'].map(name => 'scripts/daily-improvement/' + name + '.mjs')];

export function loadConfig(path, expected, inventory = SOURCES) {
  if (!isAbsolute(path) || !/^[a-f0-9]{64}$/.test(expected) || hash(readRegular(path)) !== expected) fail('config-pin');
  const st = lstatSync(path);
  if (st.uid !== process.getuid() || (st.mode & 0o077)) fail('config-permissions');
  const config = readJson(path);
  if (Object.keys(config).sort().join() !== 'binaries,gh,git,home,mode,node,pi,projects,repo,shell,sources,state,version' || config.version !== 1 || !['live', 'shadow'].includes(config.mode)) fail('config-shape');
  for (const key of ['home', 'projects', 'state', 'repo', 'node', 'pi', 'gh', 'git', 'shell']) if (typeof config[key] !== 'string' || !isAbsolute(config[key])) fail('config-path');
  if (config.repo !== join(config.state, 'repo')) fail('config-repository');
  const root = dirname(path);
  if (Object.keys(config.sources).sort().join() !== [...inventory].sort().join()) fail('source-inventory');
  for (const source of inventory) if (hash(readRegular(join(root, source), 4 * 1024 ** 2)) !== config.sources[source]) fail('source-pin');
  for (const key of ['node', 'pi', 'gh', 'git', 'shell']) if (hash(readRegular(config[key], 128 * 1024 ** 2)) !== config.binaries[key]) fail('binary-pin');
  return config;
}

function priorDays(state, day) {
  const days = join(state, 'days');
  if (!existsSync(days)) return [];
  const older = readdirSync(days).filter(x => /^\d{4}-\d\d-\d\d$/.test(x) && x < day && existsSync(join(days, x, 'report.json'))).sort();
  if (!older.length) return [];
  const missing = [];
  for (let date = Date.parse(older.at(-1) + 'T00:00:00Z') + 86400000; date < Date.parse(day + 'T00:00:00Z'); date += 86400000) {
    missing.push(new Date(date).toISOString().slice(0, 10));
    if (missing.length >= 366) break;
  }
  return missing;
}

function prune(state, day) {
  const days = join(state, 'days'), now = Date.parse(day + 'T00:00:00Z');
  for (const name of readdirSync(days)) {
    if (!/^\d{4}-\d\d-\d\d$/.test(name)) fail('unexpected-day-entry');
    const path = join(days, name), st = lstatSync(path);
    if (!st.isDirectory() || st.isSymbolicLink()) fail('unsafe-day-entry');
    const age = (now - Date.parse(name + 'T00:00:00Z')) / 86400000;
    if (age > 30) {
      for (const file of ['collection.json', 'judge.json', 'judge-input.json']) if (existsSync(join(path, file))) rmSync(join(path, file));
      const receipt = join(path, 'effects/judge.result.json');
      if (existsSync(join(path, 'report.json')) && existsSync(receipt)) {
        const result = readJson(receipt);
        if (!result.value.expired) writeJson(receipt, { inputHash: result.inputHash, value: { expired: true, outputHash: hash(result.value), model: result.value.model, usage: result.value.usage } });
      }
    }
    if (age > 90) {
      for (const file of ['report.json', 'audit.json']) if (existsSync(join(path, file))) rmSync(join(path, file));
      const prepared = join(path, 'prepared.json');
      if (existsSync(prepared) && readJson(prepared).skipped === true) rmSync(prepared);
      if (readdirSync(path).length === 0) rmdirSync(path);
    }
  }
}

export async function runDay(config, day, adapters = {}) {
  windowFor(day);
  return withOwner(config.state, () => recorded(config, async () => {
    const days = privateDir(join(config.state, 'days'));
    prune(config.state, day);
    if (!existsSync(join(days, day)) && readdirSync(days).length >= 1000) fail('daily-register-full');
    const dayDir = privateDir(join(days, day));
    const reportPath = join(dayDir, 'report.json');
    if (existsSync(reportPath)) return readJson(reportPath);
    privateDir(join(config.state, 'work'));
    const collectionPath = join(dayDir, 'collection.json'), judgePath = join(dayDir, 'judge.json'), preparedPath = join(dayDir, 'prepared.json');
    let stage = 'collect';
    const handlers = {
      audit: async () => {
        stage = 'audit';
        // The day keeps its own receipt, even an unavailable one: a later week
        // rewrites the global pointer, and later days retry the source.
        const receipt = join(dayDir, 'audit.json');
        if (!existsSync(receipt)) writeJson(receipt, runWeekly(config, day, adapters.auditSource));
      },
      collect: async () => {
        stage = 'collect';
        if (existsSync(collectionPath)) return;
        let base, repositoryCoverage = 'available';
        try { base = (adapters.repository ?? ensureRepository)(config); }
        catch (error) {
          if (!['dirty-analysis-repository', 'locked-analysis-repository', 'command-unavailable'].includes(error.message)) throw error;
          base = null; repositoryCoverage = error.message;
        }
        const registry = join(config.state, 'actions.json');
        if (existsSync(registry)) {
          const records = readJson(registry);
          for (const record of Object.values(records)) if (record.state === 'prepared' && record.pr) {
            const remote = (adapters.lookup ?? lookupPr)(config, record.pr.branch);
            if (!remote) fail('prepared-pr-missing');
            if (remote.commit !== record.pr.commit) { record.stale = true; record.pr.latestCommit = remote.commit; }
            if (remote.state === 'MERGED') record.state = 'merged';
            else if (remote.state === 'CLOSED') record.state = 'rejected';
          }
          writeJson(registry, records);
        }
        const source = (adapters.reviews ?? reviewsFor)(config, windowFor(day));
        const value = (adapters.collect ?? collect)(config, day, source.reviews, base !== null);
        writeJson(collectionPath, { day, window: value.window, report: value.report, sample: value.sample,
          links: value.links.slice(0, 4), pack: value.pack, manifestHash: hash(value.manifest ?? {}),
          linkCoverage: value.linkCoverage ?? 'unknown', repositoryCoverage, base, reviewCoverage: source.coverage }, true);
      },
      judge: async () => {
        stage = 'judge';
        if (existsSync(judgePath)) return;
        const data = readJson(collectionPath);
        const records = existsSync(join(config.state, 'actions.json')) ? readJson(join(config.state, 'actions.json')) : {};
        const evidence = data.pack.evidence.filter(e => {
          const key = fingerprint(e.kind, e.kind === 'broken_link' ? e.target : '');
          return evidenceEligible(e, records[key]);
        });
        const input = join(dayDir, 'judge-input.json');
        const stored = existsSync(input), claimed = existsSync(join(dayDir, 'effects/judge.intent.json'));
        if (claimed && !stored) fail('effect-unknown');
        const pack = stored && claimed ? readJson(input) : { ...data.pack, evidence };
        if (!stored || !claimed) writeJson(input, pack, !stored);
        const judge = claimed || pack.evidence.length
          ? await effectOnce(join(dayDir, 'effects'), 'judge', pack, () => (adapters.pi ?? invokePi)({ ...config, work: join(config.state, 'work') }, pack))
          : { version: 1, status: 'no_action', actions: [], model: null, usage: null, gate: 'no-new-evidence' };
        validateAnswer({ version: judge.version, status: judge.status, actions: judge.actions }, pack);
        registerActions(config.state, day, judge.actions, hash(config), pack.evidence);
        writeJson(judgePath, judge, true);
      },
      prepare: async () => {
        stage = 'prepare';
        if (existsSync(preparedPath)) return;
        const data = readJson(collectionPath);
        const records = readJson(join(config.state, 'actions.json'));
        const action = Object.values(records).find(x => x.category === 'broken_link' && x.state === 'proposed' && data.pack.evidence.some(e => e.kind === x.category && hash(e) === x.evidenceHash && x.evidence.includes(e.id)));
        const unresolved = readdirSync(join(config.state, 'days')).filter(x => x !== day).some(other => ['push', 'create'].some(name => {
          const dir = join(config.state, 'days', other, 'effects');
          return existsSync(join(dir, name + '.intent.json')) && !existsSync(join(dir, name + '.result.json'));
        }));
        const reason = config.mode !== 'live' ? 'shadow' : data.base === null ? 'repository-unavailable' : !action ? 'no-qualifying-action' : unresolved ? 'prior-publication-unknown' : (adapters.openDrafts ?? openDrafts)(config).length ? 'open-job-pr' : null;
        if (reason) {
          writeJson(preparedPath, { skipped: true, reason }, true); return;
        }
        const prepared = await (adapters.prepare ?? prepareLink)(config, dayDir, day, data.base, data, action);
        writeJson(preparedPath, prepared, true);
      },
      publish: async () => {
        stage = 'publish';
        const prepared = readJson(preparedPath);
        const publication = prepared.skipped ? null : await (adapters.publish ?? publish)(config, dayDir, prepared);
        const records = readJson(join(config.state, 'actions.json'));
        if (publication) {
          records[prepared.key].state = 'prepared'; records[prepared.key].pr = publication;
          if (publication.stale) records[prepared.key].stale = true;
          writeJson(join(config.state, 'actions.json'), records);
        }
        const data = readJson(collectionPath), judge = readJson(judgePath);
        // A task checkpointed before the audit phase existed resumes past it.
        await handlers.audit(); stage = 'publish';
        const report = { version: 1, day, status: 'completed', audit: readJson(join(dayDir, 'audit.json')), window: data.window, actions: judge.actions, publication,
          publicationStatus: prepared.skipped ? prepared.reason : 'prepared',
          actionStates: Object.values(records).map(({ category, target, state, label, stale = false, history = [] }) => ({ category, target, state, label, stale, historyFull: history.length >= HISTORY_LIMIT })),
          metrics: data.report, manifestHash: data.manifestHash ?? hash(data.manifest ?? {}), configVersion: hash(config), judgmentStatus: judge.status,
          model: judge.model, overheadUsage: judge.usage, gate: judge.gate ?? null, skippedDays: priorDays(config.state, day),
          coverage: { metrics: data.report.coverage.status, tools: data.sample, reviews: data.reviewCoverage, links: data.linkCoverage ?? 'unknown', repository: data.repositoryCoverage ?? 'unknown', harnesses: 'Claude only; Pi/Codex usage unmeasured' },
          claims: 'Recommendations are hypotheses; scores and tokens do not prove savings or task quality.' };
        writeJson(reportPath, report, true); writeJson(join(config.state, 'latest.json'), report);
      },
    };
    const outcome = await runDurable(config.state, day, hash({ day, mode: config.mode, rubric: 'rubric-1' }), handlers);
    if (outcome.status !== 'completed') {
      prune(config.state, day);
      const effects = join(dayDir, 'effects');
      const pending = existsSync(effects) && readdirSync(effects).some(x => x.endsWith('.intent.json') && !existsSync(join(effects, x.replace('.intent.json', '.result.json'))));
      const report = { version: 1, day, status: pending ? 'unknown' : 'blocked', stage, reason: outcome.error ? coded(outcome.error.message, 'daily-phase-failed') : 'daily-aborted' };
      writeJson(join(config.state, 'latest.json'), report);
      return report;
    }
    if (!existsSync(reportPath)) return { version: 1, day, status: 'expired', reason: 'completed-artifacts-expired-no-replay' };
    const report = readJson(reportPath); prune(config.state, day); return report;
  }));
}

export async function main(args) {
  if (args[0] === '--config' && args[2] === '--config-hash' && ['capabilities', 'editor', 'edit'].includes(args[4])) {
    try {
      const config = loadConfig(args[1], args[3]);
      const { ownerCommand } = await import('./editor.mjs');
      return await ownerCommand(config, dirname(args[1]), args.slice(4));
    } catch (error) {
      const code = error.routineCode ?? 'apply';
      return { status: 'error', code, message: error.routineCode ? error.message : 'Check the pinned installation and file permissions before retrying.' };
    }
  }
  const options = {}; let action = 'run';
  for (let i = 0; i < args.length; i++) {
    if (['run', 'status', 'report', 'decide'].includes(args[i])) { action = args[i]; continue; }
    if (!['--config', '--config-hash', '--day', '--key', '--state', '--label'].includes(args[i]) || Object.hasOwn(options, args[i]) || args[i + 1] === undefined) fail('usage');
    options[args[i]] = args[++i];
  }
  const config = loadConfig(options['--config'], options['--config-hash']);
  if (action === 'decide') return withOwner(config.state, () => disposition(config.state, options['--key'], options['--state'], options['--label']));
  if (action !== 'run') {
    const path = join(config.state, 'latest.json');
    return existsSync(path) ? readJson(path) : { status: 'never-run' };
  }
  if (Intl.DateTimeFormat().resolvedOptions().timeZone !== 'Europe/Paris') fail('host-timezone');
  const day = options['--day'] ?? new Date(Date.now() - 86400000).toISOString().slice(0, 10);
  return runDay(config, day);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main(process.argv.slice(2)).then(result => {
  process.stdout.write(JSON.stringify(result) + '\n');
  if (result.status === 'error') process.exitCode = result.code === 'busy' ? 75 : 1;
  if (['blocked', 'unknown'].includes(result.status)) process.exitCode = 1;
}).catch(() => { process.stderr.write('fleet-improvement: refused; check private status and installation\n'); process.exitCode = 1; });
