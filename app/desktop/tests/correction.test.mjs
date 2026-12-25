import assert from 'node:assert/strict';
import { test } from 'node:test';
import { observedAgents } from '../src/agents.ts';
import { inShort, sentSubject, takeBack } from '../src/correction.ts';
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
