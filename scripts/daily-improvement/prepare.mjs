import { existsSync, mkdtempSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { applyLink } from './collect.mjs';
import { command, ghJson, git } from './commands.mjs';
import { effectOnce, fail, fingerprint, hash, privateDir, readJson, writeJson } from './state.mjs';

const REPOSITORY = 'Tonours/fleet';
const remoteUrl = 'https://github.com/Tonours/fleet.git';
export function ensureRepository(config) {
  const marker = join(config.state, 'repository.json');
  const identity = { repository: REPOSITORY, path: config.repo };
  if (!existsSync(config.repo) && !existsSync(marker)) {
    const staged = mkdtempSync(join(config.state, '.clone-'));
    try {
      git(config, ['clone', '--no-tags', remoteUrl, staged], config.state);
      writeJson(marker, { ...identity, staged }, true);
    } finally { if (!existsSync(marker)) rmSync(staged, { recursive: true, force: true }); }
  }
  if (!existsSync(marker)) fail('unmanaged-repository');
  const record = readJson(marker);
  if (record.path !== config.repo || record.repository !== REPOSITORY) fail('unmanaged-repository');
  if (record.staged !== undefined) {
    if (typeof record.staged !== 'string' || dirname(record.staged) !== config.state || !/^\.clone-[A-Za-z0-9_-]+$/.test(basename(record.staged))) fail('unmanaged-repository');
    if (!existsSync(config.repo)) {
      if (!existsSync(record.staged)) fail('repository-staging-missing');
      privateDir(record.staged); renameSync(record.staged, config.repo);
    }
    else if (existsSync(record.staged)) fail('repository-promotion-conflict');
    writeJson(marker, identity);
  }
  if (!existsSync(config.repo)) fail('repository-missing');
  const origin = git(config, ['config', '--get', 'remote.origin.url']).trim();
  if (origin.toLowerCase() !== remoteUrl.toLowerCase()) fail('repository-origin');
  if (existsSync(join(config.repo, '.git/index.lock'))) fail('locked-analysis-repository');
  if (git(config, ['status', '--porcelain']).trim()) fail('dirty-analysis-repository');
  git(config, ['fetch', '--no-tags', 'origin', 'main']);
  const base = git(config, ['rev-parse', 'refs/remotes/origin/main']).trim();
  if (!/^[a-f0-9]{40}$/.test(base)) fail('invalid-base');
  git(config, ['checkout', '--detach', base]);
  return base;
}

const fields = 'headRefName,headRefOid,url,state,isDraft,isCrossRepository,headRepositoryOwner,headRepository';
const sameRepository = pr => pr.isCrossRepository === false && pr.headRepositoryOwner?.login?.toLowerCase() === 'tonours' && pr.headRepository?.name?.toLowerCase() === 'fleet';
function recordedBranches(state) {
  const days = state && join(state, 'days');
  if (!days || !existsSync(days)) return new Set();
  return new Set(readdirSync(days).filter(day => /^\d{4}-\d\d-\d\d$/.test(day)).flatMap(day => {
    const receipt = join(days, day, 'effects/prepare.result.json');
    return existsSync(receipt) ? [readJson(receipt).value?.branch] : [];
  }));
}
export function openDrafts(config) {
  const prs = ghJson(config, ['pr', 'list', '--repo', REPOSITORY, '--state', 'open', '--limit', '100', '--json', fields]);
  if (!Array.isArray(prs) || prs.length >= 100) fail('open-pr-coverage');
  const owned = recordedBranches(config.state);
  return prs.filter(x => sameRepository(x) && owned.has(x.headRefName));
}

export function lookupPr(config, branch, commit) {
  // --head searches retained PR metadata; it does not require a live branch ref.
  const prs = ghJson(config, ['pr', 'list', '--repo', REPOSITORY, '--state', 'all', '--head', branch, '--limit', '100', '--json', fields]);
  if (!Array.isArray(prs) || prs.length >= 100) fail('ambiguous-publication');
  const owned = prs.filter(sameRepository);
  if (owned.length > 1) fail('ambiguous-publication');
  if (!owned.length) return undefined;
  const pr = owned[0];
  if (pr.headRefName !== branch || !/^[a-f0-9]{40}$/.test(pr.headRefOid) || (commit !== undefined && (pr.headRefOid !== commit || (pr.state === 'OPEN' && pr.isDraft !== true))) || !/^https:\/\/github\.com\/Tonours\/fleet\/pull\/\d+$/i.test(pr.url)) fail('publication-mismatch');
  return { url: pr.url, state: pr.state, branch, commit: pr.headRefOid };
}

export async function prepareLink(config, dayDir, day, base, collection, action) {
  const issue = collection.links.find(x => action.evidence.includes(x.id) && x.path === action.target);
  if (!issue) fail('missing-link-proof');
  const key = fingerprint('broken_link', issue.path);
  const branch = 'auto/fleet-improve-' + day.replaceAll('-', '') + '-' + key.slice(0, 12);
  const input = { day, base, key, issue: issue.id, sourceHash: issue.sourceHash, replacementId: action.replacementId };
  // Missing result after a claimed preparation stays unknown; its worktree is never removed or rerun here.
  return effectOnce(join(dayDir, 'effects'), 'prepare', input, async () => {
    const patch = applyLink(config.repo, issue, action.replacementId);
    const dir = join(privateDir(join(config.state, 'worktrees')), branch.split('/').pop());
    if (existsSync(dir)) fail('existing-preparation');
    git(config, ['worktree', 'add', '-b', branch, dir, base]);
    writeFileSync(join(dir, patch.path), patch.after);
    git(config, ['-c', 'core.whitespace=blank-at-eol,blank-at-eof,space-before-tab,cr-at-eol', 'diff', '--check'], dir);
    const changed = git(config, ['diff', '--name-only'], dir).trim().split('\n');
    if (changed.length !== 1 || changed[0] !== patch.path || hash(git(config, ['show', base + ':' + patch.path])) !== hash(patch.before)) fail('patch-boundary');
    git(config, ['add', '--', patch.path], dir);
    git(config, ['-c', 'commit.gpgsign=false', 'commit', '-m', 'docs: repair a verified relative link'], dir);
    const commit = git(config, ['rev-parse', 'HEAD'], dir).trim();
    if (!/^[a-f0-9]{40}$/.test(commit)) fail('invalid-prepared-commit');
    return { day, key, branch, commit, base, dir, path: patch.path };
  });
}

export async function publish(config, dayDir, prepared) {
  const effects = join(dayDir, 'effects');
  const claimed = existsSync(join(effects, 'create.intent.json'));
  if (claimed && readJson(join(effects, 'create.intent.json')).inputHash !== hash(prepared)) fail('effect-input-changed');
  const observed = lookupPr(config, prepared.branch, claimed ? undefined : prepared.commit);
  const existing = observed && observed.commit !== prepared.commit ? { ...observed, commit: prepared.commit, latestCommit: observed.commit, stale: true } : observed;
  if (existing) {
    for (const name of ['push', 'create']) if (existsSync(join(effects, name + '.intent.json')))
      await effectOnce(effects, name, prepared, () => fail('reconciled-effect-only'), () => name === 'push' ? { pushed: true } : existing);
    return existing;
  }
  if (openDrafts(config).length) fail('existing-improvement-pr');
  if (!existsSync(join(effects, 'push.intent.json'))) {
    git(config, ['fetch', '--no-tags', 'origin', 'main']);
    if (git(config, ['rev-parse', 'refs/remotes/origin/main']).trim() !== prepared.base) fail('publication-base-changed');
  }
  await effectOnce(effects, 'push', prepared, async () => {
    git(config, ['push', '--force-with-lease=refs/heads/' + prepared.branch + ':', 'origin', prepared.commit + ':refs/heads/' + prepared.branch], prepared.dir);
    return { pushed: true };
  }, async () => {
    const line = git(config, ['ls-remote', '--heads', 'origin', 'refs/heads/' + prepared.branch]).trim();
    if (line.split(/\s+/)[0] !== prepared.commit) return undefined;
    return { pushed: true };
  });
  return effectOnce(effects, 'create', prepared, async () => {
    const body = join(dayDir, 'pr-body.md');
    const text = `Repair one verified broken relative Markdown link.\n\n## What\n- Change only the link destination in ${prepared.path}.\n- Daily improvement marker: ${prepared.day}/${prepared.key}.\n\n## Why\n- The original target is absent and the replacement is a regular repository document.\n- This draft needs review; no merge is requested.\n\n## How to test\n- Re-run the link oracle against the pinned base and inspect the one-href diff.\n`;
    writeFileSync(body, text, { mode: 0o600 });
    command(config.gh, ['pr', 'create', '--repo', REPOSITORY, '--draft', '--base', 'main', '--head', prepared.branch, '--title', 'docs: repair a verified relative link', '--body-file', body], prepared.dir);
    const found = lookupPr(config, prepared.branch, prepared.commit);
    if (!found) fail('publication-not-observed');
    return found;
  }, async () => lookupPr(config, prepared.branch, prepared.commit));
}
