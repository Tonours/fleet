import assert from 'node:assert/strict';
import { test } from 'node:test';
import { observedAgents } from '../src/agents.ts';
import {
  became, followed, foundAt, handed, inShort, leftToSend, letterBack, nearOf, nextNumber, placed, readCorrections, sentSubject, takeBack, told, unsentOf, withdrawn, written,
} from '../src/correction.ts';
import { patchLines } from '../src/pull.ts';
import { letter, propose, toSend } from '../src/writing.ts';

const item = {
  id: 'd1',
  at: '2026-12-15T20:05:00Z',
  by: 'chief',
  thread: 't4',
  asker: 'filtres',
  question: 'Je garde les filtres dans l’adresse de la page ?',
  answer: 'Oui, garde-les dans l’adresse.',
  why: 'Un lien partagé montre la même liste.',
};
const context = { offline: false, target: 'local', connection: 'c1', sleeping: true, finished: true };
const member = (id, more = {}) => ({
  id,
  slug: 'agent-' + id,
  project: 'portail',
  state: 'working',
  stage: 'progress',
  fact: 'Working',
  base: 'Working',
  session: 's-' + id,
  generation: 'g-' + id,
  privateRoot: 'parent',
  pane: { agent: 'Nora', state: 'working' },
  ...more,
});
const board = (members, desktop = {}) => ({
  at: '2026-12-16T07:45:00Z',
  paused: false,
  needsYou: { questions: { items: [] } },
  sources: [],
  desktop: {
    feed: { cursor: { epoch: 'e1' } },
    agentDialogue: true,
    agentSend: true,
    missions: members.map((one, i) => ({ id: 'm' + i, name: one.slug, members: [one] })),
    agents: [],
    others: [],
    moreLive: 0,
    moreWork: 0,
    ...desktop,
  },
});
const back = (edit = {}, reading = board([member('t4')])) =>
  takeBack({ ...item, ...edit }, observedAgents(reading, context).items, reading.desktop);
const about = (edit) => back(edit).reference;
const open = (edit) => propose({ own: 'Un brouillon', proposals: [] }, about(edit), []);
/** What leaves once the owner wrote these words. */
const sent = (words, edit) => letter(open(edit).proposals[0], words);
const bytes = (text) => new TextEncoder().encode(text).length;

test('the message tells the question, what was answered, then the words of the owner, and nothing else', () => {
  assert.equal(about().label, '« Je garde les filtres dans l’adresse de la page ? »');
  assert.equal(about().text, 'Finalement, ');
  assert.equal(toSend(open()), '', 'these words are no message without those of the owner');
  assert.equal(
    sent('Finalement, garde-les dans la session.'),
    'Réf : question:d1 « Je garde les filtres dans l’adresse de la page ? », ' +
      'répondu pour moi : « Oui, garde-les dans l’adresse. »\n\nFinalement, garde-les dans la session.',
  );
});

test('the line tells the only question, else the start of the text, and what leaves has it all, each on one line', () => {
  const { label, canonical } = about({
    question: 'Les deux marchent.\n\nJe garde la liste, ou la grille ?\nRien ne presse.',
    answer: 'Oui.\n\n- la liste\n- pas la grille',
  });
  assert.equal(label, '« Je garde la liste, ou la grille ? »');
  assert.equal(
    canonical,
    'question:d1 « Les deux marchent. Je garde la liste, ou la grille ? Rien ne presse. », ' +
      'répondu pour moi : « Oui. - la liste - pas la grille »',
  );
  assert.equal(about({ question: 'Deux points :\n1. La liste ?\n\n2. La grille ?' }).label, '« Deux points : 1. La liste ? 2. La grille ? »');
});

test('once it has left, the owner reads it as over the field: the only question, and both texts cut', () => {
  const read = (edit) => inShort(about(edit).canonical.replace(/^\S+ /, ''));
  assert.equal(
    read({ question: 'Les deux marchent.\n\nJe garde la liste, ou la grille ?\nRien ne presse.' }),
    '« Je garde la liste, ou la grille ? », répondu pour moi : « Oui, garde-les dans l’adresse. »',
  );
  const words = 'garder la liste '.repeat(40);
  const cut = `« ${'garder la liste '.repeat(12)}garder… »`;
  assert.equal(read({ question: words, answer: words }), `${cut}, répondu pour moi : ${cut}`);
  assert.equal(inShort(`« Je trie par date ? », répondu pour moi : « ${words}ou…`), `« Je trie par date ? », répondu pour moi : ${cut}`, 'one that lost its end to the words of the owner');
  assert.equal(inShort(`« ${words}ou…`), cut, 'one that lost its question to them');
  assert.equal(inShort('« Les deux marchent. Je garde la liste ? Rien…'), '« Je garde la liste ? »');
  for (const other of ['« Deux points. Un seul menu ? »', 'la PR atelier/portail#42', 'slack, Envoi Slack incertain']) assert.equal(inShort(other), other);
});

test('the line cuts a long question after a word, at 200 characters, and never inside a sign', () => {
  const told = (question) => about({ question }).label.slice(2, -2);
  const words = 'garder la liste '.repeat(40);
  assert.equal(told(words), 'garder la liste '.repeat(12) + 'garder…');
  const whole = 'a'.repeat(99) + ' ' + 'b'.repeat(100);
  assert.equal(told(whole), whole);
  assert.equal(told(whole + 'b'), 'a'.repeat(99) + '…');
  assert.equal(told('a'.repeat(199) + ' b'), 'a'.repeat(199) + '…');
  assert.equal(told('🙂'.repeat(300)), '🙂'.repeat(199) + '…');
  assert.equal(told('Un ? Deux ? ' + words), `Un ? Deux ? ${'garder la liste '.repeat(11)}garder la…`);
});

test('the longest question and answer leave whole, and still leave room for the words of the owner', () => {
  const text = 'Je garde les filtres dans l’adresse de la page, et je range la liste par date. '.repeat(26).slice(0, 1999).trimEnd();
  const long = { question: text + '.', answer: text + '!' };
  const message = sent('Finalement, non.', long);
  assert.ok(message.includes(`« ${long.question} », répondu pour moi : « ${long.answer} »\n\nFinalement, non.`));
  assert.ok(8192 - bytes(message) > 3500, `${8192 - bytes(message)} bytes are left to the owner`);
});

test('the words of the owner are never refused for a long question: the end of what they are about is cut, and shows it', () => {
  for (const sign of ['é', '題', '🙂']) {
    const long = { question: sign.repeat(2000), answer: sign.repeat(2000) };
    const whole = about(long).canonical;
    const words = 'a'.repeat(4000);
    const [subject, ...rest] = sent(words, long).split('\n\n');
    assert.deepEqual(rest, [words]);
    assert.ok(subject.endsWith('…'), sign);
    assert.ok(whole.startsWith(subject.slice('Réf : '.length, -1)), `${sign} is never cut inside`);
    const size = bytes(sent(words, long));
    assert.ok(size <= 8192 && size > 8192 - bytes(sign), `${size} bytes`);
    assert.equal(inShort(subject.replace(/^Réf : \S+ /, '')).split(', répondu pour moi')[0], about(long).label, 'and the owner reads it short');
  }
});

for (const state of ['working', 'blocked', 'sleeping'])
  test(`the agent that asked hears it while it is ${state}`, () => {
    const { agent, reference } = back({}, board([member('t1'), member('t4', { state }), member('t9')]));
    assert.equal(agent.exactRef.memberId, 't4');
    assert.equal(reference.note, undefined);
  });

test('an agent that bears the id of another one as its name does not hear for it', () => {
  const { agent, reference } = back({}, board([member('t1', { slug: 't4', pane: { agent: 't4', state: 'working' } })]));
  assert.equal(agent, undefined);
  assert.equal(reference.note, 'Son agent n’est plus joignable.');
});

const finished = 'Son agent a fini.';
const gone = 'Son agent n’est plus joignable.';
/** It lives, and this window has no way to it. */
const away = 'Son agent n’est pas joignable d’ici.';
for (const [name, reading, note, edit] of [
  ['has finished', board([member('t1'), member('t4', { state: 'resolved' })]), finished],
  ['is done', board([member('t4', { stage: 'done' })]), finished],
  ['has failed', board([member('t4', { state: 'failed' })]), finished],
  ['has finished without a session nor a root', board([member('t4', { state: 'resolved', session: null, privateRoot: null })]), finished],
  ['was deleted', board([member('t1')]), gone, { asker: null }],
  ['has no thread', board([member('t1')]), gone, { thread: null }],
  ['is in two missions', board([member('t4'), member('t4')]), away],
  ['is in two missions with distinct generations', board([member('t4', { generation: 'g1' }), member('t4', { generation: 'g2' })]), away],
  ['has no root', board([member('t4', { privateRoot: null })]), away],
  ['is starting', board([member('t4', { state: 'starting' })]), away],
  ['can only be read from here', board([member('t4')], { agentSend: false }), away],
  ['can be neither read nor written to from here', board([member('t4')], { agentDialogue: false, agentSend: false }), away],
])
  test(`the Chief hears it when the agent ${name}, and the line says why`, () => {
    const { agent, reference } = back(edit, reading);
    assert.equal(agent, undefined);
    assert.deepEqual(reference, { ...about(), note });
  });

test('question ids that hold spaces stay apart when their drafts meet', () => {
  const first = about({ id: 'a specialist asked', question: 'Première question ?' });
  const second = about({ id: 'a go that no agent waits for', question: 'Seconde question ?' });
  const touched = propose({ own: '', proposals: [] }, { ...first, wrote: 'Finalement, oui.' }, []);
  const both = propose(touched, { ...second, wrote: 'Finalement, non.' }, []);
  assert.equal(both.proposals.length, 2);
  assert.equal(both.proposals[0].text, 'Finalement, oui.');
  assert.equal(both.proposals[1].text, 'Finalement, non.');
  assert.equal(inShort(first.canonical.replace(/^\S+ /, '')), `${first.label}, répondu pour moi : « ${item.answer} »`);
  assert.equal(sentSubject('thread:t2 portail/filtres-de-recherche'), 'portail/filtres-de-recherche');
  assert.equal(sentSubject(first.canonical), `${first.label}, répondu pour moi : « ${item.answer} »`);
  assert.equal(sentSubject('check:unknown:01K1 Page des tarifs'), 'Page des tarifs');
  assert.equal(sentSubject('pr:atelier/portail#42'), 'la PR atelier/portail#42');
});

test('a long encoded question id is never truncated mid-prefix', () => {
  const longId = 'é'.repeat(128);
  assert.equal(sent('a'.repeat(7500), { id: longId }), null, 'refuses rather than truncating the routing prefix');
  const fit = sent('a'.repeat(6500), { id: longId });
  assert.ok(fit?.startsWith(`Réf : question:${encodeURI(longId)} « `), 'keeps full routing prefix and question start');
});

test('a colliding thread id in a later reading never routes a correction to another mission or generation', () => {
  const origin = board([member('t4', { generation: 'g-old' })]);
  const later = board([member('t4', { generation: 'g-new' })]);
  later.desktop.missions[0].id = 'm-other';
  const { agent, reference } = takeBack(item, observedAgents(later, context).items, later.desktop, origin);
  assert.equal(agent, undefined);
  assert.equal(reference.note, gone);
  // Same mission and generation still matches even when another mission reuses the thread id.
  const both = board([member('t4', { generation: 'g-old' }), member('t4', { generation: 'g-new' })]);
  const exact = takeBack(item, observedAgents(both, context).items, both.desktop, origin);
  assert.equal(exact.agent?.exactRef?.missionId, 'm0');
  assert.equal(exact.agent?.exactRef?.generation, 'g-old');
  assert.equal(exact.reference.note, undefined);
});

const [first, second] = ['1'.repeat(40), '2'.repeat(40)];
const patch = [
  '@@ -6,6 +6,7 @@ export function rates()',
  ' export function rates(day: string) {',
  '   const [rates, setRates] = useRates(day);',
  '-  const total = rates.length;',
  '+  const total = sum(rates);',
  '+  const next = { ...rates, total };',
  '   if (!total) {',
  '     return null;',
  '   }',
  '@@ -40,3 +41,3 @@',
  '   if (late) {',
  '     return null;',
  '   }',
].join('\n');
const lines = patchLines(patch);
/** The line of the change with this number, after it or before it. */
const at = (now, was) => lines.findIndex((line) => 'text' in line && (now ? line.now === now : line.now === undefined && line.was === was));
/** A correction written on a line of these changes. */
const on = (index, more = {}, among = lines) => ({
  ...{ id: 'c' + index, n: 1, file: 'src/rates.ts', line: among[index], near: nearOf(among, index), head: first },
  ...more,
});
/** Where a line of these changes is in other ones. */
const goes = (index, to) => {
  const next = patchLines(to);
  const found = foundAt(next, on(index));
  return found === undefined ? undefined : (next[found].now ?? next[found].was);
};

test('a line is found again where it is, in the changes where it was written on', () => {
  for (const [index, line] of lines.entries()) if ('text' in line && (line.now ?? line.was)) assert.equal(foundAt(lines, on(index)), index);
});

test('a brace that has nothing around it is found where it was written on, and nowhere else', () => {
  const alone = patchLines('@@ -11 +12 @@\n-  }\n+}');
  const index = alone.findIndex((line) => line.now === 12);
  assert.equal(foundAt(alone, on(index, {}, alone)), index);
  assert.equal(foundAt(patchLines('@@ -11 +13 @@\n-  }\n+}'), on(index, {}, alone)), undefined);
});

test('a line that moved is found by its text, and among others with the same one by the lines around it', () => {
  const moved = patch.replace('@@ -6,6 +6,7 @@', '@@ -6,6 +16,7 @@').replace('@@ -40,3 +41,3 @@', '@@ -40,3 +51,3 @@');
  assert.equal(goes(at(8), moved), 18);
  assert.equal(goes(at(11), moved), 21, 'the return under the total');
  assert.equal(goes(at(42), moved), 52, 'the return under what is late');
  assert.equal(goes(at(undefined, 8), moved), 8, 'a line that left keeps the number of before');
});

test('a line that changed is not found, and no other one takes its place', () => {
  assert.equal(goes(at(8), patch.replace('sum(rates)', 'sum(rates, day)')), undefined);
  assert.equal(goes(at(12), '@@ -80,3 +80,4 @@\n   for (const one of all) {\n+    keep(one);\n   }'), undefined, 'a brace is anywhere');
  assert.equal(goes(at(11), '@@ -80,4 +80,5 @@\n   a();\n+  return null;\n   b();\n+  return null;\n   c();'), undefined, 'two of them, and nothing tells which');
  assert.equal(goes(at(11), '@@ -80,2 +80,3 @@\n   a();\n+    return null;\n   b();'), 81, 'the only one left');
});

test('those that wait follow their lines to another commit, and what has no line there stays as it was', () => {
  const [a, b, c] = [on(at(8)), on(at(9), { n: 2 }), on(at(9), { id: 'sent', n: 3, sent: first })];
  const state = { items: [a, b, c], words: { [a.id]: 'Un', [b.id]: 'Deux', sent: 'Trois' } };
  const next = { path: 'src/rates.ts', status: 'modified', partial: false, patch: patch.replace('sum(rates)', 'sum(rates, day)').replace('@@ -6,6 +6,7 @@', '@@ -6,6 +16,7 @@') };
  const found = placed(state.items, [{ ...next, path: 'src/other.ts' }, next]);
  assert.deepEqual([...found].map(([id, { line }]) => [id, line.now]), [[b.id, 19], ['sent', 19]]);
  const now = followed(state, found, second);
  assert.deepEqual(now, { ...state, items: [a, { ...b, line: { ...b.line, now: 19 }, near: ['  const total = sum(rates, day);', '  if (!total) {'], head: second }, c] });
  assert.equal(followed(now, found, second), now, 'they are there already');
  assert.equal(placed(state.items, []).size, 0);
});

test('a correction keeps its number, and the next one follows the greatest of the version', () => {
  assert.equal(nextNumber([], first), 1);
  assert.equal(nextNumber([on(1, { n: 1 }), on(2, { n: 2 })], first), 3);
  assert.equal(nextNumber([on(2, { n: 2 })], first), 3, 'the first one was withdrawn');
  assert.equal(nextNumber([on(1, { n: 1, sent: first }), on(2, { n: 2, sent: first })], first), 3, 'those that left show on this version');
  assert.equal(nextNumber([on(1, { n: 1, sent: first })], second), 1, 'each version counts its own');
  assert.equal(nextNumber([on(1, { n: 1, sent: second })], first), 2, 'it left once another commit was there, and shows on the one that is still read');
});

test('what is written is kept with its line, even when another window has let it go', () => {
  const one = on(at(8));
  const state = written({ items: [], words: {} }, one, 'Compte aussi');
  assert.deepEqual(state, { items: [one], words: { [one.id]: 'Compte aussi' } });
  const same = written(state, one, 'Compte aussi les jours');
  assert.equal(same.items, state.items, 'a letter changes no line');
  assert.deepEqual(unsentOf(same).map(({ id }) => id), [one.id]);
  assert.deepEqual(unsentOf(written(state, one, ' \n ')), []);
  assert.deepEqual([same, written(state, one, ' \n '), { items: [], words: {} }].map(leftToSend), [1, 0, 0]);
});

test('one that is withdrawn comes back where it was, with its words', () => {
  const [a, b] = [on(at(8)), on(at(9), { n: 2 })];
  const both = written(written({ items: [], words: {} }, a, 'Un'), b, 'Deux');
  const left = withdrawn(both, a.id);
  assert.deepEqual(left, { items: [b], words: { [b.id]: 'Deux' } });
  const back = written(left, a, 'Un');
  assert.deepEqual(back.items.map(({ n }) => n), [1, 2]);
  assert.equal(back.words[a.id], 'Un');
  const taken = written({ items: [], words: {} }, on(at(11), { n: 1 }), 'Trois');
  assert.deepEqual(written(taken, a, 'Un').items.map(({ id, n }) => [id, n]), [['c' + at(11), 1], [a.id, 2]], 'its number is another one’s now');
});

test('this device gives back what it kept, but for a box where nothing was written', () => {
  const [a, b] = [on(at(8)), on(at(9), { n: 2 })];
  const state = written(written({ items: [], words: {} }, a, 'Un'), b, '');
  assert.deepEqual(readCorrections(JSON.stringify(state)), { items: [a], words: { [a.id]: 'Un' } });
  assert.deepEqual(readCorrections(null), { items: [], words: {} });
  for (const wrong of ['{', '[]', 'null', '{"items":3}', '{"items":[{"id":"x"}],"words":{}}']) assert.deepEqual(readCorrections(wrong), { items: [], words: {} }, wrong);
  const leaves = { ...state, leaving: { operation: 'op', to: 'iris', told: 'Correction', ids: [a.id], head: first } };
  assert.deepEqual(readCorrections(JSON.stringify(leaves)).leaving, leaves.leaving);
});

test('the message tells where each one is, its code, then its words, and what its owner adds comes under them', () => {
  const items = [
    on(at(9), { n: 1 }),
    on(at(undefined, 8), { n: 2, head: second }),
    on(at(12), { n: 4 }),
  ];
  const words = { [items[0].id]: 'Garde le jour.\n\nEt le total.\n', [items[1].id]: 'Remets-la.', [items[2].id]: 'Ferme plus bas.' };
  assert.equal(
    told(items, words, 241, first),
    [
      'Corrections sur la PR 241, au commit 1111111 :',
      '1. src/rates.ts:9 `const next = { ...rates, total };`\n   Garde le jour.\n\n   Et le total.',
      '2. src/rates.ts:8 (ligne retirée, au commit 2222222) `const total = rates.length;`\n   Remets-la.',
      '4. src/rates.ts:12 `}`\n   Ferme plus bas.',
    ].join('\n\n'),
  );
  assert.equal(told([items[0]], words, 241, first, false), 'Correction sur la PR 241, au commit 1111111 :\n\n1. src/rates.ts:9\n   Garde le jour.\n\n   Et le total.');
});

test('a long line is cut in the message, and what it holds never closes its quotation', () => {
  const quoted = (text) => told([on(at(8), { line: { now: 8, sign: '+', text } })], { ['c' + at(8)]: 'Non.' }, 1, first).split('\n')[2];
  assert.equal(quoted('x'.repeat(300)), '1. src/rates.ts:8 `' + 'x'.repeat(200) + '…`');
  assert.equal(quoted('  say(`${name}`);'), '1. src/rates.ts:8 `` say(`${name}`); ``');
  assert.equal(quoted('   '), '1. src/rates.ts:8');
});

test('those that left are handed over with the version that was read then, and the ones before them go', () => {
  const [old, a, b] = [on(1, { id: 'old', sent: '0'.repeat(40) }), on(at(8)), on(at(9), { n: 2 })];
  const leaves = { operation: 'op', to: 'iris', told: '…', ids: [a.id], head: second };
  const state = { items: [old, a, b], words: { old: 'Avant', [a.id]: 'Un', [b.id]: 'Deux' }, leaving: leaves };
  assert.deepEqual(handed(state), { items: [{ ...a, sent: second }, b], words: { [a.id]: 'Un', [b.id]: 'Deux' } });
  assert.deepEqual(unsentOf(state).map(({ id }) => id), [b.id], 'the ones on their way wait no more');
  assert.equal(leftToSend(state), 2, 'but nobody has them yet');
  assert.equal(leftToSend(handed(state)), 1);
  const again = handed({ ...handed(state), leaving: { ...leaves, operation: 'op2', ids: [b.id] } });
  assert.deepEqual(again.items.map(({ sent }) => sent), [second, second], 'both of this version');
  assert.equal(handed(again), again, 'another window can have said so already');
  // An edit made in another window while a correction is leaving stays unsent.
  const edited = written(state, a, 'Un, et plus');
  assert.deepEqual(handed(edited), { items: [a, b], words: { [a.id]: 'Un, et plus', [b.id]: 'Deux' } });
  // Even when leaving already recorded the words that left.
  const recorded = { ...state, leaving: { ...leaves, words: { [a.id]: 'Un' } } };
  assert.deepEqual(handed(written(recorded, a, 'Un, et plus')), { items: [a, b], words: { [a.id]: 'Un, et plus', [b.id]: 'Deux' } });
  // An edit made after another window already marked it sent stays unsent too.
  const after = written(handed(state), a, 'Un, après');
  assert.deepEqual(after.items[0].sent, undefined);
  assert.equal(after.words[a.id], 'Un, après');
});

test('one message takes all those that wait with the word under them, and the code of their lines gives way to them', () => {
  const [a, b] = [on(at(8)), on(at(9), { n: 2 })];
  const state = { items: [a, b, on(at(11), { n: 3 })], words: { [a.id]: 'Un', [b.id]: 'Deux' } };
  const says = (whole) => told([a, b], state.words, 241, first, whole);
  const leaves = (own, proposals = []) => letterBack(state, { own, proposals }, 241, first);
  assert.deepEqual(leaves(''), { body: says(), told: says(), ids: [a.id, b.id], word: false });
  assert.deepEqual(leaves(' \n'), leaves(''), 'a blank says nothing');
  assert.deepEqual(leaves('Merci.'), { ...leaves(''), body: says() + '\n\nMerci.', word: true });
  const about = { label: 'le menu', canonical: 'le menu', proposed: 'Finalement, ', text: 'Finalement, ', unfinished: true };
  assert.deepEqual(leaves('Merci.', [about]), leaves(''), 'nor does a sentence that the app started');
  assert.equal(leaves('Merci.', [{ ...about, text: 'Finalement, garde-le.' }]).body, `Réf : le menu\n\n${says()}\n\nFinalement, garde-le.`);
  const room = 8192 - bytes(says(false) + '\n\n');
  assert.equal(leaves('a'.repeat(room)).body, says(false) + '\n\n' + 'a'.repeat(room));
  assert.equal(leaves('a'.repeat(room + 1)), null);
  state.words[a.id] = 'é'.repeat(1025);
  assert.equal(leaves(''), null);
});

test('what became of a line is a fact, or is not known', () => {
  const file = (patch, partial = false) => ({ path: 'src/rates.ts', status: 'modified', patch, partial });
  const says = (index, next, whole = true) => became(on(index), next, whole);
  assert.deepEqual(says(at(8), file(patch)), { state: 'same', number: 8, index: at(8) });
  assert.deepEqual(says(at(8), file(patch.replace('sum(rates)', 'sum(rates, day)'))), { state: 'changed', number: 8, index: at(8) });
  assert.deepEqual(says(at(8), file(patch.slice(0, 120), true)), { state: 'unknown' }, 'its end was not read');
  assert.deepEqual(says(at(8), undefined), { state: 'gone' }, 'the file is as it was before the change');
  assert.deepEqual(says(at(8), undefined, false), { state: 'unknown' }, 'its file can still come');
  assert.deepEqual(says(at(undefined, 8), file(patch.replace('-  const total = rates.length;', '   const total = rates.length;'))), { state: 'gone' }, 'one that came back is no longer taken away');
  assert.deepEqual(says(at(8), file(patch.replace(/^\+.*sum\(rates\).*\n/m, ''))), { state: 'gone' }, 'what was around it is there, side by side');
  assert.deepEqual(says(at(12), file('@@ -80,3 +80,4 @@\n   for (const one of all) {\n+    keep(one);\n   }')), { state: 'unknown' }, 'a brace that can be another one');
  const further = '@@ -90,2 +90,3 @@\n   a();\n+  b();\n   c();';
  assert.deepEqual(says(at(6), file(further)), { state: 'unknown' }, 'a line that nothing changed is shown no more');
  assert.deepEqual(says(at(6), file(further + '\n@@ -6,1 +6,1 @@\n-export function rates(day: string) {\n+export function rates() {')), { state: 'gone' }, 'nothing that was around it says what took its place');
  const other = '@@ -80,3 +80,2 @@\n   if (other) {\n-    return null;\n   }';
  assert.deepEqual(says(at(11), file(other)), { state: 'unknown' }, 'an identical line deleted elsewhere does not make an untouched one gone');
});
