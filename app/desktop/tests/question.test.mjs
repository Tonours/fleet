import assert from 'node:assert/strict';
import { test } from 'node:test';
import { changed, questionAlone, restOf } from '../src/question.ts';

/** What the rule finds, once it is sure that the three parts give the text back. */
function alone(text) {
  const found = questionAlone(text);
  if (!found) return null;
  assert.equal(found.before + found.question + found.after, text, 'no word is changed, moved or lost');
  assert.equal(found.question, found.question.trim());
  return found.question;
}

const ask = 'On corrige la cause, ou on retire le test ?';

test('the one question of a text is told alone, wherever it stands', () => {
  assert.equal(alone(ask), ask);
  assert.equal(alone(`${ask} La panne vient du serveur. Elle revient une fois sur dix.`), ask);
  assert.equal(alone(`La panne vient du serveur. ${ask}`), ask);
  assert.equal(alone(`La panne vient du serveur.\n\n${ask}\n\nJe conseille de corriger.`), ask);
  assert.equal(alone(`Deux choix sont possibles :\n${ask}\n`), ask);
  assert.equal(alone(`Test du portail\n${ask}`), ask);
  const english = 'Do we fix the cause or drop the test?';
  assert.equal(alone(`${english} The failure comes from the server.`), english);
  assert.equal(alone(`${ask} je conseille de corriger.`), ask);
});

test('what surrounds the question keeps every word, in its order', () => {
  const [before, after] = ['La panne vient du serveur.\nElle est rare.', 'Je conseille de corriger.'];
  assert.equal(restOf(questionAlone(`${before} ${ask} ${after}`)), `${before}\n\n${after}`);
  assert.equal(restOf(questionAlone(`${ask}\n${after}\n`)), after);
  assert.equal(restOf(questionAlone(ask)), '');
});

test('two questions, or none, have no question alone', () => {
  assert.equal(alone(`${ask} Et on prévient qui ?`), null);
  assert.equal(alone(`${ask}\n\n- Et si la panne revient ?`), null);
  assert.equal(alone('Pourquoi ? Parce que la panne revient. On retire le test ?'), null);
  assert.equal(alone('Choisis la règle des invités. Les deux branches attendent.'), null);
  assert.equal(alone(''), null);
});

test('an item of a list is not a question alone', () => {
  for (const mark of ['-', '*', '+', '•', '–', '1.', '2)', '(3)', 'a)', 'B.', '**1.**', 'Option 2 :', '>', '|', '##'])
    assert.equal(alone(`À trancher avant ce soir.\n${mark} ${ask}`), null, mark);
});

test('the second sentence of an item, and the line under it, are still the item', () => {
  assert.equal(alone(`À trancher :\n- La panne vient du serveur. ${ask}`), null);
  assert.equal(alone(`À trancher :\n- La panne vient du serveur.\n  ${ask}`), null);
});

test('a list around the question is not in its way', () => {
  assert.equal(alone(`${ask}\n\n1. Corriger la cause\n2. Retirer le test`), ask);
  assert.equal(alone(`${ask}\n* Corriger la cause\n* Retirer le test`), ask);
  assert.equal(alone(`Ce que je sais :\n- la panne vient du serveur\n- elle revient souvent\n${ask}`), ask);
});

test('code asks nothing', () => {
  const code = '```ts\nconst found = list.find((x) => x.id === id) ? 1 : 0;\n// Vraiment ?\n```';
  assert.equal(alone(code), null);
  assert.equal(alone(`${ask}\n\n${code}`), ask);
  assert.equal(alone(`${code}\non corrige la cause ?`), 'on corrige la cause ?');
  assert.equal(alone('~~~\nVraiment ?\n~~~\n' + ask), ask);
  assert.equal(alone(`Le test lit \`a ? b : c\` puis s’arrête. ${ask}`), ask);
  assert.equal(alone('On garde `a ? b : c` dans le test ?'), 'On garde `a ? b : c` dans le test ?');
  assert.equal(alone('```\n' + ask), null, 'a block that never closes holds everything after it');
});

test('links ask nothing', () => {
  assert.equal(alone(`Voir https://fleet.test/recherche?mot=panne&page=2 avant. ${ask}`), ask);
  assert.equal(alone(`Voir [Que faire ? La règle](https://fleet.test/aide?id=4). ${ask}`), ask);
  assert.equal(alone('Voir [Que faire ? La règle](https://fleet.test/aide?id=4).'), null);
});

test('French spaces and quotes keep the sentence whole', () => {
  for (const space of ['\u00a0', '\u202f', ''])
    assert.equal(alone(`On garde le test${space}? La panne est rare.`), `On garde le test${space}?`);
  const shown = 'On affiche « Plus rien ne t’attend. » ou une page vide ?';
  assert.equal(alone(shown), shown);
  const quoted = 'L’agent demande : « On garde le test\u00a0? »';
  assert.equal(alone(`${quoted} La panne est rare.`), quoted);
  assert.equal(alone('**On garde le test ?** La panne est rare.'), '**On garde le test ?**');
});

test('a sentence that goes on after a quoted question asks nothing', () => {
  assert.equal(alone('Le bouton « On garde\u00a0? » ne répond plus.'), null);
  assert.equal(alone(`Le bouton « On garde\u00a0? » ne répond plus. ${ask}`), ask);
});

test('a point inside a name does not cut the question', () => {
  const version = 'On passe à la version 2.4 de fleet.test ou on attend la 3.0 ?';
  assert.equal(alone(version), version);
  for (const rule of [
    'On suit la règle, cf. Annexe B, ou on attend ?',
    'Cf. Annexe B, on suit la règle ?',
    'On demande au Dr. Martin ou on attend ?',
    'Should we ask Mrs. Smith or wait?',
    'On garde la règle de l’art. 12 et de la fig. 3 ?',
  ])
    assert.equal(alone(`La panne est rare. ${rule}`), rule);
  assert.equal(alone('La page répond en 200 ms. On garde le test ?'), 'On garde le test ?');
  assert.equal(alone('Je ferme la PR. On garde le test ?'), 'On garde le test ?');
  assert.equal(alone('La panne est rare… On garde le test ?'), 'On garde le test ?');
});

test('a sentence wrapped on several lines stays whole', () => {
  const next = 'On corrige la cause de la panne avant de livrer,\nou on retire le test ?';
  assert.equal(alone(`${next}\n\nLa panne est rare.`), next);
  const beforeName = 'Faut-il garder le bouton qui ouvre les filtres dans la page de\nConnexion ?';
  assert.equal(alone(beforeName), beforeName);
});

test('above 200 characters a sentence is a text, not a question alone', () => {
  const long = (length) => 'On garde ' + 'x'.repeat(length - 11) + ' ?';
  assert.equal(alone(long(200)), long(200));
  assert.equal(alone(long(201)), null);
});

test('above 200 characters, what follows the last colon is the question', () => {
  const reason = 'Le test du portail échoue une fois sur dix, ' + 'x'.repeat(150);
  assert.equal(alone(`${reason} : ${ask}`), ask);
  assert.equal(alone(`${reason}, en deux mots : ${ask} Je conseille de corriger.`), ask);
  assert.equal(restOf(questionAlone(`${reason} : ${ask}`)), `${reason} :`);
  assert.equal(alone(`${reason}, deux choix : court : ${ask}`), ask);
  assert.equal(alone(`${reason} : on livre avant 17:00 ou demain ?`), 'on livre avant 17:00 ou demain ?');
  assert.equal(alone(`${reason}, voir fleet.test:8080 ou attendre ?`), null, 'a colon inside a word');
  const long = 'on garde ' + 'x'.repeat(200) + ' ?';
  assert.equal(alone(`Un détail : ${long}`), null, 'what follows is too long as well');
  assert.equal(alone(`- ${reason} : ${ask}`), null, 'an item of a list');
  assert.equal(alone(`Un détail : ${ask}`), `Un détail : ${ask}`, 'a short sentence keeps its first words');
});

test('the longest text an agent wrote gives its question at once, and so do the slowest signs', () => {
  const rest = 'La panne vient du serveur, elle revient une fois sur dix. '.repeat(200).slice(0, 7355 - ask.length - 2);
  const text = `${ask}\n\n${rest}`;
  assert.equal(text.length, 7355);
  const start = performance.now();
  assert.equal(alone(text), ask);
  assert.equal(alone('?*'.repeat(3677)), null);
  assert.equal(alone('.'.repeat(7354) + 'x'), null);
  assert.ok(performance.now() - start < 100);
});

/** The words that went, and the ones that came. */
const differs = (before, now) => {
  const words = changed(before, now);
  return words && [before.slice(words.was.from, words.was.to), now.slice(words.is.from, words.is.to)];
};

test('two versions of an answer differ by whole words', () => {
  const half = 'Une demi-journée de plus, mais la panne ne revient pas.';
  assert.deepEqual(differs(half, 'Deux jours de plus, mais la panne ne revient pas.'), ['Une demi-journée', 'Deux jours']);
  assert.deepEqual(differs('Griser le bouton', 'Masquer le bouton'), ['Griser', 'Masquer']);
  assert.deepEqual(differs('On garde le menu', 'On garde le menu et la barre'), ['menu', 'menu et la barre']);
  assert.deepEqual(differs('Tout de suite, sans relire', 'Tout de suite,'), ['suite, sans relire', 'suite,']);
  assert.deepEqual(differs('le menu', 'garder le menu'), ['le', 'garder le']);
  assert.deepEqual(differs('oui oui', 'oui'), ['oui oui', 'oui']);
  assert.deepEqual(differs('Une ligne\nune autre', 'Deux mots'), ['Une ligne\nune autre', 'Deux mots']);
});

test('one version without a word differs whole, and the same words do not differ', () => {
  assert.deepEqual(differs('', 'Masquer le bouton'), ['', 'Masquer le bouton']);
  assert.deepEqual(differs('Masquer le bouton', ''), ['Masquer le bouton', '']);
  assert.equal(differs('Masquer le bouton', 'Masquer  le\nbouton '), null);
  assert.equal(differs('', ''), null);
});
