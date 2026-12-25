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
const list = (needsYou, options) => waitingList(present(board(needsYou), options), board(needsYou));
const ask = (id, asker, text, createdAt) => ({ id, asker, text, createdAt, actionable: true });

test('a check keeps its key when another one leaves, and two alike have two keys', () => {
  const keys = (...unknown) => list({ unknown: page(...unknown) }).map(({ key }) => key);
  const sent = { agent: 'Page des tarifs', summary: 'Prévenir sur Slack' };
  const paid = { agent: 'Factures', summary: 'Relancer le client' };
  assert.equal(keys(paid, sent)[1], keys(sent)[0]);
  assert.equal(new Set(keys(sent, sent)).size, 2);
});

test('two checks that read the same are told apart by what the daemon calls them, even once one leaves', () => {
  const told = (needs) => list(needs).map((one) => [one.key, about(one).canonical]);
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

test('a blocked agent keeps its key when the title of its PR gives it another name', () => {
  const read = (...items) => {
    const b = { ...board({ blocked: page({ name: 'api-12-ci' }) }), prs: { total: 1, read: 1, requests: [], groups: [{ key: 'progress', items }] } };
    return waitingList(present(b), b)[0];
  };
  const [before, after] = [read(), read({ repo: 'acme/api', number: 12, title: 'fix: retry the export' })];
  assert.deepEqual([before.name, after.name], ['Api 12 ci', 'Retry the export']);
  assert.equal(after.key, before.key);
});

test('what waits is in one list, decisions first, then every check', () => {
  const all = list({
    questions: page(
      ask('q2', 'Prix avec taxe', 'On affiche les prix avec ou sans taxe ?', '2026-12-24T08:20:00.000Z'),
      ask('q1', 'CI du portail', 'On corrige la cause ? La panne est rare.', '2026-12-24T08:10:00.000Z'),
    ),
    unknown: page({ agent: 'Page des tarifs', summary: 'Prévenir sur Slack' }),
    proposals: page({ agent: 'Factures', summary: 'Publier la version' }),
    blocked: page({ name: 'Import des contacts' }),
    trust: page({ project: 'portail' }),
  });
  assert.deepEqual(
    all.map(({ name, line }) => [name, line]),
    [
      ['CI du portail', 'On corrige la cause ?'],
      ['Prix avec taxe', 'On affiche les prix avec ou sans taxe ?'],
      ['Page des tarifs', 'Prévenir sur Slack'],
      ['Factures', 'Publier la version'],
      ['Import des contacts', 'Cet agent est bloqué.'],
      ['portail', 'Claude Code ne fait pas encore confiance à ce dépôt.'],
    ],
  );
  assert.equal(new Set(all.map(({ key }) => key)).size, 6);
});

test('two agents that wait never read the same, and one that waits twice keeps its name', () => {
  const both = {
    questions: page(ask('q1', 'web/prd-12-export-csv', 'On corrige ?'), ask('q2', 'web/prd-13-export-csv', 'On attend ?')),
    unknown: page({ agent: 'web/prd-12-export-csv', summary: 'Prévenir sur Slack' }),
    blocked: page({ name: 'prd-9-tidy-the-menu' }),
  };
  assert.deepEqual(
    list(both).map(({ name, whole }) => [name, whole]),
    [
      ['Export csv · PRD-12', 'Export csv · PRD-12'],
      ['Export csv · PRD-13', 'Export csv · PRD-13'],
      ['Export csv · PRD-12', 'Export csv · PRD-12'],
      ['Tidy the menu', 'Tidy the menu · PRD-9'],
    ],
  );
  assert.equal(list({ ...both, questions: page(both.questions.items[0]) })[0].name, 'Export csv');
});

test('an alert about an agent has its name and its thread, and says in French what to look at', () => {
  const alert =
    'Watchdog: prd-42-export (abc) needs attention. CI failed. Inspect its task and current session before deciding how to continue.';
  const b = board({ questions: page(ask('q1', 'web/prd-42-export', alert)) });
  const missions = [{ id: 'm', name: 'm', members: [{ id: 'abc', project: 'web', slug: 'prd-42-export', state: 'working' }] }];
  const [first] = waitingList(present(b), { ...b, desktop: { missions } });
  assert.deepEqual([first.name, first.whole, first.line], ['Export', 'Export · PRD-42', 'Activité de l’agent à vérifier']);
  assert.equal(first.thread, 'abc');
  assert.equal(about(first).label, '« Activité de l’agent à vérifier »');
});

test('a message about a question says which one, and leaves the first words to the owner', () => {
  const [first] = list({ questions: page(ask('q1', 'CI du portail', 'La panne est rare. On corrige la cause ?')) });
  assert.deepEqual(about(first), {
    label: '« On corrige la cause ? »',
    canonical: 'question:q1 « On corrige la cause ? »',
  });
});

test('two questions that an older daemon gives without an id are not one, though one agent starts both alike', () => {
  const texts = ['On garde l’ancien format ?\nPour les factures.', 'On garde l’ancien format ?\nPour les exports.'];
  const told = list({ questions: page(...texts.map((text) => ask(undefined, 'Factures', text))) }).map((one) => about(one).canonical);
  assert.equal(new Set(told).size, 2);
  for (const words of told) assert.match(words, /^question:\S+ « On garde l’ancien format \? »$/);
});

test('two questions that read the same without an id are one subject for a message, even once one leaves', () => {
  const one = ask(undefined, 'Factures', 'On garde l’ancien format ?');
  const said = (...items) => list({ questions: page(...items) }).map((one) => about(one).canonical);
  assert.deepEqual(new Set(said(one, one, one)), new Set(said(one)));
});

test('a message about a check names its subject, and starts with what to ask', () => {
  const said = (needs) => about(list(needs)[0]);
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
  const said = (...items) => list({ unknown: page(...items) }).map((one) => about(one).canonical);
  assert.deepEqual(new Set(said(sent, sent, sent)), new Set(said(sent)));
  // The Chief gets the whole name: the short one leaves its ticket out.
  const blocked = about(list({ blocked: page({ name: 'prd-42-export' }) })[0]);
  assert.deepEqual([blocked.label, blocked.canonical], ['Export', 'check:blocked Export · PRD-42']);
});

test('a decision that no question tells alone shows how its text starts', () => {
  const text = 'Deux agents ont besoin de la même règle.\n\nOn cache la liste ? On prévient les invités ?';
  const [first] = list({ questions: page(ask('q1', 'Droits des invités', text)) });
  assert.equal(first.line, 'Deux agents ont besoin de la même règle.');
});

test('an answered decision waits no more, and a check without an agent keeps its words', () => {
  const left = list(
    { questions: page(ask('q1', 'CI du portail', 'On corrige ?')), unknown: page({ agent: '', summary: 'Prévenir sur Slack' }) },
    { committed: ['q1'] },
  );
  assert.deepEqual(left.map(({ name, line }) => [name, line]), [[undefined, 'Prévenir sur Slack']]);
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
const told = (recipients, byName) => handed(recipients, board(), byName);

test('an answer says what the daemon knows of it, and no more', () => {
  assert.deepEqual(told([to('delivered')]), ['C’est transmis à l’agent.']);
  assert.deepEqual(told([to('pending')]), ['L’agent aura ta réponse à son réveil.']);
  assert.deepEqual(told([to('unreachable')]), ['Son agent n’est plus joignable, ta réponse est gardée.']);
  assert.deepEqual(told([]), ['Ta réponse est enregistrée.']);
  assert.deepEqual(told([to('delivered', 'CI du portail')], true), ['C’est transmis à CI du portail.']);
  assert.deepEqual(told([{ thread: 't4', state: 'delivered' }], true), ['C’est transmis à l’agent.']);
  // A name that is cut ends the sentence with its own sign.
  assert.deepEqual(told([to('delivered', 'prd-7-keep-the-filters-of-the-list-on-return')], true), [
    'C’est transmis à Keep the filters of the list on…',
  ]);
});

test('several agents are told together when they are in the same state, by name when they are not', () => {
  assert.deepEqual(told([to('delivered', 'a'), to('delivered', 'b')]), ['C’est transmis aux agents.']);
  assert.deepEqual(told([to('pending', 'a'), to('pending', 'b')]), ['Les agents auront ta réponse à leur réveil.']);
  assert.deepEqual(told([to('unreachable', 'a'), to('unreachable', 'b')]), [
    'Leurs agents ne sont plus joignables, ta réponse est gardée.',
  ]);
  assert.deepEqual(
    told([to('pending', 'Export'), to('delivered', 'Portail'), to('pending', 'Prix'), { thread: 't4', state: 'unreachable' }]),
    [
      'C’est transmis à Portail.',
      'Export et Prix auront ta réponse à leur réveil.',
      'Un agent n’est plus joignable, ta réponse est gardée.',
    ],
  );
});

test('a receipt tells two agents of one name apart by their threads, also when it has one of them alone', () => {
  const missions = ['web', 'api'].map((project) => ({ members: [{ id: project, project, slug: 'export-csv', state: 'working' }] }));
  const known = { ...board(), desktop: { missions } };
  const both = (first, second) => [
    { thread: 'web', label: 'export-csv', state: first },
    { thread: 'api', label: 'export-csv', state: second },
  ];
  assert.deepEqual(handed(both('delivered', 'delivered'), known, true), ['C’est transmis à web/export-csv et api/export-csv.']);
  assert.deepEqual(handed(both('delivered', 'pending'), known), [
    'C’est transmis à web/export-csv.',
    'api/export-csv aura ta réponse à son réveil.',
  ]);
  assert.deepEqual(handed(both('delivered', 'pending').slice(1), known, true), ['api/export-csv aura ta réponse à son réveil.']);
});

test('an agent that Fleet deleted has no name left, and the answer that waited for it is kept', () => {
  // What the bridge sends: a thread deleted since has no row to join.
  const { recipients } = JSON.parse(`{
    "state": "committed", "id": "g1", "operation": "op1", "revision": null, "title": null, "cost": null,
    "waiting": null, "deadline": null, "replaces": null, "successor": null, "ancestors": [],
    "committed": "2026-12-24T08:40:00.000Z", "questions": [],
    "recipients": [{ "thread": "t4", "label": null, "state": "unreachable" }]
  }`);
  for (const byName of [false, true])
    assert.deepEqual(told(recipients, byName), ['Son agent n’est plus joignable, ta réponse est gardée.']);
  assert.deepEqual(told([to('delivered', 'Portail'), ...recipients]), [
    'C’est transmis à Portail.',
    'Un agent n’est plus joignable, ta réponse est gardée.',
  ]);
  assert.deepEqual(told([{ thread: 't4', label: null, state: 'delivered' }, to('pending', 'Prix')]), [
    'C’est transmis à un agent.',
    'Prix aura ta réponse à son réveil.',
  ]);
});
