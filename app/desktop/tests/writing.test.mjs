import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  answers, budgetOf, delivered, endOf, fullField, housed, inField, inOne, joins, letter, limited, over, pastesOf, propose, putAway, received, remaining, restored,
  sending, startOf, surplus, toSend, typed, uncovered,
} from '../src/writing.ts';

const tarifs = { label: 'Page des tarifs', canonical: 'check:unknown Page des tarifs', text: 'Vérifie si elle est partie.' };
const menu = { label: '« Un seul menu ? »', canonical: 'question:q0 « Un seul menu ? »' };
const started = { label: '« On garde ? »', canonical: 'question:q1 « On garde ? »', text: 'Finalement, ', unfinished: true };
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

test('a sentence that the app started is nothing to send until the owner goes on with it', () => {
  const open = propose(mine, started, []);
  assert.equal(inField(open), 'Finalement, ');
  for (const left of ['Finalement, ', ' Finalement,\n', 'Finalement', ' ']) assert.equal(toSend(typed(open, left)).trim(), '', left);
  for (const words of ['Finalement, non.', 'Finalement non', 'Non.', ' Finalement, 1']) assert.equal(toSend(typed(open, words)), words);
  assert.equal(toSend(restored(open.own, JSON.stringify(open.proposals))), '', 'in the next window too');
  assert.equal(toSend(propose(mine, { ...started, wrote: 'Finalement, oui.' }, [])), 'Finalement, oui.');
  assert.equal(toSend(putAway(open)), mine.own, 'the text of the owner is all theirs');
  assert.equal(toSend(propose(mine, tarifs, [])), tarifs.text, 'a whole message of the app leaves as it is');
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

test('what was typed here goes over what the device keeps, each text by what it is about', () => {
  const both = typed(propose(typed(propose(mine, tarifs, []), 'Laisse tomber'), menu, []), 'Un seul');
  const device = { own: 'Écrit ailleurs', proposals: typed(propose(mine, tarifs, []), 'Écrit ailleurs aussi').proposals };
  const texts = ({ own, proposals }) => [own, ...proposals.map(({ text }) => text)];
  assert.deepEqual(texts(over(device, both, new Set())), texts(device));
  assert.deepEqual(texts(over(device, both, new Set([undefined]))), [mine.own, 'Écrit ailleurs aussi']);
  assert.deepEqual(texts(over(device, both, new Set([tarifs.canonical]))), ['Écrit ailleurs', 'Laisse tomber']);
  assert.deepEqual(texts(over(device, both, new Set([menu.canonical]))), ['Écrit ailleurs', 'Écrit ailleurs aussi', 'Un seul']);
  const inFront = { own: '', proposals: propose(mine, menu, []).proposals };
  assert.deepEqual(texts(over(inFront, both, new Set([tarifs.canonical]))), ['', 'Laisse tomber', ''], 'one that waited under the field stays there');
  const turned = { own: '', proposals: both.proposals.map((one) => ({ ...one, text: `${one.label} ailleurs` })).reverse() };
  assert.deepEqual(over(turned, both, new Set([menu.canonical])).proposals.map(({ canonical, text }) => [canonical, text]), [
    [tarifs.canonical, `${tarifs.label} ailleurs`],
    [menu.canonical, 'Un seul'],
  ], 'the one in the field stays in the field, wherever the device keeps it');
});

test('a message answers its proposal while it is there, else it is the text of the owner', () => {
  const about = { ...pending, reference: tarifs.canonical, draft: tarifs.text, message: 'x' };
  assert.equal(answers(propose(mine, tarifs, []), about), tarifs.canonical);
  assert.equal(answers(mine, about), undefined);
  const open = propose(mine, tarifs, []);
  assert.deepEqual(received(open, about, [], true, true), open, 'typed here, with the words that another window sent');
});

test('without a receipt a text leaves once the device lost it and the conversation has it', () => {
  const open = propose(mine, tarifs, []);
  const empty = { own: '', proposals: [] };
  const both = [mine.own, `Réf : ${tarifs.canonical}\n\n${tarifs.text}`];
  const nowhere = () => false;
  assert.deepEqual(remaining(open, empty, both, nowhere), empty);
  assert.deepEqual(remaining(open, open, both, nowhere), open, 'the device has them');
  assert.deepEqual(remaining(open, empty, [], nowhere), open, 'an older window wrote over the device');
  assert.deepEqual(remaining(open, empty, [tarifs.text, `Réf : ${menu.canonical}\n\n${tarifs.text}`], nowhere), open, 'the same words about something else');
  assert.deepEqual(remaining(open, empty, both, (about) => !about), { ...open, proposals: [] }, 'typed here');
  const [was, now] = ['Avant', 'Après'].map((label) => ({ label, canonical: `check:unknown:01K1 ${label}`, text: 'Vérifie' }));
  const changed = [`Réf : ${now.canonical}\n\nVérifie`];
  assert.deepEqual(remaining(propose(mine, was, []), mine, changed, nowhere), mine, 'its words changed since, its id did not');
  const kept = propose(mine, was, []);
  assert.deepEqual(remaining(kept, propose(mine, now, []), changed, nowhere), kept, 'the device has it by its id');
  assert.deepEqual(remaining(open, empty, both, (about) => about === tarifs.canonical), { ...open, own: '' }, 'with a file here');
  const bare = propose(mine, started, []);
  const attached = [`Réf : ${started.canonical}\n\nAnalyse les pièces jointes.\n\n[Pièce jointe : capture.png (image/png, 12 o) -> /tmp/capture.png]`];
  assert.deepEqual(remaining(bare, mine, attached, nowhere), mine, 'an unfinished proposal sent with a file alone leaves');
  assert.deepEqual(remaining(bare, mine, attached, (about) => about === started.canonical), bare, 'unless this window has its own file for it');
  const edited = typed(bare, 'Finalement, garde la grille.');
  assert.deepEqual(remaining(edited, mine, attached, nowhere), edited, 'what the owner typed is not an attachment-only send');
  const other = { ...started, canonical: 'question:q2 « Autre ? »' };
  assert.deepEqual(remaining(propose(mine, other, []), mine, attached, nowhere), propose(mine, other, []), 'another question stays');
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

test('a proposal says in the next window too why the Chief has it', () => {
  const note = 'Son agent a fini.';
  const open = propose(mine, { ...tarifs, note }, []);
  assert.equal(open.proposals[0].note, note);
  assert.deepEqual(restored(open.own, JSON.stringify(open.proposals)), open);
  assert.equal('note' in propose(mine, tarifs, []).proposals[0], false);
  assert.equal(propose(typed(propose(mine, tarifs, []), 'Vérifie demain.'), { ...tarifs, note }, []).proposals[0].note, note);
  assert.deepEqual(restored(null, JSON.stringify([{ ...open.proposals[0], note: {} }])).proposals, []);
});

test('words that the owner wrote already are theirs: a newer proposal waits over them, and they are never lost', () => {
  const wrote = 'Vérifie demain.';
  const open = propose(mine, { ...tarifs, wrote }, []);
  assert.equal(inField(open), wrote);
  assert.deepEqual(propose(propose(open, menu, []), tarifs, []).proposals, open.proposals);
  assert.deepEqual(propose(open, { ...tarifs, wrote }, []), open, 'the same words are not told twice');
  const both = propose(typed(propose(mine, tarifs, []), 'Laisse tomber.'), { ...tarifs, wrote }, []);
  assert.equal(inField(both), 'Laisse tomber.\n\nVérifie demain.', 'they join what was written there about the same thing');
  assert.deepEqual(putAway(both), mine);
  assert.equal(inField(propose(propose(mine, tarifs, []), { ...tarifs, wrote }, [])), wrote, 'nobody had touched that one');
  const bare = propose(mine, started, []);
  const files = [{ about: started.canonical }];
  assert.equal(inField(propose(bare, { ...started, wrote }, files)), wrote, 'nor the sentence that has a file');
  assert.equal(inField(propose(typed(bare, 'Final'), { ...started, wrote }, [])), wrote, 'nor what is left of it');
  assert.equal(inField(propose(typed(bare, 'Final'), started, [])), 'Final', 'which stays when nothing takes its place');
});

test('words that would join a text wait while a message is on its way: its receipt holds nothing else', () => {
  const wrote = 'Vérifie demain.';
  const about = { ...pending, draft: tarifs.text, reference: tarifs.canonical, message: 'x' };
  const left = sending(propose(mine, tarifs, []), about);
  assert.equal(joins(left, { ...tarifs, wrote }), true);
  assert.deepEqual(received(propose(left, { ...tarifs, wrote }, []), about).proposals.length, 1, 'joined, what has left would stay to send');
  assert.deepEqual(received(left, about), mine);
  assert.equal(inField(propose(received(left, about), { ...tarifs, wrote }, [])), wrote, 'alone once it has arrived');
  assert.equal(joins(left, tarifs), true, 'a fresh reference for the same subject also waits while its proposal is on its way');
  assert.equal(joins(left, { ...menu, wrote }), false, 'nor do words about something else');
  assert.equal(joins(mine, { ...tarifs, wrote }), false);
  const told = { ...menu, canonical: 'question:q0 « Un seul menu, en haut ? »', wrote };
  assert.equal(joins(propose(mine, menu, []), told), true, 'the same question, told with other words');
});

test('a proposal that the owner emptied hides nothing that waits under it', () => {
  const changed = typed(propose(mine, tarifs, []), 'Laisse tomber');
  assert.deepEqual(uncovered(typed(propose(changed, menu, []), '')), changed);
  assert.deepEqual(uncovered(typed(propose(typed(propose(mine, tarifs, []), ' \n'), menu, []), '')), mine, 'nor do several');
  assert.deepEqual(uncovered(changed), changed);
  assert.deepEqual(uncovered(typed(propose({ own: '', proposals: [] }, menu, []), '')), { own: '', proposals: [] });
});

test('a letter says what it is about on its first line, and is measured whole', () => {
  assert.equal(letter(tarifs, 'Vérifie demain.', ''), 'Réf : check:unknown Page des tarifs\n\nVérifie demain.');
  assert.equal(letter(undefined, 'Vérifie demain.', '[Pièce jointe]'), 'Vérifie demain.\n\n[Pièce jointe]');
  assert.equal(letter(undefined, 'é'.repeat(4096)).length, 4096);
  const multibyte = letter({ canonical: 'question:q1 ' + 'é'.repeat(3000) }, 'a'.repeat(4000));
  assert.ok(multibyte && new TextEncoder().encode(multibyte).length <= 8192, 'multibyte subject truncation stays within 8192 UTF-8 bytes');
  assert.equal(letter(undefined, 'é'.repeat(4096) + 'a'), null);
  assert.equal(letter(tarifs, 'é'.repeat(4096)), null);
});

test('a letter that is too long cuts the end of a long subject, and never the words nor a short subject', () => {
  const about = { canonical: 'question:q1 ' + 'b'.repeat(3000) };
  const size = (text) => new TextEncoder().encode(text).length;
  const room = 8192 - size(`Réf : ${about.canonical}\n\n`);
  assert.equal(letter(about, 'a'.repeat(room)), `Réf : ${about.canonical}\n\n${'a'.repeat(room)}`);
  const cut = letter(about, 'a'.repeat(room), 'z');
  assert.equal(cut, `Réf : ${about.canonical.slice(0, -6)}…\n\n${'a'.repeat(room)}\n\nz`);
  assert.equal(size(cut), 8192);
  assert.equal(size(letter(about, 'a'.repeat(8192 - 212))), 8192, 'it keeps 200 characters');
  assert.equal(letter(about, 'a'.repeat(8192 - 211)), null, 'and never less');
  assert.equal(letter(tarifs, 'a'.repeat(8192 - size(`Réf : ${tarifs.canonical}\n\n`) + 1)), null);
});

test('an agent has a message: the text that made it leaves, and no other', () => {
  const same = 'Laisse tomber';
  const both = typed(propose({ ...mine, own: same }, tarifs, []), same);
  assert.deepEqual(delivered(both, letter(tarifs, same)), { own: same, proposals: [] });
  assert.deepEqual(delivered(both, same), { ...both, own: '' });
  assert.deepEqual(delivered(both, letter(menu, same)), both);
  assert.deepEqual(delivered(typed(both, same + ', merci'), letter(tarifs, same)), typed(both, same + ', merci'));
  const under = propose(both, menu, []);
  assert.deepEqual(delivered(under, letter(tarifs, same)), propose({ own: same, proposals: [] }, menu, []), 'under a newer one too');
  const [told, word] = ['1. src/a.ts:8\n   Un', { own: same, proposals: [] }];
  assert.deepEqual(delivered(word, letter(undefined, told, same), told), { ...word, own: '' }, 'what was told over it is no text of its field');
  assert.deepEqual(delivered(both, letter(tarifs, told, same), told), { own: same, proposals: [] });
  assert.deepEqual(delivered(word, told, told), word, 'they left without it');
});

test('a take-back updates a touched question draft metadata while preserving the owner words', () => {
  const waiting = { label: '« On garde ? »', canonical: 'question:q1 « On garde ? »' };
  const takeBack = {
    label: '« On garde ? »',
    canonical: 'question:q1 « On garde ? », répondu pour moi : « Oui »',
    text: 'Finalement, ',
    unfinished: true,
  };
  const edited = typed(propose(mine, waiting, []), 'Non, changeons.');
  const updated = propose(edited, takeBack, []);
  assert.equal(updated.proposals.length, 1);
  assert.equal(updated.proposals[0].canonical, takeBack.canonical);
  assert.equal(inField(updated), 'Non, changeons.');
  assert.equal(toSend(updated), 'Non, changeons.');
  const whitespace = typed(propose(mine, waiting, []), '   ');
  const fresh = propose(whitespace, takeBack, []);
  assert.equal(fresh.proposals[0].canonical, takeBack.canonical);
  assert.equal(inField(fresh), 'Finalement, ');
  assert.equal(toSend(fresh), '');
  // Sending the older canonical from another window reconciles by subject id without duplicating.
  const sentOld = { ...pending, draft: 'Non, changeons.', reference: waiting.canonical, message: 'x' };
  const leaving = sending(edited, sentOld, updated);
  assert.equal(leaving.proposals.length, 1);
  assert.equal(leaving.proposals[0].sent, true);
  assert.deepEqual(received(leaving, sentOld), mine);
  // Newer words saved under the refreshed canonical stay instead of being overwritten or duplicated.
  const newerWords = typed(updated, 'Finalement, gardons.');
  assert.deepEqual(sending(edited, sentOld, newerWords), newerWords);
  assert.deepEqual(received(newerWords, sentOld), newerWords);
});

test('a text that is too long says by how many characters, as the daemon counts them', () => {
  const excess = (...text) => Array.from(limited(...text).past).length;
  assert.equal(excess('😀'.repeat(300), { characters: 300 }), 0);
  assert.equal(excess('😀'.repeat(302), { characters: 300 }), 2);
  assert.equal(excess('é'.repeat(500), { bytes: 1000 }), 0);
  assert.equal(excess('a' + 'é'.repeat(500), { bytes: 1000 }), 1, 'one that fits by half does not fit');
  assert.equal(excess('a'.repeat(900), { bytes: 1000 }, 102), 2, 'with what goes beside it');
  assert.deepEqual([limited('😀a😀b', { characters: 2 }).past, limited('éaéb', { bytes: 4 }).past], ['😀b', 'éb'], 'its end, whole');
  const barely = 'question:q1 « ' + 'a'.repeat(185) + ' »';
  const split = 'question:q1 ' + 'a'.repeat(187) + '😀' + 'é'.repeat(50);
  assert.deepEqual([barely.length, split.slice(199, 201)], [201, '😀'], 'one subject past the cut, one cut in a character');
  const full = 'a'.repeat(7978);
  assert.deepEqual([letter({ canonical: split }, full), surplus({ canonical: split }, full).past], [null, 'a'], 'that one keeps 200 characters too');
  const endless = { canonical: `question:${'a'.repeat(9000)} Trop` };
  assert.deepEqual([surplus(endless, 'un mot').past, surplus(endless, '').says], ['un mot', 'Encore 0 octet'], 'its subject leaves no room');
  for (const canonical of [undefined, 'check:unknown Page des tarifs', 'question:q1 ' + 'é'.repeat(3000), barely, split])
    for (const files of ['', '[Pièce jointe : notes.txt]\n[Pièce jointe : été.png]']) {
      const about = canonical && { canonical };
      const words = 'a'.repeat(9000);
      const left = words.length - surplus(about, words, files).past.length;
      assert.notEqual(letter(about, words.slice(0, left), files), null);
      assert.equal(letter(about, words.slice(0, left + 1), files), null);
      assert.deepEqual(surplus(about, words.slice(0, left), files), { past: '', says: 'Encore 0 octet' });
    }
});

test('a text says what is left near its limit, then what is too long and how much is taken', () => {
  const says = (length, most, taken) => limited('a'.repeat(length), most, taken).says?.replace(/\s/gu, ' ');
  const cases = [
    [225, { characters: 240 }, undefined],
    [226, { characters: 240 }, 'Encore 14 caractères'],
    [239, { characters: 240 }, 'Encore 1 caractère'],
    [240, { characters: 240 }, 'Encore 0 caractère'],
    [241, { characters: 240 }, '1 caractère de trop, 240 au plus'],
    [5330, { characters: 4096 }, '1 234 caractères de trop, 4 096 au plus'],
    [1212, { bytes: 1200 }, '12 caractères de trop, 1 200 octets au plus'],
    [8404, { bytes: 8192 }, '212 caractères de trop, 8 Ko au plus'],
    [65537, { bytes: 65536 }, '1 caractère de trop, 64 Ko au plus'],
  ];
  for (const [length, most, said] of cases) assert.equal(says(length, most), said, `${length}`);
  assert.equal(says(7900, { bytes: 8192 }, 100), 'Encore 192 octets', 'with what goes beside it');
  assert.equal(limited('é'.repeat(599), { bytes: 1200 }).says, 'Encore 2 octets', 'two characters, only when they are as light');
  assert.equal(limited('é'.repeat(599), { characters: 600 }).says, 'Encore 1 caractère');
});

test('what the daemon takes on one line keeps its words', () => {
  assert.equal(inOne(' La liste montre  l’export\n\n  et son total\tà droite \n'), 'La liste montre  l’export et son total à droite');
  assert.equal(inOne('Un retour dans une note\u2028reste\u00a0: une ligne'), 'Un retour dans une note reste\u00a0: une ligne');
  assert.equal(inOne('Un titre de diapositive\vsur deux lignes\x07'), 'Un titre de diapositive sur deux lignes', 'no control is left');
});

test('what is too long starts at its first letter, in a text that is counted without some of its blanks', () => {
  const letters = (text) => text.replace(/[\s\p{Cc}]/gu, '');
  for (const text of [' a\n\nb\tc  d \n\n e\n', 'aX\n\nY et X Y\n \nX\n\nY', 'un mot, un mot\n\n', 'a\u00a0\n b\u2028 c'])
    for (const counted of [text, text.trim(), inOne(text)])
      for (let most = 0; most < counted.length; most++) {
        const past = counted.slice(most);
        const rest = text.slice(startOf(text, past));
        assert.equal(letters(rest), letters(past), JSON.stringify([text, past]));
        if (letters(past[0])) assert.equal(rest[0], past[0], JSON.stringify([text, past]));
      }
  assert.equal(startOf('un mot', 'plus que tout ce mot'), 0, 'all of it is too long');
});

test('what one answers is told by its last sentences, without their marks', () => {
  assert.equal(endOf('Fait.'), 'Fait.');
  assert.equal(endOf('Les trois points sont faits.\n\nJ’ai gardé `les filtres` dans **l’adresse**.'), 'Les trois points sont faits. J’ai gardé les filtres dans l’adresse.');
  const long = 'Une phrase qui remplit une ligne de plus de cinquante lettres. ';
  assert.equal(endOf(long.repeat(9)), `… ${long.trim()}`);
  assert.equal(endOf('Oui. '.repeat(40)), `… ${'Oui. '.repeat(21).trim()}`);
  assert.equal(endOf(`${long}Et ${'a'.repeat(300)}.`), `… Et ${'a'.repeat(300)}.`, 'the last one is whole, however long');
  assert.equal(endOf('# Reste\n\n- le tri\n- [les filtres](https://exemple.fr/a_b)\n\n```ts\nconst a = 1;\n```\n'), 'Reste le tri les filtres');
  assert.equal(endOf('```\nnpm test\n```'), '');
  assert.equal(endOf('Voilà la cause.\n\n```ts\nconst x = 1;\nreturn x;'), 'Voilà la cause.');
  assert.equal(endOf('```ts\nconst x = 1;'), '');
  assert.equal(endOf('```npm test``` passe.'), 'npm test passe.');
  assert.equal(endOf('1. lance `npm run un_test`\n2. dis-moi'), 'lance npm run un_test dis-moi');
  assert.equal(
    endOf('Intro.\n\n```ts\nconst a = 1;\n\nconst b = 2;\n```\n\nTout est prêt.'),
    'Intro. Tout est prêt.',
    'blank lines inside a backtick fence do not close it early',
  );
  assert.equal(
    endOf('Intro.\n\n~~~sh\necho un\n\necho deux\n~~~\n\nTout est prêt.'),
    'Intro. Tout est prêt.',
    'blank lines inside a tilde fence do not close it early',
  );
});

test('folded pastes travel with drafts, proposals, receipts and other-window sends', () => {
  const paste = { id: 'p1', text: 'LONG' };
  const withPaste = typed({ own: 'Avant', proposals: [] }, 'Avant', [paste]);
  assert.equal(fullField(withPaste), 'Avant\n\nLONG');
  assert.equal(toSend(withPaste), 'Avant\n\nLONG');
  assert.deepEqual(pastesOf(withPaste), [paste]);
  assert.deepEqual(restored(withPaste.own, '[]', undefined, JSON.stringify([paste])), withPaste);
  assert.equal(budgetOf(undefined), 8192);
  // H1: with a proposal on top, own pastes never leak into the proposal.
  const proposedOverOwn = propose(withPaste, tarifs, []);
  assert.deepEqual(pastesOf(proposedOverOwn), []);
  assert.equal(toSend(proposedOverOwn), tarifs.text);
  assert.equal(fullField(putAway(proposedOverOwn)), 'Avant\n\nLONG');
  // Proposal with its own folded paste is treated as touched and survives another reference.
  const onProp = typed(propose(mine, started, []), 'Finalement, ', [{ id: 'p2', text: 'DETAILS' }]);
  assert.equal(toSend(onProp), 'Finalement, \n\nDETAILS');
  assert.equal(fullField(putAway(propose(onProp, menu, []))), 'Finalement, \n\nDETAILS');
  assert.deepEqual(uncovered(typed(propose(mine, menu, []), '', [{ id: 'p3', text: 'SEUL' }])).proposals.length, 1);
  // Receipt and remaining match assembled text and clear pastes too.
  assert.deepEqual(delivered(withPaste, 'Avant\n\nLONG'), { own: '', proposals: [] });
  assert.deepEqual(
    received(withPaste, { ...pending, draft: 'Avant\n\nLONG', message: 'Avant\n\nLONG' }, [], true),
    { own: '', proposals: [] },
  );
  assert.deepEqual(
    remaining(withPaste, { own: '', proposals: [] }, ['Avant\n\nLONG'], () => false),
    { own: '', proposals: [] },
  );
});

test('folded pastes travel with drafts, proposals, receipts and other-window sends', () => {
  const paste = { id: 'p1', text: 'LONG' };
  const withPaste = typed({ own: 'Avant', proposals: [] }, 'Avant', [paste]);
  assert.equal(fullField(withPaste), 'Avant\n\nLONG');
  assert.equal(toSend(withPaste), 'Avant\n\nLONG');
  assert.deepEqual(pastesOf(withPaste), [paste]);
  assert.deepEqual(restored(withPaste.own, '[]', undefined, JSON.stringify([paste])), withPaste);
  assert.equal(budgetOf(undefined), 8192);
  // H1: with a proposal on top, own pastes never leak into the proposal.
  const proposedOverOwn = propose(withPaste, tarifs, []);
  assert.deepEqual(pastesOf(proposedOverOwn), []);
  assert.equal(toSend(proposedOverOwn), tarifs.text);
  assert.equal(fullField(putAway(proposedOverOwn)), 'Avant\n\nLONG');
  // Proposal with its own folded paste is treated as touched and survives another reference.
  const onProp = typed(propose(mine, started, []), 'Finalement, ', [{ id: 'p2', text: 'DETAILS' }]);
  assert.equal(toSend(onProp), 'Finalement, \n\nDETAILS');
  assert.equal(fullField(putAway(propose(onProp, menu, []))), 'Finalement, \n\nDETAILS');
  assert.deepEqual(uncovered(typed(propose(mine, menu, []), '', [{ id: 'p3', text: 'SEUL' }])).proposals.length, 1);
  // Receipt and remaining match assembled text and clear pastes too.
  assert.deepEqual(delivered(withPaste, 'Avant\n\nLONG'), { own: '', proposals: [] });
  assert.deepEqual(
    received(withPaste, { ...pending, draft: 'Avant\n\nLONG', message: 'Avant\n\nLONG' }, [], true),
    { own: '', proposals: [] },
  );
  assert.deepEqual(
    remaining(withPaste, { own: '', proposals: [] }, ['Avant\n\nLONG'], () => false),
    { own: '', proposals: [] },
  );
});
