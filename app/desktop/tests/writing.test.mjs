import assert from 'node:assert/strict';
import { test } from 'node:test';
import { inField, propose, putAway, received, restored, typed } from '../src/writing.ts';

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

test('a message that left takes its own text and no other', () => {
  const about = { ...pending, draft: 'Laisse tomber', reference: tarifs.canonical, message: 'x' };
  const open = typed(propose(mine, tarifs, []), 'Laisse tomber');
  assert.deepEqual(received(open, about), mine);
  assert.deepEqual(received(typed(open, 'Laisse tomber, merci'), about), typed(open, 'Laisse tomber, merci'));
  const both = { ...open, own: 'Laisse tomber' };
  assert.equal(received(both, about).own, 'Laisse tomber');
  assert.deepEqual(received(both, { ...pending, draft: 'Laisse tomber', message: 'x' }), { ...both, own: '' });
});

test('a message sent by an older window takes the text it was written in', () => {
  const message = 'Réf : pr:atelier/portail#42\n\nClasse le dossier';
  assert.equal(received({ own: 'Classe le dossier', proposals: [] }, { ...pending, message }).own, '');
  assert.equal(received({ own: 'dossier', proposals: [] }, { ...pending, message }).own, 'dossier');
});

test('what the device kept is read again, and nothing that it cannot have written', () => {
  const open = propose(mine, tarifs, []);
  assert.deepEqual(restored(open.own, JSON.stringify(open.proposals)), open);
  assert.deepEqual(restored(null, null), { own: '', proposals: [] });
  for (const broken of ['{', 'null', '{"text":1}', '[null, 1, {"text":"a"}]'])
    assert.deepEqual(restored('Bonjour', broken), { own: 'Bonjour', proposals: [] });
});
