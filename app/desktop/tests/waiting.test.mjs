import assert from 'node:assert/strict';
import { test } from 'node:test';
import { present } from '../src/board.ts';
import { about, handed, named, reminder, waitingList } from '../src/waiting.ts';

const none = { items: [], more: 0 };
const board = (needsYou) => ({
  at: '2026-12-24T08:45:00.000Z',
  paused: false,
  sources: [{ name: 'github', stale: false, readAt: '2026-12-24T08:44:00.000Z' }],
  needsYou: { questions: none, proposals: none, unknown: none, blocked: none, trust: none, ...needsYou },
  threads: none,
  prs: { total: 0, read: 0, requests: [] },
});
const page = (...items) => ({ items, more: 0 });
const ask = (id, asker, text, createdAt) => ({ id, asker, text, createdAt, actionable: true });

test('a check keeps its key when another one leaves, and two alike have two keys', () => {
  const keys = (...unknown) => waitingList(present(board({ unknown: page(...unknown) }))).map(({ key }) => key);
  const sent = { agent: 'Page des tarifs', summary: 'Prévenir sur Slack' };
  const paid = { agent: 'Factures', summary: 'Relancer le client' };
  assert.equal(keys(paid, sent)[1], keys(sent)[0]);
  assert.equal(new Set(keys(sent, sent)).size, 2);
});

test('two checks that read the same are told apart by what the daemon calls them, even once one leaves', () => {
  const told = (needs) => waitingList(present(board(needs))).map((one) => [one.key, about(one).canonical]);
  const ids = ['01K1', '01K2', '01K3'];
  const checks = {
    unknown: ids.map((id) => ({ id, agent: 'Page des tarifs', summary: 'Prévenir sur Slack' })),
    proposals: ids.map((id) => ({ id, agent: 'Factures', summary: 'Publier la version' })),
    blocked: ids.map((session) => ({ session, name: 'Import des contacts' })),
    trust: ids.map((id) => ({ id, project: 'portail' })),
  };
  for (const [kind, items] of Object.entries(checks)) {
    const three = told({ [kind]: page(...items) });
    for (const names of [0, 1].map((i) => three.map((one) => one[i]))) assert.equal(new Set(names).size, 3, kind);
    assert.deepEqual(told({ [kind]: page(...items.slice(1)) }), three.slice(1), kind);
    // The first word is for the Chief, the rest is what the owner reads.
    for (const [, canonical] of three) assert.match(canonical, /^check:[a-z]+:\S+ (Page des tarifs, |Factures, |Import des contacts$|portail$)/);
  }
});

test('what waits is in one list, decisions first, then every check', () => {
  const list = waitingList(
    present(
      board({
        questions: page(
          ask('q2', 'Prix avec taxe', 'On affiche les prix avec ou sans taxe ?', '2026-12-24T08:20:00.000Z'),
          ask('q1', 'CI du portail', 'On corrige la cause ? La panne est rare.', '2026-12-24T08:10:00.000Z'),
        ),
        unknown: page({ agent: 'Page des tarifs', summary: 'Prévenir sur Slack' }),
        proposals: page({ agent: 'Factures', summary: 'Publier la version' }),
        blocked: page({ name: 'Import des contacts' }),
        trust: page({ project: 'portail' }),
      }),
    ),
  );
  assert.deepEqual(
    list.map(({ name, line }) => [name, line]),
    [
      ['CI du portail', 'On corrige la cause ?'],
      ['Prix avec taxe', 'On affiche les prix avec ou sans taxe ?'],
      ['Page des tarifs', 'Prévenir sur Slack'],
      ['Factures', 'Publier la version'],
      ['Import des contacts', 'Cet agent est bloqué.'],
      ['portail', 'Claude Code ne fait pas encore confiance à ce dépôt.'],
    ],
  );
  assert.equal(new Set(list.map(({ key }) => key)).size, 6);
});

test('an alert about an agent has the name of its subject, and says in French what to look at', () => {
  const alert =
    'Watchdog: prd-42-export (abc) needs attention. CI failed. Inspect its task and current session before deciding how to continue.';
  const [first] = waitingList(present(board({ questions: page(ask('q1', 'MCP', alert)) })));
  assert.deepEqual([first.name, first.line], ['Export · PRD-42', 'Activité de l’agent à vérifier']);
  assert.equal(about(first).label, '« Activité de l’agent à vérifier »');
});

test('a message about a question says which one, and leaves the first words to the owner', () => {
  const [first] = waitingList(
    present(board({ questions: page(ask('q1', 'CI du portail', 'La panne est rare. On corrige la cause ?')) })),
  );
  assert.deepEqual(about(first), {
    label: '« On corrige la cause ? »',
    canonical: 'question:q1 « On corrige la cause ? »',
  });
});

test('two questions that an older daemon gives without an id are not one, though one agent starts both alike', () => {
  const texts = ['On garde l’ancien format ?\nPour les factures.', 'On garde l’ancien format ?\nPour les exports.'];
  const list = waitingList(present(board({ questions: page(...texts.map((text) => ask(undefined, 'Factures', text))) })));
  const told = list.map((one) => about(one).canonical);
  assert.equal(new Set(told).size, 2);
  for (const words of told) assert.match(words, /^question:\S+ « On garde l’ancien format \? »$/);
});

test('two questions that read the same without an id are one subject for a message, even once one leaves', () => {
  const one = ask(undefined, 'Factures', 'On garde l’ancien format ?');
  const said = (...items) => waitingList(present(board({ questions: page(...items) }))).map((one) => about(one).canonical);
  assert.deepEqual(new Set(said(one, one, one)), new Set(said(one)));
});

test('a message about a check names its subject, and starts with what to ask', () => {
  const said = (needs) => about(waitingList(present(board(needs)))[0]);
  assert.deepEqual(said({ unknown: page({ agent: 'Page des tarifs', summary: 'Prévenir sur Slack' }) }), {
    label: 'Page des tarifs',
    canonical: 'check:unknown Page des tarifs, Prévenir sur Slack',
    text: 'Vérifie si cette action est allée au bout, et dis-moi quoi faire.',
  });
  assert.deepEqual(said({ trust: page({ project: 'portail' }) }), {
    label: 'portail',
    canonical: 'check:trust portail',
    text: 'Explique-moi ce que je dois vérifier avant de faire confiance à ce dépôt.',
  });
  assert.equal(said({ unknown: page({ summary: 'Prévenir sur Slack' }) }).label, 'Prévenir sur Slack');
});

test('two checks that an older daemon gives without an id are one subject for a message, even once one leaves', () => {
  const sent = { agent: 'Page des tarifs', summary: 'Prévenir sur Slack' };
  const said = (...items) => waitingList(present(board({ unknown: page(...items) }))).map((one) => about(one).canonical);
  assert.deepEqual(new Set(said(sent, sent, sent)), new Set(said(sent)));
});

test('a decision that no question tells alone shows how its text starts', () => {
  const text = 'Deux agents ont besoin de la même règle.\n\nOn cache la liste ? On prévient les invités ?';
  const [first] = waitingList(present(board({ questions: page(ask('q1', 'Droits des invités', text)) })));
  assert.equal(first.line, 'Deux agents ont besoin de la même règle.');
});

test('an answered decision waits no more, and a check without an agent keeps its words', () => {
  const list = waitingList(
    present(board({ questions: page(ask('q1', 'CI du portail', 'On corrige ?')), unknown: page({ agent: '', summary: 'Prévenir sur Slack' }) }), {
      committed: ['q1'],
    }),
  );
  assert.deepEqual(list.map(({ name, line }) => [name, line]), [[undefined, 'Prévenir sur Slack']]);
});

const waits = (...names) => names.map((name, i) => ({ key: 'k' + i, name, line: 'Une demande' }));
const says = (list) => {
  const { shown, others } = named(list);
  return [...shown.map(({ name }) => name), ...(others ? [others] : [])];
};

test('a sentence holds three names at most, then two and how many others', () => {
  assert.deepEqual(says([]), []);
  assert.deepEqual(says(waits('a')), ['a']);
  assert.deepEqual(says(waits('a', 'b', 'c')), ['a', 'b', 'c']);
  assert.deepEqual(says(waits('a', 'b', 'c', 'd')), ['a', 'b', 2]);
  assert.deepEqual(says(waits(...Array.from({ length: 20 }, (_, i) => 'a' + i))), ['a0', 'a1', 18]);
});

test('a subject that waits for several answers is named once, and none of them is left out of the count', () => {
  assert.deepEqual(says(waits('a', 'a')), ['a', 1]);
  assert.deepEqual(says(waits('a', 'a', 'b')), ['a', 'b', 1]);
  assert.deepEqual(says(waits('a', 'a', 'b', 'c')), ['a', 'b', 2]);
  assert.deepEqual(says(waits(undefined, undefined)), [undefined, undefined]);
});

test('the line above the field names the only decision that waits, else it counts them all', () => {
  const [ci, prix] = ['CI du portail', 'Prix avec taxe'].map((name) => ({ key: name, name, line: 'Oui ?', question: {} }));
  const check = { key: 'v:0', name: 'Page des tarifs', line: 'Prévenir sur Slack', check: {} };
  assert.equal(reminder([ci]), 'CI du portail attend ta réponse.');
  assert.equal(reminder([ci, prix]), 'Deux décisions t’attendent.');
  assert.equal(reminder([ci, check]), 'Une décision et une vérification t’attendent.');
  assert.equal(reminder([check]), 'Une vérification t’attend.');
});

const to = (state, label = state) => ({ thread: label, label, state });

test('an answer says what the daemon knows of it, and no more', () => {
  assert.deepEqual(handed([to('delivered')]), ['C’est transmis à l’agent.']);
  assert.deepEqual(handed([to('pending')]), ['L’agent aura ta réponse à son réveil.']);
  assert.deepEqual(handed([to('unreachable')]), ['Son agent n’est plus joignable, ta réponse est gardée.']);
  assert.deepEqual(handed([]), ['Ta réponse est enregistrée.']);
  assert.deepEqual(handed([to('delivered', 'CI du portail')], true), ['C’est transmis à CI du portail.']);
  assert.deepEqual(handed([{ thread: 't4', state: 'delivered' }], true), ['C’est transmis à l’agent.']);
});

test('several agents are told together when they are in the same state, by name when they are not', () => {
  assert.deepEqual(handed([to('delivered', 'a'), to('delivered', 'b')]), ['C’est transmis aux agents.']);
  assert.deepEqual(handed([to('pending', 'a'), to('pending', 'b')]), ['Les agents auront ta réponse à leur réveil.']);
  assert.deepEqual(handed([to('unreachable', 'a'), to('unreachable', 'b')]), [
    'Leurs agents ne sont plus joignables, ta réponse est gardée.',
  ]);
  assert.deepEqual(
    handed([to('pending', 'Export'), to('delivered', 'Portail'), to('pending', 'Prix'), { thread: 't4', state: 'unreachable' }]),
    [
      'C’est transmis à Portail.',
      'Export et Prix auront ta réponse à leur réveil.',
      'Un agent n’est plus joignable, ta réponse est gardée.',
    ],
  );
});
