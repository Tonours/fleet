import assert from 'node:assert/strict';
import { test } from 'node:test';
import { exactSubjectKey, observedAgents } from '../src/agents.ts';
import { present } from '../src/board.ts';
import { beside, everySubject, only, order, titles } from '../src/subjects.ts';
import { waitingList } from '../src/waiting.ts';

const at = '2026-12-24T10:00:00Z';
const ago = (minutes) => new Date(Date.parse(at) - minutes * 60_000).toISOString();

const agent = (id, edit = {}) => ({
  id,
  slug: id,
  project: 'portail',
  state: 'working',
  stage: 'progress',
  fact: 'Working',
  note: null,
  generation: `g-${id}`,
  session: `s-${id}`,
  wake: null,
  pane: { agent: null, harness: 'Codex', state: 'working' },
  activity: null,
  pr: null,
  ...edit,
});
const pane = (state) => ({ agent: null, harness: 'Codex', state });
const pull = (number, state = 'OPEN') => ({ number, state, url: `https://github.com/exemple/portail/pull/${number}` });
const context = { offline: false, target: 'local', connection: 'c', sleeping: true, finished: true };
const mission = (id, members, edit = {}) => ({ id, name: id, fact: '', members, decisions: [], ...edit });
const alone = (...members) => members.map((member) => mission(`m-${member.id}`, [member]));
const waiting = { state: 'blocked', fact: 'le chief décide' };
const ask = (id, asker, text = 'On garde la page ?') => ({ id, asker, text, createdAt: at });

function read({ missions = [], others = [], agents = [], needs = {}, merge = [], prs = [] }) {
  const list = (items = []) => ({ items, more: 0 });
  const board = {
    at,
    paused: false,
    sources: [],
    needsYou: {
      questions: list(needs.questions),
      proposals: list(needs.proposals),
      unknown: list(needs.unknown),
      blocked: list(needs.blocked),
      trust: list(needs.trust),
    },
    threads: list(),
    prs: { total: 0, read: 0, requests: [], groups: [{ key: 'merge', items: merge }, { key: 'blocked', items: prs }] },
    desktop: { missions, others, agents, moreLive: 0, moreWork: 0, feed: { cursor: { epoch: 'e', seq: 1, witness: null } } },
  };
  return everySubject(board, waitingList(present(board), board), observedAgents(board, context).items);
}

/** The page as it reads: a title, then its rows as « name: what it does ». */
const page = (groups) =>
  Object.fromEntries(groups.map(({ kind, rows }) => [titles[kind], rows.map((row) => `${row.name}: ${row.does}`)]));
const stands = (member) => {
  const [group, ...rest] = read({ missions: alone(member) });
  assert.equal(rest.length, 0);
  assert.equal(group.rows.length, 1);
  return [titles[group.kind], group.rows[0].does];
};

test('every agent of the reading has one row, whatever its state', () => {
  const members = [];
  for (const state of ['starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed', 'invented'])
    for (const terminal of [null, 'working', 'blocked', 'idle', 'done', 'gone', 'unreadable', 'unknown', 'invented'])
      for (const pr of [null, pull(7), pull(7, 'MERGED'), pull(7, 'CLOSED')])
        for (const stalled of [false, true])
          for (const fact of ['Working', '#7 · Checks failed', ''])
            members.push(
              agent(`t${members.length}`, { state, pr, fact, pane: terminal && pane(terminal), activity: { tool: null, at: ago(14), stalled } }),
            );
  const groups = read({ missions: [mission('m', members)] });
  const rows = groups.flatMap((group) => group.rows.map((row) => row.id));
  assert.equal(rows.length, members.length);
  assert.deepEqual(new Set(rows), new Set(members.map((member) => member.id)));
  assert.deepEqual(groups.map((group) => titles[group.kind]), ['À toi', 'En échec', 'Sans activité', 'Au travail', 'Fini', 'En pause']);
});

test('an agent that two missions share has one row, which opens neither', () => {
  const shared = agent('export');
  const groups = read({ missions: [mission('a', [shared]), mission('b', [agent('photo'), shared])] });
  assert.deepEqual(groups[0].rows.map(({ id, agent }) => [id, agent?.memberId]), [['export', undefined], ['photo', 'photo']]);
});

test('a placed work whose terminal is not read goes on, unless no agent runs there', () => {
  const placed = (edit) => agent('loin', { remote: true, session: null, pane: null, base: 'Working', ...edit });
  assert.deepEqual(stands(placed()), ['Au travail', 'Actif au relevé']);
  assert.deepEqual(stands(placed({ state: 'sleeping', fact: 'Sleeping', base: 'Sleeping' })), ['En pause', 'En veille']);
  assert.equal(stands(placed({ fact: 'No agent running', base: 'No agent running' }))[0], 'Sans activité');
  assert.equal(stands(placed({ remote: false }))[0], 'Sans activité');
});

test('the groups keep their order, and an empty one has no title', () => {
  const missions = alone(
    agent('rest', { state: 'sleeping', pane: null, fact: 'Sleeping' }),
    agent('done', { state: 'resolved', pane: null, session: null, fact: 'Finished' }),
    agent('work'),
    agent('quiet', { activity: { tool: 'Bash', at: ago(14), stalled: true } }),
    agent('fail', { state: 'failed', pane: null, fact: 'Failed' }),
    agent('wait', { pane: pane('blocked') }),
  );
  const others = [{ session: 's', name: 'essai', state: 'idle' }];
  assert.deepEqual(Object.keys(page(read({ missions, others }))), [
    'À toi',
    'En échec',
    'Sans activité',
    'Au travail',
    'Fini',
    'En pause',
    'Autres activités',
  ]);
  assert.deepEqual(Object.keys(page(read({ missions: missions.slice(2, 3) }))), ['Au travail']);
  assert.deepEqual(read({}), []);
});

test('an agent that goes on is at work, gives no sign, or has stopped for now', () => {
  const silent = { tool: 'Bash', at: ago(14), stalled: true };
  for (const [edit, title, does] of [
    [{ state: 'resolved', pane: null, session: null, privateRoot: 'm', fact: '#7 · Merged' }, 'Fini', 'PR fusionnée'],
    [{ pane: pane('idle'), fact: '#7 · Ready to merge', pr: pull(7) }, 'Fini', 'PR prête à fusionner'],
    [{ fact: '#7 · Ready to merge', pr: pull(7) }, 'Au travail', 'PR prête à fusionner'],
    [{ state: 'failed', pane: null, fact: 'Failed: no disk left' }, 'En échec', 'En échec · no disk left'],
    [{ fact: '#7 · Checks failed', pr: pull(7) }, 'En échec', 'CI en échec'],
    [{ activity: silent }, 'Sans activité', 'Sans activité depuis 14 min'],
    [{ activity: silent, fact: '#7 · Checks failed', pr: pull(7) }, 'En échec', 'CI en échec · Sans activité depuis 14 min'],
    [{ pane: null, fact: 'No agent running' }, 'Sans activité', 'État inconnu'],
    [{ pane: pane('gone'), fact: 'No agent running' }, 'Sans activité', 'Terminal absent'],
    [{ state: 'starting', pane: null, fact: 'Starting' }, 'Au travail', 'Démarrage'],
    [{ fact: '#7 · Checks running', pr: pull(7) }, 'Au travail', 'CI en cours'],
    [{ state: 'sleeping', pane: null, fact: 'Limited until 15:00' }, 'En pause', 'Quota atteint jusqu’à 15:00'],
    [{ pane: pane('idle'), fact: 'Idle' }, 'En pause', 'Inactif'],
    [{ pane: pane('done'), fact: '#7 · Awaiting review', pr: pull(7) }, 'En pause', 'Attend une relecture'],
    [waiting, 'En pause', 'Attend une décision'],
    [{ ...waiting, activity: silent }, 'Sans activité', 'Sans activité depuis 14 min'],
  ])
    assert.deepEqual(stands(agent('export', edit)), [title, does], JSON.stringify(edit));
});

test('of two agents that wait, only the one that asks the owner is « À toi », with its question', () => {
  const missions = [mission('m', [agent('export', waiting), agent('photo', waiting)], { decisions: ['q1'] })];
  const groups = read({ missions, needs: { questions: [ask('q1', 'portail/photo')] } });
  assert.deepEqual(page(groups), { 'À toi': ['Photo: On garde la page ?'], 'En pause': ['Export: Attend une décision'] });
  assert.deepEqual([groups[0].rows[0].agent.memberId, groups[0].rows[0].request], ['photo', undefined]);
});

test('a new agent that took the name of a finished one is the one that asks', () => {
  const old = agent('old', { slug: 'photo', state: 'resolved', pane: null, fact: 'Finished' });
  const groups = read({ missions: alone(old, agent('new', { ...waiting, slug: 'photo' })), needs: { questions: [ask('q1', 'portail/photo')] } });
  assert.deepEqual(
    groups.map(({ kind, rows }) => [titles[kind], rows.map(({ id, does }) => [id, does])]),
    [['À toi', [['new', 'On garde la page ?']]], ['Fini', [['old', 'Travail terminé']]]],
  );
});

test('an agent that asks twice is told by the first of its requests', () => {
  const missions = [mission('m', [agent('photo', waiting)], { decisions: ['q1', 'q2'] })];
  const questions = [ask('q1', 'portail/photo'), { ...ask('q2', 'portail/photo', 'Et la liste ?'), createdAt: ago(-1) }];
  assert.deepEqual(page(read({ missions, needs: { questions } })), { 'À toi': ['Photo: On garde la page ?'] });
});

test('« À toi » follows the order of the requests, then come the terminals that no check names', () => {
  const holding = (id) => mission(`m-${id}`, [agent(id, waiting)], { decisions: [id] });
  const reading = {
    missions: [...alone(agent('terminal', { pane: pane('blocked') })), holding('later'), holding('now')],
    needs: {
      questions: [{ ...ask('later', 'portail/later'), createdAt: ago(1) }, { ...ask('now', 'portail/now'), createdAt: ago(2) }],
      trust: [{ project: 'vitrine' }],
    },
  };
  assert.deepEqual(page(read(reading))['À toi'], [
    'Now: On garde la page ?',
    'Later: On garde la page ?',
    'vitrine: Claude Code ne fait pas encore confiance à ce dépôt.',
    'Terminal: Bloqué',
  ]);
});

test('a text that no short question sums up says that it waits, and « Ce qui t’attend » tells more', () => {
  const holding = (text) =>
    read({
      missions: [mission('m', [agent('photo', waiting)], { decisions: ['q1'] })],
      needs: { questions: [ask('q1', 'portail/photo', text)] },
    });
  assert.deepEqual(page(holding('Deux agents ont besoin de la même règle. Je propose la première.')), { 'À toi': ['Photo: attend ta décision'] });
  assert.deepEqual(page(holding('Le test casse. On corrige la cause ?')), { 'À toi': ['Photo: On corrige la cause ?'] });
});

test('a request that comes from no subject keeps its row, and opens itself', () => {
  const needs = {
    questions: [ask('q1', 'veille'), ask(undefined, 'portail/ancien', 'Et celle-ci ?')],
    unknown: [{ agent: 'envoi', summary: 'Le message est-il parti ?' }],
    proposals: [{ agent: '', summary: 'Ranger les étiquettes' }],
    trust: [{ project: 'vitrine' }],
  };
  const [{ kind, rows }, ...rest] = read({ needs });
  assert.deepEqual([titles[kind], rest], ['À toi', []]);
  assert.deepEqual(rows.map((row) => [row.name, row.does]), [
    ['Ancien', 'Et celle-ci ?'],
    ['Veille', 'On garde la page ?'],
    ['Envoi', 'Le message est-il parti ?'],
    ['Ranger les étiquettes', ''],
    ['vitrine', 'Claude Code ne fait pas encore confiance à ce dépôt.'],
  ]);
  assert.deepEqual(rows.map(({ request }) => request.question?.id ?? request.check?.kind), [undefined, 'q1', 'unknown', 'proposal', 'trust']);
  assert.ok(rows.every(({ agent }) => !agent));
  assert.equal(new Set(rows.map((row) => row.id)).size, rows.length);
});

test('a blocked terminal waits for the owner once, with its subject or alone', () => {
  const missions = alone(agent('export', { pane: pane('blocked'), fact: 'Pane blocked' }));
  const others = [
    { session: 's1', name: 'essai', state: 'blocked' },
    { session: 's2', name: 'veille', state: 'idle' },
  ];
  const blocked = [{ name: 'export' }, { name: 'essai' }];
  const groups = read({ missions, others, needs: { blocked } });
  assert.deepEqual(page(groups), {
    'À toi': ['Essai: bloqué dans son terminal', 'Export: Bloqué'],
    'Autres activités': ['Veille: Inactif'],
  });
  assert.equal(groups[0].rows[0].request.check.agent, 'essai');
  assert.deepEqual(
    page(read({ others, needs: { blocked } }))['À toi'],
    ['Export: Cet agent est bloqué.', 'Essai: bloqué dans son terminal'],
    'the headline counts it, and the reading holds no agent for it',
  );
});

test('the session of a blocked terminal says whose check it is, or its name, which is the id of its thread', () => {
  const rows = (blocked, state = 'blocked') => page(read({ missions: alone(agent('export', { pane: pane(state) })), needs: { blocked } }))['À toi'];
  for (const check of [(id) => ({ name: id, session: 's-' + id }), (id) => ({ name: id })]) {
    assert.deepEqual(rows(['photo', 'export'].map(check)), ['Photo: Cet agent est bloqué.', 'Export: Bloqué']);
    assert.deepEqual(rows([check('photo')]), ['Photo: Cet agent est bloqué.', 'Export: Bloqué'], 'the reading cut the other one');
  }
  const own = 'Export: Cet agent est bloqué.';
  assert.deepEqual(rows([{ name: 'export', session: 's-before' }]), [own, 'Export: Bloqué'], 'another terminal of this thread');
  assert.deepEqual(rows([{ name: 'export' }], 'working'), [own], 'the one that this thread has now works');
});

test('a blocked terminal keeps its row when the reading cut its check', () => {
  const [{ kind, rows }] = read({ others: [{ session: 's1', name: 'essai', state: 'blocked' }] });
  assert.deepEqual([titles[kind], rows[0].name, rows[0].request], ['À toi', 'Essai', undefined]);
});

test('two agents that read the same have the least that tells them apart', () => {
  const name = (...slugs) =>
    read({ missions: alone(...slugs.map((slug, i) => agent(`t${i}`, { slug }))) }).flatMap(({ rows }) => rows.map((row) => row.name));
  assert.deepEqual(name('prd-7-tidy-the-menu', 'nightly-audit'), ['Nightly audit', 'Tidy the menu']);
  assert.deepEqual(name('prd-7-tidy-the-menu', 'prd-9-tidy-the-menu'), ['Tidy the menu · PRD-7', 'Tidy the menu · PRD-9']);
  assert.deepEqual(name('prd-7-tidy-the-menu', 'prd-7-tidy-the-menu'), [
    'Tidy the menu · PRD-7 · portail · activité 1 sur 2',
    'Tidy the menu · PRD-7 · portail · activité 2 sur 2',
  ]);
  const ended = ['prd-7-veille', 'prd-9-veille'].map((slug, i) => agent(`t${i}`, { slug, state: 'resolved', pane: null, fact: 'Finished' }));
  const [{ rows }] = read({ missions: alone(...ended) });
  assert.deepEqual(rows.map((row) => row.name), ['Veille · PRD-7 · portail', 'Veille · PRD-9 · portail'], 'no number is needed');
});

test('the activities that belong to no subject come last, told apart, and open nothing', () => {
  const groups = read({
    missions: alone(agent('export')),
    others: [{ session: 's1', name: 'essai', state: 'working' }],
    agents: [
      { name: 'veille', project: 'portail', state: 'running', fact: '' },
      { name: 'veille', project: 'vitrine', state: 'error', fact: '' },
      { name: 'notes', project: null, state: 'waiting', fact: '' },
      { name: 'notes', project: null, state: 'waiting', fact: '' },
      { name: 'repos', project: null, state: 'ok', fact: '' },
    ],
  });
  assert.deepEqual(page(groups), {
    'Au travail': ['Export: En cours'],
    'Autres activités': [
      'Essai: En cours',
      'Notes · activité 1 sur 2: En attente',
      'Notes · activité 2 sur 2: En attente',
      'Veille · vitrine: Dernier passage en échec · vitrine',
      'Veille · portail: Exécution en cours · portail',
    ],
  });
  assert.ok(groups[1].rows.every((row) => !row.agent && !row.request));
});

test('a number opens exactly what it counts, and never a neighbour of an agent that left', () => {
  const groups = read({
    missions: alone(agent('a'), agent('b', { state: 'resolved', fact: 'Finished' }), agent('c'), agent('d')),
    others: [{ session: 's1', name: 'essai', state: 'working' }],
  });
  const key = groups.at(-1).rows[0].id;
  const counted = ['c', 'gone', 'b', key].map((id) => ({ id, name: `Nom de ${id}` }));
  const [{ kind, rows }, ...rest] = only(groups, counted);
  assert.deepEqual([kind, rest], [undefined, []]);
  assert.deepEqual(rows.map((row) => row.id), ['c', 'gone', 'b', key]);
  assert.deepEqual(rows.map((row) => row.agent?.memberId), ['c', undefined, 'b', undefined]);
  assert.deepEqual([rows[1].name, rows[1].does], ['Nom de gone', 'ne figure plus dans le relevé']);
  const told = { id: 'c', name: 'Nom de c', does: 'CI en échec' };
  assert.equal(only(groups, [told])[0].rows[0].does, told.does, 'as the number told it');
});

test('counted subjects with colliding thread ids match by exact subject key and refuse ambiguous bare ids', () => {
  const first = agent('shared', { slug: 'a', generation: 'g1', session: 's1' });
  const second = agent('shared', { slug: 'b', generation: 'g2', session: 's2' });
  const groups = read({ missions: [mission('m1', [first]), mission('m2', [second])] });
  const exactRows = groups[0].rows.map((row) => ({
    id: row.id,
    key: exactSubjectKey(row.agent),
    name: row.name,
  }));
  const matched = only(groups, exactRows)[0].rows;
  assert.deepEqual(matched.map((row) => row.agent?.missionId), ['m1', 'm2']);
  const bare = only(groups, [{ id: 'shared', name: 'Ambiguous' }])[0].rows;
  assert.equal(bare[0].agent, undefined);
  const onlySecond = read({ missions: [mission('m2', [second])] });
  const stale = only(onlySecond, [exactRows[0]])[0].rows;
  assert.equal(stale[0].agent, undefined, 'a stale exact key never falls back to another generation with the same thread id');
});

test('one goes from a subject to the next in the order of the page, and to nothing else', () => {
  const groups = read({
    missions: alone(agent('work'), agent('fail', { state: 'failed', fact: 'Failed' }), agent('rest', { state: 'sleeping', pane: null })),
    others: [{ session: 's1', name: 'essai', state: 'working' }],
    needs: { trust: [{ project: 'vitrine' }] },
  });
  assert.deepEqual(order(groups).map(({ memberId }) => memberId), ['fail', 'work', 'rest']);
  assert.deepEqual(order([]), []);
});

test('the words beside a name go on from it, and never repeat the title over them', () => {
  assert.equal(beside('Contrôles en échec'), 'contrôles en échec');
  assert.equal(beside('PR fusionnée'), 'PR fusionnée');
  assert.equal(beside('L’agent corrige'), 'l’agent corrige');
  assert.equal(beside('Sans activité depuis 14 min', 'quiet'), 'depuis 14 min');
  assert.equal(beside('Sans activité depuis 14 min', 'work'), 'sans activité depuis 14 min');
  assert.equal(beside('En pause, à ta demande', 'rest'), 'à ta demande');
  assert.equal(beside('En échec', 'fail'), '');
  assert.equal(beside('Finissait hier', 'done'), 'finissait hier');
  /** A whole sentence is what someone wrote. */
  for (const sentence of ['On garde la page ?', 'Cet agent est bloqué.', 'Deux choix : la page, ou la liste. Je garde la page.'])
    assert.equal(beside(sentence, 'wait'), sentence);
});
