import { dateLabel, present, sourceFreshness, type Failure } from './board.ts';
import type { Cursor, Member, Mission, Reading } from './desktop';
import type { Decided, DecidedItem, Moved, MovedPull, MovedThread } from './dialogue';
import { memberState, silence } from './facts.ts';
import { capital, distinctNames, wholeName } from './names.ts';
import { counted, inWords, some, sorted } from './waiting.ts';

const day = (at: string) => new Date(at).toDateString();

/** What waits for the owner, counted. A late source is told in the menu, a request left out is told here. */
export function headline({
  board,
  now,
  opened,
  answered,
  ...options
}: {
  board: Reading;
  now: string;
  /** When this device opened Fleet before, if it ever did. */
  opened: string | null;
  /** The owner has answered since the window opened. */
  answered?: boolean;
  committed?: readonly string[];
  error?: Failure | null;
}): { text: string; leftOut: string | null; complete: boolean } {
  const { questions, verifications, omitted } = present(board, options);
  const complete = ['fresh', 'idle'].includes(sourceFreshness(board, options).kind);
  const text =
    counted(questions.length, verifications.length) ||
    `${answered ? 'Plus rien' : 'Rien'} ne t’attend${complete ? '' : ' dans ce relevé'}.`;
  const left = omitted.total;
  return {
    text: !answered && (!opened || day(opened) !== day(now)) ? `Bonjour. ${text}` : text,
    leftOut: left
      ? `${capital(some(left, 'demande'))} ${left > 1 ? 'ne sont' : 'n’est'} pas dans ce relevé.`
      : null,
    complete,
  };
}

/** The two lists of one interval, with the board they were asked from. */
interface Lists {
  board: Reading;
  moved: Moved;
  decided: Decided;
  /** The counts of `moved` that join two readings. One subject can be in both, so there are at least this many. */
  least?: { prs: boolean; deleted: boolean };
}
/** What a reading is asked for: an opening of the window, during a visit. */
export interface Asked {
  raised: object;
  visit: number;
}
/** The lists of a reading, with what a mark of it sends back. */
export interface Listed extends Lists, Asked {
  from: number;
  cursor: Cursor;
}

/** In the order they are told: failures first. */
const kinds = ['failed', 'silent', 'done', 'closed', 'going'] as const;
type Kind = (typeof kinds)[number];
/** Among failures, the ones nobody works on come first. */
const agents = ['stopped', 'silent', 'working'] as const;

export interface Subject {
  /** Its mission in the snapshot, or the one its root would have. */
  id: string;
  /** Its agents stay the same when its mission takes another id: a ticket came, or it left the board. */
  members: readonly string[];
  name: string;
  /** Its whole name and its ticket, for the tooltip. */
  whole: string;
  kind: Kind;
  /** The thread whose page opens. */
  thread: string;
  agent: (typeof agents)[number];
  /** For how long this agent has given no sign. */
  quiet: string;
  /** What became of its PRs. */
  outcome: string | null;
  /** When it moved last, or the last sign of a silent agent. */
  at: string | null;
  fact: string;
  last: number;
}

export type Opens =
  | { to: 'subject'; subject: Subject }
  | { to: 'subjects'; title: string; subjects: Subject[] }
  | { to: 'pulls'; pulls?: readonly MovedPull[] }
  | { to: 'decided'; decided: Decided };

/** Words, with the names and the numbers that open something. */
export type Sentence = (string | { text: string; opens: Opens })[];

/** What the Chief tells at one time. Its words never change. */
export interface Telling {
  /** Its rank among all that this window told. Two of them can have the same time. */
  nth: number;
  at: string;
  /** The one of an opening. The others are news. */
  opening?: boolean;
  paragraphs: Sentence[][];
}

export interface Line {
  key: string;
  /** Null for what has no state of its own. */
  kind: Kind | null;
  title: string;
  whole?: string;
  at: string | null;
  fact: string | null;
  opens: Opens | null;
}

/** The third column: the present of what moved, then the decisions. */
export interface Column {
  /** The opening that it tells. */
  raised: object;
  since: string;
  lines: Line[];
  decided: {
    title: Sentence;
    shown: DecidedItem[];
    more: { text: string; opens: Opens } | null;
  } | null;
}

/** For the nouns that take « un ». */
const many = (n: number, noun: string) => `${inWords(n)} ${noun}${n > 1 ? 's' : ''}`;
const pulls = (n: number) => `${n > 1 ? inWords(n) : 'une'} PR`;
const verb = (n: number, one: string, several: string) => (n > 1 ? several : one);
const and = <T>(items: T[]): (T | string)[] =>
  items.flatMap((item, i) => (i === 0 ? [item] : [i === items.length - 1 ? ' et ' : ', ', item]));

export const plain = (sentence: Sentence) =>
  sentence.map((part) => (typeof part === 'string' ? part : part.text)).join('');

const days = (date: Date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000;

/** The last reading, as a person says it. */
export function since(last: string, now: string): string {
  const from = new Date(last);
  const today = new Date(now);
  const gone = days(today) - days(from);
  const hour = from.getHours();
  const time = dateLabel(last, last, from);
  const said = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat('fr-FR', { ...options, timeZone: 'UTC' }).format(days(from) * 86_400_000);
  if (gone < 1) return hour >= 5 && hour < 12 && today.getHours() >= 12 ? 'Depuis ce matin' : `Depuis ${time}`;
  if (gone === 1) return hour >= 18 ? 'Depuis hier soir' : `Depuis hier, ${time}`;
  if (gone < 7) return `Depuis ${said({ weekday: 'long' })}`;
  return `Depuis le ${from.getDate() === 1 ? '1er' : from.getDate()} ${said({ month: 'long' })}`;
}

const over = ({ state, pr }: Member) => state === 'resolved' || pr?.state === 'MERGED';
const working = ({ state, pane, activity }: Member) =>
  state === 'working' && pane?.state === 'working' && !activity?.stalled;
/** A closed PR or a stop only says that the work goes no further. */
const finished = ({ pr, base, fact }: Member) =>
  pr?.state === 'MERGED' || /^(#\d+ · )?(Merged|Finished|Report complete)\b/.test(base ?? fact);
const sign = ({ activity }: Member) => Date.parse(activity?.at ?? '') || 0;

/** A subject that waits for the owner is told by its request. */
const waits = ({ decisions, members }: Mission, board: Reading) =>
  decisions.length > 0 || members.some((member) => memberState(member, board).kind === 'waiting');

/** A subject before its name, which depends on the ones told with it. */
interface Found extends Omit<Subject, 'name' | 'whole'> {
  /** Its mission, or the agent that signs its questions when the mission has no other name. */
  signature: string;
}

/** One subject by its present, which all its agents make: finished, else failed, else silent, else going on. */
function describe({ id, name, root, members }: Mission, board: Reading, rows: MovedThread[] = []): Found {
  const states = new Map(members.map((member) => [member, memberState(member, board)]));
  const live = members.filter((member) => !over(member));
  const busy = live.find(working);
  const failed = live.filter((member) => states.get(member)?.kind === 'failed');
  const quiet = live.filter(({ activity }) => activity?.stalled).sort((a, b) => sign(b) - sign(a));
  /** A coordinator that only waits for its workers does not hold the subject open (`board/topic.rs`). */
  const counted = members.filter(
    (member) =>
      member.id !== root || members.length === 1 || member.pr || ['failed', 'blocked'].includes(member.state),
  );
  const left = counted.filter((member) => !over(member));
  const ready = left.filter((member) => states.get(member)?.kind === 'done');
  const ended = !busy && !quiet.length && ready.length === left.length;
  const [kind, lead]: [Kind, Member] = ended
    ? ready.length || counted.some(finished)
      ? ['done', ready[0] ?? counted.find(finished)]
      : ['closed', counted[0]]
    : failed.length
      ? ['failed', failed.find((member) => !working(member)) ?? failed[0]]
      : quiet.length && !busy
        ? ['silent', quiet[0]]
        : ['going', busy ?? left[0]];
  /**
   * A failure is in the hands of its own agent (`lead`) or its coordinator, never of another worker:
   * when one worker handles its own failure while another failed worker is stopped, `lead` is that
   * unhandled stopped worker so both the wording ("son agent est arrêté") and the link open it.
   */
  const hands = [lead, ...live.filter((member) => member.id === root)];
  const mute = quiet.find((member) => hands.includes(member));
  const agent = hands.some(working) ? 'working' : mute ? 'silent' : 'stopped';
  const still = silence(mute?.activity ?? null, board.at);
  const tended = { agent, quiet: still[0].toLowerCase() + still.slice(1) } as const;
  const [fact] = states.get(lead)!.text.split(' · ');
  const news = rows.reduce<MovedThread | null>((last, row) => (last && last.last > row.last ? last : row), null);
  const own = members.find(({ slug }) => slug === name);
  return {
    id,
    members: members.map((member) => member.id),
    signature: own?.project ? `${own.project}/${name}` : name,
    kind,
    thread: (
      hands.find(working) ??
      mute ??
      [...hands, ...live].find(({ state }) => state !== 'resolved') ??
      lead
    ).id,
    ...tended,
    outcome: outcome(ready, counted, kind),
    at: kind === 'silent' ? (lead.activity?.at ?? null) : (news?.at ?? null),
    fact: kind === 'failed' ? `${fact}, ${tending([tended])}` : fact,
    last: news?.last ?? 0,
  };
}

function outcome(ready: Member[], counted: Member[], kind: Kind) {
  const count = (state: string) => counted.filter(({ pr }) => pr?.state === state).length;
  if (ready.length) return verb(ready.length, 'sa PR est prête à fusionner', 'ses PR sont prêtes à fusionner');
  const [n, end] = kind === 'closed' ? [count('CLOSED'), 'fermée'] : [count('MERGED'), 'fusionnée'];
  return n ? verb(n, `sa PR est ${end}`, `ses PR sont ${end}s`) : null;
}

/** Who takes care of subjects that failed. They all have an agent in the same state. */
function tending(subjects: Pick<Subject, 'agent' | 'quiet'>[]) {
  const [{ agent, quiet }] = subjects;
  if (subjects.length > 1)
    return {
      working: 'leurs agents s’en occupent',
      silent: 'leurs agents sont sans activité depuis plus de dix minutes',
      stopped: 'leurs agents sont arrêtés',
    }[agent];
  return {
    working: 'son agent s’en occupe',
    silent: `son agent est ${quiet}`,
    stopped: 'son agent est arrêté',
  }[agent];
}

/** Where a thread stands without its board, in the words of the daemon (`thread_fact` in `board/topic.rs`). */
const facts = {
  starting: 'Starting',
  working: 'Working',
  blocked: 'le chief décide',
  sleeping: 'Sleeping',
  failed: 'Failed',
};
const ends = { merged: 'Merged', closed: 'PR closed', done: 'Finished', owner: 'Stopped' };

/** Threads that the snapshot no longer has, in the shape of a mission it has: the same rules read both. */
function gone(root: string, rows: MovedThread[]): Mission {
  const members = rows.map(({ thread, label, state, failed, resolution, pr }): Member => {
    const end = ends[resolution ?? (pr?.state === 'closed' ? 'closed' : 'done')];
    return {
      id: thread,
      slug: label,
      project: '',
      state,
      stage: '',
      fact: state === 'resolved' ? end : failed ? 'Checks failed' : facts[state],
      note: null,
      session: null,
      wake: null,
      pane: null,
      activity: null,
      pr: pr && { ...pr, state: pr.state.toUpperCase() },
    };
  });
  const { label } = rows.find(({ thread }) => thread === root) ?? rows[0];
  return { id: `thread:${root}`, root, name: label, fact: '', members, decisions: [] };
}

/** The daemon says an agent silent after ten minutes without a sign (`daemon/asks.rs`). */
const SILENT_AFTER = 10 * 60_000;
const rank = ({ kind, agent }: Found) =>
  kinds.indexOf(kind) * agents.length + (kind === 'failed' ? agents.indexOf(agent) : 0);

/** The board with the subjects that it no longer has, as the lists tell them, and what moved in each. */
function complete({ board, moved }: Pick<Lists, 'board' | 'moved'>) {
  const missions = board.desktop.missions.filter(({ members }) => members.length);
  const home = (id: string) => missions.find(({ members }) => members.some((member) => member.id === id));
  const rows = new Map<Mission, MovedThread[]>();
  const lost = new Map<string, MovedThread[]>();
  for (const row of moved.threads) {
    /** A mission keeps its root when the agent of it has left the board. */
    const mission = home(row.thread) ?? home(row.root) ?? missions.find(({ root }) => root === row.root);
    if (mission) rows.set(mission, [...(rows.get(mission) ?? []), row]);
    else lost.set(row.root, [...(lost.get(row.root) ?? []), row]);
  }
  for (const [root, group] of lost) {
    const mission = gone(root, group);
    missions.push(mission);
    rows.set(mission, group);
  }
  /** A name is read on the board, the one of a lost thread too. */
  return { board: { ...board, desktop: { ...board.desktop, missions } }, rows };
}

/** The subjects that moved, in the order they are told, and the ones that did not. The snapshot does the grouping. */
function gather(lists: Pick<Lists, 'board' | 'moved'>) {
  const { board, rows } = complete(lists);
  const told: Found[] = [];
  const still: Found[] = [];
  let withheld = false;
  for (const mission of board.desktop.missions) {
    if (waits(mission, board)) {
      // Only block marking when a waiting mission has an ending/failure in this interval that
      // would be lost on reload once its request clears; live waiting missions stay on the board.
      if (rows.has(mission) && endings.includes(describe(mission, board, rows.get(mission)).kind)) {
        withheld = true;
      }
      continue;
    }
    const subject = describe(mission, board, rows.get(mission));
    /** The journal does not write that an agent goes silent. */
    const fell = subject.kind === 'silent' && Date.parse(subject.at ?? '') + SILENT_AFTER > Date.parse(lists.moved.since);
    if (rows.has(mission) || fell) told.push(subject);
    else if (!mission.members.every(over)) still.push(subject);
  }
  told.sort((a, b) => rank(a) - rank(b) || b.last - a.last);
  return { told: named(told, board), still: named(still, board), withheld };
}

/** Subjects told together, each with a name that no other one has. */
function named(subjects: Found[], board: Reading): Subject[] {
  const name = distinctNames(subjects.map(({ signature }) => signature), board);
  return subjects.map(({ signature, ...subject }) => ({
    ...subject,
    name: name(signature),
    whole: wholeName(signature, board),
  }));
}

const titles: Record<Kind, string> = {
  failed: 'En échec',
  silent: 'Sans activité',
  done: 'Fini',
  closed: 'Arrêté',
  going: 'Au travail',
};
const count = (text: string, subjects: Subject[], title = titles[subjects[0].kind]) => ({
  text,
  opens: { to: 'subjects' as const, title, subjects },
});

/** Up to three names, then a number. */
const who = (subjects: Subject[], first = true): Sentence => {
  if (subjects.length <= 3)
    return and(subjects.map((subject) => ({ text: subject.name, opens: { to: 'subject' as const, subject } })));
  const text = many(subjects.length, 'sujet');
  return [count(first ? capital(text) : text, subjects)];
};

const failure = (subjects: Subject[]): Sentence => [
  ...who(subjects),
  ` ${verb(subjects.length, 'est', 'sont')} en échec, ${tending(subjects)}.`,
];

/** What was settled for the owner. The number opens the whole of it. */
function settled(decided: Decided): Sentence | null {
  const { items, proposals } = decided;
  if (items.length)
    return ['J’ai tranché ', { text: some(items.length, 'question'), opens: { to: 'decided', decided } }, ' pour toi'];
  return proposals ? [`J’ai trié ${sorted(decided)} pour toi`] : null;
}

type Gathered = ReturnType<typeof gather>;

/** Open Mes PR when every counted PR is in the open-PR list; otherwise open the counted PRs themselves. */
function pullsLink(board: Reading, moved: Moved): Opens {
  const list = moved.pulls;
  if (!list?.length) return { to: 'pulls' };
  const open = new Set(
    (board.prs?.groups ?? []).flatMap(({ items }) =>
      items.map((pr) => `${pr.repo.toLowerCase()}#${pr.number}`),
    ),
  );
  return list.every((pr) => open.has(pr.subject.toLowerCase())) ? { to: 'pulls' } : { to: 'pulls', pulls: list };
}

function words({ board, moved, decided }: Lists, { told, still }: Gathered): Omit<Telling, 'nth'> | null {
  const [failed, quiet, done, closed, going] = kinds.map((kind) => told.filter((subject) => subject.kind === kind));
  const sentences: Sentence[] = [];
  const others = () => (sentences.length ? 'autre' : 'sujet');
  const start = since(moved.since, board.at);
  for (const agent of agents) {
    const group = failed.filter((subject) => subject.agent === agent);
    if (group.length) sentences.push(failure(group));
  }
  if (quiet.length)
    sentences.push([
      ...who(quiet),
      quiet.length > 1 ? ' sont sans activité depuis plus de dix minutes.' : ` est ${quiet[0].quiet}.`,
    ]);
  if (done.length) sentences.push([`${start}, `, ...who(done, false), ` ${verb(done.length, 'a', 'ont')} fini.`]);
  if (closed.length) sentences.push([...who(closed), ` ${verb(closed.length, 's’arrête', 's’arrêtent')} là.`]);
  if (moved.deleted) {
    const away = many(moved.deleted, others());
    const put = verb(moved.deleted, 'a été rangé', 'ont été rangés');
    sentences.push([done.length ? `${capital(away)} ${put} depuis.` : `${start}, ${away} ${put}.`]);
  }
  /** Facts remain after the interval: one of these may have moved in them. */
  const calm = moved.more ? [] : still;
  const unmoved = (text: string): Sentence => [
    count(text, calm, 'N’ont pas bougé'),
    ` ${verb(calm.length, 'n’a', 'n’ont')} pas bougé.`,
  ];
  if (going.length)
    sentences.push([
      count(capital(many(going.length, others())), going),
      ` ${verb(going.length, 'avance', 'avancent')}${calm.length ? ', ' : '.'}`,
      ...(calm.length ? unmoved(inWords(calm.length)) : []),
    ]);
  else if (calm.length) sentences.push(unmoved(capital(many(calm.length, others()))));
  if (moved.prs)
    sentences.push([
      { text: capital(pulls(moved.prs)), opens: pullsLink(board, moved) },
      ` ${verb(moved.prs, 'a', 'ont')}${sentences.length ? ' aussi' : ''} bougé.`,
    ]);

  const apart = settled(decided);
  const paragraphs = [
    sentences,
    apart ? [[...apart, '.']] : [],
    [
      ...(moved.more ? [['Il y a d’autres nouvelles, je te les donne ensuite.']] : []),
      ...(moved.gap ? [['Une partie de l’historique manque.']] : []),
    ],
  ].filter((said) => said.length);
  return paragraphs.length ? { at: board.at, opening: true, paragraphs } : null;
}

const groups: Record<Kind, string> = {
  failed: 'en échec',
  silent: 'sans activité',
  done: 'ont fini',
  closed: 's’arrêtent là',
  going: 'avancent',
};

/** One subject on its line. */
const lineOf = (subject: Subject): Line => ({
  key: subject.id,
  kind: subject.kind,
  title: subject.name,
  whole: subject.whole,
  at: subject.at,
  fact: subject.fact,
  opens: { to: 'subject', subject },
});

/** Ten subjects by name. Above ten, more than three of a kind are one line that opens them. */
function list({ board, moved, decided, least }: Lists, { told, still }: Gathered): Omit<Column, 'raised'> {
  const lines = kinds.flatMap((kind): Line[] => {
    const subjects = told.filter((subject) => subject.kind === kind);
    if (told.length <= 10 || subjects.length <= 3) return subjects.map(lineOf);
    const [first, second, ...rest] = subjects;
    const { text, opens } = count(`${capital(inWords(subjects.length))} ${groups[kind]}`, subjects);
    return [
      { key: kind, kind, title: text, at: null, fact: `${first.name}, ${second.name} et ${many(rest.length, 'autre')}`, opens },
    ];
  });
  const line = (key: string, title: string, opens: Opens | null = null, fact: string | null = null) =>
    lines.push({ key, kind: null, title, at: null, fact, opens });
  const atLeast = (joined: boolean | undefined, text: string) => capital(joined ? `au moins ${text}` : text);
  if (moved.prs) {
    const opens = pullsLink(board, moved);
    line(
      'prs',
      `${atLeast(least?.prs, pulls(moved.prs))} ${verb(moved.prs, 'a', 'ont')} bougé`,
      opens,
      opens.to === 'pulls' && opens.pulls ? null : 'Dans Mes PR',
    );
  }
  if (still.length && !moved.more)
    line(
      'still',
      `${capital(inWords(still.length))} ${verb(still.length, 'n’a', 'n’ont')} pas bougé`,
      { to: 'subjects', title: 'N’ont pas bougé', subjects: still },
    );
  if (moved.deleted)
    line(
      'deleted',
      `${atLeast(least?.deleted, inWords(moved.deleted))} ${verb(moved.deleted, 'a été rangé', 'ont été rangés')}`,
    );
  if (moved.more) line('more', 'D’autres nouvelles suivent');
  if (moved.gap) line('gap', 'Une partie de l’historique manque');

  const { items } = decided;
  const title = settled(decided);
  const rest = items.length > 3 ? items.slice(2) : [];
  return {
    since: since(moved.since, board.at),
    lines,
    decided: title && {
      title,
      shown: items.slice(0, items.length - rest.length),
      more: rest.length
        ? { text: `Voir les ${many(rest.length, 'autre')}`, opens: { to: 'decided', decided: { proposals: 0, items: rest } } }
        : null,
    },
  };
}

const endings: Kind[] = ['failed', 'done', 'closed'];

/**
 * What an opening tells. `again` is for one that comes back after a mark: it holds the request alone when
 * nothing ended, failed or was decided since. A cut interval is told: what follows it needs its mark to come.
 */
export function opening(lists: Lists, again = false) {
  const { moved, decided } = lists;
  const gathered = gather(lists);
  const { told, withheld } = gathered;
  const alone =
    again && !moved.more && !decided.items.length && !told.some(({ kind }) => endings.includes(kind));
  return {
    alone,
    message: alone ? null : words(lists, gathered),
    /** A waiting mission has moved rows withheld from this opening: block marking until told. */
    withheld,
    /** All that moved is named or counted: a mark can cover it. */
    whole: !withheld && (!alone || !(told.length || moved.prs || moved.deleted || moved.gap || decided.proposals)),
    /** The subjects that are named or counted because they moved. */
    subjects: told,
    column: list(lists, gathered),
    /** The threads of what moved, failures first. */
    threads: told.map(({ thread }) => thread),
  };
}

type Stands = ReadonlyMap<string, Kind>;
const stood = (was: Stands | undefined, { members }: Mission) => members.map(({ id }) => was?.get(id)).find(Boolean);

/**
 * Where the subject of each agent stands. While its request waits it stays where it was: how it ended or
 * failed behind the request is still to tell. One that the board no longer has stays too.
 */
function stands(board: Reading, was?: Stands): Stands {
  return new Map([
    ...(was ?? []),
    ...board.desktop.missions
      .filter(({ members }) => members.length)
      .flatMap((mission) => {
        const { kind } = describe(mission, board);
        const told = waits(mission, board) ? (stood(was, mission) ?? (endings.includes(kind) ? 'going' : kind)) : kind;
        return mission.members.map(({ id }): [string, Kind] => [id, told]);
      }),
  ]);
}

const naming = ({ members }: Subject) => (sentence: Sentence) =>
  sentence.some(
    (part) =>
      typeof part !== 'string' &&
      part.opens.to === 'subject' &&
      part.opens.subject.members.some((id) => members.includes(id)),
  );

/** What ended or failed since, one sentence each. What was said last of a subject is not said again. */
function news(said: readonly Telling[], was: Stands, board: Reading): Omit<Telling, 'nth'> | null {
  const sentences = said.flatMap(({ paragraphs }) => paragraphs.flat());
  const lastOf = (subject: Subject) => sentences.filter(naming(subject)).at(-1);
  const ended = board.desktop.missions
    .filter((mission) => mission.members.length && !waits(mission, board))
    .flatMap((mission) => {
      const subject = describe(mission, board);
      const known = stood(was, mission);
      return known && known !== subject.kind && endings.includes(subject.kind) ? [subject] : [];
    })
    .sort((a, b) => rank(a) - rank(b));
  const paragraphs = named(ended, board)
    .map((subject): [Subject, Sentence] => {
      const { kind, outcome } = subject;
      const end = kind === 'done' ? 'a fini' : 's’arrête là';
      return [
        subject,
        kind === 'failed' ? failure([subject]) : [...who([subject]), ` ${end}${outcome ? `, ${outcome}` : ''}.`],
      ];
    })
    .filter(([subject, sentence]) => plain(lastOf(subject) ?? []) !== plain(sentence))
    .map(([, sentence]) => [sentence]);
  return paragraphs.length ? { at: board.at, paragraphs } : null;
}

/** What this window told. Its words never change. */
export interface Spoken extends Asked {
  /** The reading that the last opening told. A mark covers it, unless something was left out. */
  reading: Listed;
  whole: boolean;
  /** True while a mission with moved rows in `reading` still has a pending request withholding its news. */
  withheld: boolean;
  /** Where the last interval that was told starts. */
  from: number;
  /** Before this opening. */
  before: readonly Telling[];
  /** By this opening, then the news. */
  messages: readonly Telling[];
  /** The owner did something since this opening. */
  acted: boolean;
  /** The rank that came next when they last did something: they had all the messages under it. */
  had: number;
  /** The latest decided list still linked in `before` or `messages`, with its board. */
  decided?: { decided: Decided; board: Reading };
  stands: Stands;
}

const nthAfter = (said: readonly Telling[]) => (said.at(-1)?.nth ?? -1) + 1;
const saidBy = ({ before, messages }: Spoken) => [...before, ...messages];

/** The owner did something: they had all that was told up to `through`. */
export const act = (was: Spoken, through = nthAfter(saidBy(was))): Spoken => ({
  ...was,
  acted: true,
  had: Math.max(was.had, through),
});

/**
 * An opening. One that comes back tells again what was not marked. Its words take the place of all that came
 * without any action of the owner since, but for the news of a subject that they do not tell.
 */
function open(reading: Listed, was?: Spoken): Spoken {
  const { raised, visit, board, from } = reading;
  const { alone, message, whole, withheld, subjects } = opening(reading, !!was && from > was.from);
  const all = was ? saidBy(was) : [];
  const had = was?.had ?? 0;
  const told = (said: Sentence[]) => subjects.some((subject) => said.some(naming(subject)));
  const before = all.flatMap((one) => {
    if (!message || one.nth < had) return one;
    const paragraphs = one.opening ? [] : one.paragraphs.filter((said) => !told(said));
    return paragraphs.length ? { ...one, paragraphs } : [];
  });
  const nextMessages = message ? [{ ...message, nth: nthAfter(all) }] : [];
  const hasDecided = reading.decided.items.length > 0 || reading.decided.proposals > 0;
  const keptDecided = hasDecided
    ? { decided: reading.decided, board: reading.board }
    : !message || before.some((one) => one.opening)
      ? was?.decided
      : undefined;
  return {
    raised,
    visit,
    reading,
    whole,
    withheld,
    /** One that holds the request alone was not told. */
    from: was && alone ? was.from : from,
    before,
    messages: nextMessages,
    acted: false,
    had,
    decided: keptDecided,
    stands: stands(complete(reading).board),
  };
}

/**
 * The same opening at another reading of the board: the same object when no subject changed. The board keeps what
 * ended for a day, and a hundred agents at most (`daemon/board.rs`): lists as recent as it have the ones that left.
 */
function goOn(was: Spoken, snapshot: Reading, lists: Listed | null | undefined): Spoken {
  const { epoch, seq, witness } = snapshot.desktop.feed.cursor;
  const recent = lists?.cursor.epoch === epoch && lists.cursor.seq === seq && lists.cursor.witness === witness;
  const board = recent ? complete({ board: snapshot, moved: lists.moved }).board : snapshot;
  const now = stands(board, was.stands);
  const withheld = was.withheld && gather({ board, moved: was.reading.moved }).withheld;
  const unchanged =
    withheld === was.withheld &&
    now.size === was.stands.size &&
    [...now].every(([id, kind]) => was.stands.get(id) === kind);
  if (unchanged) return was;
  const said = saidBy(was);
  const message = news(said, was.stands, board);
  return {
    ...was,
    withheld,
    stands: now,
    messages: message ? [...was.messages, { ...message, nth: nthAfter(said) }] : was.messages,
  };
}

/**
 * What the window tells once an opening, a reading of the lists or one of the board is there. An opening is
 * told by a reading that it asked for. One that comes back while the owner did nothing keeps its words.
 */
export function tell(was: Spoken | undefined, asked: Asked, lists: Listed | null | undefined, board: Reading) {
  const now = was && goOn(was, board, lists);
  const { raised, visit } = asked;
  if (now?.raised === raised && (!now.acted || now.reading.raised === raised)) return now;
  if (now?.visit === visit && !now.acted) return { ...now, raised };
  return lists?.raised === raised ? open(lists, now) : now;
}

/** After a mark the readings start where it ended. What was shown stays, with what moved since. */
function joined(shown: Lists | undefined, next: Lists): Lists {
  if (!shown) return next;
  const { moved, decided } = next;
  const rows = new Map([...shown.moved.threads, ...moved.threads].map((row) => [row.thread, row]));
  const items = new Map([...shown.decided.items, ...decided.items].map((item) => [item.id, item]));
  const combinedPulls =
    shown.moved.pulls || moved.pulls
      ? [
          ...new Map(
            [...(shown.moved.pulls ?? []), ...(moved.pulls ?? [])].map((pr) => [pr.url.toLowerCase(), pr]),
          ).values(),
        ]
      : undefined;
  /** The daemon counts them without a name. The larger count is right when the other one is zero. */
  const joins = (one: number, other: number, joined = false) => joined || (one > 0 && other > 0);
  return {
    ...next,
    moved: {
      ...moved,
      since: shown.moved.since,
      gap: shown.moved.gap || moved.gap,
      prs: combinedPulls ? Math.max(combinedPulls.length, shown.moved.prs, moved.prs) : Math.max(shown.moved.prs, moved.prs),
      ...(combinedPulls ? { pulls: combinedPulls } : {}),
      deleted: Math.max(shown.moved.deleted, moved.deleted),
      threads: [...rows.values()],
    },
    least: {
      prs: joins(shown.moved.prs, moved.prs, shown.least?.prs),
      deleted: joins(shown.moved.deleted, moved.deleted, shown.least?.deleted),
    },
    decided: {
      proposals: Math.max(shown.decided.proposals, decided.proposals),
      least: joins(shown.decided.proposals, decided.proposals, shown.decided.least),
      items: [...items.values()],
    },
  };
}

/** What the third column holds during one opening: its last reading, and what the marks closed before it. */
export interface Held {
  last: Listed;
  closed?: Lists;
}
export function keep(was: Held | undefined, last: Listed): Held {
  if (was?.last.raised !== last.raised) return { last };
  return { last, closed: was.last.from === last.from ? was.closed : joined(was.closed, was.last) };
}
/** The present of what moved, on the board of now. */
export function presentOf({ last, closed }: Held, board: Reading) {
  const all = joined(closed, last);
  const { column, threads, subjects } = opening({ ...all, board });
  return { column: { ...column, raised: last.raised }, threads, subjects, decided: all.decided };
}

/**
 * While the pointer is on the column its lines keep their place: their words follow, a new line waits. What
 * comes whole is the next opening, which a mark can cover, and what takes the place of nothing.
 */
export function hold(shown: Column, next: Column): Column {
  if (shown.raised !== next.raised || !(shown.lines.length || shown.decided)) return next;
  const now = new Map(next.lines.map((line) => [line.key, line]));
  return { ...shown, lines: shown.lines.map((line) => now.get(line.key) ?? line) };
}
