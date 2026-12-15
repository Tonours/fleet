import { keySelection, localStore } from './localKeys';
import { cachePrefix } from './dialogue';
import type { Scope } from './desktop';
import type { Pull } from './proofs';
import { read } from './useProofReceipts';

/** A pull request seen through its Slack requests, with or without a GitHub row. */
export const identity = (pr: Pull) => pr.repo.toLowerCase() + '#' + pr.number;

/** Local keys of one pull request: its draft, its unconfirmed send, and the mark of a request to find again. */
export const requestKeys = (scope: Scope, pr: Pull) => {
  const prefix = cachePrefix(scope) + 'review:' + identity(pr);
  return { draft: prefix + ':draft', pending: prefix + ':pending', known: prefix + ':known' };
};

/**
 * Remember that an active request exists, or forget it. False means the mark
 * could not be written: the caller must keep any other trace of the request.
 */
export function mark(key: string, pr: Pull | undefined) {
  try {
    if (!pr) localStore.removeItem(key);
    else if (!localStorage.getItem(key))
      localStore.setItem(key, JSON.stringify({ repo: pr.repo, number: pr.number }));
    return true;
  } catch {
    return false;
  }
}

const requestNames = keySelection((names, prefix) =>
  names.filter((key) => key.startsWith(prefix)).sort(),
);

/** Pull requests with an unconfirmed or known request for this source and instance. */
export function localRequests(scope: Scope): Pull[] {
  const prefix = cachePrefix(scope) + 'review:';
  try {
    return requestNames(prefix)
      .flatMap((key) => {
        const [, repo, number] = /^(.+)#(\d+):(?:pending|known)$/.exec(key.slice(prefix.length)) ?? [];
        if (!repo) return [];
        // The key is lowercase. The mark keeps the spelling of the repository.
        const saved = read<Pull>(prefix + repo + '#' + number + ':known')?.repo;
        const spelled = typeof saved === 'string' && saved.toLowerCase() === repo;
        return [{ repo: spelled ? saved : repo, number: Number(number) }];
      });
  } catch {
    return [];
  }
}
