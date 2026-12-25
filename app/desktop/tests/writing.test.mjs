import assert from 'node:assert/strict';
import { test } from 'node:test';
import { housed, inField, propose, putAway, received, restored, sending, typed } from '../src/writing.ts';

const tarifs = { label: 'Page des tarifs', canonical: 'check:unknown Page des tarifs', text: 'Vérifie si elle est partie.' };
const menu = { label: '« Un seul menu ? »', canonical: 'question:q0 « Un seul menu ? »' };
const mine = { own: 'Range la page d’accueil', proposals: [] };
const pending = { epoch: 'e1', conversation: 'global', operation: 'op-1', previous: 0 };

test('what the app proposes takes the field and gives it back untouched', () => {
  const open = propose(mine, tarifs, []);
  assert.equal(inField(open), 'Vérifie si elle est partie.');
  assert.equal(inField(typed(open, 'Laisse tomber')), 'Laisse tomber');
  assert.equal(typed(open, 'Laisse tomber').own, 'Range la page d’accueil');
  assert.deepEqual(putAway(typed(open, 'Laisse tomber')), mine);
  assert.deepEqual(putAway(mine), { own: '', proposals: [] });
});

test('a proposal that was changed waits under the next one, one that was not makes room', () => {
  const files = [{ about: tarifs.canonical }, {}];
  assert.deepEqual(putAway(propose(propose(mine, tarifs, []), menu, [])), mine);
  assert.equal(inField(putAway(propose(propose(mine, tarifs, []), menu, files))), 'Vérifie si elle est partie.');
  const changed = typed(propose(mine, tarifs, []), 'Laisse tomber');
  assert.equal(inField(putAway(propose(changed, menu, []))), 'Laisse tomber');
  assert.deepEqual(propose(propose(changed, menu, []), tarifs, []).proposals, changed.proposals);
});

test('a proposal that was sent waits under the next one until it arrives, on the device too', () => {
  const about = { ...pending, draft: tarifs.text, reference: tarifs.canonical, message: 'x' };
  const over = propose(sending(propose(mine, tarifs, []), about), menu, []);
  assert.equal(inField(putAway(over)), 'Vérifie si elle est partie.');
  assert.deepEqual(restored(over.own, JSON.stringify(over.proposals)), over);
  assert.deepEqual(received(over, about), propose(mine, menu, []));
  assert.equal(inField(propose(over, tarifs, [])), 'Vérifie si elle est partie.');
  // Only the one that leaves is marked.
  const two = propose(propose(mine, tarifs, []), menu, [{ about: tarifs.canonical }]);
  assert.deepEqual(sending(two, { ...about, reference: menu.canonical }).proposals.map(({ sent }) => sent), [undefined, true]);
  // What another window wrote since stays, and the one that leaves goes with it.
  const elsewhere = { own: 'Écrit ailleurs', proposals: propose(mine, menu, []).proposals };
  const left = sending(propose(mine, tarifs, []), about, elsewhere);
  assert.equal(left.own, 'Écrit ailleurs');
  assert.deepEqual(left.proposals.map(({ canonical, text, sent }) => [canonical, text, sent]), [
    [menu.canonical, elsewhere.proposals[0].text, undefined],
    [tarifs.canonical, tarifs.text, true],
  ]);
  // Later words of another window for the one that leaves did not leave: they stay when the message has arrived.
  const later = typed(propose(mine, tarifs, []), 'Laisse tomber');
  assert.deepEqual(sending(propose(mine, tarifs, []), about, later), later);
  assert.deepEqual(received(later, about), later);
  // The text of the owner is no proposal, and nothing makes it leave.
  assert.deepEqual(propose(sending(mine, { ...pending, draft: mine.own, message: 'x' }), menu, []), propose(mine, menu, []));
});

test('a message that left takes its own text and no other', () => {
  const about = { ...pending, draft: 'Laisse tomber', reference: tarifs.canonical, message: 'x' };
  const open = typed(propose(mine, tarifs, []), 'Laisse tomber');
  assert.deepEqual(received(open, about), mine);
  assert.deepEqual(received(typed(open, 'Laisse tomber, merci'), about), typed(open, 'Laisse tomber, merci'));
  const both = { ...open, own: 'Laisse tomber' };
  assert.equal(received(both, about).own, 'Laisse tomber');
  assert.deepEqual(received(both, { ...pending, draft: 'Laisse tomber', message: 'x' }), { ...both, own: '' });
});

test('a message that another window sent leaves the proposal that this one has a file for', () => {
  const sent = { ...pending, draft: tarifs.text, reference: tarifs.canonical, message: 'x' };
  const open = propose(mine, tarifs, []);
  const here = received(sending(open, sent), sent, [{}, { about: tarifs.canonical }]);
  assert.equal(here.proposals.length, 1);
  assert.equal(inField(here), tarifs.text);
  assert.ok(!here.proposals[0].sent, 'this window did not send it');
  assert.deepEqual(putAway(here), mine);
  assert.deepEqual(received(open, sent, [{}, { about: menu.canonical }]), mine, 'the files of something else keep nothing');
  assert.deepEqual(received(mine, { ...pending, draft: mine.own, message: 'x' }, [{}]).own, '', 'a file of the owner stays alone');
});

test('a message about a proposal that is gone takes nothing, even with the words of the owner', () => {
  const about = { ...pending, draft: mine.own, reference: tarifs.canonical, message: 'x' };
  assert.deepEqual(received(mine, about), mine);
  assert.deepEqual(received(propose(mine, menu, []), about), propose(mine, menu, []));
});

test('a file whose proposal has left without it waits with the text of the owner', () => {
  const files = [{ name: 'à moi' }, { name: 'menu', about: menu.canonical }, { name: 'tarifs', about: tarifs.canonical }];
  const open = propose(propose(mine, tarifs, files), menu, files);
  assert.equal(open.proposals.length, 2);
  assert.deepEqual(housed(files, open), files);
  assert.deepEqual(
    housed(files, { ...open, proposals: open.proposals.slice(1) }).map(({ name, about }) => [name, about]),
    [['à moi', undefined], ['menu', menu.canonical], ['tarifs', undefined]],
  );
});

test('a message sent by an older window takes the text it was written in', () => {
  const message = 'Réf : pr:atelier/portail#42\n\nClasse le dossier';
  assert.equal(received({ own: 'Classe le dossier', proposals: [] }, { ...pending, message }).own, '');
  assert.equal(received({ own: 'dossier', proposals: [] }, { ...pending, message }).own, 'dossier');
  const own = { own: 'Classe le dossier', proposals: [] };
  assert.deepEqual(received(own, { ...pending, message }, [], true), own, 'not once the owner writes apart');
});

test('a draft that came from the device leaves with its message, one typed in this window stays', () => {
  const open = propose({ own: 'Classe le dossier', proposals: [] }, tarifs, []);
  const message = { ...pending, draft: 'Classe le dossier', message: 'Classe le dossier' };
  assert.deepEqual(received(open, message, [], true), { ...open, own: '' });
  assert.deepEqual(received(open, { ...message, draft: 'Classe' }, [], true), open, 'not other words');
  assert.deepEqual(received(open, message, [], true, true), open, 'another window sent the same words');
});

test('a proposal is about the same question or check once its words changed, when it has an id', () => {
  for (const id of ['check:unknown:01K1', 'question:q0']) {
    const [was, now] = ['« Page » À vérifier', '« Tarifs » À vérifier'].map((label) => ({ label, canonical: id + ' ' + label, text: 'Vérifie.' }));
    const changed = typed(propose(mine, was, []), 'Laisse tomber');
    assert.equal(inField(propose(putAway(propose(changed, tarifs, [])), now, [])), 'Laisse tomber', id);
    assert.equal(propose(changed, now, []).proposals.length, 1, id);
    const bare = propose(mine, was, []);
    assert.deepEqual(propose(bare, now, [{ about: was.canonical }]), bare, 'a file for it keeps it as it was');
    assert.equal(propose(bare, now, []).proposals[0].canonical, now.canonical, id);
  }
  const other = { ...tarifs, canonical: 'check:unknown Autre page' };
  assert.equal(propose(typed(propose(mine, tarifs, []), 'Laisse tomber'), other, []).proposals.length, 2, 'without an id');
});

test('an app without proposals had one draft: what it sent about something leaves with its message', () => {
  const about = { ...pending, draft: 'Classe le dossier', reference: 'pr:atelier/portail#42', message: 'x' };
  assert.deepEqual(restored('Classe le dossier', null, about), { own: '', proposals: [] });
  assert.equal(restored('Classe le dossier demain', null, about).own, 'Classe le dossier demain');
  assert.equal(restored('Classe le dossier', null, { ...about, reference: undefined }).own, 'Classe le dossier');
  // This app keeps the two apart.
  const open = propose({ own: 'Classe le dossier', proposals: [] }, tarifs, []);
  assert.deepEqual(restored(open.own, JSON.stringify(open.proposals), about), open);
});

test('what the device kept is read again, and nothing that it cannot have written', () => {
  const open = propose(mine, tarifs, []);
  assert.deepEqual(restored(open.own, JSON.stringify(open.proposals)), open);
  assert.deepEqual(restored(null, null), { own: '', proposals: [] });
  for (const broken of ['{', 'null', '{"text":1}', '[null, 1, {"text":"a"}]'])
    assert.deepEqual(restored('Bonjour', broken), { own: 'Bonjour', proposals: [] });
});
