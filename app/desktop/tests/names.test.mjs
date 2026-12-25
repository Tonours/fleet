import assert from 'node:assert/strict';
import { test } from 'node:test';
import { distinctNames, shortName, twinsOf, whoIs, wholeName } from '../src/names.ts';

const pull = (repo, number, title) => ({ repo, number, title, fact: 'Draft', head: null, updatedAt: null, forYou: true });
const board = ({ pulls = [], requests = null, missions = [] } = {}) => ({
  prs: { total: pulls.length, read: pulls.length, groups: [{ key: 'progress', items: pulls }], requests },
  desktop: { missions },
});
const mission = (identifier, title, members = []) => ({ ticket: { identifier, title, url: null }, members });

test('a short name is the words of the name, without its ticket', () => {
  const known = board({ missions: [mission('OPS-7', 'Rotate the keys')] });
  for (const [name, expected] of [
    ['prd-1234-export-csv', 'Export csv'],
    ['PRD-1234-export-csv', 'Export csv'],
    ['PRD-1234 Export the customers', 'Export the customers'],
    ['export-csv', 'Export csv'],
    ['checkout', 'Checkout'],
    // Any team key is a ticket once a mission carries it, else it is a word like the others.
    ['ops-7-rotate-keys', 'Rotate keys'],
    ['ops-9-archive-the-logs', 'Archive the logs'],
    ['OPS-9 Archive the logs', 'Archive the logs'],
    ['step-2-rename', 'Step 2 rename'],
    ['conflict-10283', 'Conflict 10283'],
    ['SHA-256 du binaire', 'SHA-256 du binaire'],
    ['UTF-8 decoding', 'UTF-8 decoding'],
    ['SHA-256', 'SHA-256'],
    // A question is signed with the project of its thread.
    ['web/prd-1234-export-csv', 'Export csv'],
    ['Iris', 'Iris'],
    ['Agent 12', 'Agent 12'],
    ['Suivi du build A/B', 'Suivi du build A/B'],
  ])
    assert.equal(shortName(name, known), expected, name);
});

test('a name that is only a ticket takes its title, else stays the ticket', () => {
  assert.equal(shortName('prd-2828', board({ missions: [mission('PRD-2828', 'Export csv')] })), 'Export csv');
  assert.equal(shortName('prd-2828', board()), 'PRD-2828');
});

test('a mission of Linear and its thread, which has the ticket alone, have one name, short and whole', () => {
  const thread = { id: 't1', project: 'web', slug: 'prd-2828', state: 'working' };
  const known = board({ missions: [{ name: 'PRD-2828 Export csv', ...mission('PRD-2828', 'Export csv', [thread]) }] });
  for (const name of ['t1', 'prd-2828', 'web/prd-2828', 'PRD-2828 Export csv']) {
    assert.equal(shortName(name, known), 'Export csv', name);
    assert.equal(wholeName(name, known), 'Export csv · PRD-2828', name);
  }
  assert.equal(wholeName('prd-2828', board()), 'PRD-2828');
  // The key of a team that only the tickets of the reading know.
  assert.equal(wholeName('ops-7-rotate-keys', board({ missions: [mission('OPS-7', 'Rotate the keys')] })), 'Rotate keys · OPS-7');
});

test('the agents of a mission do not lengthen its name, and two of them still read apart', () => {
  const agent = (id, slug) => ({ id, project: 'web', slug, state: 'working' });
  const members = [agent('t1', 'prd-12-export-csv'), agent('t2', 'prd-13-export-csv')];
  const linear = { name: 'PRD-11 Export csv', ...mission('PRD-11', 'Export csv', members) };
  assert.equal(shortName(linear.name, board({ missions: [linear] })), 'Export csv');
  // The first agent of a family gives it its name: this name is still the one of an agent.
  const family = { name: 'prd-12-export-csv', members };
  for (const [name, expected] of [['t1', 'PRD-12'], ['prd-12-export-csv', 'PRD-12'], ['t2', 'PRD-13']])
    assert.equal(shortName(name, board({ missions: [family] })), 'Export csv · ' + expected, name);
  const elsewhere = { name: 'Menu', members: [agent('t3', 'prd-14-export-csv')] };
  assert.equal(shortName(linear.name, board({ missions: [linear, elsewhere] })), 'Export csv · PRD-11');
});

test('a name that Fleet wrote for a PR takes the title of this PR without its prefix', () => {
  // The names are the ones that `pr_slug` writes in `daemon/prs.rs`.
  for (const [repo, number, name] of [
    ['o/r', 7, 'r-7-ci'],
    ['AcmeCompany/api_node_sdk', 1234, 'api-node-sdk-1234-review'],
    ['o/a-very-long-repository-name-here', 12345, 'a-very-long-repos-12345-review'],
    ['o/abcd-efgh', 123456789012345, 'abcd-123456789012345-conflict'],
    ['o/___', 7, 'pr-7-ci'],
    ['o/portal', 12, 'portal-12-conflict'],
    ['o/portal', 12, 'portal-12-council'],
  ]) {
    const pulls = [pull(repo, number, 'feat(ui)!: wait for the page')];
    assert.equal(shortName(name, board({ pulls })), 'Wait for the page', name);
    assert.equal(shortName(name, board({ requests: pulls })), 'Wait for the page', name);
  }
});

test('a number in a name is a PR only when the reading confirms it', () => {
  const missions = [mission('OPS-7', 'Rotate the keys')];
  const known = board({ pulls: [pull('acme/api', 12, 'fix: retry the export')], missions });
  for (const [name, expected] of [
    ['phase-2-review', 'Phase 2 review'],
    ['web-12-ci', 'Web 12 ci'],
    ['api-13-ci', 'Api 13 ci'],
    // Fleet alone writes this end.
    ['web-12-council', 'PR 12'],
    // The key of a ticket is not a repository.
    ['prd-1234-review', 'Review'],
    ['eng-7-council', 'Council'],
    ['ops-9-ci', 'Ci'],
  ])
    assert.equal(shortName(name, known), expected, name);
  const listed = board({ pulls: [pull('acme/ops', 9, 'fix: close the menu')], missions });
  assert.equal(shortName('ops-9-ci', listed), 'Close the menu');
});

test('a PR gives its title only when the name can come from no other one', () => {
  const [one, other] = [pull('one/api', 12, 'fix: retry the export'), pull('other/api', 12, 'fix: close the menu')];
  assert.equal(shortName('api-12-ci', board({ pulls: [one, other] })), 'PR 12');
  assert.equal(shortName('api-12-ci', board({ pulls: [one], requests: [one] })), 'Retry the export');
  // An older daemon lists the requested reviews without their title.
  assert.equal(shortName('api-12-review', board({ requests: [{ repo: 'one/api', number: 12 }] })), 'PR 12');
  // The address that a thread keeps settles it. The name alone can be of both.
  const held = (id, project, repo) =>
    ({ id, project, slug: 'api-12-ci', pr: { number: 12, state: 'OPEN', url: `https://github.com/${repo}/pull/12` } });
  const known = board({
    pulls: [one, other],
    missions: [{ members: [held('t1', 'first', 'one/api')] }, { members: [held('t2', 'second', 'other/api')] }],
  });
  for (const [name, expected] of [
    ['t1', 'Retry the export'],
    ['t2', 'Close the menu'],
    ['second/api-12-ci', 'Close the menu'],
    ['api-12-ci', 'PR 12'],
  ])
    assert.equal(shortName(name, known), expected, name);
});

test('the name of a thread stays when its PR is merged and leaves the list', () => {
  const list = [pull('acme/api', 42, 'feat: sharpen the rights')];
  const named = (pr, pulls = [], slug = 'api-42-ci', team = 'OPS-7') => shortName(slug, board({
    pulls,
    missions: [
      mission(team, 'Rotate the keys'),
      { members: [{ id: 't1', project: 'api', slug, pr: { number: 42, state: 'OPEN', url: 'https://github.com/acme/api/pull/42', ...pr } }] },
    ],
  }));
  const title = 'feat: sharpen the rights';
  assert.equal(named({ title }, list), 'Sharpen the rights');
  assert.equal(named({ title, state: 'MERGED' }), 'Sharpen the rights');
  // The list has the last title. What the thread keeps can be older.
  assert.equal(named({ title: 'feat: first words' }, list), 'Sharpen the rights');
  // An older daemon keeps no title.
  assert.equal(named({}, list), 'Sharpen the rights');
  assert.equal(named({ state: 'MERGED' }), 'PR 42');
  // The PR of a thread names it only by its number, and never a ticket.
  assert.equal(named({ title, number: 7 }), 'Api 42 ci');
  assert.equal(named({ title }, [], 'prd-42-review'), 'Review');
  // A repository can be called like a team. The address of the thread then writes this very name, which settles it.
  for (const state of ['OPEN', 'MERGED']) assert.equal(named({ title, state }, [], 'api-42-ci', 'API-7'), 'Sharpen the rights');
  assert.equal(named({ title, url: 'https://github.com/acme/web/pull/42' }, [], 'api-42-ci', 'API-7'), 'Ci');
});

test('a long name is cut at the end of a word, within 32 characters', () => {
  const title = 'feat: keep the filters of the list when the owner comes back to the page';
  for (const [name, expected] of [
    ['api-12-review', 'Keep the filters of the list…'],
    ['prd-1-keep-the-filters-of-this-list', 'Keep the filters of this list'],
    ['Navigation au clavier du menu 32', 'Navigation au clavier du menu 32'],
    ['Navigation au clavier du menu 323', 'Navigation au clavier du menu…'],
    ['Renommer les dossiers, archives comprises', 'Renommer les dossiers, archives…'],
    ['Renommer les vieux dossiers, puis trier', 'Renommer les vieux dossiers…'],
    // One word can be longer than a line.
    ['Anticonstitutionnellement-antiprotectionniste', 'Anticonstitutionnellement-antip…'],
  ]) {
    const short = shortName(name, board({ pulls: [pull('o/api', 12, title)] }));
    assert.equal(short, expected);
    assert.ok(short.length <= 32, short);
  }
});

test('the id of a thread gives the name of this thread', () => {
  const members = [{ id: 't3k9x2m4q', slug: 'prd-9-export-csv' }];
  assert.equal(shortName('t3k9x2m4q', board({ missions: [mission('PRD-9', 'Exports', members)] })), 'Export csv');
});

test('several agents never read the same, and one agent keeps one name', () => {
  for (const [askers, expected] of [
    [['web/export-csv', 'web/tidy-the-menu', 'web/export-csv'], ['Export csv', 'Tidy the menu', 'Export csv']],
    [
      ['web/prd-12-export-csv', 'web/tidy-the-menu', 'web/prd-13-export-csv'],
      ['Export csv · PRD-12', 'Tidy the menu', 'Export csv · PRD-13'],
    ],
    // Whole, the names can still be the same: then the project tells them apart.
    [
      ['web/export-csv', 'api/export-csv', 'web/prd-12-export-csv'],
      ['web/export-csv', 'api/export-csv', 'Export csv · PRD-12'],
    ],
    [[], []],
  ])
    assert.deepEqual(askers.map(distinctNames(askers, board())), expected);

  // The daemon signs a question with the project, a check with the slug and a thread with its id.
  const members = [{ id: 't3k9x2m4q', project: 'web', slug: 'prd-9-export-csv' }];
  const known = board({ missions: [mission('PRD-9', 'Exports', members)] });
  const written = ['web/prd-9-export-csv', 'prd-9-export-csv', 't3k9x2m4q'];
  assert.deepEqual(written.map(distinctNames(written, known)), ['Export csv', 'Export csv', 'Export csv']);
  assert.deepEqual(
    [...written, 'api/prd-12-export-csv'].map(distinctNames([...written, 'api/prd-12-export-csv'], known)),
    ['Export csv · PRD-9', 'Export csv · PRD-9', 'Export csv · PRD-9', 'Export csv · PRD-12'],
  );
  assert.equal(distinctNames(written, known)('web/tidy-the-menu'), 'Tidy the menu', 'out of the list');

  // An id tells nothing to a person: a thread known by its id has its signature too.
  const twins = [['t1', 'web'], ['t2', 'api']].map(([id, project]) => ({ id, project, slug: 'export-csv', state: 'working' }));
  const two = board({ missions: twins.map((member) => ({ members: [member] })) });
  assert.deepEqual(['t1', 't2'].map(distinctNames(['t1', 't2'], two)), ['web/export-csv', 'api/export-csv']);
  assert.equal(distinctNames(['t2'], two)('t2'), 'Export csv');

  // An answer, a decision and a receipt keep the slug alone, which is the one of both: their thread says who.
  for (const [thread, kept, reading, expected] of [
    ['t1', 'export-csv', two, 't1'],
    ['t2', 'export-csv', two, 't2'],
    ['t2', null, two, 't2'],
    ['gone', 'export-csv', two, 'export-csv'],
    ['gone', null, two, null],
    [null, 'export-csv', two, 'export-csv'],
    ['t3k9x2m4q', 'prd-9-export-csv', known, 'prd-9-export-csv'],
  ])
    assert.equal(whoIs(thread, kept, reading), expected, `${thread} ${kept}`);

  // They name one agent at a time. It is told from the other one all the same, also once it has left the reading.
  for (const [name, reading, expected] of [
    ['t1', two, 'web/export-csv'],
    ['api/export-csv', two, 'api/export-csv'],
    ['export-csv', two, 'export-csv'],
    ['old/export-csv', two, 'old/export-csv'],
    ['prd-9-export-csv', known, 'Export csv'],
    ['prd-12-export-csv', board(), 'Export csv'],
  ])
    assert.equal(distinctNames(twinsOf(name, reading), reading)(name), expected, name);
});

test('an agent has its whole name on every screen when another one reads the same', () => {
  const agent = (id, slug, over) => ({ id, project: 'web', slug, state: 'working', ...over });
  const read = (...members) => board({ pulls: [pull('acme/web', 42, 'feat: export CSV')], missions: [{ members }] });
  for (const [other, expected] of [
    [agent('t2', 'prd-13-export-csv'), 'Export csv · PRD-12'],
    [agent('t2', 'prd-13-export-csv', { state: 'sleeping' }), 'Export csv · PRD-12'],
    [agent('t2', 'web-42-ci'), 'Export csv · PRD-12'],
    [agent('t2', 'tidy-the-menu'), 'Export csv'],
    // No list shows an agent that is over, and the project tells apart two agents of one name.
    [agent('t2', 'prd-13-export-csv', { state: 'resolved' }), 'Export csv'],
    [agent('t2', 'prd-12-export-csv', { project: 'api' }), 'Export csv'],
  ])
    for (const name of ['t1', 'prd-12-export-csv', 'web/prd-12-export-csv'])
      assert.equal(shortName(name, read(agent('t1', 'prd-12-export-csv'), other)), expected, other.slug);

  // Fleet sends several agents to one PR.
  const both = read(agent('t1', 'web-42-ci'), agent('t2', 'web-42-review'));
  assert.deepEqual(['t1', 't2'].map((id) => shortName(id, both)), ['Export CSV · web-42-ci', 'Export CSV · web-42-review']);
  // One that is over and still told is not the one at work.
  const after = read(agent('t1', 'web-42-ci', { state: 'resolved' }), agent('t2', 'web-42-review'));
  assert.deepEqual(['t1', 't2'].map((id) => shortName(id, after)), ['Export CSV · web-42-ci', 'Export CSV']);
});

test('an agent that a list shows outside the missions counts too', () => {
  const read = (over) => {
    const known = board({ missions: [{ members: [{ id: 't1', project: 'web', slug: 'prd-12-export-csv', state: 'working' }] }] });
    Object.assign(known.desktop, over);
    return known;
  };
  const pane = { session: 's1', name: 'eng-8-export-csv', state: 'working' };
  const entry = (state) => ({ name: 'eng-9-export-csv', project: null, state, fact: '' });
  for (const [over, ...expected] of [
    [{ others: [pane] }, 'Export csv · PRD-12', 'Export csv · ENG-8'],
    [{ agents: [entry('running')] }, 'Export csv · PRD-12', undefined, 'Export csv · ENG-9'],
    [{ others: [pane], agents: [entry('error')] }, 'Export csv · PRD-12', 'Export csv · ENG-8', 'Export csv · ENG-9'],
    // No list shows an agent of the catalogue whose last run went well.
    [{ agents: [entry('ok')] }, 'Export csv'],
    [{ agents: [entry('none')] }, 'Export csv'],
  ])
    for (const [i, name] of ['t1', 'eng-8-export-csv', 'eng-9-export-csv'].entries())
      if (expected[i]) assert.equal(shortName(name, read(over)), expected[i], name);
  // The project or the rank tells apart two agents of the catalogue that have one name.
  const twice = board();
  twice.desktop.agents = [entry('running'), { ...entry('running'), project: 'web' }];
  assert.equal(shortName('eng-9-export-csv', twice), 'Export csv');
});

test('a reading is searched once, however many agents it names', () => {
  const members = Array.from({ length: 40 }, (_, i) => ({ id: 't' + i, project: 'web', slug: 'prd-' + i + '-export', state: 'working' }));
  let searches = 0;
  const missions = [mission('PRD-9', 'Exports', members)];
  const known = { prs: null, desktop: { get missions() { searches++; return missions; } } };
  for (const { id } of members) assert.match(shortName(id, known), /^Export · PRD-\d+$/);
  assert.ok(searches <= 4, `${searches} searches`);
});

test('the whole name keeps the ticket and every word, for the tooltip', () => {
  const members = [{ id: 't3k9x2m4q', slug: 'prd-9-keep-the-filters-of-the-list-on-return' }];
  const known = board({ missions: [mission('PRD-9', 'Exports', members)] });
  const whole = 'Keep the filters of the list on return · PRD-9';
  for (const name of ['t3k9x2m4q', 'prd-9-keep-the-filters-of-the-list-on-return', 'web/prd-9-keep-the-filters-of-the-list-on-return'])
    assert.equal(wholeName(name, known), whole, name);
  // Under the title of a PR, which can be cut, the name that Fleet wrote says its repository and its task.
  const pulls = [pull('o/api', 12, 'feat: keep the filters of the list when the owner comes back')];
  assert.equal(wholeName('api-12-ci', board({ pulls })), 'Keep the filters of the list when the owner comes back · api-12-ci');
  assert.equal(wholeName('api-12-ci', board()), 'api-12-ci');
});

test('the limited preview has no missions, and still names its threads', () => {
  assert.equal(shortName('prd-1234-export-csv', { prs: null }), 'Export csv');
});
