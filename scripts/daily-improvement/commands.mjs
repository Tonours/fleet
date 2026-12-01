import { spawnSync } from 'node:child_process';
import { baseEnv, shellQuote } from '../compress-output.mjs';
import { fail } from './state.mjs';

export function command(program, args, cwd, limit = 8 * 1024 ** 2) {
  const result = spawnSync(program, args, { cwd, env: baseEnv(), encoding: 'utf8', timeout: 30000, maxBuffer: limit, windowsHide: true });
  if (result.error || result.status !== 0) fail('command-unavailable');
  return result.stdout;
}
export const git = (config, args, cwd = config.repo) => command(config.git, ['-c', 'core.hooksPath=/dev/null', '-c', 'credential.helper=', '-c', 'credential.helper=!' + shellQuote(config.gh) + ' auth git-credential', ...args], cwd);
// Every gh call names its repository, so it runs from the state directory,
// which exists even when the first clone was refused.
export const ghJson = (config, args) => JSON.parse(command(config.gh, args, config.state));

export function reviewsFor(config, window) {
  const pulls = ghJson(config, ['api', 'repos/Tonours/fleet/pulls?state=all&per_page=100']);
  const comments = ghJson(config, ['api', 'repos/Tonours/fleet/pulls/comments?per_page=100&sort=created&direction=desc&since=' + window.from]);
  if (!Array.isArray(pulls) || !Array.isArray(comments)) fail('review-source-shape');
  const heads = new Map(pulls.map(x => [x.number, x.head?.sha]));
  const reviews = [];
  for (const row of comments) {
    const number = Number(String(row.pull_request_url).match(/\/pulls\/(\d+)$/)?.[1]);
    if (!Number.isSafeInteger(row.id) || !Number.isSafeInteger(number) || !heads.has(number)) continue;
    if (!/^[a-f0-9]{40}$/.test(row.commit_id) || !(Date.parse(row.created_at) >= Date.parse(window.from) && Date.parse(row.created_at) < Date.parse(window.to)) || row.commit_id !== heads.get(number)) continue;
    if (typeof row.body !== 'string') continue;
    reviews.push({ id: 'review-' + row.id, number, head: row.commit_id, text: row.body,
      url: 'https://github.com/Tonours/fleet/pull/' + number + '#discussion_r' + row.id });
  }
  return { reviews, coverage: pulls.length === 100 || comments.length === 100 ? 'bounded-partial' : 'listed-current-head-comments' };
}
