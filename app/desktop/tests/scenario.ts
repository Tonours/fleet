import { createHash } from 'node:crypto';
import { personalPage } from './personal.ts';
import { accessPeer } from './access.ts';
import { blockagePeer } from './blockages.ts';
import { draftChangePeer } from './draftChange.ts';
import { factoryPeer } from './factory.ts';
import { queuePeer } from './queue.ts';
import fixture from './board.json' with { type: 'json' };
import type { Attempt, Cursor, Entry, FeedPage, MessageCapability, Reading } from '../src/desktop';
import type { ProfileOption } from '../src/dialogue';
import type { Question } from '../src/board';

export function syntheticFingerprint(seed: string): string {
  return 'v1:' + createHash('sha256').update(seed).digest('hex');
}

export const syntheticDefaultIdentity = {
  id: '@default',
  provider: 'claude',
  model: 'claude-sonnet-5-5',
  fingerprint: syntheticFingerprint('synthetic:@default:claude:claude-sonnet-5-5'),
};

export const unverifiedMessageCapability: MessageCapability = {
  version: 2,
  available: false,
  reason: 'isolationUnverified',
  profileIdentity: syntheticDefaultIdentity,
};

/** Explicit opt-in capability for synthetic positive-sending fixtures only. */
export const syntheticEligibleCapability: MessageCapability = {
  version: 2,
  available: true,
  profileIdentity: syntheticDefaultIdentity,
};

export function syntheticProfileOption({
  id,
  provider,
  model,
  effort,
  default: isDefault = false,
  available = false,
  reason,
  effectiveProvider,
  fingerprintSeed,
  omitIdentity = false,
}: {
  id: string;
  provider: string;
  model: string;
  effort?: string | null;
  default?: boolean;
  available?: boolean;
  reason?: string | null;
  effectiveProvider?: string;
  fingerprintSeed?: string;
  omitIdentity?: boolean;
}): ProfileOption {
  const resolvedProvider =
    effectiveProvider ??
    (provider === 'pi'
      ? model.includes('/')
        ? `pi/${model.slice(0, model.indexOf('/'))}`
        : undefined
      : provider);
  const identity =
    !omitIdentity && model.trim() && resolvedProvider
      ? {
          id,
          provider: resolvedProvider,
          model,
          fingerprint: syntheticFingerprint(
            fingerprintSeed ?? `synthetic:${id}:${resolvedProvider}:${model}:${effort ?? ''}:${available}`,
          ),
        }
      : undefined;
  const messageCapability: MessageCapability = available
    ? { version: 2, available: true, ...(identity ? { profileIdentity: identity } : {}) }
    : {
        version: 2,
        available: false,
        reason: reason ?? 'isolationUnverified',
        ...(identity ? { profileIdentity: identity } : {}),
      };
  return {
    id,
    provider,
    model,
    ...(effort != null ? { effort } : {}),
    default: isDefault,
    messageCapability,
  };
}

export type Query = {
  before?: number | null;
  after?: number | null;
  cursor?: { epoch: string; seq: number };
};
const projects = ['MCP', 'Navigation', 'Zendesk', 'Comptes', 'Recherche'];
const changes = [
  'Le contrôle des droits est prêt. Deux agents attendent ton choix.',
  'Le conflit est résolu. 8 tests sur 12 terminés.',
  'Les 16 PR sont prêtes. Il reste à obtenir le feu vert produit.',
  'La connexion est rétablie. Les vérifications sont passées.',
  'Les filtres sont prêts à être examinés sur mobile.',
];
const names = [
  'Exporter un dossier',
  'Simplifier les menus',
  'Synchroniser les tickets',
  'Renouveler la session',
  'Filtres de recherche',
];
const questions = [
  'Sans droit d’export, on grise le bouton ?',
  'On garde les raccourcis du menu précédent ?',
  'On regroupe les livraisons par équipe ?',
  'Prévenir avant la fin de session ?',
  'Garder le dernier filtre actif ?',
  'Inclure les dossiers archivés ?',
  'Afficher les favoris en premier ?',
  'Autoriser une synchronisation manuelle ?',
];

/** When the board of the fixtures was read. */
export const readAt = Date.parse(fixture.at);

export function scenario(now = readAt) {
  const date = (minutes: number) => new Date(now - minutes * 60000).toISOString();
  const state = { epoch: 'demo', latest: 1200, floor: 1, done: 0, offline: false, late: false, settled: false, batch: 0 };
  function page(query: Query = {}): FeedPage {
    const { latest, floor, epoch } = state;
    const reset = !!query.cursor && (query.cursor.epoch !== epoch || query.cursor.seq > latest);
    const start = query.after == null ? (query.before ?? latest + 1) - 50 : query.after + 1;
    const first = Math.max(start, floor);
    const last = Math.min(start + 49, latest);
    const events = Array.from({ length: Math.max(0, last - first + 1) }, (_, i): Entry => {
      const seq = first + i;
      const n = (1201 - (seq % 5)) % 5;
      const text = n === 1 && seq > 1200 ? 'Conflit résolu. 12 tests sur 12 terminés.' : changes[n];
      return {
        seq,
        at: date(latest - seq + 1),
        kind: 'wake',
        thread: 't' + n,
        project: projects[n],
        slug: names[n],
        mission: 'thread:t' + n,
        incomplete: false,
        subject: projects[n],
        text,
      };
    });
    if (events.length) events.push(events[0], events.at(-1)!);
    return {
      version: 1,
      cursor: { epoch, seq: latest, witness: 'demo' + latest },
      reset,
      truncated: floor > 1,
      first,
      last,
      older: first > floor,
      newer: last < latest,
      events,
      links: {},
    };
  }
  function reviews(): Reading['desktop']['history'] {
    return {
      version: 1,
      epoch: state.epoch,
      reset: false,
      next: null,
      total: 4,
      items: [
        {
          id: 'request:older',
          repo: 'atelier/docs',
          number: 42,
          head: 'a'.repeat(40),
          at: date(3000),
          state: 'resolved',
          attempts: null,
          note: null,
          verdict: state.settled ? 'commented' : null,
          approved: false,
          posted: state.settled,
          delivery: state.settled ? 'done' : 'pending',
          verifying: false,
        },
      ],
    };
  }
  function snapshot(query: Query = {}): Reading & { daemon: { pid: number } } {
    const members = projects.map((project, i) => ({
      id: 't' + i,
      project,
      slug: names[i],
      state: i ? 'working' : 'blocked',
      stage: i ? 'progress' : 'needs',
      fact: i ? 'Working' : 'le chief décide',
      base: i ? 'Working' : 'Answer question',
      session: 's' + i,
      pane: { agent: 'Agent ' + (i + 1), state: 'working', harness: 'Codex' },
      note: changes[i],
      pr: null,
      wake: null,
      activity: null,
    }));
    const attempt = (id: string, head: string, minutes: number): Attempt => ({
      id,
      repo: 'atelier/docs',
      number: 42,
      head,
      at: date(minutes),
      state: 'working',
      attempts: null,
      note: null,
      verdict: null,
      approved: false,
      posted: false,
      delivery: 'pending',
      verifying: false,
    });
    const items: Attempt[] = [
      { ...attempt('request:c', 'cccccc3', 4), delivery: 'unavailable', verdict: 'commented', posted: true },
      {
        ...attempt('native:b', 'bbbbbb2', 25),
        attempts: 2,
        note: 'Relance terminée',
        state: 'reviewed',
        verdict: 'approve',
        delivery: null,
      },
      {
        ...attempt('request:a' + state.batch, 'aaaaaa1', 2000),
        state: 'resolved',
        posted: true,
        approved: true,
        delivery: 'done',
        verdict: 'approved',
      },
    ];
    const q = questions.map((text, i): Question => ({
      id: 'q' + i,
      text,
      asker: projects[i % 5],
      project: projects[i % 5],
      createdAt: date(60 - i),
      ...(i === 0
        ? {
            recommended: 'grey',
            options: [{ key: 'grey', label: 'Griser, comme dans Contacts et Dossiers' }],
          }
        : {}),
    }));
    const prs = [10, 65, null].map((age, i) => ({
      repo: 'atelier/portail',
      number: 42 + i,
      title: ['Affiner les droits', 'Navigation mobile', 'Liste des tickets'][i],
      fact: 'Retour de review',
      head: '1eea25e893388db5b4cb999009c2860dbabca7f9',
      updatedAt: age === null ? null : date(age),
      forYou: true,
    }));
    return {
      // A test may reshape its board in place; the next one must not inherit it.
      ...structuredClone(fixture),
      at: date(0),
      sources: [{ name: 'GitHub', readAt: date(2), stale: state.late }],
      needsYou: { ...structuredClone(fixture.needsYou), questions: { items: q.slice(state.done), more: 0 } },
      threads: {
        items: members.map((m, i) => ({
          ...m,
          createdAt: date(150),
          noteAt: date(i + 1),
          progress: i === 1 ? { sample: 9, estimate: { percent: 64, late: false } } : null,
        })),
        more: 0,
      },
      prs: {
        total: 3,
        read: 3,
        readAt: date(2),
        groups: [{ key: 'feedback', items: prs }],
        requests: [{ repo: 'atelier/docs', number: 42, title: 'Corriger les exemples' }],
      },
      desktop: {
        version: 1,
        chiefActions: false,
        messageCapability: unverifiedMessageCapability,
        feed: page(query),
        history: {
          version: 1,
          epoch: state.epoch,
          reset: false,
          items,
          next: { epoch: state.epoch, id: items[2].id, at: items[2].at },
          total: items.length + 1,
        },
        missions: members.map((m, i) => ({
          id: 'thread:' + m.id,
          name: m.project,
          fact: m.fact,
          members: [m],
          decisions: q.filter((x) => x.project === m.project).map((x) => x.id!),
        })),
        agents: Array.from({ length: 30 }, (_, i) => ({
          name: 'Agent ' + (i + 1),
          project: projects[i % 5],
          state: 'working',
          fact: changes[i % 5],
        })),
        others: [],
        moreLive: 0,
        moreWork: 0,
        hidden: 0,
        watch: [],
        watchError: false,
        watchMore: 0,
        requestsMore: 0,
      },
    };
  }
  return { state, page, snapshot, reviews };
}

import type {
  AgentMessage,
  Answered,
  API,
  Moved,
  ReturnCategory,
  ReturnFact,
  ReturnGroup,
  Turn,
  Watch as Commitment,
} from '../src/dialogue';

/** What the journal holds of `moved`. Each reading takes the rows after the last mark. */
export interface News extends Pick<Moved, 'since' | 'threads'>, Partial<Pick<Moved, 'gap' | 'deleted' | 'prs'>> {
  /** This reading ends there: facts remain after it. */
  until?: number;
}

function movedAfter({ until, threads, ...news }: News, from: number, cursor: Cursor): Moved {
  const through = until ? { ...cursor, seq: until, witness: 'demo' + until } : cursor;
  return {
    ...{ gap: false, deleted: 0, prs: 0, ...news, through, more: !!until },
    threads: threads.filter(({ last }) => last > from && last <= through.seq),
  };
}

const subjects = [
  { key: '5a1c0e9b7d42', kind: 'thread', label: 'portail-ci' },
  { key: 'c3d4e5f60718', kind: 'thread', label: 'Fil c3d4e5' },
  { key: '0f0e0d0c0b0a', kind: 'mission', label: 'Mission 0f0e0d' },
] as const;
const cycle: ReturnCategory[] = ['relaunch', 'update', 'decision', 'failure', 'progress', 'resolved'];

/** Every fifth journal row is a recap fact. The rest is bookkeeping the recap skips. */
function returnFacts(from: number, to: number, now: number) {
  const facts: (ReturnFact & { subject: number })[] = [];
  for (let seq = from + 1; seq <= to; seq++)
    if (seq % 5 === 0)
      facts.push({
        seq,
        at: new Date(now - (1200 - seq) * 60_000).toISOString(),
        category: cycle[(seq / 5) % cycle.length],
        subject: (seq / 5) % subjects.length,
      });
  return facts;
}

function returnGroups(facts: (ReturnFact & { subject: number })[]): ReturnGroup[] {
  const groups: ReturnGroup[] = [];
  for (const { subject, ...fact } of facts) {
    const group = groups.find((g) => g.key === subjects[subject].key);
    if (group) group.facts.push(fact);
    else groups.push({ ...subjects[subject], actor: null, check: null, facts: [fact] });
  }
  return groups;
}

function returnSummary(facts: ReturnFact[], page = false) {
  const relaunch = facts.filter((f) => f.category === 'relaunch').length;
  const decision = facts.filter((f) => f.category === 'decision').length;
  const fleet = facts.filter((f) => f.category === 'resolved').length;
  const failures = page ? facts.filter((f) => f.category === 'failure').length : 0;
  const rest = facts.length - relaunch - failures;
  const news = facts.length - relaunch - decision - fleet;
  const parts = [
    failures && `${failures} ${failures === 1 ? 'échec enregistré' : 'échecs enregistrés'}`,
    relaunch && `${relaunch} ${relaunch === 1 ? 'relance acceptée' : 'relances acceptées'}, résultat non vérifié`,
    failures && rest && `${rest} ${rest === 1 ? 'autre fait' : 'autres faits'}`,
    !failures && fleet && `${fleet} ${fleet === 1 ? 'action de Fleet enregistrée' : 'actions de Fleet enregistrées'}`,
    !failures && decision && `${decision} ${decision === 1 ? 'changement' : 'changements'} sur les décisions`,
    !failures && news && `${news} ${news === 1 ? 'nouvelle' : 'nouvelles'} de mission`,
  ].filter(Boolean);
  return parts.length ? `Depuis ta dernière lecture, ${parts.join(' · ')}.` : null;
}

type PrivateRequest = { [K in keyof API]?: API[K][0] };

// Shared by the browser and the native test peer. Nothing leaves this process.
export function dialogue(now = Date.now(), { eligible = false }: { eligible?: boolean } = {}) {
  const started = Date.now();
  /** The time of the dialogue goes on from the day of the window, not from the one of the machine. */
  const clock = () => now + Date.now() - started;
  const decisions = decisionPeer(clock);
  const planning = missionPeer(clock);
  const proofs = proofPeer(clock);
  const queue = queuePeer(now);
  const access = accessPeer(now, queue);
  const blockages = blockagePeer(now, queue);
  const draftChange = draftChangePeer(clock);
  const factory = factoryPeer(now);
  const turns: Turn[] = [];
  const direct: AgentMessage[] = [];
  const stream: (import('../src/dialogue').AgentLine & {thread:string})[]=[];
  const activity: (import('../src/dialogue').AgentEvent & {thread:string})[]=[];
  const advice = new Map<string, API['advice'][1]>();
  const archive: API['read'][1]['archive'] = [];
  const reads = new Map<string, number>([['feed', 1153]]);
  const watches: Commitment[] = [];
  const defaultCapability = (eligible
    ? syntheticEligibleCapability
    : unverifiedMessageCapability) as MessageCapability | undefined;
  const state = {
    quiet: false,
    failAck: false,
    drop: false,
    dispatches: 0,
    refuse: false,
    /** A daemon with return pages. False plays an older daemon that refuses `through`. */
    paged: true,
    /** The Chief takes its time: a message stays without an answer. */
    answering: false,
    /** The last turn left out of the Chief's context by `desktop-fresh`. */
    fresh: 0,
    /** Apply the next mark, then lose its acknowledgement. */
    loseAck: false,
    /** What was decided for the owner. An older daemon says nothing. */
    decided: undefined as API['read'][1]['decided'],
    /** What moved since the last mark. An older daemon says nothing. */
    moved: undefined as News | undefined,
    /** Why the terminal of an agent cannot be shown. */
    jump: undefined as 'rejected' | 'internal' | undefined,
    /** What the owner answered to agents, in the app or in a terminal. An older daemon says nothing. */
    answers: [] as Answered[] | undefined,
    available: eligible,
    messageCapability: defaultCapability,
    profiles: [
      {
        id: syntheticDefaultIdentity.id,
        provider: 'claude',
        model: syntheticDefaultIdentity.model,
        default: true,
        messageCapability: defaultCapability,
      },
    ] as ProfileOption[] | undefined,
  };
  const index = new Map<string, string>();
  /** An answer stays with its question: the title of each choice, then the text added. */
  function keep({ epoch, id, operation, answers }: API['answer'][0], reply: unknown) {
    const receipt = decisions.receipts.get(operation) ?? (reply as Partial<Receipt>);
    const detail = decisions.handle({ decision: { epoch, id } }) as Partial<Detail>;
    if (!receipt.committed) return;
    for (const [i, { id, thread, asker, text, options }] of (detail.questions ?? []).entries()) {
      if (!state.answers || state.answers.some((told) => told.id === id)) continue;
      const titles = answers[i].keys.map((key) => options.find((one) => one.key === key)!.label.split('\n')[0]);
      const answer = [...titles, answers[i].text?.trim()].filter(Boolean).join('\n');
      if (!answer) continue;
      const delivery = receipt.recipients?.find((one) => one.thread === thread)?.state ?? null;
      const told = { id, at: receipt.committed, thread, asker: asker?.split('/').at(-1) ?? null, question: text, answer };
      state.answers.push({ ...told, decision: receipt.id!, state: delivery });
    }
  }
  function handle(q: PrivateRequest) {
    if (state.refuse) return 'refused';
    if (q['agent-stream']) {
      const { target, before } = q['agent-stream'];
      const rows = stream.filter(row => row.thread === target.thread);
      const end = before ? rows.findIndex(row => row.id === before) : rows.length;
      return {version:1, lines:rows.slice(Math.max(0,end-60),end),more:end>60,matched:true,partial:false};
    }
    if (q['agent-change']) return draftChange.handle(q['agent-change']);
    if (q['agent-history']) {
      const { target, before, eventBefore } = q['agent-history'];
      if (!target) {
        const byThread = new Map(direct.map(({thread,generation,mission:root,seq,sent})=>[JSON.stringify([thread,generation,root]),{thread,generation,root,seq,sent}]));
        const threads = Array.from(byThread.values()).filter(row=>!before||row.seq<before).sort((a,b)=>b.seq-a.seq);
        return { version:1, threads: threads.slice(0,20), messages:[], more:threads.length>20, live:false };
      }
      const messages = direct.filter(m => m.mission === target.root && m.thread === target.thread && m.generation === target.generation && (!before || m.seq < before));
      const events=activity.filter(e=>e.thread===target.thread&&(!eventBefore||e.seq<eventBefore));
      return {version:1,live:true,events: events.slice(-40),earlier:events.length>40,messages:messages.slice(-20), more:messages.length > 20};
    }
    if (q['agent-message']) {
      const { target, operation, message } = q['agent-message'];
      let row = direct.find(m => m.operation === operation);
      if (!row && message) {
        row = {thread:target.thread, mission:target.root, generation:target.generation, operation, message, seq:direct.length+1, sent:now, received:null, reply:null,answered:null};
        direct.push(row);
        if (state.failAck) return 'timeout';
      }
      return {version:1, message:row ?? null};
    }
    if (q.personal) return personalPage(q.personal, now);
    if (q.review) return proofs.review(q.review);
    if (q.proof || q['proof-file']) return proofs.handle(q);
    if (q.ticket || q.plan) return planning.handle(q.ticket ?? q.plan!);
    if (q.decision || q.answer) {
      const reply = decisions.handle(q);
      if (q.answer) keep(q.answer, reply);
      return reply;
    }
    if (q.attention) return queue.handle(q.attention);
    if (q.proposal) return queue.decide(q.proposal);
    if (q.access) return access.handle(q.access);
    if (q.blockages) return blockages.handle(q.blockages);
    if (q.orders) return factory.handle(q.orders);
    if (q.line) return factory.line(q.line);
    if (q.order) return factory.act(q.order);
    if (q.jump) return state.jump ?? { ...q.jump, name: 'agent' };
    if (q.read) {
      const { cursor, mark, space, through } = q.read;
      const from = reads.get(space) ?? 0;
      if (!state.paged) {
        if (through) return 'invalid';
        const count = cursor.seq - from;
        const summary =
          space === 'feed' && count > 0
            ? `Depuis ta dernière lecture, ${count} ${count === 1 ? 'nouvelle' : 'nouvelles'} de mission.`
            : null;
        if (mark && count > 0) {
          if (from !== q.read.from) return 'invalid';
          reads.set(space, cursor.seq);
          if (summary) archive.unshift({ text: summary, at: now });
        }
        return { version: 1, from, summary, archive };
      }
      const all = returnFacts(from, cursor.seq, now);
      const shown = all.slice(0, 20);
      const more = all.length > 20;
      const end = more
        ? { epoch: cursor.epoch, seq: shown.at(-1)!.seq, witness: 'demo' + shown.at(-1)!.seq }
        : cursor;
      const summary = space === 'feed' ? returnSummary(all) : null;
      const page =
        space === 'feed'
          ? {
              version: 1 as const,
              from,
              through: end,
              hasMore: more,
              gap: false,
              summary: returnSummary(shown, true),
              shown: shown.length,
              total: all.length,
              groups: returnGroups(shown),
            }
          : undefined;
      const moved = page && state.moved && movedAfter(state.moved, from, cursor);
      if (through && ![end, moved?.through].some((one) => JSON.stringify(one) === JSON.stringify(through))) return 'invalid';
      const point = through ?? cursor;
      if (mark && point.seq !== from) {
        if (from !== q.read.from) return 'invalid';
        reads.set(space, point.seq);
        if (state.moved) {
          state.moved = { since: new Date(now).toISOString(), threads: state.moved.threads };
          state.decided &&= { proposals: 0, items: [] };
        }
        const text = through
          ? JSON.stringify(through) === JSON.stringify(end)
            ? page?.summary
            : returnSummary(returnFacts(from, point.seq, now), true)
          : summary;
        if (text) archive.unshift({ text, at: now });
        if (state.loseAck) {
          state.loseAck = false;
          return 'timeout';
        }
      }
      return {
        version: 1,
        from,
        summary,
        archive,
        ...(page ? { page } : {}),
        ...(page && state.decided ? { decided: state.decided } : {}),
        ...(moved ? { moved } : {}),
      };
    }
    if (q.fresh) {
      const own = turns.filter((t) => t.conversation === q.fresh!.conversation);
      if (own.some((t) => t.state === 'pending')) return 'rejected';
      state.fresh = Math.max(0, ...own.map((t) => t.seq));
      return { version: 1, fresh: state.fresh };
    }
    if (q.skills) {
      const plan = { name: 'plan-implement', description: 'Plans and builds end to end.' };
      const pr = { name: 'pr', description: 'Opens a PR or rewrites its body.' };
      const council = { name: 'pr-council-review', description: 'Reviews a GitHub PR.' };
      return { version: 1, skills: { claude: [plan, pr, council], codex: [plan], pi: [pr] } };
    }
    if (q.stop) {
      const turn = turns.find((t) => t.operation === q.stop!.operation);
      if (!turn) return 'rejected';
      if (turn.state === 'pending') {
        const { live } = turn;
        Object.assign(turn, { state: 'interrupted', reply: live?.text ?? '', steps: live?.steps, live: null, finished: now });
      }
      return { version: 1, turn };
    }
    if (q.conversation) {
      const { conversation, open, before } = q.conversation;
      const id = conversation ?? open?.key ?? 'global';
      const root = id.startsWith('thread:') ? id.substring(7) : null;
      const label = root ? (projects[Number(root.substring(1))] ?? id) : 'Avec Fleet';
      if (open) index.set(id, label);
      const history = turns.filter((t) => t.conversation === id && (!before || t.seq < before));
      const from = history.length > 20 ? history.at(-20)!.sent : -Infinity;
      const until = turns.find((t) => t.conversation === id && before && t.seq >= before)?.sent ?? Infinity;
      const answers = state.answers
        ?.filter(({ at }) => Date.parse(at) >= from && Date.parse(at) < until)
        .sort((a, b) => Date.parse(a.at) - Date.parse(b.at))
        .slice(-200);
      return {
        version: 1,
        id,
        label,
        root,
        parent: null,
        available: state.available,
        ...(state.messageCapability !== undefined ? { messageCapability: state.messageCapability } : {}),
        ...(state.profiles !== undefined ? { profiles: state.profiles } : {}),
        turns: history.slice(-20),
        more: history.length > 20,
        ...(id === 'global' && answers ? { answers } : {}),
        moreIndex: false,
        index: [...index].map(([id, label]) => ({ id, label })),
        quiet: state.quiet,
        watches,
        reviews: proofs.watches(),
      };
    }
    if (q.watch) {
      const c = q.watch.change;
      if (c.kind === 'policy') state.quiet = c.quiet;
      if (c.kind === 'stop')
        watches.splice(0, watches.length, ...watches.filter((w) => w.conversation !== c.conversation));
      if (c.kind === 'start') {
        if (c.deadline && (!c.action || !c.source || c.deadline < now)) return 'rejected';
        watches.push({
          ...c,
          label: index.get(c.conversation) ?? 'MCP',
          state: 'active',
          checked: now,
          success: now,
          alert: null,
        });
      }
      return { version: 1, quiet: state.quiet, watches };
    }
    const approval = q['approve-advice'];
    const operation = q.advice?.operation ?? approval?.operation ?? q.operation?.operation;
    if (operation && (q.advice || approval || advice.has(operation))) {
      if (q.advice && !advice.has(operation)) {
        const { thread } = q.advice;
        const mission = thread === 'Navigation' ? 'a' : 'thread:' + thread;
        const turn: Turn = {
          operation, conversation: mission, seq: turns.length + 1, previous: 0,
          recipient: 'chief-of-staff', sent: now, finished: now, state: 'answered',
          message: 'Qu’est-ce qui bloque cette mission et quelle suite recommandes-tu ?',
          reply: 'La flèche haut ferme le menu.',
        };
        turns.push(turn);
        index.set(mission, 'Simplifier les menus');
        advice.set(operation, { root: thread, turn, proposal: {
          revision: 'r1', instruction: 'Isoler le test de la flèche haut.',
          effect: 'Libérer les trois autres tests.', targets: [thread, 'Tests'],
        } });
      }
      const result = advice.get(operation);
      if (!result?.proposal) return 'rejected';
      if (approval) {
        if (approval.revision !== result.proposal.revision) return 'rejected';
        result.deliveries ??= Object.fromEntries(result.proposal.targets.map(id => [id, 'queued']));
      }
      return { version: 1, ...result };
    }
    const op = q.operation ?? q.message;
    if (!op) throw new Error('Unsupported request');
    let turn = turns.find((t) => t.operation === op.operation);
    if (q.message && turn) {
      const bound = turn.profileIdentity;
      const matchesBound =
        bound == null ||
        (bound.id === q.message.profile && bound.fingerprint === q.message.fingerprint);
      if (
        turn.conversation !== q.message.conversation ||
        turn.previous !== q.message.previous ||
        turn.message !== q.message.message ||
        !matchesBound
      ) {
        return 'rejected';
      }
    }
    if (q.message && !turn) {
      let resolvedIdentity: Turn['profileIdentity'] = null;
      if (q.message.profile !== undefined || q.message.fingerprint !== undefined) {
        const candidates = [
          ...(state.profiles ?? []).map((p) => p.messageCapability?.profileIdentity),
          state.messageCapability?.profileIdentity,
        ];
        const matched = candidates.find(
          (id) => id && id.id === q.message!.profile && id.fingerprint === q.message!.fingerprint,
        );
        if (!matched) return 'rejected';
        resolvedIdentity = matched;
      }
      state.dispatches++;
      if (state.drop) return 'timeout';
      const reply =
        q.message.conversation === 'thread:t0'
          ? 'Je griserais « Exporter », comme dans Contacts et Dossiers. Les deux agents attendent ce choix.'
          : q.message.message.includes('surveille')
            ? 'Je surveille le feu vert produit.'
            : 'MCP attend ton avis. La connexion est rétablie et les 16 PR Zendesk attendent le feu vert produit.';
      turn = {
        ...q.message,
        seq: turns.length + 1,
        recipient: 'chief-of-staff',
        sent: now,
        ...(state.answering
          ? { state: 'pending' as const, finished: null, reply: null }
          : { state: 'answered' as const, finished: now, reply }),
        profileIdentity: resolvedIdentity,
      };
      turns.push(turn);
      if (state.failAck) return 'timeout';
    }
    return { version: 1, turn: turn ?? null };
  }
  return { handle, decisions, planning, proofs, queue, access, blockages, draftChange, factory, state, turns, reads, archive, watches, direct, activity, stream };
}

import type { Detail, Receipt, Prompt } from '../src/decisions';

// Synthetic MCP decision. A replacement has a new question id, as on withdrawal
// and re-ask. An external single answer leaves independent surviving questions.
function decisionPeer(clock: () => number) {
  const receipts = new Map<string, Receipt>();
  const calls: API['answer'][0][] = [];
  const flags = {
    change: 'none' as 'none' | 'replace' | 'outside' | 'withdraw',
    lost: false,
    skipped: false,
    deadline: undefined as number | undefined,
    context: undefined as Pick<Detail, 'waiting' | 'deadline' | 'cost'> | undefined,
    /** When the daemon gets an answer, by its own clock. */
    committed: undefined as number | undefined,
  };
  const item: Prompt = {
    id: 'q0',
    status: 'open',
    text: questions[0],
    mode: 'single',
    seen: 'v1',
    opened: 0,
    asker: 'Interface',
    thread: 't0',
    project: 'MCP',
    recommended: 'grey',
    reason: 'Contacts et Dossiers font déjà ce choix.',
    comparison:
      'Griser · Exporter reste visible, mais indisponible.\nMasquer · Le menu ne contient plus Exporter.',
    options: [
      { key: 'grey', label: 'Griser le bouton Exporter' },
      { key: 'hide', label: 'Masquer le bouton\nLe menu reste plus court' },
    ],
  };
  const entries: Prompt[] = [
    item,
    {
      id: 'hint',
      text: 'Comment expliquer la restriction ?',
      seen: 'v2',
      opened: 0,
      status: 'open',
      thread: 't0',
      asker: 'Interface',
      project: 'MCP',
      mode: 'text',
      options: [],
    },
    {
      id: 'screens',
      text: 'À quels écrans appliquer la règle ?',
      seen: 'v3',
      opened: 0,
      status: 'open',
      thread: 't1',
      asker: 'API',
      project: 'MCP',
      mode: 'multiple',
      min: 1,
      max: 2,
      options: [
        { key: 'contacts', label: 'Contacts' },
        { key: 'files', label: 'Dossiers' },
      ],
    },
  ];
  function view(id: string): Detail {
    const base: Detail = {
      id,
      title: 'Exporter sans permission',
      cost: 'Deux agents attendent cette règle.',
      state: 'open',
      revision: 'rev-' + id,
      questions: entries,
    };
    if (id === 'group' && flags.change !== 'none') {
      const changed = structuredClone(entries);
      if (flags.change === 'outside') {
        changed[0].status = 'answered';
        changed[0].answer = { key: 'hide', at: new Date(clock()).toISOString() };
      } else changed[0].status = 'withdrawn';
      return {
        ...base,
        state: 'conflict',
        questions: changed,
        successor: flags.change === 'replace' ? 'updated' : undefined,
      };
    }
    if (id === 'updated')
      return {
        ...base,
        replaces: flags.skipped ? 'intermediate' : 'group',
        ancestors: flags.skipped ? ['intermediate', 'group'] : ['group'],
        questions: [
          { ...item, id: 'new', seen: 'v4', options: [{ key: 'grey', label: 'Griser avec une icône' }] },
          ...entries.slice(1),
        ],
      };
    if (id === 'group') return { ...base, ...flags.context };
    const single = entries.find((q) => q.id === id);
    return {
      id,
      state: 'open',
      revision: 'rev-' + id,
      replaces: single ? 'group' : undefined,
      deadline: id === 'q2' ? flags.deadline : undefined,
      questions: [
        single
          ? {
              ...single,
              mode: single.mode === 'multiple' ? 'single' : single.mode,
              min: undefined,
              max: undefined,
            }
          : { ...entries[1], id, project: projects[Number(id.slice(1)) % projects.length] ?? 'Navigation', text: questions[Number(id.slice(1))] ?? questions[1] },
      ],
    };
  }
  function adapt(board: Reading) {
    board.desktop.decisions = true;
    board.desktop.planning = true;
    board.desktop.proofs = true;
    board.desktop.reviewRequest = true;
    const answered = new Set([...receipts.values()].map((r) => r.id));
    const page = board.needsYou.questions;
    const ids =
      flags.change === 'none' ? ['group'] : flags.change === 'replace' ? ['updated'] : ['hint', 'screens'];
    const first = page.items.find((q) => q.id === 'q0');
    page.items = [
      ...(first
        ? ids.map((id) => ({
            ...first,
            id,
            ...(id === 'group' && flags.context?.deadline != null
              ? { deadline: flags.context.deadline, priority: 0, priorityReason: 'deadline' as const }
              : {}),
            members: view(id).questions.map((q) => q.id),
            text: view(id).questions.length === 1 ? view(id).questions[0].text : view(id).title!,
            options: [],
            recommended: undefined,
            actionable: true,
          }))
        : []),
      ...page.items.filter((q) => q.id !== 'q0').map((q) => ({ ...q, actionable: q.id === 'q1' })),
    ].filter((q) => !answered.has(q.id!));
    board.desktop.missions[0].decisions.push('hint', 'screens', 'new');
    return board;
  }
  function handle(q: PrivateRequest) {
    if (q.decision) {
      const params = q.decision;
      if ('operation' in params && params.operation)
        return { version: 1, ...(receipts.get(params.operation) ?? { state: 'absent' }) };
      if ('id' in params) return { version: 1, ...view(params.id) };
    }
    if (q.answer) {
      const { id, operation } = q.answer;
      calls.push(q.answer);
      const detail = view(id);
      if (detail.state === 'conflict') return { version: 1, ...detail };
      if (q.answer.answers.length !== detail.questions.length || detail.revision !== q.answer.revision)
        return 'rejected';
      if (!receipts.has(operation))
        receipts.set(operation, {
          id,
          operation,
          state: 'committed',
          committed: new Date(flags.committed ?? clock()).toISOString(),
          recipients: [
            ...new Map(
              detail.questions.map((q) => [
                q.thread,
                { thread: q.thread, label: q.asker, state: 'delivered' as const },
              ]),
            ).values(),
          ],
        });
      return flags.lost ? 'timeout' : { version: 1, ...receipts.get(operation) };
    }
    return 'rejected';
  }
  return { calls, flags, receipts, adapt, handle, item, entries };
}

import type { View, Plan, Mission, PlanningAPI } from '../src/planning';

function missionPeer(clock: () => number) {
  const flags = { drop: false, changed: false, creates: 0, starts: 0 };
  const receipts = new Set<string>();
  const mission: Mission = {
    id: 'demo-id',
    identifier: 'ENG-42',
    managed: true,
    paused: false,
    abandoned: false,
    revision: 0,
    creation: null,
    delivery: 'observed',
    observed: new Date(clock()).toISOString(),
    status: 'À faire',
  };
  const ticket = {
    identifier: 'ENG-42',
    project: 'Contacts',
    team: 'ENG',
    state: 'asking',
    title: 'Rendre le bouton Exporter visible',
    url: 'https://linear.app/demo/issue/ENG-42',
    updated: new Date(clock()).toISOString(),
    revision: 1,
    starts: 0,
    stale: false,
    note: null,
    moved: false,
  };
  const history: Plan[] = [];
  let plan: Plan | undefined;
  let enrolled = false;
  const stamp = () => [mission.revision, mission.paused, ticket.state].join('/');
  function proposal(feedback?: string) {
    if (plan) history.unshift({ ...plan, state: 'superseded' });
    const revision = ++mission.revision;
    plan = {
      revision,
      ticketRevision: 1,
      start: 1,
      branch: 'fix/eng-42-export',
      repo: 'contacts',
      destination: null,
      state: 'ready',
      approved: null,
      author: null,
      feedback: feedback ?? null,
      fingerprint: 'demo-' + revision,
      content: {
        result: 'Sans permission, le bouton Exporter reste visible et grisé.',
        scope: feedback ?? 'Contacts',
        risks: 'Dossiers utilise le même composant.',
        checks: 'Tester les deux niveaux de permission et vérifier Dossiers.',
        unknowns: 'Confirmer le partage du composant.',
        detail:
          'Vérifier la permission à l’ouverture de Contacts. Désactiver le bouton et expliquer la permission manquante. Contrôler le parcours avec droit d’export.',
      },
    };
  }
  function handle(q: PlanningAPI['ticket' | 'plan'][0]): (View & { version: number }) | string {
    const reply = { state: 'ok', version: 1 };
    if (q.action === 'teams')
      return { ...reply, teams: [{ key: 'ENG', state: 'À faire', project: 'Contacts', token: 'eng' }] };
    if (q.action === 'list')
      return {
        ...reply,
        missions: enrolled ? [{ id: mission.id, identifier: mission.identifier, title: ticket.title }] : [],
      };
    if (q.action === 'operation' && !receipts.has(q.operation!)) return { ...reply, state: 'absent' };
    if (q.action === 'import' && !q.id?.includes('ENG-42')) return { ...reply, state: 'unsupported' };
    if (q.action === 'approve' && flags.changed) {
      flags.changed = false;
      proposal('Limiter à Contacts');
    }
    if (q.stamp && q.stamp !== stamp()) return { ...reply, state: 'changed' };
    if (q.operation && !receipts.has(q.operation)) {
      receipts.add(q.operation);
      if (q.action === 'import') enrolled = true;
      if (q.action === 'create') {
        flags.creates++;
        enrolled = true;
        mission.creation = q.idea!;
        ticket.title = q.idea!.title;
        mission.delivery = 'unknown';
        mission.observed = null;
        mission.status = null;
        mission.identifier = null;
        if (flags.drop) {
          flags.drop = false;
          return 'timeout';
        }
      }
      if (q.action === 'check') {
        mission.delivery = 'observed';
        mission.observed = new Date(clock()).toISOString();
        mission.status = 'À faire';
        mission.identifier = ticket.identifier;
      }
      if (q.action === 'authorize') ticket.state = 'queued';
      if (q.action === 'propose' || q.action === 'modify') proposal(q.feedback);
      if (q.action === 'approve' && plan) {
        flags.starts++;
        ticket.state = 'started';
        ticket.starts++;
        plan.state = 'approved';
        plan.approved = new Date(clock()).toISOString();
        plan.author = 'owner';
      }
      if (q.action === 'pause') mission.paused = true;
      if (q.action === 'resume') mission.paused = false;
      if (q.action === 'abandon') {
        mission.abandoned = true;
        ticket.state = 'stopped';
      }
    }
    const observed = mission.delivery === 'observed';
    return {
      ...reply,
      operation: q.operation,
      mission,
      stamp: stamp(),
      ticket: observed ? ticket : undefined,
      plan,
      history: history.filter((p) => !q.before || p.revision < q.before).slice(0, 10),
      go:
        observed && ticket.state === 'asking'
          ? { id: 'go', seen: 'go-1', text: 'Autoriser la préparation dans Contacts ?' }
          : undefined,
      queued: ticket.state === 'started' ? ['Vérification'] : [],
      prs:
        ticket.state === 'started'
          ? [{ url: 'https://github.com/atelier/portail/pull/42', number: 42, state: 'OPEN' }]
          : [],
      workers:
        ticket.state === 'started'
          ? [
              {
                thread: 'dev',
                label: 'Contacts',
                role: 'implementation',
                state: 'blocked',
                decision: 'group',
                pr: null,
              },
              {
                thread: 'test',
                label: 'Permissions API',
                role: 'verification',
                state: 'working',
                decision: null,
                pr: null,
              },
            ]
          : [],
    };
  }
  return { handle, flags };
}

// Captures from two commits in an isolated example, with the same input.
// This peer deliberately has no GitHub connection.
import { readFileSync } from 'node:fs';
import type { Proof } from '../src/proofs';
function proofPeer(clock: () => number) {
  const file = (name: string) => readFileSync(new URL('./results/' + name, import.meta.url));
  const [before, after] = JSON.parse(file('captures.json').toString());
  let head: string = after.head;
  const stamp = () => new Date(clock()).toISOString();
  const flags = {
    rejectedPatch: false,
    /** GitHub shows a publication that nobody had seen arrive. */
    late: false,
    verified: false,
    failRefresh: false,
    offline: false,
    /** State of the result itself: `unlinked`, `ambiguous`, `changed`… */
    detail: 'ok',
    partial: false,
    lost: false,
    corrupt: false,
    posts: 0,
    correct: 0,
    shared: 0,
    conflict: false,
  };
  let publication: { operation: string; head: string; state: string } | undefined;
  const receipts = new Map<string, object>();
  const history: Proof[] = [];
  let current: Proof[] = [
    {
      id: 1,
      head,
      role: 'verification',
      at: stamp(),
      images: [before, after],
      check: {
        scenario: 'export',
        kind: 'ui',
        title: 'Exporter un contact sans permission',
        result: 'passed',
        before: 'Action absente du menu.',
        after: 'Exporter reste visible et désactivé.',
        data: 'Lina Morel · Atelier Vert',
        steps: 'Ouvrir Contacts avec un compte en lecture seule.',
        base: before.head,
      },
    },
    {
      id: 2,
      head,
      role: 'implementation',
      at: stamp(),
      check: {
        scenario: 'api',
        kind: 'api',
        title: 'Droits renvoyés par l’API',
        result: 'passed',
        input: JSON.stringify(after.input, null, 2),
        output: JSON.stringify(after.output, null, 2),
        steps: 'Charger les permissions du contact.',
      },
    },
    {
      id: 3,
      head,
      role: 'verification',
      at: stamp(),
      check: {
        scenario: 'mobile',
        kind: 'ui',
        title: 'Navigation sur mobile',
        result: 'blocked',
        reason: 'Aucun appareil tactile disponible.',
        steps: 'Sur mobile, ouvrir Contacts et toucher le menu du contact.',
      },
    },
  ];
  let count = 3;
  const seen = () => head + '-' + count + '-' + flags.shared;
  let published = seen();
  type SimulatedRequest = import('../src/ReviewRequest').Entry & { repo: string; number: number };
  const invitations: SimulatedRequest[] = [];
  /** The key of a withdrawal, and the request that it ends. */
  const withdrawals = new Map<string, string>();
  const sending = {
    retireLost: false,
    retireCalls: 0,
    readError: false,
    historyError: false,
    uncertain: false,
    lost: false,
    unknown: false,
    refused: false,
    posts: 0,
  };
  function follow(phase: string) {
    const row = invitations[0];
    if (!row || row.state !== 'delivered') return;
    const now = clock();
    row.earlierChoice =
      phase === 'obsolete'
        ? {
            question: 'q-export',
            request: 'review-1',
            preview: 'obsolete-1',
            text: 'Faut-il inclure les comptes suspendus ?',
          }
        : undefined;
    if (row.earlierChoice) phase = 'decision';
    const malformed = phase === 'malformed';
    if (malformed) phase = 'inspect';
    row.watch = {
      repo: row.repo,
      number: row.number,
      issue: 'issue-1',
      request: row.operation,
      head,
      phase,
      detail: malformed
        ? 'Référence à vérifier sur GitHub · https://github.com/atelier/portail/pull/42#issuecomment-6'
        : phase === 'inspect'
          ? 'https://github.com/atelier/portail/pull/42#issuecomment-7'
          : undefined,
      attempted: now,
      observed: now - 120000,
      due: now + 120000,
      stopped: ['withdrawn', 'merged', 'closed'].includes(phase) ? phase : undefined,
    };
    row.activity ??= [{ id: 1, kind: 'assignment', head, at: now - 120000, outcome: 'recorded' }];
    if (phase === 'updated')
      row.activity.unshift(
        { id: 3, kind: 'reminder', head, at: now, outcome: 'verified' },
        { id: 2, kind: 'reply', head, at: now - 30000, outcome: 'verified' },
      );
  }
  // Like the daemon: delivered requests whose follow-up is still active.
  function watches() {
    return invitations
      .filter((x) => x.state === 'delivered' && !x.revoked && !x.watch?.stopped)
      .map(
        (x) =>
          x.watch ?? {
            repo: x.repo,
            number: x.number,
            issue: 'issue-1',
            request: x.operation,
            head: x.proposal.head,
            phase: 'scheduled',
            due: 0,
          },
      );
  }
  /** Add a request sent earlier, possibly from another machine. */
  function request(state: string, fields: Partial<SimulatedRequest> = {}) {
    const entry: SimulatedRequest = {
      repo: 'atelier/portail',
      number: 42,
      id: invitations.length + 1,
      operation: 'earlier-' + (invitations.length + 1),
      state,
      confirmed: clock() - 3600000,
      channel: 'DTEST',
      ts: state === 'delivered' ? '123.456789' : undefined,
      proposal: {
        head,
        visibility: 'PRIVATE',
        message: 'Peux-tu relire cette PR ?',
        audience: {
          key: 'dm:lea',
          id: 'ULEA',
          name: 'Léa Martin',
          kind: 'dm',
          shared: false,
          private: true,
          workspace: 'Atelier',
          team: 'TTEST',
        },
        scopeVersion: 2,
        scope: 'Suivi des retours techniques sur cette PR.',
        passed: 2,
        blocked: 1,
        failed: 0,
        untested: 0,
        outstanding: 0,
        missing: 1,
      },
      ...fields,
    };
    invitations.unshift(entry);
    return entry;
  }
  function review(q: API['review'][0]) {
    const base = { version: 1, state: 'ok' };
    const routes = [
      { key: 'dm:lea', id: 'ULEA' },
      { key: 'channel', id: 'CTEAM' },
    ];
    if (q.action === 'detail' && sending.historyError) return 'timeout';
    const own = invitations.filter(
      (x) => x.repo.toLowerCase() === q.repo.toLowerCase() && x.number === q.number,
    );
    if (q.action === 'detail') return { ...base, history: own, routes };
    if (q.action === 'operation' && sending.readError) return 'timeout';
    const key = q.target ?? q.operation!;
    const old = invitations.find((x) => x.operation === (withdrawals.get(key) ?? key));
    if (old) {
      if (q.action === 'retire') {
        sending.retireCalls++;
        if (!old.earlierChoice || old.earlierChoice.preview !== q.preview)
          return { ...base, state: 'changed' };
        const reference = old.earlierChoice.question;
        follow('scheduled');
        old.activity?.unshift({
          id: old.activity[0].id + 1,
          kind: 'retired',
          head,
          at: clock(),
          outcome: 'recorded',
          reference,
        });
        return sending.retireLost ? 'timeout' : { ...base, state: 'retired' };
      }
      if (q.action === 'inspect' && old.watch?.phase === 'inspect') {
        if (!q.preview)
          return { ...base, state: 'inspection', reference: old.watch.detail, preview: 'item-v1' };
        if (q.preview !== 'item-v1') return { ...base, state: 'changed' };
        follow('scheduled');
        return { ...base, state: 'inspected' };
      }
      if (q.action === 'activity')
        return { ...base, activity: old.activity?.filter((a) => a.id < q.before!).slice(0, 11) };
      if (q.action === 'revoke') {
        withdrawals.set(q.operation!, old.operation);
        old.revoked = clock();
        if (old.watch) follow('withdrawn');
      }
      if (q.action === 'check' && old.state === 'unknown' && !sending.unknown) {
        old.state = 'delivered';
        old.ts = '123.456789';
      }
      return { ...base, state: old.state, request: old };
    }
    if (q.action === 'operation') return { ...base, state: 'absent', request: null };
    if (own.some((x) => x.state === 'unknown' || (x.state === 'delivered' && !x.revoked)))
      return { ...base, state: 'active' };
    if (q.head !== head || q.seen !== seen()) return { ...base, state: 'changed' };
    if (published !== seen() || publication?.state === 'unknown') return { ...base, state: 'evidence' };
    const dm = q.route === 'dm:lea';
    const url = 'https://github.com/' + q.repo + '/pull/' + q.number;
    const proposal = {
      head,
      visibility: 'PRIVATE',
      message: q.text + '\n' + url + '\nVérifications dans la PR · ' + url + '#v%C3%A9rifications',
      audience: {
        ...routes[dm ? 0 : 1],
        name: dm ? 'Léa Martin' : 'équipe-contacts',
        kind: dm ? 'dm' : 'channel',
        shared: false,
        private: true,
        workspace: 'Atelier',
        team: 'TTEST',
      },
      scopeVersion: 2,
      scope:
        'Sur cette PR, Fleet pourra traiter les retours techniques, relancer les vérifications, répondre et solliciter de nouveau cette même audience après validation des contrôles. Les choix produit te reviennent. Aucun accord, fusion ou déploiement. Tu peux arrêter le suivi à tout moment.',
      passed: current.filter((p) => p.check.result === 'passed').length,
      blocked: current.filter((p) => p.check.result === 'blocked').length,
      failed: 0,
      untested: 0,
      outstanding: 0,
      missing: current.filter((p) => p.check.kind === 'ui' && !p.shared).length,
    };
    const preview = JSON.stringify([seen(), proposal, invitations.length]);
    if (q.action === 'preview') return { ...base, state: 'prepared', proposal, preview };
    if (q.action !== 'confirm' || preview !== q.preview) return { ...base, state: 'changed' };
    sending.posts++;
    const entry = {
      repo: q.repo,
      number: q.number,
      id: invitations.length + 1,
      operation: q.operation!,
      proposal,
      state: sending.refused ? 'refused' : sending.unknown ? 'unknown' : 'delivered',
      confirmed: clock(),
      channel: dm ? 'DTEST' : 'CTEAM',
      ts: sending.refused || sending.unknown ? undefined : '123.456789',
    };
    invitations.unshift(entry);
    if (sending.uncertain) return { ...base, state: 'uncertain' };
    if (sending.lost) {
      sending.lost = false;
      return 'timeout';
    }
    return { ...base, state: entry.state, request: entry };
  }
  function push() {
    history.unshift(...current);
    current = [];
    head = 'c'.repeat(40);
  }
  function handle(query: PrivateRequest) {
    const base = { version: 1, state: 'ok', visibility: 'PRIVATE', head, seen: seen() };
    const q = query.proof;
    const image = query['proof-file'];
    if (image) {
      const side = image.side === 'before' ? before : after;
      const bytes = file(image.side + '.png');
      return {
        ...base,
        ...image,
        bytes: side.bytes,
        chunk: flags.corrupt
          ? Buffer.from(bytes.map((v, i) => (i === image.offset ? v ^ 1 : v)))
              .subarray(image.offset, image.offset + 48 * 1024)
              .toString('base64')
          : bytes.subarray(image.offset, image.offset + 48 * 1024).toString('base64'),
      };
    }
    if (!q || q.number !== 42) return { ...base, state: 'unlinked' };
    if (q.action === 'detail' && flags.failRefresh) return 'timeout';
    if (q.action === 'detail' && flags.offline) return { ...base, state: 'unavailable' };
    if (q.action === 'detail' && flags.detail !== 'ok') return { ...base, state: flags.detail };
    if (q.action === 'detail')
      return {
        ...base,
        base: before.head,
        current,
        history,
        more: false,
        repeat: history
          .filter(
            (p, i) =>
              history.findIndex((x) => x.check.scenario === p.check.scenario) === i &&
              !current.some((x) => x.check.scenario === p.check.scenario),
          )
          .map((p) => p.check),
        canCorrect: true,
        publication,
      };
    const op = q.operation ?? '';
    if (flags.late) publication = { operation: op, state: 'unknown', head };
    if (publication?.operation === op && publication.state === 'unknown') {
      if (q.action === 'operation')
        return { ...base, state: 'notObserved', operation: op, preview: 'release' };
      if (q.action === 'release' && q.preview === 'release') {
        publication.state = 'released';
        return { ...base, state: 'released', operation: op };
      }
    }
    if (receipts.has(op)) return receipts.get(op);
    if (q.action === 'operation') return { ...base, state: 'absent' };
    if (q.head !== head || q.seen !== seen()) return { ...base, state: 'changed' };
    if (q.action === 'preview' || q.action === 'prepare') {
      if (flags.conflict) return { ...base, state: 'conflict' };
      return {
        ...base,
        state: 'prepared',
        preview: 'preview:' + seen(),
        reference: 'refs/heads/fleet-evidence/42/demo',
        markdown:
          '## Vérifications\n\nRévision ' +
          head +
          '\n\n' +
          current
            .map(
              (p) =>
                '### ' +
                p.check.title +
                '\n' +
                (p.check.before ? 'Avant · ' + p.check.before + '\n' : '') +
                (p.check.after ?? p.check.output ?? p.check.reason) +
                '\n' +
                (p.check.kind === 'ui' && !p.shared
                  ? 'Captures indisponibles pour les lecteurs de la PR.'
                  : ''),
            )
            .join('\n\n'),
      };
    }
    if (q.action === 'record' && q.check) {
      const prior = current.find((p) => p.check.scenario === q.check!.scenario);
      if (prior) history.unshift(prior);
      current = current.filter((p) => p !== prior);
      current.push({ id: ++count, head, check: q.check, at: stamp(), role: 'owner' });
    }
    if (q.action === 'correct') flags.correct++;
    if (q.action === 'publish') {
      flags.posts++;
      if (flags.rejectedPatch) {
        publication = { operation: op, state: 'unknown', head };
        return { ...base, ...publication, action: 'publish' };
      }
      publication = flags.verified ? { operation: op, state: 'verified', head } : undefined;
      published = seen();
    }
    if (q.action === 'share') {
      flags.shared++;
      const proof = current.find((p) => p.id === q.proof)!;
      proof.upload = op;
      if (!flags.partial) proof.shared = 'a'.repeat(40);
    }
    const result = {
      ...base,
      state: q.action === 'record' ? 'recorded' : q.action === 'correct' ? 'waiting' : 'verified',
      action: q.action,
      at: stamp(),
      operation: op,
    };
    if (flags.partial && q.action === 'share') result.state = 'unknown';
    receipts.set(op, result);
    if (flags.lost) {
      flags.lost = false;
      return 'timeout';
    }
    return result;
  }
  return { handle, flags, push, review, sending, follow, watches, request };
}
