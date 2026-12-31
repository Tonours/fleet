import assert from 'node:assert/strict';
import { test } from 'node:test';
import { alikeOf, projectsIn } from '../src/sentence.ts';

const projects = ['web', 'factures', 'site-vitrine', 'site', 'équipe'];

test('a sentence names a project by its own name, as a word', () => {
  for (const [sentence, named] of [
    ['', []],
    ['Réparer la redirection après la connexion', []],
    ['Réparer la redirection de web', ['web']],
    ['Web : réparer la redirection.', ['web']],
    ['[web] Réparer la redirection', ['web']],
    ['Réparer la redirection (dans `web`)…', ['web']],
    ['Trier la liste d’équipe', ['équipe']],
    ['Trier la liste des equipes de l’Equipe', ['équipe']],
    ['Un détail\n\nIl se voit dans\nfactures, le matin', ['factures']],
    ['Exporter une facture', []],
    ['Porter la TVA de factures dans web', ['web', 'factures']],
    ['Corriger web,factures et site', ['web', 'factures', 'site']],
  ])
    assert.deepEqual(projectsIn(sentence, projects), named, sentence);
});

test('a name inside a longer one is not named by it', () => {
  for (const [sentence, named] of [
    ['Changer le logo de site-vitrine', ['site-vitrine']],
    ['Changer le logo du site vitrine', ['site-vitrine']],
    ['Changer le logo du site vitrine et celui du site', ['site-vitrine', 'site']],
    ['Changer le logo du « site vitrine »', ['site-vitrine']],
    ['Corriger le site. Vitrine à revoir.', ['site']],
    ['Corriger le site (vitrine comprise)', ['site']],
    ['Corriger le site\nVitrine à revoir', ['site']],
    ['Corriger le site’vitrine', ['site']],
  ])
    assert.deepEqual(projectsIn(sentence, projects), named, sentence);
});

test('a path, an address or a longer word names no project', () => {
  for (const sentence of [
    'Ranger src/web/index.ts, web/ et web.config.js',
    'Suivre https://web.dev/articles et http://atelier/web',
    'Suivre https://example.org/l’web et ranger src/l\'web ou src\\l\'web',
    'Ranger `src/vieux web/logo.svg`, puis écrire à dev@example.org?subject=l’web',
    'Une web-app pour #web, @web et web2',
  ])
    assert.deepEqual(projectsIn(sentence, projects), [], sentence);
});

const order = (id, title, more = {}) => ({ id, title, project: 'web', slug: id, phase: 'building', closedAt: null, ...more });
/** Without a project when it is null. */
const about = (sentence, orders, project = 'web', slug = 'nouveau') => {
  const { order: { id } = {}, same } = alikeOf(sentence, { project: project ?? undefined, slug }, orders) ?? {};
  return id && [id, same];
};

test('the same words as an open order are that order, under any name', () => {
  const orders = [order('export', 'Exporter les factures en CSV'), order('login', 'Réparer la redirection')];
  assert.deepEqual(about('Réparer la redirection', orders), ['login', true]);
  assert.deepEqual(about('  # Réparer la redirection\n', orders), ['login', true]);
  assert.deepEqual(about('Réparer la redirection', orders, null), ['login', true]);
  assert.deepEqual(about('Réparer la redirection\n\nElle va à l’accueil.', orders), ['login', false], 'the window has its first line alone');
  const long = 'Réparer la redirection '.repeat(12).trim();
  assert.deepEqual(about(long, [order('long', long.slice(0, 200))]), ['long', false], 'and cuts it');
  assert.deepEqual(about('Réparer la redirection', orders, 'api'), ['login', false], 'another project');
});

test('an order that was delivered comes back under its own name alone', () => {
  const over = { closedAt: 1, phase: 'delivered' };
  const merged = [order('login', 'Réparer la redirection', over)];
  assert.deepEqual(about('Réparer la redirection', merged, 'web', 'login'), ['login', true]);
  assert.deepEqual(about('Réparer la redirection', [order('login-r2', 'Réparer la redirection', { ...over, asked: 'login' })], 'web', 'login'), ['login-r2', true]);
  assert.equal(about('Réparer la redirection', merged), undefined);
  assert.equal(about('Réparer la redirection', merged, null, 'login'), undefined);
  assert.equal(about('Réparer la redirection du menu', merged, 'web', 'login'), undefined);
  assert.equal(about('Réparer la redirection', [order('login', 'Réparer la redirection', { ...over, phase: 'abandoned' })], 'web', 'login'), undefined);
});

test('an open order is close when half of what either one is about is in both', () => {
  const orders = [
    order('export', 'Exporter les factures en CSV'),
    order('login', 'Réparer la redirection'),
    order('ci', 'Réparer la CI', { project: 'api' }),
    order('nameless', null),
  ];
  for (const [sentence, close, project] of [
    ['Export des factures de mars en PDF', 'export'],
    ['La redirection boucle après la connexion', 'login'],
    ['La CI échoue sur main depuis hier', 'ci', 'api'],
    ['La CI échoue sur main depuis hier', undefined, 'web'],
    ['La CI échoue sur main depuis hier', 'ci', null],
    ['Quand un export dépasse 10 000 lignes, prévenir par mail quand il est prêt', undefined],
    ['', undefined],
  ])
    assert.deepEqual(about(sentence, orders, project), close && [close, false], sentence);
  assert.deepEqual(about('Exporter les factures payées en CSV', [order('paid', 'Trier les factures payées'), orders[0]]), ['export', false], 'the closest one');
});

test('what every request says, and the name of its project, make no two works close', () => {
  assert.equal(about('Réparer la liste des contacts dans les réglages', [order('login', 'Réparer la redirection')]), undefined);
  const shop = [order('dark', 'Thème sombre du site vitrine', { project: 'site-vitrine' })];
  assert.equal(about('Le site vitrine charge trop lentement', shop, 'site-vitrine'), undefined);
});
