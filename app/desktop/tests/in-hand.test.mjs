import assert from 'node:assert/strict';
import { test } from 'node:test';
import { calling, fitting, fresh, hushed, open, pageIn, readTabs, restore, same, spaceOf, targetIn, told, writeTabs } from '../src/inHand.ts';

const work = (own) => ({ key: own.thread ?? own.order ?? own.pr, name: 'Exporter en CSV', mark: 'running', says: 'Son agent écrit le code.', word: 'Écrit le code', leads: {}, ...own });
const tab = (own) => ({ name: 'Exporter en CSV', page: { to: 'agent' }, ...own });
const day = (own = {}) => ({ waits: [], going: [], halted: [], aside: [], ...own });
/** The tabs after each of these works was opened. */
const hand = (...works) => works.reduce(({ tabs }, one) => open(tabs, tab(one)), { tabs: [] });
const ids = ({ tabs }) => tabs.map(({ id }) => id);

test('a work has one tab, whichever of its pages one opens, and a new one goes after the others', () => {
  const two = hand({ order: 'o1', thread: 't1', pr: 'p1' }, { thread: 't2' });
  assert.deepEqual(ids(two), ['order:o1', 'thread:t2']);
  assert.equal(two.id, 'thread:t2');
  for (const one of [{ order: 'o1' }, { thread: 't1' }, { pr: 'p1' }]) {
    const { tabs, id } = open(two.tabs, tab({ ...one, page: { to: 'order' } }));
    assert.deepEqual([id, tabs.length], ['order:o1', 2]);
    assert.deepEqual(tabs[0], { ...two.tabs[0], page: { to: 'order' } });
  }
});

test('two agents of one PR are two works, and so are two orders of one agent', () => {
  assert.deepEqual(ids(hand({ thread: 't1', pr: 'p' }, { thread: 't2', pr: 'p' })), ['thread:t1', 'thread:t2']);
  assert.deepEqual(ids(hand({ order: 'o1', thread: 't' }, { order: 'o2', thread: 't' })), ['order:o1', 'order:o2']);
  assert.equal(same([work({ thread: 't2', pr: 'p' })], { thread: 't1', pr: 'p' }), undefined);
});

test('a PR alone is one work with who follows it', () => {
  assert.equal(same([work({ thread: 't2', pr: 'p' })], { pr: 'p' }).thread, 't2');
  assert.equal(same([work({ pr: 'p' })], { order: 'o', thread: 't', pr: 'p' }).pr, 'p');
});

test('the order that one opened tells more than its agent, which can go on after it', () => {
  assert.equal(same([work({ thread: 't' }), work({ order: 'o', thread: 't' })], { order: 'o', thread: 't' }).order, 'o');
});

test('no two tabs have the same id, even once the agent of an order was replaced', () => {
  const [one] = fresh(hand({ thread: 't1' }).tabs, [work({ order: 'o', thread: 't1' })]);
  const [replaced] = fresh([one], [work({ order: 'o', thread: 't2' })]);
  assert.deepEqual([replaced.id, replaced.thread], ['thread:t1', 't2']);
  const { tabs } = open([replaced], tab({ thread: 't1' }));
  assert.equal(tabs.length, 2);
  assert.equal(new Set(tabs.map(({ id }) => id)).size, 2);
});

test('a tab keeps its place while its work moves on, under the name of now', () => {
  const { tabs } = hand({ order: 'o1' }, { thread: 't2' }, { pr: 'p3' });
  const moved = fresh(tabs, [
    work({ pr: 'p3', name: 'Une PR' }),
    work({ thread: 't2', pr: 'p2', name: 'Un agent' }),
    work({ order: 'o1', thread: 't1', at: 3, name: 'Un ordre' }),
  ]);
  assert.deepEqual(moved.map(({ id, name, order, thread, pr, at }) => [id, name, order, thread, pr, at]), [
    ['order:o1', 'Un ordre', 'o1', 't1', undefined, 3],
    ['thread:t2', 'Un agent', undefined, 't2', 'p2', undefined],
    ['pr:p3', 'Une PR', undefined, undefined, 'p3', undefined],
  ]);
  const nothingNewNorLost = [work({ order: 'o1', thread: 't1', at: 3, name: 'Un ordre' })];
  assert.equal(fresh(moved, nothingNewNorLost), moved);
});

test('two works that turn out to be one have one tab, the first one or the one that its owner reads', () => {
  const { tabs } = hand({ order: 'o', thread: 't1', pr: 'p1' }, { thread: 't2' }, { pr: 'p2', page: { to: 'pull', space: 'reviews' } });
  const read = [work({ order: 'o', thread: 't1', pr: 'p2', at: 3 }), work({ thread: 't2' })];
  const refs = (all) => all.map(({ id, order, thread, pr }) => [id, order, thread, pr]);
  assert.deepEqual(refs(fresh(tabs, read)), [['order:o', 'o', 't1', 'p2'], ['thread:t2', undefined, 't2', undefined]]);
  const shown = fresh(tabs, read, false, 'pr:p2');
  assert.deepEqual(refs(shown), [['thread:t2', undefined, 't2', undefined], ['pr:p2', 'o', 't1', 'p2']]);
  assert.deepEqual(shown[1].page, { to: 'pull', space: 'reviews' });
  assert.equal(fresh(shown, read, false, 'pr:p2'), shown);
  // The same once one opens the first of the two.
  const opened = open(tabs, tab({ order: 'o', thread: 't1', pr: 'p2' }));
  assert.deepEqual([ids(opened), opened.id], [['order:o', 'thread:t2'], 'order:o']);
});

test('two agents of one PR keep their two tabs, whoever follows it', () => {
  const { tabs } = hand({ pr: 'p' }, { thread: 't1' }, { thread: 't2' });
  const read = [work({ thread: 't1', pr: 'p' }), work({ thread: 't2', pr: 'p' })];
  assert.deepEqual(ids({ tabs: fresh(tabs, read) }), ['pr:p', 'thread:t2']);
  assert.deepEqual(ids({ tabs: fresh(tabs, read, false, 'thread:t2') }), ['pr:p', 'thread:t2']);
  assert.deepEqual(ids({ tabs: fresh(tabs, read, false, 'thread:t1') }), ['thread:t1', 'thread:t2']);
});

test('while the orders are not read, the agent of one does not give it its name', () => {
  const { tabs } = hand({ order: 'o1', thread: 't1' }, { thread: 't2' });
  const read = [work({ thread: 't1', name: 'Nora' }), work({ thread: 't2', name: 'Iris' })];
  assert.deepEqual(fresh(tabs, read, true).map(({ name }) => name), ['Exporter en CSV', 'Iris']);
  assert.deepEqual(fresh(tabs, read).map(({ name }) => name), ['Nora', 'Iris']);
});

test('a work has a page in every view that tells it, the one that was left there first', () => {
  const one = tab({ id: 'x', order: 'o', thread: 't', pr: 'personal:a/b#1', page: { to: 'order' } });
  assert.equal(spaceOf(one.page), 'order');
  assert.equal(spaceOf({ to: 'agent' }), 'agent');
  assert.equal(pageIn(one, 'order'), one.page);
  assert.deepEqual(pageIn({ ...one, page: { to: 'agent' } }, 'order'), { to: 'order' });
  assert.deepEqual(pageIn(one, 'agent'), { to: 'agent' });
  assert.deepEqual(pageIn(one, 'reviews'), { to: 'pull', space: 'reviews' });
  assert.deepEqual(pageIn(one, 'personal'), { to: 'pull', space: 'personal' });
  assert.deepEqual(pageIn(tab({ thread: 't' }), 'personal'), { to: 'agent' });
});

test('its page is the one of the pull request that its work has now', () => {
  const { tabs } = open([], tab({ order: 'o', thread: 't', pr: 'personal:a/b#5', page: { to: 'pull', space: 'reviews' } }));
  assert.equal(targetIn('reviews', tabs[0]), 'reviews:a/b#5');
  const [now] = fresh(tabs, [work({ order: 'o', thread: 't', pr: 'personal:a/b#7' })]);
  assert.equal(targetIn('reviews', now), 'reviews:a/b#7');
  assert.equal(targetIn('personal', now), 'personal:a/b#7');
});

test('a tab that one takes back has its place again, unless its work was opened since', () => {
  const { tabs } = hand({ order: 'a', thread: 'ta' }, { order: 'b', thread: 'tb' }, { order: 'c', thread: 'tc' });
  const [a, b, c] = tabs;
  assert.deepEqual(restore([a, c], { tab: b, at: 1 }), tabs);
  assert.deepEqual(restore([a, b], { tab: c, at: 2 }), tabs);
  assert.deepEqual(restore([], { tab: b, at: 1 }), [b]);
  const again = open([a, c], tab({ thread: 'tb' })).tabs;
  assert.equal(restore(again, { tab: b, at: 1 }), again);
});

test('what is kept on this device finds the work again, and has nothing of its session', () => {
  const { tabs } = hand(
    { order: 'o1', thread: 't1', at: 2, page: { to: 'order' }, session: 's', epoch: 'e', privateRoot: '/x' },
    { pr: 'p', page: { to: 'pull', space: 'reviews' } },
  );
  const text = writeTabs(tabs);
  assert.doesNotMatch(text, /session|epoch|privateRoot/);
  assert.deepEqual(readTabs(text), [
    { id: 'order:o1', order: 'o1', thread: 't1', name: 'Exporter en CSV', at: 2, page: { to: 'order' } },
    { id: 'pr:p', pr: 'p', name: 'Exporter en CSV', page: { to: 'pull', space: 'reviews' } },
  ]);
  assert.equal(writeTabs([]), null);
});

test('a record that this app cannot read opens nothing, and takes no other one away', () => {
  const refs = { order: 'o', thread: 't', pr: 'personal:a/b#1' };
  for (const text of [null, '', 'null', '{}', '[null]', '[{"id":"a"}]'])
    assert.deepEqual(readTabs(text), []);
  for (const page of [{ to: 'ailleurs' }, { to: 'pull', space: 'day' }, { to: 'pull' }, null])
    assert.deepEqual(readTabs(JSON.stringify([{ id: 'a', name: 'A', ...refs, page }])), []);
  const good = { id: 'a', name: 'A', thread: 't', page: { to: 'agent' } };
  assert.deepEqual(readTabs(JSON.stringify([{ id: 1 }, good, { ...good, name: 'B' }, { ...good, id: 'b', order: 4, at: 'x' }])), [good, { ...good, id: 'b' }]);
  const order = { id: 'a', name: 'A', order: 'o', page: { to: 'order' } };
  assert.deepEqual(readTabs(JSON.stringify([{ ...order, page: { to: 'order', step: 'building' } }])), [order], 'the step that an older window kept');
  assert.deepEqual(readTabs(JSON.stringify([{ ...order, page: { to: 'factory' } }])), [order], 'a legacy factory tab with an order migrates to its order sheet');
  assert.deepEqual(readTabs(JSON.stringify([{ id: 'f', name: 'Usine', page: { to: 'factory' } }])), [], 'a legacy factory tab without an order is dropped');
});

test('a tab whose work has no such page opens nothing', () => {
  const pages = { order: { to: 'order' }, thread: { to: 'agent' }, pr: { to: 'pull', space: 'personal' } };
  const refs = { order: 'o', thread: 't', pr: 'personal:a/b#1' };
  for (const [ref, page] of Object.entries(pages)) {
    const { [ref]: own, ...others } = refs;
    assert.equal(readTabs(JSON.stringify([{ id: 'a', name: 'A', [ref]: own, page }])).length, 1, ref);
    for (const value of [undefined, 4, '']) assert.deepEqual(readTabs(JSON.stringify([{ id: 'a', name: 'A', ...others, [ref]: value, page }])), [], ref);
  }
});

test('how far an order was is one of its steps, or it was merged', () => {
  const read = (at) => readTabs(JSON.stringify([{ id: 'a', name: 'A', order: 'o', at, page: { to: 'order' } }]))[0].at;
  assert.deepEqual([-1, 6, 1.5, '2', null].map(read), Array(5).fill(undefined));
  assert.deepEqual([0, 4, 5].map(read), [0, 4, 5]);
});

test('a tab says what happens in its work, or that nobody finds it', () => {
  const one = tab({ id: 'x', order: 'o', at: 1 });
  const says = (day, own = {}) => {
    const { word, mark, at, waits } = told(one, day, own);
    return [word, mark, at, waits];
  };
  assert.deepEqual(says(day({ going: [work({ order: 'o', at: 2 })] })), ['Écrit le code', 'running', 2, false]);
  assert.deepEqual(says(day({ waits: [work({ order: 'o', at: 4, word: 'Prêt à fusionner', mark: 'attention', gesture: 'merge' })] })), ['Prêt à fusionner', 'attention', 4, true]);
  assert.deepEqual(says(day()), ['Introuvable', 'resting', 1, false]);
  assert.deepEqual(says(day(), { orders: 'reading' }), ['lecture…', 'resting', 1, false]);
  assert.deepEqual(says(day(), { orders: 'failed' }), ['État inconnu', 'resting', 1, false]);
});

test('an order that no reading has had yet starts, or is on its way, and one that was merged is not lost', () => {
  const says = (own, options) => told(tab({ id: 'x', order: 'o', ...own }), day(), options).word;
  assert.equal(says({}, { launched: new Set(['o']) }), 'Démarre');
  assert.equal(says({}, { launched: new Set(['o', 'p']) }), 'Démarre', 'another one was launched since');
  assert.equal(says({}, { launched: new Set(['o']), orders: 'reading' }), 'lecture…');
  assert.equal(says({}, { shown: 'x' }), 'lecture…');
  assert.equal(says({}, { shown: 'y', launched: new Set(['p']) }), 'Introuvable');
  const met = { at: 2 };
  assert.equal(says(met, { launched: new Set(['o']), shown: 'x' }), 'Introuvable');
  assert.equal(says({ at: 5 }), 'Fusionné');
  assert.equal(says({ order: undefined, thread: 't' }, { shown: 'x' }), 'Introuvable');
});

test('an agent that is read before its order does not speak for it, unless the order cannot be read', () => {
  const going = day({ going: [work({ thread: 't', word: 'En cours' })] });
  const [ofOrder, ofAgent] = [tab({ id: 'x', order: 'o', thread: 't' }), tab({ id: 'y', thread: 't' })];
  assert.equal(told(ofOrder, going, { orders: 'reading' }).word, 'lecture…');
  assert.equal(told(ofOrder, going, { orders: 'failed' }).word, 'En cours');
  assert.equal(told(ofAgent, going, { orders: 'reading' }).word, 'En cours');
});

test('once nothing is read any more a tab gives the hour of what it says, unless its work is over', () => {
  const late = { of: 'de 10:31', at: 'à 10:31' };
  const says = (group, word, mark = 'attention') => {
    const { word: said, mark: shown } = told(tab({ id: 'x', order: 'o' }), day({ [group]: [work({ order: 'o', word, mark })] }), { late });
    return [said, shown];
  };
  assert.deepEqual(says('waits', 'Une question'), ['Une question à 10:31', 'attention']);
  assert.deepEqual(says('waits', 'Bloqué', 'destructive'), ['Bloqué à 10:31', 'destructive']);
  assert.deepEqual(says('waits', 'À relire'), ['À relire, vu à 10:31', 'attention']);
  assert.deepEqual(says('waits', 'Prêt à fusionner'), ['Prêt à 10:31', 'attention']);
  assert.deepEqual(says('waits', 'Prêt, à regarder', 'warning'), ['Prêt à 10:31', 'warning']);
  assert.deepEqual(says('going', 'Écrit le code', 'running'), ['état de 10:31', 'resting']);
  assert.deepEqual(says('halted', 'À l’arrêt', 'muted'), ['état de 10:31', 'resting']);
  assert.deepEqual(says('aside', 'Fusionné', 'success'), ['Fusionné', 'success']);
});

test('a message that was written and not sent is told while its owner is elsewhere, and nothing waits for them', () => {
  const one = tab({ id: 'thread:t', thread: 't' });
  const goes = work({ thread: 't' });
  const says = (given, known) => told(one, day(given), { drafted: (thread) => thread === 't', ...known }).word;
  assert.equal(says({ going: [goes] }), 'Brouillon');
  assert.equal(says({ halted: [goes] }), 'Brouillon');
  assert.equal(says({ waits: [goes] }), 'Écrit le code');
  assert.equal(says({ aside: [goes] }), 'Écrit le code', 'nobody would read it any more');
  assert.equal(says({ going: [goes] }, { shown: 'thread:t' }), 'Écrit le code', 'its field shows it');
  assert.equal(says({ going: [goes] }, { late: { of: 'de 10:31', at: 'à 10:31' } }), 'état de 10:31');
  assert.equal(says({}), 'Introuvable');
  assert.equal(says({ going: [goes] }, { drafted: () => false }), 'Écrit le code');
  assert.equal(says({ going: [{ ...goes, word: 'À renvoyer', says: '1 correction non envoyée' }] }), 'À renvoyer', 'a direct-message draft does not hide unsent corrections');
  const { waits, mark } = told(one, day({ going: [goes] }), { drafted: () => true });
  assert.deepEqual([waits, mark], [false, 'running']);
});

test('the orders can be late alone: only what they tell has their hour', () => {
  const stale = { of: 'de 10:20', at: 'à 10:20' };
  const waits = [work({ order: 'o', thread: 't', word: 'Prêt à fusionner' }), work({ thread: 'u', word: 'Une question' })];
  const says = (own, late) => told(tab({ id: 'x', ...own }), day({ waits }), { stale, late }).word;
  assert.equal(says({ order: 'o' }), 'Prêt à 10:20');
  assert.equal(says({ thread: 't' }), 'Prêt à 10:20');
  assert.equal(says({ thread: 'u' }), 'Une question');
  const nothingIsRead = { of: 'de 10:31', at: 'à 10:31' };
  assert.equal(says({ order: 'o' }, nothingIsRead), 'Prêt à 10:20');
  assert.equal(says({ thread: 'u' }, nothingIsRead), 'Une question à 10:31');
});

test('a pull request that its owner has read is not lost once nobody asks it any more', () => {
  const page = { to: 'pull', space: 'reviews' };
  const says = (own, followed) => told(tab({ id: 'x', page, ...own }), day(), { followed: new Map(followed) }).word;
  assert.equal(says({ pr: 'p' }, [['p', true]]), 'Relue');
  assert.equal(says({ pr: 'p' }, [['p', false]]), 'Suivie', 'its review runs, or failed');
  assert.equal(says({ pr: 'p' }, [['q', true]]), 'Introuvable');
  assert.equal(says({ order: 'o', at: 2, pr: 'p' }, [['p', true]]), 'Introuvable');
  assert.equal(says({ pr: 'p', page: { to: 'pull', space: 'personal' } }, [['p', true]]), 'Introuvable', 'one of the owner left their list');
});

test('a review tab keeps its last word known and warns when requests could not be read', () => {
  const page = { to: 'pull', space: 'reviews' };
  const remembered = new Map([['x', 'À relire']]);
  const watched = told(tab({ id: 'x', page, pr: 'p' }), day(), {
    followed: new Map([['p', false]]),
    requestsUnavailable: true,
    remembered,
  });
  assert.equal(watched.word, 'À relire');
  assert.match(watched.says, /demandes.*n’ont pas pu être lues/i);
  const requestsOnly = told(tab({ id: 'x', page, pr: 'p' }), day(), {
    followed: new Map(),
    requestsUnavailable: true,
    remembered,
  });
  assert.equal(requestsOnly.word, 'À relire');
  assert.match(requestsOnly.says, /demandes.*n’ont pas pu être lues/i);
});

test('a work that waited already does not call again once an order or an agent follows it', () => {
  const read = (was, waits) => calling(was, waits, () => false);
  const alone = { ...work({ pr: 'p' }), key: 'pull:p' };
  const followed = { ...work({ order: 'o', thread: 't', pr: 'p' }), key: 't' };
  assert.deepEqual([...read(read(undefined, [alone]), [followed]).calls.keys()], []);
  const called = read(read(undefined, []), [alone]);
  assert.deepEqual([...called.calls.keys()], ['pull:p']);
  assert.deepEqual([...read(called, [followed]).calls.keys()], ['t']);
  const another = { ...work({ thread: 'u', pr: 'p' }), key: 'u' };
  assert.deepEqual([...read(read(undefined, [followed]), [followed, another]).calls.keys()], ['u']);
});

test('a work calls from the reading where it begins to wait, until one opens it or it waits no more', () => {
  const read = (was, waits, seen = []) => calling(was, waits.map((key) => ({ key })), (key) => seen.includes(key));
  const first = read(undefined, ['a', 'b']);
  assert.deepEqual([...first.calls.keys()], []);
  const then = read(first, ['a', 'b', 'c', 'd']);
  assert.deepEqual([...then.calls.keys()], ['c', 'd']);
  assert.equal(read(then, ['a', 'b', 'c', 'd']), then);
  assert.deepEqual([...read(then, ['a', 'c', 'd'], ['d']).calls.keys()], ['c']);
  assert.deepEqual([...read(then, ['a', 'd']).calls.keys()], ['d']);
  assert.deepEqual([...read(first, ['a', 'b', 'c'], ['c']).calls.keys()], []);
  assert.deepEqual([...read(read(first, ['a']), ['a', 'b']).calls.keys()], ['b']);
});

test('the works that call stay in the order in which they began to wait, whatever their place among what waits', () => {
  const read = (was, waits, seen = []) => calling(was, waits.map((one) => (typeof one === 'string' ? { key: one } : one)), (key) => seen.includes(key));
  const one = read(read(undefined, ['a']), ['a', 'c']);
  const two = read(one, ['b', 'a', 'c']);
  assert.deepEqual([...two.calls.keys()], ['c', 'b']);
  assert.deepEqual([...read(two, ['d', 'b', 'a', 'c']).calls.keys()], ['c', 'b', 'd']);
  // One that begins anew has a new turn, and the turn of the one that one opened goes to nobody.
  const opened = read(two, ['b', 'a', 'c'], ['b']);
  const anew = read(read(opened, ['a', 'c']), ['b', 'a', 'c']);
  assert.ok(anew.calls.get('b') > two.calls.get('b'));
  // An order that starts to follow a pull request gives its work another key, and takes no other turn.
  const pull = read(read(undefined, []), [{ key: 'pull:p', pr: 'p' }]);
  const more = read(pull, [{ key: 'x' }, { key: 'pull:p', pr: 'p' }]);
  const followed = read(more, [{ key: 'x' }, { key: 't', order: 'o', thread: 't', pr: 'p' }]);
  assert.deepEqual([...followed.calls], [['t', pull.calls.get('pull:p')], ['x', more.calls.get('x')]]);
});

test('a work that its owner puts off calls again only once it has stopped waiting', () => {
  const read = (was, waits) => calling(was, waits.map((key) => ({ key })), () => false);
  const two = read(read(undefined, []), ['a', 'b']);
  const off = hushed(two, 'a');
  assert.deepEqual([...off.calls.keys()], ['b']);
  assert.equal(hushed(off, 'a'), off);
  assert.deepEqual([...read(off, ['a', 'b', 'c']).calls.keys()], ['b', 'c']);
  assert.deepEqual([...read(read(off, ['b']), ['a', 'b']).calls.keys()], ['b', 'a']);
});

const holds = (width, count, at, own) => {
  const { from, to } = fitting({ width, count, at, scale: 1, page: false, more: true, ...own });
  return [from, to];
};

test('a bar under a finger holds whole places only, the open one among them', () => {
  for (const width of [360, 390, 430]) {
    assert.deepEqual(holds(width, 4, 2), [2, 3]);
    assert.deepEqual(holds(width, 1, 0), [0, 1]);
    const nothingOpen = -1;
    assert.deepEqual(holds(width, 4, nothingOpen), [3, 4]);
    assert.deepEqual(holds(width, 4, nothingOpen, { page: true }), [4, 4]);
  }
  assert.deepEqual(holds(390, 0, -1), [0, 0]);
  assert.deepEqual(holds(844, 4, 3), [0, 4]);
  assert.deepEqual(holds(844, 40, 0), [0, 4]);
  assert.deepEqual(holds(844, 40, 20), [17, 21]);
  assert.deepEqual(holds(780, 4, 0, { page: true }), [0, 2]);
  const itsButtonLeaves = { page: true, more: false };
  assert.deepEqual(holds(780, 4, 0, itsButtonLeaves), [0, 3]);
});

test('two works both show once the place of the others is theirs', () => {
  assert.deepEqual(holds(442, 2, 0), [0, 2]);
  assert.deepEqual(holds(441, 2, 0), [0, 1]);
});

test('at twice the size the works give their names up, and keep their number', () => {
  assert.deepEqual(holds(390, 4, 2, { scale: 2 }), [4, 4]);
  assert.deepEqual(holds(390, 1, 0, { scale: 2 }), [1, 1]);
  assert.deepEqual(holds(844, 4, 2, { scale: 2 }), [2, 3]);
});
