import assert from 'node:assert/strict';
import { test } from 'node:test';
import { observedAgents } from '../src/agents.ts';
import { present } from '../src/board.ts';
import { waitingList } from '../src/waiting.ts';
import { aloneOf, dayOf, gestures, haltOf, holding, inTerminal, onMachine, sheetQuestionsOf, titleOf, worksIn } from '../src/works.ts';
import { cases, halts, order as made } from './factory.ts';

const at = '2026-12-24T10:00:00Z';
const now = Date.parse(at);
const ago = (minutes) => now - minutes * 60_000;

const pane = (state) => ({ agent: null, harness: 'Codex', state });
const url = (number) => `https://github.com/atelier/portail/pull/${number}`;
const agent = (id, edit = {}) => ({
  id, slug: id, project: 'portail', state: 'working', stage: 'progress', fact: 'Working', note: null,
  generation: `g-${id}`, session: `s-${id}`, wake: null, pane: pane('working'), activity: null, pr: null, ...edit,
});
const asks = { state: 'blocked', fact: 'Answer question', base: 'Answer question' };
const ask = (id, asker, minutes = 0, text = `On garde ${id} ?`) => ({ id, asker, text, createdAt: new Date(ago(minutes)).toISOString() });
const pull = (number, fact, edit = {}) => ({ repo: 'atelier/portail', number, title: `fix(web): PR ${number}`, fact, head: null, updatedAt: null, forYou: true, ...edit });
const order = (id, edit = {}) => made(id, edit.phase ?? 'building', now, { project: 'portail', threadId: `t-${id}`, ...edit });
const mine = (action, edit = {}) => ({ who: 'owner', action, ...edit });

/** A day, from what the daemon gives. `answered` has left the window and not the reading yet. Agents that share `decisions` are of one mission. */
const read = (given) => reading(given).day;
function reading({ corrections, members = [], decisions, orders = [], past = [], needs = {}, groups = {}, requests = [], answered = [] }) {
  const mission = (id, members, decisions = []) => ({ id: `m-${id}`, name: id, fact: '', members, decisions });
  const list = (items = []) => ({ items, more: 0 });
  const board = {
    at,
    paused: false,
    sources: [],
    needsYou: Object.fromEntries(['questions', 'proposals', 'unknown', 'blocked', 'trust'].map((name) => [name, list(needs[name])])),
    threads: list(),
    prs: { total: 0, read: 0, requests, groups: Object.entries(groups).map(([key, items]) => ({ key, items })) },
    desktop: {
      missions: decisions ? [mission('all', members, decisions)] : members.map((member) => mission(member.id, [member])),
      others: [], agents: [], moreLive: 0, moreWork: 0, feed: { cursor: { epoch: 'e', seq: 1, witness: null } },
    },
  };
  const { items } = observedAgents(board, { offline: false, target: 'local', connection: 'c', sleeping: true, finished: true });
  return { agents: items, day: dayOf({ corrections, board, agents: items, waits: waitingList(present(board, { committed: answered }), board), orders, past }) };
}

/** The page as it reads: each gesture, then its rows as « name: why ». */
const page = ({ waits, going, halted }) => ({
  ...Object.groupBy(waits.map(({ gesture, name, says }) => [gestures[gesture], `${name}: ${says}`]), ([title]) => title),
  ...(going.length && { 'Sans toi': going.map(({ name, says }) => `${name}: ${says}`) }),
  ...(halted.length && { 'À l’arrêt': halted.map(({ name }) => name) }),
});
const reads = (day) => Object.fromEntries(Object.entries(page(day)).map(([title, rows]) => [title, rows.map((row) => (Array.isArray(row) ? row[1] : row))]));

test('an order, its agent and its PR are one work, under a name that does not change', () => {
  const alone = order('a');
  const opened = order('a', { pr: { number: 7, url: url(7), weakened: [] } });
  const held = { members: [agent('t-a')], groups: { progress: [pull(7, 'Checks running', { forYou: false })] } };
  const [before, after] = [read({ ...held, orders: [alone], groups: {} }), read({ ...held, orders: [opened] })];
  assert.deepEqual(reads(after), { 'Sans toi': ['Ordre a: Écrit le code'] });
  assert.deepEqual([before, after].map(({ going }) => going.map(({ key }) => key)), [['t-a'], ['t-a']]);
  assert.equal(after.going[0].pull, 7);

  // The daemon can read its PR before its order. A draft says nothing of it, and its agent has it.
  const drafted = agent('t-a', { pr: { number: 7, state: 'OPEN', url: url(7) } });
  for (const [members, fact] of [[[agent('t-a')], 'Order a says when it may ship'], [[drafted], 'Draft']])
    assert.deepEqual(reads(read({ members, orders: [alone], groups: { progress: [pull(7, fact, { forYou: false })] } })), {
      'Sans toi': ['Ordre a: Écrit le code'],
    });
  // An older daemon does not say the thread of an order, which has its name. One that is over can have had it before.
  const members = [agent('t-0', { slug: 'a', state: 'resolved' }), agent('t-a', { slug: 'a' })];
  assert.deepEqual(reads(read({ orders: [order('a', { threadId: undefined })], members })), {
    'Sans toi': ['Ordre a: Écrit le code'],
  });
});

test('the day and the tab count only corrections waiting on this PR', () => {
  const orders = [order('a', { pr: { number: 7, url: url(7), weakened: [] } }), order('b')];
  for (const [count, says] of [[1, '1 correction non envoyée'], [2, '2 corrections non envoyées']]) {
    const { going } = read({ orders, corrections: new Map([['personal:atelier/portail#7', count]]) });
    assert.equal(going[0].word, 'À renvoyer');
    assert.equal(going[0].says, says);
    assert.equal(going[1].word, 'Écrit le code');
  }
  // The question of its agent is what the owner has to read.
  const asks = mine('answer its question: `fleet context --question q1`', { pr: { number: 7, url: url(7), weakened: [] } });
  const { waits } = read({ orders: [order('a', asks)], corrections: new Map([['personal:atelier/portail#7', 1]]) });
  assert.deepEqual([waits[0].gesture, waits[0].says], ['answer', 'Son agent attend ta réponse.']);
});

test('two orders of one project are two works', () => {
  assert.deepEqual(reads(read({ orders: [order('a'), order('b')] })), { 'Sans toi': ['Ordre a: Écrit le code', 'Ordre b: Écrit le code'] });
});

test('an agent without an order, and a PR without an agent, are works too', () => {
  const pr = { number: 8, state: 'OPEN', url: url(8) };
  const day = read({
    members: [agent('ci', { pr }), agent('tva')],
    groups: { waiting: [pull(8, 'Awaiting review', { forYou: false }), pull(9, 'Awaiting review', { forYou: false })] },
  });
  assert.deepEqual(day.going.map(({ key, name, pull }) => [key, name, pull]), [
    ['ci', 'Ci', 8],
    ['tva', 'Tva', undefined],
    ['pull:personal:atelier/portail#9', 'PR 9', 9],
  ]);
  assert.deepEqual(day.waits, []);
  // Its order can be missing: the PR is not lost with it.
  const orphan = read({ orders: [order('a')], groups: { progress: [pull(9, 'Order b says when it may ship', { forYou: false })] } });
  assert.deepEqual(reads(orphan), { 'Sans toi': ['Ordre a: Écrit le code', 'PR 9: Pas encore à fusionner, l’ordre b suit son cours'] });
});

test('an order waits under what its owner does of it, or goes on', () => {
  const waits = (own) => reads(read({ orders: [order('a', own)] }));
  const merges = mine(`merge ${url(7)} on GitHub`, { phase: 'ready', pr: { number: 7, url: url(7), weakened: [] } });
  assert.deepEqual(waits(mine('answer its question: `fleet context --question q1`')), { Répondre: ['Ordre a: Son agent attend ta réponse.'] });
  assert.deepEqual(waits(merges), { Fusionner: ['Ordre a: Il ne manque que ta fusion.'] });
  assert.deepEqual(waits({ ...merges, remarks: 2, pr: { ...merges.pr, weakened: ['a.test.ts (deleted)'], optional: { failed: ['lint'], more: 0, running: false, whole: true } } }), {
    Fusionner: ['Ordre a: Il ne manque que ta fusion. Un fichier de tests supprimé, lint en échec, 2 remarques à lire.'],
  });
  const { own, now: says } = cases.find(({ word }) => word === 'Deux objections');
  assert.deepEqual(waits({ ...own, phase: 'reviewing' }), { Fusionner: [`Ordre a: ${says}`] });
  assert.deepEqual(waits(mine('PR #7 is closed: reopen it or abandon the order')), { Débloquer: ['Ordre a: Sa PR a été fermée sans être fusionnée.'] });
  assert.deepEqual(waits({ who: 'github', action: 'checks.required: 2 of 3 still run', phase: 'checking' }), { 'Sans toi': ['Ordre a: Contrôles'] });
});

test('a question that Fleet puts first goes before a longer wait', () => {
  const day = read({
    members: ['a', 'b', 'c'].map((id) => agent(id, asks)),
    needs: { questions: [ask('late', 'portail/a', 50), { ...ask('due', 'portail/b', 5), priority: 0 }, { ...ask('holds', 'portail/c', 20), priority: 1 }] },
  });
  assert.deepEqual(day.waits.map(({ asks }) => asks), [['id:due'], ['id:holds'], ['id:late']]);
});

test('an order whose agent starts goes on without its owner, whichever way the daemon says it', () => {
  const starts = [
    mine('its agent is starting; if this lasts, look for a dialog in the pane of t-a'),
    { who: 'fleet', action: 'starts its agent' },
  ];
  for (const own of starts) {
    const { waits, going } = read({ orders: [order('a', { phase: 'admitted', ...own })] });
    assert.deepEqual([waits.length, going.length], [0, 1]);
  }
});

test('what one cause holds stands apart, and starts again with it', () => {
  const day = read({
    orders: [
      order('a', halts('/usr/bin/fleet is gone')),
      order('b', mine('Fleet is paused: `fleet resume` starts its agent')),
      order('c', { who: 'nobody', suspended: 'Plus tard', action: 'suspended, `fleet order resume c` takes it up again: Plus tard' }),
    ],
    members: [agent('t-a', { pane: pane('blocked') })],
    needs: { blocked: [{ name: 't-a', session: 's-t-a' }] },
  });
  assert.deepEqual(reads(day), { 'À l’arrêt': ['Ordre a', 'Ordre b'] });
  assert.equal(day.outage.file, '/usr/bin/fleet');
  // What its agent asked before is still to answer, and Fleet lists it, even once its owner put the order aside.
  for (const own of [halts('/usr/bin/fleet is gone'), { who: 'nobody', suspended: 'Plus tard', action: 'suspended, `fleet order resume a` takes it up again: Plus tard' }])
    assert.deepEqual(reads(read({ orders: [order('a', own)], members: [agent('t-a', asks)], needs: { questions: [ask('q', 'portail/t-a')] } })), {
      Répondre: ['Ordre a: On garde q ?'],
    });
});

test('a work tells its order, and one that is over or that its owner put aside is known without a row', () => {
  const [aside, pr] = [{ who: 'nobody', suspended: 'Plus tard', acts: ['resume'] }, { number: 7, url: url(7), weakened: [] }];
  const past = [order('e', { phase: 'abandoned', closedAt: 1 }), order('f', { phase: 'delivered', closedAt: 1 })];
  const day = read({ orders: [order('a', aside), order('b'), order('c', { pr })], past, members: [agent('t-d')], requests: [pull(7, '')] });
  assert.deepEqual(reads(day), { Relectures: ['Ordre c: On te demande une relecture.'], 'Sans toi': ['Ordre b: Écrit le code', 'T d: En cours'] });
  assert.deepEqual([...day.waits, ...day.going].map(({ order }) => order), ['c', 'b', undefined]);
  assert.deepEqual(day.aside.map(({ says, order }) => [says, order]), [['Suspendu', 'a'], ['Abandonné', 'e'], ['Fusionné', 'f']]);

  // Under a hand it says so where it stands, whatever it was at.
  const became = { Suspendu: { orders: [order('a', aside)] }, Abandonné: { past: [order('a', { phase: 'abandoned', closedAt: 1 })] }, Fusionné: { past: [order('a', { phase: 'delivered', closedAt: 1 })] } };
  for (const own of [{}, mine('PR #7 is closed: reopen it or abandon the order'), halts('/usr/bin/fleet is gone')])
    for (const [word, now] of Object.entries(became)) {
      const { waits, going, halted, more } = holding(read({ orders: [order('a', own)] }), read(now));
      assert.deepEqual([...waits, ...going, ...halted].map(({ says, left, order }) => [says, left, order]), [[word, true, 'a']]);
      assert.equal(more, 0);
    }
  // Its agent can go on without it: that is another work, which comes after.
  for (const own of [{}, mine('PR #7 is closed: reopen it or abandon the order'), halts('/usr/bin/fleet is gone')]) {
    const { waits, going, halted, came } = holding(read({ orders: [order('a', own)] }), read({ ...became.Abandonné, members: [agent('t-a')] }));
    assert.deepEqual([...waits, ...going, ...halted].map(({ says, word, left, order }) => [says, word, left, order]), [['Abandonné', 'Abandonné', true, 'a']]);
    assert.deepEqual(came.map(({ key, says }) => [key, says]), [['t-a', 'En cours']]);
  }
  assert.equal(haltOf([]), '');
});

test('two causes that hold works each say what makes them start again', () => {
  const held = (id) => order(id, halts('/usr/bin/fleet is gone'));
  const paused = (id) => order(id, mine('Fleet is paused: `fleet resume` starts its agent'));
  const says = (...orders) => haltOf(read({ orders }).halted);
  const [command, owner] = ['Un travail attend la commande de Fleet et repartira seul avec elle.', 'Un travail attend que tu reprennes Fleet et repartira seul avec lui.'];
  assert.deepEqual([says(held('a')), says(paused('a'))], [command, owner]);
  assert.equal(says(held('a'), held('b')), 'Deux travaux attendent la commande de Fleet et repartiront seuls avec elle.');
  assert.equal(says(paused('a'), held('b')), `${command} Un autre attend que tu reprennes Fleet et repartira seul avec lui.`);
  assert.equal(says(paused('a'), paused('b'), held('c')), `${command} Deux autres attendent que tu reprennes Fleet et repartiront seuls avec lui.`);
  // Under a hand, only the ones that have not started again wait for something.
  const day = read({ orders: [held('a'), paused('b')] });
  const later = (...orders) => haltOf(holding(day, read({ orders })).halted);
  assert.deepEqual([later(order('a'), paused('b')), later(held('a'), order('b'))], [owner, command]);
  assert.equal(later(order('a'), order('b')), 'Deux travaux sont repartis.');
  assert.equal(haltOf(holding(read({ orders: [held('a')] }), read({ orders: [order('a')] })).halted), 'Un travail est reparti.');
});

test('a question is asked by its work, once, and leaves with its answer', () => {
  const orders = [order('a', mine('answer its question: `fleet context --question q1`'))];
  const members = [agent('t-a', asks), agent('ci', asks)];
  const questions = [ask('q1', 'portail/t-a', 5), ask('q2', 'portail/ci', 25), ask('q3', 'portail/ci', 1)];
  const day = read({ orders, members, needs: { questions } });
  assert.deepEqual(reads(day), { Répondre: ['Ci: On garde q2 ? Une autre demande suit.', 'Ordre a: On garde q1 ?'] });
  assert.deepEqual(day.waits.map(({ asks, since }) => [asks, since]), [[['id:q2', 'id:q3'], ago(25)], [['id:q1'], ago(5)]]);

  const answered = ['q1', 'q2', 'q3'];
  assert.deepEqual(reads(read({ orders, members, needs: { questions }, answered })), { 'Sans toi': ['Ordre a: Ta réponse est partie', 'Ci: Ta réponse est partie'] });
  // A terminal that stays blocked still waits for its owner.
  const blocked = { blocked: [{ name: 't-a', session: 's-t-a' }] };
  assert.deepEqual(reads(read({ orders, members: [agent('t-a', { ...asks, pane: pane('blocked') })], needs: { questions: [questions[0]], ...blocked }, answered })), {
    Débloquer: ['Ordre a: Cet agent est bloqué.'],
  });
  // The orders are read apart: one can ask the next question while the reading still has the one before.
  const next = [order('a', mine('answer its question: `fleet context --question q4`'))];
  assert.deepEqual(reads(read({ orders: next, members, needs: { questions }, answered })), {
    Répondre: ['Ordre a: Son agent attend ta réponse.'],
    'Sans toi': ['Ci: Ta réponse est partie'],
  });
});

test('the question that an order waits for is its own, even when its agent is not in the reading', () => {
  const orders = ['a', 'b'].map((id) => order(id, mine(`answer its question: \`fleet context --question q-${id}\``)));
  const alone = read({ orders: [orders[0]], needs: { questions: [ask('q-a', 'portail/a', 5)] } });
  assert.deepEqual(alone.waits.map(({ key, says, asks }) => [key, says, asks]), [['t-a', 'On garde q-a ?', ['id:q-a']]]);
  // One answer for two of them: the reading has it under the first one alone.
  const group = { questions: [{ ...ask('g', 'portail/t-a', 5, 'Même règle ?'), members: ['q-a', 'q-b'] }] };
  const members = [agent('t-a', asks), agent('t-b', asks)];
  assert.deepEqual(reads(read({ orders, members, needs: group })), { Répondre: ['Ordre b: Son agent attend ta réponse.', 'Ordre a: Même règle ?'] });
  assert.deepEqual(reads(read({ orders, members, needs: group, answered: ['g'] })), {
    'Sans toi': ['Ordre a: Ta réponse est partie', 'Ordre b: Ta réponse est partie'],
  });
});

test('one answer for two agents of a mission leaves with both of them, whoever the reading names', () => {
  const questions = [{ ...ask('g', 'portail/ci', 5, 'Même règle ?'), members: ['q-a', 'q-b'] }];
  const group = { members: [agent('ci', asks), agent('tva', asks), agent('menus')], decisions: ['q-a', 'q-b'], needs: { questions } };
  assert.deepEqual(reads(read(group)), { Répondre: ['Ci: Même règle ?', 'Tva: Attend ta réponse'], 'Sans toi': ['Menus: En cours'] });
  assert.deepEqual(reads(read({ ...group, answered: ['g'] })), { 'Sans toi': ['Ci: Ta réponse est partie', 'Tva: Ta réponse est partie', 'Menus: En cours'] });
  // Another question of the mission still waits, and nothing says whose it is.
  for (const more of [[], [ask('q-c', 'Oscar')]])
    assert.ok(reads(read({ ...group, decisions: ['q-a', 'q-b', 'q-c'], needs: { questions: [...questions, ...more] }, answered: ['g'] })).Répondre.includes('Tva: Attend ta réponse'));
});

test('an order that shares its question waits as long as the others, with the rank that Fleet gives it', () => {
  const orders = [order('b', mine('answer its question: `fleet context --question q-b`', { waitsSince: ago(1) }))];
  const members = ['a', 'b', 'c'].map((id) => agent(`t-${id}`, asks));
  const questions = [{ ...ask('g', 'portail/t-a', 5, 'Même règle ?'), members: ['q-a', 'q-b'], priority: 1 }, { ...ask('late', 'portail/t-c', 50), priority: 2 }];
  assert.deepEqual(read({ orders, members, needs: { questions } }).waits.map(({ key }) => key), ['t-a', 't-b', 't-c']);
});

test('what the agent of an order asks goes with this order, even when the reading leaves the agent out', () => {
  const works = (own, needs) => {
    const { waits, going } = read({ orders: [order('a', own), order('b')], needs });
    return [waits.map(({ key, asks }) => [key, asks]), going.map(({ key }) => key)];
  };
  const text = 'Watchdog: a (t-a) needs attention. No sign for an hour. Inspect its task and current session before deciding how to continue.';
  const proposals = (...names) => names.map((agent, i) => ({ id: `p${i}`, agent, summary: `Publier ${i} ?` }));
  assert.deepEqual(works({}, { proposals: proposals('t-a', 'portail/a'), questions: [ask('w', 't-a', 0, text)] }), [[['t-a', ['id:w', 'proposal:p0', 'proposal:p1']]], ['t-b']]);
  // An older daemon does not say the thread of an order.
  const older = mine('answer its question: `fleet context --question q1`', { threadId: undefined });
  assert.deepEqual(works(older, { proposals: proposals('portail/a'), questions: [ask('q1', 't-a'), ask('q2', 'portail/a')] }), [[['order:a', ['id:q1', 'id:q2', 'proposal:p0']]], ['t-b']]);
});

test('the Chief answers first what an agent asks: its order goes on until the question is for its owner', () => {
  const orders = [order('a', mine('answer its question: `fleet context --question q1`'))];
  const chief = { state: 'blocked', fact: 'le chief décide', base: 'le chief décide' };
  assert.deepEqual(reads(read({ orders, members: [agent('t-a', chief)] })), { 'Sans toi': ['Ordre a: Attend une décision'] });
  // The daemon says who an agent waits for, even for a question past the hundredth, which the reading leaves out.
  assert.deepEqual(reads(read({ orders, members: [agent('t-a', asks)] })), { Répondre: ['Ordre a: Son agent attend ta réponse.'] });
  const checked = [order('a', { who: 'github', action: 'checks.required: 2 of 3 still run', phase: 'checking' })];
  assert.deepEqual(reads(read({ orders: checked, members: [agent('t-a', asks)] })), { Répondre: ['Ordre a: Attend ta réponse'] });
  const questions = [ask('q1', 'portail/t-a')];
  assert.deepEqual(reads(read({ orders: checked, members: [agent('t-a', asks)], needs: { questions }, answered: ['q1'] })), { 'Sans toi': ['Ordre a: Contrôles'] });
});

test('a work keeps its name once its agent has its answer, whatever the one of its terminal', () => {
  const named = (edit) => read({ members: [agent('droits-des-invites', { ...edit, pane: { ...pane('working'), agent: 'Oscar' } })], needs: { questions: edit ? [ask('q', 'portail/droits-des-invites')] : [] } });
  assert.deepEqual(reads(named(asks)), { Répondre: ['Droits des invites: On garde q ?'] });
  assert.deepEqual(reads(named()), { 'Sans toi': ['Droits des invites: En cours'] });
});

test('two works of one name are two rows, told apart by their projects', () => {
  const members = ['clients', 'portail'].map((project) => agent(`${project}-ci`, { slug: 'reparer-la-ci', project }));
  assert.deepEqual(read({ members }).going.map(({ name, project }) => [name, project]), [['Reparer la ci', 'clients'], ['Reparer la ci', 'portail']]);
});

test('a question that this reading leaves out keeps its agent under what waits', () => {
  assert.deepEqual(reads(read({ members: [agent('ci', asks), agent('tva', { pane: pane('blocked') })] })), {
    Répondre: ['Ci: Attend ta réponse'],
    Débloquer: ['Tva: Bloqué'],
  });
});

test('a check goes with the agent that it names, and has its own row when nobody can tell which one', () => {
  const day = read({
    members: [agent('tva'), agent('x1', { slug: 'menu', pane: pane('blocked') }), agent('x2', { slug: 'menu' })],
    needs: {
      blocked: [{ name: 'menu', session: 's-x1' }],
      proposals: [{ id: 'p1', agent: 'portail/tva', summary: 'Publier ce commentaire ?' }],
      unknown: [{ id: 'u1', agent: 'menu', summary: 'Commentaire sur la PR #7' }],
      trust: [{ id: 'd1', project: 'docs' }],
    },
  });
  assert.deepEqual(day.waits.map(({ key, gesture, mark, leads }) => [key, gesture, mark, leads.to]), [
    ['tva', 'answer', 'attention', 'request'],
    ['x1', 'free', 'attention', 'request'],
    ['ask:unknown:u1', 'free', 'attention', 'request'],
    ['ask:trust:d1', 'free', 'attention', 'request'],
  ]);
  assert.deepEqual(day.going.map(({ key }) => key), ['x2']);
  // The terminal of its agent waits while its order goes on.
  const blocked = read({ orders: [order('a')], members: [agent('t-a', { pane: pane('blocked') })], needs: { blocked: [{ name: 't-a', session: 's-t-a' }] } });
  assert.deepEqual(blocked.waits.map(({ key, gesture, leads }) => [key, gesture, leads.to]), [['t-a', 'free', 'request']]);
});

test('an agent that nobody frees waits for its owner, one that rests does not', () => {
  const silent = { activity: { tool: null, at: new Date(ago(14)).toISOString(), stalled: true } };
  const day = read({
    members: [
      agent('ci', { state: 'failed', fact: 'Failed: quota' }),
      agent('tva', silent),
      agent('taux', { activity: { ...silent.activity, at: null } }),
      agent('menu', { fact: 'No agent running', pane: null }),
      agent('csv', { fact: 'Idle', pane: pane('idle') }),
      agent('lien', { state: 'sleeping', fact: 'Sleeping', pane: null }),
      agent('theme', { fact: 'Checks failed' }),
      // Red checks wake an agent. This one gives no sign of it.
      agent('import', { fact: 'Checks failed', activity: { ...silent.activity, at: new Date(ago(20)).toISOString() } }),
    ],
  });
  assert.deepEqual(reads(day), {
    // The end of their line says since when.
    Débloquer: ['Import: CI en échec · Sans activité', 'Tva: Sans activité', 'Menu: Agent arrêté', 'Taux: Sans activité récente', 'Ci: En échec · quota'],
    'Sans toi': ['Theme: CI en échec', 'Csv: Inactif', 'Lien: En veille'],
  });
  assert.deepEqual([day.waits, day.going].map((works) => works.map(({ mark }) => mark)), [
    ['destructive', 'attention', 'attention', 'attention', 'destructive'],
    ['running', 'resting', 'resting'],
  ]);
  assert.deepEqual(day.waits.map(({ since }) => since), [ago(20), ago(14), undefined, undefined, undefined]);
});

test('a placed work takes no request of this machine, and none of its terminals', () => {
  const placed = (edit) => agent('relecteur', { remote: true, session: null, pane: null, base: 'Working', ...edit });
  const day = read({
    members: [placed()],
    needs: {
      proposals: [{ id: 'p', agent: 'relecteur', summary: 'Publier' }],
      questions: [ask('ancienne', 'portail/relecteur')],
    },
  });
  assert.deepEqual(day.going.map(({ key }) => key), ['relecteur']);
  const [blocked] = read({ members: [placed({ pane: pane('blocked'), fact: 'Pane blocked', base: 'Pane blocked' })] }).waits;
  assert.equal(blocked.word, 'Bloqué ailleurs');
  assert.equal(inTerminal(blocked), false);
  assert.deepEqual(read({ members: [placed({ base: 'Answer question' })] }).waits, []);
});

test('what is over is not in the day', () => {
  const day = read({
    members: [
      agent('ci', { state: 'resolved', fact: 'Finished' }),
      agent('tva', { pr: { number: 8, state: 'MERGED', url: url(8) }, fact: 'Finishing after merge' }),
      agent('csv', { pr: { number: 9, state: 'MERGED', url: url(9) }, state: 'failed', fact: 'Failed: quota' }),
    ],
  });
  assert.deepEqual(reads(day), {});
});

test('a PR waits under what the daemon leaves to its owner', () => {
  const pr = (number) => ({ number, state: 'OPEN', url: url(number) });
  const day = read({
    members: [
      agent('ready', { fact: 'Ready to merge', pane: pane('idle'), pr: pr(1) }),
      agent('busy', { fact: 'Ready to merge', pr: pr(2) }),
      agent('back', { fact: 'Changes requested', pane: pane('idle'), pr: pr(3) }),
      agent('handled', { fact: 'Checks failed', pane: pane('idle'), pr: pr(4) }),
      agent('held', { fact: 'Ready to merge', pane: pane('idle'), pr: pr(10) }),
      agent('unlisted', { fact: 'Ready to merge', pane: pane('idle'), pr: pr(11) }),
      agent('late', { fact: 'Ready to merge', pane: pane('idle'), pr: pr(12) }),
    ],
    groups: {
      merge: [pull(1, 'Approved'), pull(2, 'Approved'), pull(5, 'Approved')],
      feedback: [pull(3, 'Changes requested · no follow-up observed'), pull(6, 'Changes requested', { forYou: false })],
      blocked: [pull(4, 'Checks failed', { forYou: false }), pull(7, 'Conflicts with base · no follow-up observed'), pull(12, 'Behind base · no follow-up observed')],
      announce: [pull(8, 'Green · not announced', { title: 'feat(web): prévenir le canal' })],
      waiting: [pull(9, 'Awaiting review', { forYou: false }), pull(10, 'Approved · blocked by branch rules', { forYou: false })],
    },
    requests: [{ repo: 'atelier/docs', number: 42, title: 'Corriger les exemples', author: 'camille' }, { repo: 'atelier/docs', number: 43 }],
  });
  const rows = (works) => works.map(({ pull }) => pull);
  assert.deepEqual(Object.fromEntries(Object.entries(Object.groupBy(day.waits, ({ gesture }) => gesture)).map(([gesture, works]) => [gesture, rows(works)])), {
    merge: [1, 11, 5], free: [12, 7], read: [3, 8, 42, 43],
  });
  assert.deepEqual(rows(day.going), [2, 4, 10, 6, 9]);
  // An agent says that its PR is approved. « Mes PR » knows what still holds the merge.
  assert.equal(day.going.find(({ pull }) => pull === 10).says, 'Approuvée · Fusion bloquée par les règles de la branche');
  assert.equal(day.waits.find(({ pull }) => pull === 12).says, 'En retard sur la branche de base · Aucune suite lancée');
  assert.deepEqual(day.waits.filter(({ leads }) => leads.to !== 'pull').map(({ pull }) => pull), [11]);
  assert.equal(day.waits.find(({ pull }) => pull === 8).name, 'Prévenir le canal');
  assert.equal(day.waits.at(-2).says, 'camille te demande une relecture.');
  assert.equal(day.waits.at(-1).name, 'atelier/docs#43');
});

test('the review that a colleague asks is one work with the agent that reads the PR', () => {
  const on = (edit) => agent('relecture', { pr: { number: 42, state: 'OPEN', url: url(42) }, ...edit });
  const requests = [{ repo: 'Atelier/portail', number: 42, title: 'docs: corriger les exemples', author: 'camille' }];
  const asked = { Relectures: ['Corriger les exemples: camille te demande une relecture.'] };
  const works = [[], [on()], [on({ fact: 'Ready to merge', pane: pane('idle') })], [on({ fact: 'No agent running', pane: null })]].map((members) => read({ members, requests }));
  for (const day of works) assert.deepEqual(reads(day), asked);
  // It is the same one before its agent starts and once it has left.
  assert.equal(new Set(works.map(({ waits }) => waits[0].key)).size, 1);
  assert.deepEqual(works[1].waits[0].leads, { to: 'pull', space: 'reviews', target: 'reviews:atelier/portail#42' });
  const questions = { questions: [ask('q', 'portail/relecture')] };
  assert.deepEqual(reads(read({ members: [on(asks)], requests, needs: questions })), { Répondre: ['Corriger les exemples: On garde q ?'] });
  assert.deepEqual(reads(read({ members: [on(asks)], requests, needs: questions, answered: ['q'] })), asked);
});

test('it is also one work with the order that goes on with the PR', () => {
  const requests = [{ repo: 'Atelier/portail', number: 7, title: 'docs: corriger les exemples', author: 'camille' }];
  const pr = { number: 7, url: url(7), weakened: [] };
  const asked = { Relectures: ['Ordre a: camille te demande une relecture.'] };
  // Its agent has the PR before it, and what stops Fleet or the order stops no colleague.
  for (const [edit, members] of [
    [{ pr }, []],
    [{}, [agent('t-a', { pr: { number: 7, state: 'OPEN', url: url(7) } })]],
    [{ pr, ...halts() }, []],
    [{ pr, ...mine('Fleet is paused: `fleet resume` starts it again') }, []],
    [{ pr, suspended: 'plus tard' }, []],
  ]) {
    const day = read({ orders: [order('a', edit)], members, requests });
    assert.deepEqual(reads(day), asked);
    assert.deepEqual(day.waits.map(({ key, whole, pull, leads }) => [key, whole, pull, leads]), [['t-a', undefined, 7, { to: 'pull', space: 'reviews', target: 'reviews:atelier/portail#7' }]]);
  }
  // The review of another PR of its agent has its own row, once, whether that order goes on or waits.
  const both = [...requests, { ...requests[0], number: 5 }];
  const old = agent('t-a', { pr: { number: 5, state: 'OPEN', url: url(5) } });
  assert.deepEqual(read({ orders: [order('a', { pr })], members: [old], requests: both }).waits.map(({ pull }) => pull), [7, 5]);
  const other = { members: [old], requests: [both[1]], groups: { merge: [pull(5, 'Approved')] } };
  const review = { Relectures: ['Corriger les exemples: camille te demande une relecture.'] };
  assert.deepEqual(reads(read({ ...other, orders: [order('a', { pr })] })), { ...review, 'Sans toi': ['Ordre a: Écrit le code'] });
  assert.deepEqual(reads(read({ ...other, orders: [order('a', { pr, ...halts() })] })), { ...review, 'À l’arrêt': ['Ordre a'] });
  // So does another one that « Mes PR » has.
  const groups = { merge: [pull(5, 'Approved')], progress: [pull(7, 'Checks running', { forYou: false })] };
  assert.deepEqual(reads(read({ orders: [order('a', { pr })], members: [old], groups })), { Fusionner: ['PR 5: Approuvée'], 'Sans toi': ['Ordre a: Écrit le code'] });
  // What the order itself waits for goes first.
  const closed = order('a', mine('PR #7 is closed: reopen it or abandon the order', { pr }));
  assert.deepEqual(reads(read({ orders: [closed], requests })), { Débloquer: ['Ordre a: Sa PR a été fermée sans être fusionnée.'] });
  assert.deepEqual(reads(read({ ...other, orders: [closed] })), { Débloquer: ['Ordre a: Sa PR a été fermée sans être fusionnée.'], ...review });
  assert.deepEqual(reads(read({ orders: [order('a', { pr })], requests, needs: { questions: [ask('q', 't-a')] } })), { Répondre: ['Ordre a: On garde q ?'] });
});

test('a machine works on its orders and its agents, not on a PR, a terminal or an access that no work has', () => {
  const follows = agent('docs', { pr: { number: 42, state: 'OPEN', url: url(42) } });
  const setup = {
    orders: [order('a'), order('b', halts('/usr/bin/fleet is gone'))],
    groups: { feedback: [pull(9, 'Changes requested')], waiting: [pull(8, 'Awaiting review', { forYou: false })] },
    requests: [{ repo: 'atelier/portail', number: 42, title: 'docs: corriger les exemples', author: 'camille', url: url(42), updatedAt: null }],
    needs: { trust: [{ project: 'vitrine' }], blocked: [{ name: 'iris' }] },
  };
  const rows = ({ waits, going, halted }) => [waits, going, halted].map((all) => all.map(({ name }) => name));
  const works = (...members) => {
    const { day, agents } = reading({ ...setup, members });
    return [day, onMachine(day, agents)].map(rows);
  };
  assert.deepEqual(works(follows), [
    [['Iris', 'vitrine', 'Corriger les exemples', 'PR 9'], ['Ordre a', 'PR 8'], ['Ordre b']],
    [[], ['Corriger les exemples', 'Ordre a', 'Ordre b'], []],
  ]);
  for (const members of [[], [{ ...follows, state: 'resolved', stage: 'done' }], [{ ...follows, state: 'failed' }]])
    assert.deepEqual(works(...members)[1], [[], ['Ordre a', 'Ordre b'], []]);
  // The same terminal is the one of a work, once its agent is there.
  assert.deepEqual(works(agent('iris'))[1], [[], ['Iris', 'Ordre a', 'Ordre b'], []]);
});

test('the longest wait comes first, then what nothing dates', () => {
  const day = read({
    orders: [
      order('a', mine('PR #7 is closed: reopen it or abandon the order', { waitsSince: ago(5) })),
      order('b', mine('PR #8 is closed: reopen it or abandon the order', { waitsSince: ago(50) })),
    ],
    members: [agent('ci', { state: 'failed', fact: 'Failed: quota' }), agent('tva', { activity: { tool: null, at: new Date(ago(14)).toISOString(), stalled: true } })],
    needs: { questions: [ask('q', 'ailleurs/ci', 1)] },
  });
  assert.deepEqual(day.waits.map(({ key }) => key), ['ask:id:q', 't-b', 'tva', 't-a', 'ci']);
});

test('the title counts the rows under it', () => {
  const works = (...rows) => rows.map((gesture) => ({ gesture, leads: {} }));
  const says = (waits, going = 0, outage) => {
    const day = { waits: works(...waits), going: works(...Array(going).fill(undefined)), outage: outage && {} };
    return [titleOf(day), aloneOf(day)];
  };
  assert.deepEqual(says([]), ['Rien ne t’attend', undefined]);
  assert.deepEqual(says([], 1), ['Rien ne t’attend', 'Un travail avance sans toi']);
  assert.deepEqual(says([], 10), ['Rien ne t’attend', 'Dix travaux avancent sans toi']);
  assert.deepEqual(says(['merge'], 1), ['Un travail t’attend', 'Un autre avance sans toi']);
  assert.deepEqual(says(['answer']), ['Une question t’attend', undefined]);
  assert.deepEqual(says(['answer', 'answer']), ['Deux questions t’attendent', undefined]);
  assert.deepEqual(says(['answer', 'read']), ['Deux travaux t’attendent, dont une question', undefined]);
  assert.deepEqual(says([...Array(3).fill('answer'), ...Array(6).fill('free')], 7), ['Neuf travaux t’attendent, dont trois questions', 'Sept autres avancent sans toi']);
  assert.deepEqual(says(Array(40).fill('merge')), ['40 travaux t’attendent', undefined]);
  assert.deepEqual(says([], 2, true), ['Une panne t’attend', 'Deux travaux avancent sans toi']);
  assert.deepEqual(says(['merge'], 2, true), ['Une panne et un travail t’attendent', 'Deux autres avancent sans toi']);
  // An act to allow is answered too, and is no question.
  const proposals = [{ id: 'p', agent: 'portail/ci', summary: 'Publier le site' }];
  assert.equal(titleOf(read({ members: [agent('ci')], needs: { proposals } })), 'Un travail t’attend');
  assert.equal(titleOf(read({ members: [agent('ci')], needs: { proposals, questions: [ask('q', 'portail/tva')] } })), 'Deux travaux t’attendent, dont une question');
});

test('a reading that lacks a part of the day only says that nothing waits in it', () => {
  assert.equal(titleOf({ waits: [] }, false), 'Rien ne t’attend dans ce relevé');
  assert.equal(titleOf({ waits: [{ gesture: 'merge', leads: {} }] }, false), 'Un travail t’attend');
  assert.equal(titleOf({ waits: [], outage: {} }, false), 'Une panne t’attend');
});

test('under a hand every row keeps its place, and says what became of its work', () => {
  const merge = (id, edit) => order(id, mine(`merge ${url(id.charCodeAt(0))} on GitHub`, { phase: 'ready', pr: { number: id.charCodeAt(0), url: url(id.charCodeAt(0)), weakened: [] }, ...edit }));
  const closed = (id, minutes) => order(id, mine(`PR #${id.charCodeAt(0)} is closed: reopen it or abandon the order`, { waitsSince: ago(minutes) }));
  const rows = (works) => works.map(({ key, gesture, says, left }) => [key, gesture, says, left]);
  const stopped = (id) => order(id, halts('/usr/bin/fleet is gone'));
  // An effect without an agent has its words for a name, and no line under it.
  const needs = { unknown: [{ id: 'u1', agent: '', summary: 'Commentaire sur la PR #7' }] };
  const drawn = read({ orders: [merge('a', { waitsSince: ago(30) }), merge('b', { waitsSince: ago(20) }), closed('c', 10), order('d'), order('e'), stopped('g'), stopped('h')], needs });
  assert.deepEqual(holding(drawn, drawn), { ...drawn, more: 0, came: [] });

  // One goes on again, one is merged, one asks something else, one comes back to its owner, and one is new.
  const now = read({ orders: [order('a'), merge('c'), closed('d', 1), closed('f', 60), stopped('g')] });
  const held = holding(drawn, now);
  assert.deepEqual(rows(held.waits), [
    ['t-a', 'merge', 'Écrit le code', true],
    ['t-b', 'merge', 'N’attend plus', true],
    ['t-c', 'free', 'Il ne manque que ta fusion.', undefined],
    ['ask:unknown:u1', 'free', '', true],
  ]);
  assert.deepEqual(rows(held.going), [
    ['t-d', undefined, 'Sa PR a été fermée sans être fusionnée.', true],
    ['t-e', undefined, 'Terminé', true],
  ]);
  assert.deepEqual(rows(held.halted), [
    ['t-g', undefined, 'À l’arrêt', undefined],
    ['t-h', undefined, 'Reparti', true],
  ]);
  assert.equal(held.more, 2);
  const renamed = holding(drawn, read({ orders: [order('a', { title: 'Un autre titre', pr: { number: 12, url: url(12), weakened: [] } })] })).waits[0];
  assert.deepEqual([renamed.name, renamed.pull, renamed.pr, renamed.left], ['Un autre titre', 12, 'personal:atelier/portail#12', true]);
  // What the title counts is on screen: the rows that have not left, and the line of the others.
  assert.equal(held.waits.filter(({ left }) => !left).length + held.more, now.waits.length);
});

test('under a hand a work that is put aside or over says so, and not only that it is no longer there', () => {
  const pr = { number: 7, url: url(7), weakened: [] };
  const suspended = { who: 'nobody', suspended: 'Plus tard', action: 'suspended, `fleet order resume a` takes it up again: Plus tard' };
  const drawn = read({ orders: [order('a'), order('b', { pr }), order('c'), order('d')] });
  const held = holding(drawn, read({ orders: [order('a', suspended), order('f')], past: [order('b', { phase: 'delivered', pr }), order('c', { phase: 'abandoned' }), order('g', { phase: 'delivered' })] }));
  assert.deepEqual(held.going.map(({ key, says, left }) => [key, says, left]), [['t-a', 'Suspendu', true], ['t-b', 'Fusionné', true], ['t-c', 'Abandonné', true], ['t-d', 'Terminé', true]]);
  assert.deepEqual(held.came.map(({ key }) => key), ['t-f'], 'what is over comes in no row');
  // Its agent takes another order: the row stays the one of the order that it told.
  const next = holding(read({ orders: [order('a')] }), read({ orders: [order('e', { threadId: 't-a' })], past: [order('a', { phase: 'abandoned' })] }));
  assert.deepEqual(next.going.map(({ name, says, left }) => [name, says, left]), [['Ordre a', 'Abandonné', true]]);
});

test('orders that are read late keep the rows of their agents, under a hand too', () => {
  const seen = { members: [agent('t-a', asks), agent('t-b')], needs: { questions: [ask('q', 'portail/t-a')] } };
  const held = holding(read(seen), read({ ...seen, orders: [order('a', mine('answer its question')), order('b')] }));
  assert.deepEqual([...held.waits, ...held.going].map(({ name, left }) => [name, left]), [['Ordre a', undefined], ['Ordre b', undefined]]);
  assert.equal(held.more, 0);
});

test('under a hand a PR and who follows it keep one row, whichever of them the reading gives', () => {
  const requests = [{ repo: 'Atelier/portail', number: 42, title: 'docs: corriger les exemples', author: 'camille' }];
  const on = (number, id = 't-a', edit = {}) => agent(id, { pr: { number, state: 'OPEN', url: url(number) }, fact: 'No agent running', pane: null, ...edit });
  const stops = (number) => order('a', mine(`PR #${number} is closed: reopen it or abandon the order`, { pr: { number, url: url(number), weakened: [] } }));
  const [asked, listed] = [{ requests }, { groups: { merge: [pull(7, 'Approved')] } }];
  for (const [number, given] of [[42, asked], [7, listed]]) {
    const follows = [{ members: [on(number)] }, { orders: [stops(number)] }];
    const days = [given, ...follows, ...follows.map((one) => ({ ...given, ...one }))].map(read);
    for (const [i, drawn] of days.entries())
      for (const [j, now] of days.entries()) {
        const [{ waits, more }, [was], [is]] = [holding(drawn, now), drawn.waits, now.waits];
        assert.deepEqual([waits.map(({ key, name, says, left }) => [key, name, says, left]), more], [[[was.key, is.name, is.says, undefined]], 0], `${i} then ${j}`);
      }
  }

  // Once the review is given its agent goes on, and it can be asked again.
  const works = [on(42, 't-a', { fact: 'Working', pane: pane('working') })];
  const [alone, both] = [read({ members: works }), read({ ...asked, members: works })];
  assert.deepEqual(holding(both, alone).waits.map(({ says, left }) => [says, left]), [['En cours', true]]);
  assert.deepEqual(holding(alone, both).going.map(({ says, left }) => [says, left]), [['camille te demande une relecture.', true]]);
  assert.equal(holding(alone, both).more, 1);

  // Two agents of one PR are two works: each row keeps its own, and takes no second one.
  const agents = (...ids) => read({ members: ids.map((id) => on(7, id)) });
  const rows = (drawn, now) => {
    const { waits, more, came } = holding(drawn, now);
    return [...waits.map(({ name, left }) => (left ? `(${name})` : name)), more, ...came.map(({ name }) => name)];
  };
  assert.deepEqual(rows(agents('t-b'), agents('t-a', 't-b')), ['T b', 1, 'T a']);
  assert.deepEqual(rows(read(listed), agents('t-a', 't-b')), ['T a', 1, 'T b']);
  assert.deepEqual(rows(agents('t-a', 't-b'), read(listed)), ['PR 7', '(T b)', 0]);
});

test('under a hand an outage keeps its place and says how it is now, and one that comes takes none', () => {
  const stopped = (...ids) => read({ orders: ids.map((id) => order(id, halts('/usr/bin/fleet is gone'))) });
  const [one, two, over] = [stopped('a'), stopped('a', 'b'), read({ orders: [order('a')] })];
  assert.deepEqual([holding(one, two).outage.held.length, holding(one, two).outage.left], [2, undefined]);
  assert.deepEqual([holding(one, over).outage.held.length, holding(one, over).outage.left], [1, true]);
  assert.deepEqual([holding(over, one).outage, holding(over, one).more], [undefined, 0]);
});

test('a work says in two or three words what happens in it', () => {
  const word = (given) => worksIn(read(given)).map(({ word }) => word);
  const asking = (needs, edit = asks) => ({ members: [agent('ci', edit)], needs });
  const questions = (n) => ({ questions: Array.from({ length: n }, (_, i) => ask(`q${i}`, 'portail/ci')) });
  assert.deepEqual(word(asking(questions(1))), ['Une question']);
  assert.deepEqual(word(asking(questions(3))), ['Trois questions']);
  assert.deepEqual(word(asking({ proposals: [{ id: 'p', agent: 'portail/ci', summary: 'Publier le site' }] })), ['Un accord']);
  assert.deepEqual(word(asking({ blocked: [{ name: 'ci', session: 's-ci' }] }, { pane: pane('blocked') })), ['Au terminal']);
  assert.deepEqual(word({ ...asking(questions(1)), answered: ['q0'] }), ['Reprend']);
  assert.deepEqual(word({ members: [agent('ci', asks)] }), ['Une question']);
  assert.deepEqual(word({ members: [agent('ci', { pane: pane('blocked') })] }), ['Au terminal']);
  const silent = agent('ci', { activity: { tool: null, at: new Date(ago(50)).toISOString(), stalled: true } });
  assert.deepEqual(word({ members: [silent] }), ['Sans activité']);
  assert.deepEqual(word({ members: [agent('ci', { state: 'failed', fact: 'Failed: quota' })] }), ['En échec']);
  assert.deepEqual(word({ members: [agent('ci')] }), ['En cours']);

  const requests = [{ repo: 'Atelier/portail', number: 42, title: 'docs: corriger les exemples', author: 'camille' }];
  assert.deepEqual(word({ requests }), ['À relire']);
  assert.deepEqual(word({ requests, members: [agent('ci', { pr: { number: 42, state: 'OPEN', url: url(42) } })] }), ['À relire']);
  const listed = Object.entries({ merge: 'Approved', feedback: 'Changes requested', announce: 'Review required · not announced', blocked: 'Behind base · no follow-up observed' });
  assert.deepEqual(listed.flatMap(([group, fact]) => word({ groups: { [group]: [pull(8, fact)] } })), ['Prêt à fusionner', 'Un retour', 'À faire relire', 'Bloqué']);
  const going = ['Checks running', 'Conflicts with base', 'Blocked by branch rules', 'Order b says when it may ship', 'Approved · Blocked by branch rules'];
  assert.deepEqual(going.flatMap((fact) => word({ groups: { progress: [pull(8, fact, { forYou: false })] } })), [
    'CI en cours', 'Conflits', 'Fusion bloquée', 'Pas encore à fusionner', 'Approuvée',
  ]);

  for (const { word: said, own, phases } of cases)
    for (const phase of phases) {
      const given = [order('a', { phase, ...own })];
      const [work] = worksIn(read(given[0].closedAt === null ? { orders: given } : { past: given }));
      assert.equal(work.word, said);
    }
});

test('a work tells its order, its agent and its PR, and how far it is', () => {
  const pr = { number: 7, url: url(7), weakened: [] };
  const found = (given) => worksIn(read(given)).map(({ order, thread, pr, at }) => [order, thread, pr, at]);
  const key = (number) => `personal:atelier/portail#${number}`;
  assert.deepEqual(found({ orders: [order('a', { pr }), order('b', { threadId: undefined })], members: [agent('ci')], groups: { progress: [pull(9, 'Checks running')] } }), [
    ['a', 't-a', key(7), 1],
    ['b', undefined, undefined, 1],
    [undefined, 'ci', undefined, undefined],
    [undefined, undefined, key(9), undefined],
  ]);
  const requests = [{ repo: 'Atelier/portail', number: 7, title: 'docs: corriger les exemples', author: 'camille' }];
  assert.deepEqual(found({ orders: [order('a', { pr })], requests }), [['a', 't-a', key(7), 1]]);
  assert.deepEqual(found({ members: [agent('ci', { pr: { number: 7, state: 'OPEN', url: url(7) } })], requests }), [[undefined, 'ci', key(7), undefined]]);
});

test('an order that is closed is still one work with its agent and its PR', () => {
  const pr = { number: 7, url: url(7), weakened: [] };
  const past = [order('a', { phase: 'delivered', pr }), order('b', { phase: 'abandoned', threadId: undefined })];
  const members = [agent('t-9', { slug: 'b' })];
  const refs = worksIn(read({ past, members })).filter(({ order }) => order).map(({ order, thread, pr, pull }) => [order, thread, pr, pull]);
  assert.deepEqual(refs, [['a', 't-a', 'personal:atelier/portail#7', 7], ['b', 't-9', undefined, undefined]]);
  // An older daemon does not say who worked on it, and nobody in this reading has its name.
  assert.equal(worksIn(read({ past: [past[1]] }))[0].thread, undefined);
});

test('an order whose request starts with signs alone goes by its short name, open or closed', () => {
  const nameless = (id, given) => order(id, { slug: `menu-${id}`, title: '', ...given });
  const day = read({ orders: [nameless('a')], past: [nameless('b', { phase: 'delivered' }), nameless('c', { title: null, phase: 'abandoned' })] });
  assert.deepEqual(worksIn(day).map(({ name }) => name), ['menu-a', 'menu-b', 'menu-c']);
});

test('what is over or put aside is in no row, and says so to who still has it in hand', () => {
  const day = read({
    orders: [order('a', { who: 'nobody', suspended: 'Plus tard', action: 'suspended, `fleet order resume a` takes it up again: Plus tard' })],
    past: [order('b', { phase: 'delivered' }), order('c', { phase: 'abandoned' })],
    members: [
      agent('t-b', { state: 'resolved', fact: 'Merged', pr: { number: 7, state: 'MERGED', url: url(7) } }),
      agent('ci', { state: 'resolved', fact: 'Merged', pr: { number: 8, state: 'MERGED', url: url(8) } }),
      agent('fin', { fact: 'Finishing after merge', pr: { number: 9, state: 'MERGED', url: url(9) } }),
      agent('tva', { state: 'resolved', fact: 'Stopped' }),
    ],
  });
  assert.deepEqual(reads(day), {});
  assert.deepEqual(worksIn(day).map(({ order, thread, word, at }) => [order ?? thread, word, at]), [
    ['a', 'Suspendu', 1],
    ['fin', 'Fusionné', undefined],
    ['ci', 'Fusionné', undefined],
    ['t-b', 'Fusionné', undefined],
    ['tva', 'Travail arrêté', undefined],
    ['b', 'Fusionné', 5],
    ['c', 'Abandonné', 0],
  ]);
});

test('a silent agent brings its order to the owner once, unless it was put aside', () => {
  const members = [agent('t-a', { activity: { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true } })];
  const day = read({ members, orders: [order('a')] });
  assert.deepEqual(day.waits.map(({ gesture, mark, since, leads }) => [gesture, mark, since, leads]), [['free', 'attention', ago(14), { to: 'order', id: 'a' }]]);
  assert.deepEqual(day.going, []);
  assert.deepEqual(read({ members, orders: [order('a', { who: 'nobody', suspended: 'Demain' })] }).waits, []);
});

test('an order with an actionable question leads to its sheet when decisions are available', () => {
  const members = [agent('t-a', asks)];
  const orders = [order('a', mine('answer its question: `fleet context --question q1`'))];
  const needs = { questions: [{ ...ask('q1', 'portail/t-a', 5), actionable: true }] };
  const board = {
    at,
    paused: false,
    sources: [],
    needsYou: Object.fromEntries(['questions', 'proposals', 'unknown', 'blocked', 'trust'].map((name) => [name, { items: needs[name] ?? [], more: 0 }])),
    threads: { items: [], more: 0 },
    prs: { total: 0, read: 0, requests: [], groups: [] },
    desktop: {
      decisions: true,
      missions: [{ id: 'm-a', name: 'a', fact: '', members, decisions: [] }],
      others: [], agents: [], moreLive: 0, moreWork: 0, feed: { cursor: { epoch: 'e', seq: 1, witness: null } },
    },
  };
  const { items } = observedAgents(board, { offline: false, target: 'local', connection: 'c', sleeping: true, finished: true });
  const waits = waitingList(present(board, { committed: [] }), board);
  const inline = dayOf({ board, agents: items, waits, orders });
  assert.deepEqual(inline.waits.map(({ key, gesture, asks: keys, leads }) => [key, gesture, keys, leads]), [
    ['t-a', 'answer', ['id:q1'], { to: 'order', id: 'a' }],
  ]);

  /** Without inline decisions capability, for a non-actionable question, or for a proposal check, it stays a request on the day. */
  const older = read({ members, orders, needs });
  assert.equal(older.waits[0].leads.to, 'request');
  const readOnlyBoard = { ...board, needsYou: { ...board.needsYou, questions: { items: [{ ...ask('q1', 'portail/t-a', 5), actionable: false }], more: 0 } } };
  const readOnly = dayOf({ board: readOnlyBoard, agents: items, waits: waitingList(present(readOnlyBoard, { committed: [] }), readOnlyBoard), orders });
  assert.equal(readOnly.waits[0].leads.to, 'request');
  const proposalBoard = { ...board, needsYou: { ...board.needsYou, questions: { items: [], more: 0 }, proposals: { items: [{ id: 'p1', agent: 'portail/t-a', summary: 'Publier ?' }], more: 0 } } };
  const proposal = dayOf({
    board: proposalBoard,
    agents: items,
    waits: waitingList(present(proposalBoard, { committed: [] }), proposalBoard),
    orders,
  });
  assert.equal(proposal.waits[0].leads.to, 'request');
});

test('sheetQuestionsOf is the single source of truth shared with dayOf even when missions omit the agent', () => {
  const ord = order('ci', {
    project: 'portail',
    slug: 'reparer-la-ci',
    threadId: 't-ci',
    who: 'fleet',
    action: 'review.logic: round 1 runs',
  });
  const q = { ...ask('q-b8', 'portail/reparer-la-ci', 5), actionable: true };
  const board = {
    at,
    paused: false,
    sources: [],
    needsYou: Object.fromEntries(['questions', 'proposals', 'unknown', 'blocked', 'trust'].map((name) => [name, { items: name === 'questions' ? [q] : [], more: 0 }])),
    threads: { items: [], more: 0 },
    prs: { total: 0, read: 0, requests: [], groups: [] },
    desktop: {
      decisions: true,
      missions: [],
      others: [], agents: [], moreLive: 0, moreWork: 0, feed: { cursor: { epoch: 'e', seq: 1, witness: null } },
    },
  };
  const waits = waitingList(present(board, { committed: [] }), board);
  const carried = sheetQuestionsOf(ord, board, waits);
  assert.deepEqual(carried.map((one) => one.question?.id), ['q-b8']);
  const day = dayOf({ board, agents: [], waits, orders: [ord] });
  assert.deepEqual(day.waits[0].leads, { to: 'order', id: 'ci' });

  /** Closed order, read-only question, or missing decisions capability yields none (unless kept). */
  assert.deepEqual(sheetQuestionsOf({ ...ord, closedAt: at }, board, waits), []);
  assert.deepEqual(sheetQuestionsOf(ord, { ...board, desktop: { ...board.desktop, decisions: false } }, waits), []);
  const roBoard = { ...board, needsYou: { ...board.needsYou, questions: { items: [{ ...q, actionable: false }], more: 0 } } };
  const roWaits = waitingList(present(roBoard, { committed: [] }), roBoard);
  assert.deepEqual(sheetQuestionsOf(ord, roBoard, roWaits), []);
  assert.deepEqual(sheetQuestionsOf(ord, roBoard, roWaits, 'q-b8').map((one) => one.question?.id), ['q-b8']);
});
