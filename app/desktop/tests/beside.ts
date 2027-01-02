import { expect, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import type { Detail, Prompt, Receipt } from '../src/decisions';
import type { Member, Reading } from '../src/desktop';
import type { Decided, DecidedItem, MovedThread } from '../src/dialogue';
import { journal, open, tool } from './rig.ts';
import type { News } from './scenario.ts';

/** 08:45 in Paris. */
export const now = Date.parse('2026-12-16T07:45:00Z');
const ago = (minutes: number) => now - minutes * 60_000;
const iso = (minutes: number) => new Date(ago(minutes)).toISOString();

/** A thread and the agent that works in it. */
export interface Subject extends Partial<Pick<Member, 'state' | 'stage' | 'note' | 'pr' | 'base' | 'branch' | 'kept' | 'remote' | 'activity' | 'pane'>> {
  id: string;
  agent: string;
  project: string;
  slug: string;
  /** The last thing it said, and how many minutes ago. */
  said?: string;
  saidAgo?: number;
  /** Changes when it starts again. */
  run?: string;
}

/** A question, which is a decision of its own. */
export interface Ask extends Partial<Pick<Prompt, 'recommended' | 'renders'>> {
  id: string;
  /** The thread that asks. */
  of: string;
  text: string;
  /** The first one is recommended. Its second line says what it leads to. */
  options?: string[];
  minutes?: number;
  /** Other questions that are answered with it. */
  linked?: Ask[];
}

type Rig = Awaited<ReturnType<typeof open>>;
type Prepare = NonNullable<NonNullable<Parameters<typeof open>[4]>['prepare']>;

/** The app on a day with these subjects and these questions. A flow changes them in place, then reads again. */
export async function day(
  page: Page,
  {
    subjects,
    asks = [],
    moved,
    decided = { proposals: 0, items: [] },
    adjust,
    prepare,
    dist,
    today,
    read: reads,
  }: {
    subjects: Subject[];
    asks?: Ask[];
    /** What moved since the last reading. Without it, the daemon is an older one. */
    moved?: News;
    decided?: Decided;
    adjust?: (board: Reading) => void;
    prepare?: Prepare;
    dist?: string;
    /** Stays on the day, as `open` does. */
    today?: boolean;
    /** False for a window that leaves its first page before the conversation is read. */
    read?: boolean;
  },
) {
  let receipts = new Map<string, Receipt>();
  const label = (id: string) => {
    const { project, slug } = subjects.find((one) => one.id === id)!;
    return project + '/' + slug;
  };
  const waiting = () => asks.filter(({ id }) => ![...receipts.values()].some((one) => one.id === id));
  const asked = (id: string) => waiting().some(({ of, linked = [] }) => [of, ...linked.map((one) => one.of)].includes(id));
  /**
   * Its thread as `board/topic.rs` and `board/json.rs` write it. A question blocks it, and its fact names the Chief even
   * when the owner is asked: only `base`, and the fact of its mission, say so.
   */
  const thread = ({ id, state: own = 'working', stage, base, note, pr }: Subject) => {
    const state = own === 'working' && asked(id) ? 'blocked' : own;
    const blocked = state === 'blocked';
    const does = blocked ? 'le chief décide' : pr ? `#${pr.number} · Awaiting review` : own === 'sleeping' ? 'Sleeping' : 'Working';
    const signals = (note ? ` · note: ${note} (1m ago)` : '') + (blocked && pr ? ' · review awaiting' : '');
    return {
      state,
      stage: stage ?? (pr ? 'review' : 'progress'),
      base: asked(id) ? 'Answer question' : (base ?? does),
      fact: (base ?? does) + signals,
    };
  };
  const prompt = ({ id, of, text, options = [], minutes: _, linked: __, ...more }: Ask): Prompt => ({
    id,
    status: 'open',
    text,
    mode: options.length ? 'single' : 'text',
    seen: 'v1',
    opened: 0,
    asker: label(of),
    thread: of,
    project: label(of).split('/')[0],
    options: options.map((label, i) => ({ key: 'k' + i, label })),
    recommended: options.length ? 'k0' : undefined,
    ...more,
  });
  const read = (id: string): Detail | undefined => {
    const ask = asks.find((one) => one.id === id);
    if (!ask) return;
    const { linked = [] } = ask;
    const questions = linked.length ? [ask, ...linked].map((one, i) => prompt({ ...one, id: `${id}-${i}` })) : [prompt(ask)];
    return { id, state: 'open', revision: 'rev-' + id, questions };
  };

  let calls: ReturnType<typeof journal> = [];
  const rig = await open(
    page,
    (board) => {
      Object.assign(board.desktop, {
        agentDialogue: true,
        agentSend: true,
        agentStream: true,
        agents: [],
        others: [],
        watch: [],
        history: { ...board.desktop.history, items: [], next: null, total: 0 },
        missions: subjects.map(({ id, agent, slug, project, state, note = null, pr = null, branch, kept, remote, activity = null, pane, run = '' }, i) => ({
          id: 'thread:' + id,
          name: slug,
          fact: asked(id) ? 'Answer question' : thread(subjects[i]).fact,
          decisions: [],
          members: [
            {
              ...{ id, project, slug, note, pr },
              ...(branch !== undefined ? { branch } : {}),
              ...(kept !== undefined ? { kept } : {}),
              ...(remote ? { remote: true } : {}),
              ...thread(subjects[i]),
              generation: (remote ? 'remote:' : '') + createHash('sha256').update(id + run).digest('hex'),
              privateRoot: remote ? null : 'parent',
              session: remote || pane === null ? null : 'session-' + id,
              pane: pane === undefined
                ? { agent: remote ? null : agent, state: state === 'blocked' ? 'blocked' : 'working', harness: remote ? '' : 'Codex' }
                : pane,
              wake: null,
              activity,
            },
          ],
        })),
      });
      for (const kind of ['unknown', 'proposals', 'blocked', 'trust'] as const) board.needsYou[kind] = { items: [], more: 0 };
      board.needsYou.questions = {
        items: waiting().map((ask) => {
          const { id, text, project } = prompt(ask);
          const createdAt = new Date(ago(ask.minutes ?? 9)).toISOString();
          return { id, text, asker: label(ask.of), project, createdAt, actionable: true };
        }),
        more: 0,
      };
      adjust?.(board);
    },
    true,
    true,
    {
      now,
      dist,
      today,
      read: reads,
      prepare(chat) {
        receipts = chat.decisions.receipts;
        chat.decisions.adapt = (board) => Object.assign(board, { desktop: { ...board.desktop, decisions: true } });
        const { handle } = chat.decisions;
        chat.decisions.handle = (q) => {
          const kept = q.decision && 'operation' in q.decision && receipts.get(q.decision.operation);
          if (kept) return { version: 1, ...kept };
          const id = q.answer?.id ?? (q.decision && 'id' in q.decision ? q.decision.id : undefined);
          if (id === undefined) return handle(q);
          const detail = read(id);
          if (!detail) return 'rejected';
          if (!q.answer) return { version: 1, ...detail };
          const { operation } = q.answer;
          const receipt: Receipt = {
            ...{ id, operation, state: 'committed', committed: new Date(chat.decisions.flags.committed ?? now).toISOString() },
            recipients: detail.questions.map(({ thread, asker }) => ({ thread, label: asker, state: 'delivered' })),
          };
          chat.decisions.calls.push(q.answer);
          // What became of it is asked by its operation, to the peer itself.
          for (const kept of [receipts, chat.decisions.receipts]) kept.set(operation, receipt);
          return chat.decisions.flags.lost ? 'timeout' : { version: 1, ...receipt };
        };
        chat.stream.push(
          ...subjects.flatMap(({ id, said, saidAgo = 12 }) =>
            said ? [{ thread: id, id: 'said-' + id, source: 'agent' as const, at: ago(saidAgo), text: said }] : [],
          ),
        );
        if (moved) Object.assign(chat.state, { moved, decided });
        prepare?.(chat);
        calls = journal(chat);
      },
    },
  );
  return { ...rig, calls, subjects, asks };
}

const pull = (number: number, state = 'OPEN') => ({ number, state, url: `https://github.com/atelier/portail/pull/${number}` });
/** Fleet closes the terminal of an agent that stops, and its session ends with it. */
const asleep = { state: 'sleeping', pane: null } as const;
/** Where a subject can stand, as the daemon writes it. */
const stands = {
  failed: (n) => ({ stage: 'checks', base: `#${n} · Checks failed`, pr: pull(n) }),
  /** It failed, and no agent works on it. */
  left: (n) => ({ ...asleep, stage: 'checks', base: `#${n} · Checks failed`, pr: pull(n) }),
  silent: () => ({ activity: { tool: 'Bash', at: iso(14), stalled: true } }),
  ready: (n) => ({ ...asleep, stage: 'review', base: `#${n} · Ready to merge`, pr: pull(n) }),
  merged: (n) => ({ ...asleep, state: 'resolved', stage: 'done', base: `#${n} · Merged`, pr: pull(n, 'MERGED') }),
} satisfies Record<string, (n: number) => Partial<Subject>>;

export function put(where: keyof typeof stands, ...subjects: Subject[]) {
  for (const subject of subjects) Object.assign(subject, stands[where](100 + Number(subject.id.slice(1))));
}

/** The journal of these subjects, the last one to move first. The owner had read it at 19:05 the evening before. */
export const news = (subjects: Subject[], more: Partial<News> = {}, last = 1200): News => ({
  since: '2026-12-15T18:05:00.000Z',
  threads: subjects.map(({ id, slug, state = 'working', base, pr = null }, i) => ({
    ...{ thread: id, root: id, label: slug, last: last - i, at: iso(5 + i * 10) },
    state: state as MovedThread['state'],
    failed: !!base?.includes('failed'),
    pr: pr && { ...pr, url: pr.url!, state: pr.state.toLowerCase() as 'open' },
  })),
  ...more,
});

/** Something new that an agent says in its session. */
export const says = (rig: Rig, thread: string, text: string, at = now) =>
  rig.chat.stream.push({ thread, id: text, source: 'agent', at, text });

/** The subject that shows in the second column, or in the place of the conversation. */
export const beside = (page: Page) => page.locator('#side-pane > aside:not([data-list])').filter({ visible: true });
export const name = (page: Page) => beside(page).locator('[data-part=head] h2');
/** What its agent asks or said last, and all that came since. */
export const texts = (page: Page) =>
  beside(page).locator('[data-target=top], article:not([data-part=past] article) .reading-copy');
/** What folds above them. */
export const fold = (page: Page) => beside(page).locator('[data-target=fold]');
/** « Tous les sujets »: the third column on three, the second one on two, the page on one. */
export const subjects = (page: Page) => page.getByRole('complementary', { name: 'Tous les sujets' });
/** Opens it from the bar. */
export async function every(page: Page) {
  await tool(page, 'Tous les sujets');
  const list = subjects(page);
  await expect(list.getByRole('heading', { level: 2 })).toBeFocused();
  return list;
}
/** The third column. */
export const list = (page: Page) => page.locator('#list-pane');

/** An image for each of two answers, the first one wide, the second one tall. */
export const renders = (page: Page) =>
  Promise.all(
    [
      [1400, 500],
      [500, 900],
    ].map(async (size, i) => {
      const png = await page.evaluate(([width, height]) => {
        const canvas = Object.assign(document.createElement('canvas'), { width, height });
        canvas.getContext('2d')!.fillRect(0, 0, width, height);
        return canvas.toDataURL().split(',')[1];
      }, size);
      return { key: 'k' + i, png, digest: createHash('sha256').update(png).digest('hex') };
    }),
  );

export const portal: Subject = {
  id: 't0',
  agent: 'Iris',
  project: 'portail',
  slug: 'reparer-la-ci',
  state: 'blocked',
  said: 'La CI casse au même endroit après deux relances.',
};
export const guests: Subject = {
  id: 't1',
  agent: 'Oscar',
  project: 'portail',
  slug: 'droits-des-invites',
  state: 'blocked',
  said: 'Je compare la page des membres et celle du partage.',
};
export const search: Subject = {
  id: 't2',
  agent: 'Nora',
  project: 'portail',
  slug: 'filtres-de-recherche',
  said: 'Les filtres sont faits. Je lance les tests, puis je te montre le résultat.',
  pr: { number: 240, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/240' },
};
const others: Subject[] = [
  ['Atlas', 'clients', 'export-csv'],
  ['Maud', 'factures', 'factures-en-double'],
  ['Basile', 'portail', 'navigation-au-clavier'],
  ['Léa', 'portail', 'photo-de-profil'],
  ['Zoé', 'portail', 'notifications-par-mail'],
  ['Milo', 'clients', 'import-des-contacts'],
  ['Anouk', 'portail', 'calendrier-partage'],
  ['Hugo', 'factures', 'prix-avec-taxe'],
  ['Inès', 'clients', 'webhooks-en-retard'],
  ['Jules', 'portail', 'journal-des-actions'],
  ['Lila', 'vitrine', 'theme-sombre'],
  ['Marius', 'vitrine', 'traductions-en-espagnol'],
  ['Noé', 'portail', 'archivage-des-dossiers'],
  ['Olga', 'portail', 'etiquettes-en-couleur'],
  ['Paul', 'portail', 'commentaires-epingles'],
  ['Rosa', 'portail', 'pieces-jointes-lourdes'],
  ['Sacha', 'clients', 'tri-des-tableaux'],
  ['Théo', 'portail', 'raccourcis-clavier'],
  ['Ulysse', 'factures', 'impression-des-devis'],
  ['Vera', 'clients', 'sauvegarde-de-nuit'],
  ['Yann', 'portail', 'sessions-expirees'],
  ['Alba', 'portail', 'invitations-par-lien'],
].map(([agent, project, slug], i) => ({
  id: 't' + (i + 3),
  ...{ agent, project, slug },
  said: 'La page est faite, il me reste les cas d’erreur.',
}));

export const cause: Ask = {
  id: 'cause',
  of: 't0',
  text:
    'La CI casse au même endroit après deux relances : le test attend une réponse que le serveur n’envoie plus depuis la mise à jour de mardi. ' +
    'Je peux corriger le serveur, ce qui touche aussi la page des tarifs, ou retirer le test et livrer aujourd’hui. ' +
    'J’ai vérifié que rien d’autre ne casse. On corrige la cause de la panne, ou on retire le test ?',
  options: [
    'Corriger la cause\nUne demi-journée de plus, mais la panne ne revient pas.',
    'Retirer le test\nOn livre aujourd’hui, et la panne reste cachée.',
  ],
};
/** No question tells it alone. */
export const rule: Ask = {
  id: 'rule',
  of: 't1',
  minutes: 21,
  text:
    'Deux agents ont besoin de la même règle avant de continuer.\nAujourd’hui un invité voit la liste complète des membres quand il ouvre le partage d’un dossier, ' +
    'alors que la page des membres la lui cache. Le support a reçu trois messages à ce sujet ce mois-ci. Je propose de suivre la page des membres : ' +
    'l’invité voit seulement son équipe, partout. L’autre choix garde la liste complète et demande une option pour la cacher. ' +
    'Je n’ai rien changé pour l’instant, et les deux branches attendent ta réponse.',
  options: [
    'Seulement son équipe\nC’est déjà la règle de la page des membres.',
    'Toute la liste\nPlus simple à faire, mais plus ouvert.',
  ],
};
export const place: Ask = {
  id: 'place',
  of: 't2',
  minutes: 4,
  text: 'J’ai fait les deux versions pour que tu voies. On met les filtres au-dessus de la liste, ou à gauche ?',
  options: ['Au-dessus de la liste\nLa liste garde toute sa largeur.', 'À gauche de la liste\nTous les filtres restent visibles.'],
};

/** The usual morning of AC-1: one question, and six other subjects. */
export const morning = () => ({ subjects: [portal, guests, search, ...others.slice(0, 4)].map((one) => ({ ...one })), asks: [cause] });
/** The busy afternoon of AC-1: 25 subjects, three questions and a message to check. */
export const afternoon = () => ({
  subjects: [portal, guests, search, ...others].map((one) => ({ ...one })),
  asks: [cause, rule, place],
  adjust: (board: Reading) => {
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  },
});

const settled = (count: number, [first, second]: Subject[]): Decided => ({
  proposals: 0,
  items: Array.from({ length: count }, (_, i): DecidedItem => ({
    ...(i % 2
      ? { question: 'Je garde les filtres dans l’adresse de la page ?', answer: 'Oui, pour pouvoir partager un lien.' }
      : {
          question: 'Échap ferme le panneau, ou vide d’abord la recherche ?',
          answer: 'Il ferme le panneau, comme dans le reste de l’app.',
        }),
    ...{ id: 'settled' + i, at: iso(700 - i * 60), by: 'chief', why: null },
    ...{ thread: (i % 2 ? second : first).id, asker: (i % 2 ? second : first).slug },
  })),
});

/** The morning, with a daemon that tells what moved: one failed, two ended, three go on and four did not move. */
export function night() {
  const { subjects, asks } = morning();
  const [, guest, filters, clients, bills, keys, photo] = subjects;
  Object.assign(guest, { state: 'working', stage: 'progress' });
  put('failed', bills);
  put('merged', keys, photo);
  subjects.push(...others.slice(4, 8).map((one) => ({ ...one })));
  return { subjects, asks, moved: news([clients, filters, guest, bills, keys, photo]), decided: settled(2, [keys, filters]) };
}

/** The afternoon, with this daemon: more subjects than the third column names one by one. This question comes first. */
export function rush(first = cause) {
  const { subjects, asks, ...today } = afternoon();
  const rest = subjects.slice(3);
  put('failed', ...rest.slice(0, 2));
  put('silent', rest[2]);
  put('merged', ...rest.slice(3, 15));
  return {
    ...today,
    subjects,
    asks: asks.map((ask) => (ask === first ? { ...ask, minutes: 40 } : ask)),
    moved: news(rest.slice(0, 19), { prs: 3 }),
    decided: settled(10, rest.slice(3)),
  };
}
