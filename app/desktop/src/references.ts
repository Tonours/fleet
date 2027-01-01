import { label, memberPull, type Reading } from './desktop';
import { pullState } from './facts';
import { shortName } from './names';

type Facts = { title?: string; status?: string };
export type Reference = Facts & {
  url: string;
  kind: 'pull' | 'issue' | 'linear' | 'web';
  label: string;
  host: string;
};

export function webUrl(raw: string) {
  if (raw.length > 4096 || !/^https:\/\/[^/]/i.test(raw) || /[\s\\\p{Cc}\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/u.test(raw)) return;
  try {
    const url = new URL(raw);
    if (url.hostname && !url.username && !url.password) return url;
  } catch {
    // Invalid Markdown destinations stay plain text.
  }
}

const repoPattern = /^[\w.-]+\/[\w.-]+$/;
const validRepo = (name: string) => repoPattern.test(name) && !name.split('/').some(s => /^\.+$/.test(s));
function repoInScope(repo: string, owners: Set<string>) {
  return owners.size === 0 || owners.has(repo.split('/')[0].toLowerCase());
}

export function pullUrl(repo: string, number: number) {
  return validRepo(repo) && Number.isSafeInteger(number) && number > 0
    ? 'https://github.com/' + repo + '/pull/' + number
    : undefined;
}

function unique(map: Map<string, string | null>, key: string, repo: string) {
  if (!map.has(key)) map.set(key, repo);
  else if (map.get(key)?.toLowerCase() !== repo.toLowerCase()) map.set(key, null);
}

function linearIssue(url: URL) {
  if (url.host !== 'linear.app') return;
  const match = /^\/(?:([\w-]+)\/)?issue\/([a-z][\w]*-[1-9]\d*)(?:\/([^/]+))?\/?$/i.exec(url.pathname);
  if (!match) return;
  return { team: match[1], id: match[2].toUpperCase(), slug: match[3] };
}

// Index only facts in the current snapshot. Never request metadata while rendering a message.
export function referenceIndex(board?: Reading) {
  const owners = new Set(board?.desktop.githubOrgs?.map(owner => owner.toLowerCase()));
  // Unrecognized keys are often standards like UTF-8 or SHA-256.
  const ticketPrefixes = new Set(['PRD', 'ENG']);
  const tickets = new Map<string, { url: string; team?: string; title: string } | null>();
  const facts = new Map<string, Facts>();
  const numbers = new Map<string, string | null>();
  const names = new Map<string, string | null>();
  function add(row: { repo: string; number: number }, data?: Facts) {
    if (!pullUrl(row.repo, row.number) || !repoInScope(row.repo, owners)) return;
    const repo = row.repo.toLowerCase();
    unique(numbers, String(row.number), row.repo);
    unique(names, repo.split('/')[1], row.repo);
    if (data) facts.set(repo + '#' + row.number, data);
  }
  for (const row of board?.desktop.history.items ?? []) add(row);
  for (const row of board?.desktop.watch ?? []) add(row);
  for (const mission of board?.desktop.missions ?? []) {
    const ticket = mission.ticket;
    const url = ticket?.url && webUrl(ticket.url);
    const issue = url && linearIssue(url);
    if (ticket && url && issue && issue.id === ticket.identifier.toUpperCase()) {
      ticketPrefixes.add(issue.id.split('-')[0]);
      const known = tickets.get(issue.id);
      // A team key can occur in two Linear workspaces.
      tickets.set(issue.id, known === null || (known !== undefined && known.team !== issue.team)
        ? null
        : { url: url.href, team: issue.team, title: ticket.title });
    }
    for (const member of mission.members) {
      const pull = memberPull(member);
      if (!member.pr || !pull) continue;
      const state = label(member.pr.state);
      // Merged or closed, a PR no longer moves.
      const status = member.pr.state === 'OPEN' ? pullState(state, board!) : state;
      add(pull, { title: shortName(mission.name, board!), status });
    }
  }
  for (const row of board?.prs?.requests ?? []) add(row, { title: row.title, status: 'Review demandée' });
  for (const group of board?.prs?.groups ?? [])
    for (const row of group.items) add(row, { title: row.title, status: pullState(row.fact, board!) });
  return { facts, numbers, names, owners, tickets, ticketPrefixes };
}
export type Index = ReturnType<typeof referenceIndex>;

export function describe(raw: string, index: Index): Reference | undefined {
  const parsed = webUrl(raw);
  if (!parsed) return;
  const { host, pathname, href: url } = parsed;
  if (/^(?:www\.)?github\.com\.?$/.test(parsed.hostname) && index.owners.size &&
      !index.owners.has(pathname.split('/')[1]?.toLowerCase())) return;
  if (host === 'github.com') {
    const match = /^\/([\w.-]+\/[\w.-]+)\/(pull|issues)\/([1-9]\d*)(?:\/|$)/.exec(pathname);
    if (match) {
      const label = match[1] + '#' + match[3];
      const pull = match[2] === 'pull';
      return { host, url, kind: pull ? 'pull' : 'issue', label, ...(pull && index.facts.get(label.toLowerCase())) };
    }
  }
  const issue = linearIssue(parsed);
  if (issue) {
    const known = index.tickets.get(issue.id);
    let title = known && known.team === issue.team ? known.title : undefined;
    if (!title && issue.slug) {
      try {
        const words = decodeURIComponent(issue.slug).replaceAll('-', ' ');
        title = words.charAt(0).toUpperCase() + words.slice(1);
      } catch {
        // The identifier is still useful if the optional slug cannot be decoded.
      }
    }
    return { host, url, kind: 'linear', label: issue.id, title };
  }
  return { host, url, label: raw, kind: 'web' };
}

// A repository heading scopes the list below it. A different heading ends that scope.
export function sectionRepo(raw: string) {
  const match = /^\s*(?:#{1,6}\s+|\*\*|__|`)?([\w.-]+\/[\w.-]+)(?=\s|:|\*\*|`|$)/.exec(raw);
  return match && validRepo(match[1]) ? match[1] : undefined;
}

export function textReferences(text: string, index: Index, repo?: string) {
  const parts: (string | { text: string; url: string })[] = [];
  let start = 0;
  let current = repo;
  const pattern = /https?:\/\/[^\s<>"`]+|(?<![\w./-])(?:(?:([\w.-]+\/[\w.-]+)\s*)?#([1-9]\d{0,12})(?!\w)|((?:[A-Z][A-Z0-9_]{0,31}|prd|eng)-[1-9]\d{0,12})(?![\w-]))/g;
  for (const match of text.matchAll(pattern)) {
    const at = match.index;
    const [, fullRepo, number, ticket] = match;
    let label = match[0];
    let url: string | undefined;
    if (number) {
      const hint = text.slice(Math.max(0, at - 100), at).match(/([\w.-]+)\s+$/)?.[1]?.toLowerCase();
      const named = hint ? index.names.get(hint) : undefined;
      const resolved = fullRepo ?? (named === null ? undefined : named ?? current ?? index.numbers.get(number));
      if (resolved) {
        // Even an excluded repository scopes the following bare numbers.
        if (fullRepo || named) current = resolved;
        if (repoInScope(resolved, index.owners)) url = pullUrl(resolved, Number(number));
      }
    } else if (ticket) {
      const id = ticket.toUpperCase();
      const known = index.tickets.get(id);
      if (known !== null && index.ticketPrefixes.has(id.split('-')[0])) {
        url = known?.url ?? 'https://linear.app/issue/' + id;
      }
    } else {
      label = label.replace(/[.,;:!?)\]]+$/, '');
      url = webUrl(label)?.href;
    }
    if (!url) continue;
    if (at > start) parts.push(text.slice(start, at));
    parts.push({ text: label, url });
    start = at + label.length;
  }
  if (start < text.length) parts.push(text.slice(start));
  return parts;
}
