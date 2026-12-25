import assert from 'node:assert/strict';
import { test } from 'node:test';
import { observedAgents } from '../src/agents.ts';
import { takeBack } from '../src/correction.ts';
import { letter, propose } from '../src/writing.ts';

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
/** What leaves once the owner wrote these words. */
const sent = (words, edit) => letter(propose({ own: 'Un brouillon', proposals: [] }, about(edit), []).proposals[0], words);
const bytes = (text) => new TextEncoder().encode(text).length;

test('the message tells the question, what was answered, then the words of the owner, and nothing else', () => {
  assert.equal(about().label, '« Je garde les filtres dans l’adresse de la page ? »');
  assert.equal(about().text, 'Finalement, ');
  assert.equal(
    sent('Finalement, garde-les dans la session.'),
    'Réf : question:d1 « Je garde les filtres dans l’adresse de la page ? », ' +
      'répondu pour moi : « Oui, garde-les dans l’adresse. »\n\nFinalement, garde-les dans la session.',
  );
});

test('a question is told by its only question, else from its start, always on one line', () => {
  const label = (question) => about({ question }).label;
  assert.equal(label('Les deux marchent.\n\nJe garde la liste, ou la grille ?\nRien ne presse.'), '« Je garde la liste, ou la grille ? »');
  assert.equal(label('Deux points :\n1. La liste ?\n\n2. La grille ?'), '« Deux points : 1. La liste ? 2. La grille ? »');
  assert.equal(about({ answer: 'Oui.\n\n- la liste\n- pas la grille' }).canonical.split(' : ')[1], '« Oui. - la liste - pas la grille »');
});

test('a long text is cut after a word, at 200 characters, and never inside a sign', () => {
  const quoted = (answer) => /répondu pour moi : « (.*) »$/s.exec(about({ answer }).canonical)[1];
  const words = 'garder la liste '.repeat(40);
  assert.equal(quoted(words), 'garder la liste '.repeat(12) + 'garder…');
  const whole = 'a'.repeat(99) + ' ' + 'b'.repeat(100);
  assert.equal(quoted(whole), whole);
  assert.equal(quoted(whole + 'b'), 'a'.repeat(99) + '…');
  assert.equal(quoted('a'.repeat(199) + ' b'), 'a'.repeat(199) + '…');
  assert.equal(quoted('🙂'.repeat(300)), '🙂'.repeat(199) + '…');
  assert.equal(about({ question: 'Un ? Deux ? ' + words }).label, `« Un ? Deux ? ${'garder la liste '.repeat(11)}garder la… »`);
});

test('a message stays under the 8,192 bytes that an agent and the Chief take, its quotes included', () => {
  assert.equal(letter(undefined, 'é'.repeat(4096)).length, 4096);
  assert.equal(letter(undefined, 'é'.repeat(4096) + 'a'), null);
  const long = { question: '🙂'.repeat(500), answer: '🙂'.repeat(500) };
  const room = 8192 - bytes(sent('', long));
  assert.ok(room > 6400, `${room} bytes are left to the owner`);
  assert.equal(bytes(sent('a'.repeat(room - 2), long)), 8192);
  assert.equal(sent('a'.repeat(room - 1), long), null);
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
for (const [name, reading, note, edit] of [
  ['has finished', board([member('t1'), member('t4', { state: 'resolved' })]), finished],
  ['is done', board([member('t4', { stage: 'done' })]), finished],
  ['has failed', board([member('t4', { state: 'failed' })]), finished],
  ['has finished without a session nor a root', board([member('t4', { state: 'resolved', session: null, privateRoot: null })]), finished],
  ['was deleted', board([member('t1')]), gone, { asker: null }],
  ['has no thread', board([member('t1')]), gone, { thread: null }],
  ['is in two missions', board([member('t4'), member('t4')]), gone],
  ['has no root', board([member('t4', { privateRoot: null })]), gone],
  ['cannot be written to from here', board([member('t4')], { agentSend: false }), gone],
])
  test(`the Chief hears it when the agent ${name}, and the line says why`, () => {
    const { agent, reference } = back(edit, reading);
    assert.equal(agent, undefined);
    assert.deepEqual(reference, { ...about(), note });
  });
