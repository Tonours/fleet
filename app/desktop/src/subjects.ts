import type { AgentExactRef, ObservedAgent } from './agents';
import type { Member, Reading } from './desktop';
import { memberState } from './facts.ts';
import { exactSubjectKey, inFull, standing, toldApart } from './agents.ts';
import { questionAlone, watchdog } from './question.ts';
import type { Waiting } from './waiting';

/** « Tous les sujets », in the order of the page. */
export const titles = {
  wait: 'À toi',
  fail: 'En échec',
  quiet: 'Sans activité',
  work: 'Au travail',
  done: 'Fini',
  rest: 'En pause',
  other: 'Autres activités',
};
export type Kind = keyof typeof titles;
/** The state that a title names, if it names one. */
export const named = (title: string) => (Object.keys(titles) as Kind[]).find((kind) => titles[kind] === title);

export interface Row {
  /** The id of its thread, for a subject. */
  id: string;
  name: string;
  /** Its whole name and its project, for the tooltip. */
  whole?: string;
  /** What it does, or what it waits for. */
  does: string;
  /** The exact agent that its page shows. */
  agent?: AgentExactRef;
  /** What the owner is asked, when no agent of the reading asks it. */
  request?: Waiting;
}

export interface Group {
  /** Absent for what a number counts: the head of the page says it. */
  kind?: Kind;
  rows: Row[];
}

/**
 * `memberState` decides. An agent that goes on is at work, gives no sign without a terminal, or has stopped for now.
 * The terminal of a placed work may not be read yet: its machine says when no agent runs there.
 */
export function kindOf(member: Member, board: Reading): Kind {
  const terminal = member.pane?.state ?? '';
  switch (memberState(member, board).kind) {
    case 'waiting':
      return 'wait';
    case 'failed':
      return 'fail';
    case 'done':
      return 'done';
    case 'silent':
      return 'quiet';
    case 'going':
      if (member.state === 'starting') return 'work';
      if (['blocked', 'sleeping'].includes(member.state) || ['idle', 'done'].includes(terminal)) return 'rest';
      if (member.remote && !terminal) return member.base === 'No agent running' ? 'quiet' : 'work';
      return terminal === 'working' ? 'work' : 'quiet';
  }
}

/** What a request says after a name. « Ce qui t’attend » begins the text that no short question sums up. */
export const asks = ({ question, line }: Waiting) =>
  question && !watchdog(question.text) && !questionAlone(question.text) ? 'attend ta décision' : line;

/** Every agent of the reading once, under what it is now, then the activities that belong to no subject. */
export function everySubject(board: Reading, waits: readonly Waiting[], agents: readonly ObservedAgent[]): Group[] {
  const rows: Record<Kind, Row[]> = { wait: [], fail: [], quiet: [], work: [], done: [], rest: [], other: [] };
  const byExact = new Map<string, Member>(
    board.desktop.missions.flatMap((mission) =>
      mission.members.map((member) => [`${mission.id}\0${member.id}\0${member.generation ?? ''}`, member] as const),
    ),
  );
  const byMember = new Map<string, Member[]>();
  for (const mission of board.desktop.missions) {
    for (const member of mission.members) {
      const list = byMember.get(member.id) ?? [];
      list.push(member);
      byMember.set(member.id, list);
    }
  }
  /** What each agent waits for: the first of its requests. */
  const asked = new Map(waits.map((one) => [one.thread, asks(one)] as const).reverse());
  const seen = new Set<string>();
  const seenThreads = new Set<string>();
  /** A blocked terminal has one row, and no check of one is lost. */
  const checks = new Set(waits.filter(({ check }) => check?.kind === 'blocked'));

  for (const item of agents) {
    const { key, thread, exactRef, project, statusLabel, sourceLabel, fullName, name } = item;
    const row = { id: thread?.member ?? key, name: toldApart(item, agents), whole: inFull(item) };
    const exactKey = exactRef ? `${exactRef.missionId}\0${exactRef.memberId}\0${exactRef.generation ?? ''}` : undefined;
    const member = (exactKey ? byExact.get(exactKey) : undefined) ?? (thread ? byMember.get(thread.member)?.[0] : undefined);
    if (member) {
      const dedupeKey = exactKey ?? member.id;
      if (seen.has(dedupeKey)) continue;
      seen.add(dedupeKey);
      const uniqueThread = (byMember.get(member.id)?.length ?? 0) === 1;
      if (uniqueThread) seenThreads.add(member.id);
      /** An older daemon gives no session: it names the terminal of a thread by the id of that thread. */
      const own = member.remote
        ? undefined
        : [...checks].find(({ check }) => (check!.id ? check!.id === member.session : check!.agent === member.id));
      if (own && member.pane?.state === 'blocked') checks.delete(own);
      rows[kindOf(member, board)].push({
        ...row,
        does: (uniqueThread ? asked.get(member.id) : undefined) ?? standing(item),
        agent: exactRef ?? undefined,
      });
    } else if (item.source === 'other' && statusLabel === 'Bloqué') {
      const request = [...checks].find(({ whole }) => whole?.toLowerCase() === (fullName ?? name).toLowerCase());
      if (request) checks.delete(request);
      rows.wait.push({ ...row, does: 'bloqué dans son terminal', request });
    } else {
      rows.other.push({ ...row, whole: sourceLabel, does: [statusLabel, project].filter(Boolean).join(' · ') });
    }
  }
  for (const request of waits) {
    const { key: id, name, whole, line, thread, check } = request;
    if (seenThreads.has(thread ?? '') || (check?.kind === 'blocked' && !checks.has(request))) continue;
    rows.wait.push({ id, name: name ?? line, whole, does: name ? asks(request) : '', request });
  }

  /** As the app asks them. A terminal that no check names comes last. */
  const turn = ({ id, request }: Row) => {
    const at = waits.findIndex((one) => one === request || one.thread === id);
    return at < 0 ? waits.length : at;
  };
  rows.wait.sort((a, b) => turn(a) - turn(b));

  return (Object.keys(titles) as Kind[]).flatMap((kind) => (rows[kind].length ? [{ kind, rows: rows[kind] }] : []));
}

/** What a number counts, as it was told: its name, and what it did then. */
export interface Counted {
  /** The thread whose page opens. */
  id: string;
  /** Exact subject key when known, to disambiguate colliding thread ids across missions. */
  key?: string;
  name: string;
  does?: string;
}

/** What a number counts, each once and nothing else. One that left the reading keeps its line. */
export function only(groups: readonly Group[], counted: readonly Counted[]): Group[] {
  const all = groups.flatMap((group) => group.rows);
  const byKey = new Map(all.flatMap((row) => (row.agent ? [[exactSubjectKey(row.agent), row] as const] : [])));
  const byId = new Map<string, Row[]>();
  for (const row of all) {
    const list = byId.get(row.id);
    if (list) list.push(row);
    else byId.set(row.id, [row]);
  }
  return [
    {
      rows: counted.map(({ id, key, name, does }) => {
        const sameId = byId.get(id);
        const row =
          (key ? byKey.get(key) : sameId?.length === 1 ? sameId[0] : undefined) ?? {
            id: key ?? id,
            does: 'ne figure plus dans le relevé',
          };
        return { ...row, name, does: does ?? row.does };
      }),
    },
  ];
}

/** The subjects one after the other, as the page lists them. */
export const order = (groups: readonly Group[]) => groups.flatMap((group) => group.rows.flatMap(({ agent }) => agent ?? []));

/** The words that follow a name, without what the title over them says. A whole sentence stays as it was written. */
export function beside(words: string, kind?: Kind) {
  const low = /[.?!…]$/.test(words) ? words : words.replace(/^\p{Lu}(?=[\p{Ll}’])/u, (letter) => letter.toLowerCase());
  const said = kind && titles[kind].toLowerCase();
  if (!said || !low.startsWith(said) || /^\p{L}/u.test(low.slice(said.length))) return low;
  return low.slice(said.length).replace(/^[\s:,·]+/, '');
}
