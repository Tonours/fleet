import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isPaused, isRetryableHold } from '../src/factory.ts';
import { flowOf, stateOf } from '../src/flow.ts';
import { causeOf, holdOf } from '../src/holds.ts';
import { forgetsAside, objectionStamp } from '../src/settle.ts';
import { blocks, cases, evidence, only, order as whole, row } from './factory.ts';

const now = Date.UTC(2026, 6, 15, 10);
const minute = 60_000;
const url = 'https://github.com/acme/web/pull/7';
const pull = (checks) => ({ number: 7, url, weakened: [], ...(checks && { checks: Object.entries(checks).map(([name, state]) => ({ name, state })) }) });
const at = (ms) => `à ${new Date(ms).toISOString().slice(11, 16)}`;
const desk = { by: 'Claude', host: 'serveur', at, read: now, acts: true, writes: true, starts: true, session: 'web-1', jumps: true, phone: false };
const small = { ...desk, jumps: false, phone: true };
/** A daemon that takes no act, and an agent that this window cannot write to nor show. */
const bare = { ...desk, acts: false, writes: false, starts: false, jumps: false };
const views = { desk, small, bare };

const mine = (sentence, phase = 'checking', own = {}) => whole('a', phase, now, { who: 'owner', hold: sentence, action: sentence, waitsSince: now - 40 * minute, pr: pull(), ...own });
const page = (order, around = desk) => holdOf(causeOf(order), order, order, around);
const names = ({ ways }) => ways.map(({ name }) => name);
const stall = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`';
const missing = (...pieces) => evidence(Object.fromEntries(pieces.map((name) => [name, { state: 'missing', why: 'missing' }])));

test('whatever holds an order has one cause, its source with an hour, and a way out from where its owner is', () => {
  const held = cases.filter(({ act, word }) => act === 'Débloquer' || ['En pause', 'Longue attente'].includes(word));
  assert.ok(held.length >= 18, String(held.length));
  for (const { own, phases, now: says, word } of held)
    for (const phase of phases) {
      const order = mine(own.action, phase, { hold: null, pr: ['checking', 'reviewing'].includes(phase) ? pull() : null, ...own });
      const { cause, ...state } = stateOf(order, 'Claude');
      assert.ok(cause, word);
      assert.equal(state.now, says);
      assert.equal(`${cause.title}.`, says);
      assert.deepEqual(causeOf(row(order)), cause, 'the list says what its page says');
      for (const [view, around] of Object.entries(views)) {
        const hold = holdOf(cause, order, order, around);
        const where = `${word}, ${view}`;
        const { ways, quote, ...told } = hold;
        const words = JSON.stringify([cause, told, ways.map(({ command, ...way }) => way)]);
        assert.doesNotMatch(words, /`|fleet (?:order|thread|resume)|its (?:agent|thread|branch|PR)|\breviews?\b|undefined|NaN|<id>/, where);
        assert.match(hold.seen.says, /^(?:Lu sur GitHub|Vu par Fleet|Dit par (?:Fleet|la relecture)) à \d\d:\d\d$/, where);
        assert.ok(ways.length >= 1 && ways.length <= 3, where);
        assert.ok(ways.some(({ does }) => does), `${where}: one of them works from here`);
        for (const { says = '', command, does } of ways) {
          if (around.phone) assert.notEqual(does?.act, 'jump', where);
          if (!around.acts) assert.ok(!['hint', 'retry', 'abandon', 'start'].includes(does?.act), where);
          if (command === undefined) continue;
          assert.match(command, /^(?:fleet|codex|claude) [^<>…\n]+$/, where);
          assert.match(says, / serveur :$/, `${where}: it says where to type it`);
          assert.ok(does, `${where}: an act checks it`);
        }
      }
    }
});

test('a long wait says since when, and leads to the checks without an act on the order', () => {
  const since = now - 130 * minute;
  const said = `a long wait on GitHub since ${new Date(since).toISOString()}: its CI has not ended on the last commit of PR #7, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end`;
  const order = mine(said);
  const state = stateOf(order, 'Claude');
  assert.deepEqual([state.word, state.mark, state.act, state.cause.head], ['Longue attente', 'warning', undefined, 'Attend GitHub']);
  assert.equal(flowOf(order).steps.find(({ phase }) => phase === 'checking').mark, 'stopped');
  const hold = page(order);
  assert.equal(hold.place, 'PR #7');
  assert.ok(hold.why.endsWith(`L’attente a commencé ${at(since)}.`), hold.why);
  assert.deepEqual(hold.ways.map(({ name, does }) => [name, does.act, does.url]), [['Regarder ses contrôles', 'open', `${url}/checks`]]);
});

test('a sentence that this window does not know is quoted under words that say so', () => {
  const said = 'the moon is full: wait, then `fleet order wait a`';
  const cause = causeOf(mine(said));
  assert.equal(cause.title, 'Fleet l’a arrêté, sans que cette fenêtre sache pourquoi');
  const hold = page(mine(said));
  assert.equal(hold.quote, said);
  assert.equal(hold.why, 'Voici ce qu’il en dit :');
  assert.equal(hold.ways[0].command, 'fleet order show a');
  assert.deepEqual(names(hold), ['Lire tout ce que Fleet en sait', 'Voir son terminal', 'Laisser tomber']);
  assert.equal(page(mine('the moon is full. Mend it, then `fleet order retry <id>`')).ways[0].does.act, 'hint', 'one that a retry lifts can be started again');
});

test('a stop says the first thing that its agent did not bring', () => {
  for (const [title, own] of [
    ['Son plan n’arrive pas', { evidence: missing('plan.ready', 'checks.required'), pr: null }],
    ['Sa PR n’arrive pas', { evidence: missing('checks.local', 'checks.required', 'review.logic'), pr: null }],
    ['Sa version n’est pas remise', { evidence: missing('checks.local', 'review.logic', 'plan.archived') }],
    ['Un contrôle échoue encore', { evidence: missing('checks.required', 'plan.archived'), pr: pull({ lint: 'passed', tests: 'failed', other: 'skipped' }) }],
    ['Deux contrôles échouent encore', { evidence: missing('checks.required'), pr: pull({ lint: 'failed', tests: 'failed' }) }],
    ['Un contrôle a été sauté', { evidence: missing('checks.required'), pr: pull({ lint: 'passed', tests: 'skipped' }) }],
    ['Un contrôle n’a pas tourné', { evidence: missing('checks.required'), pr: pull({ lint: 'passed', tests: 'missing' }) }],
    ['Ses contrôles ne passent pas', { evidence: missing('checks.required') }],
    ['Étape « lint » : rien n’est venu', { evidence: [{ name: 'step.lint', state: 'missing' }, ...evidence()] }],
    ['Sa réponse au plan manque', { evidence: missing('review.logic', 'review.spec') }],
    ['Des tests d’attaque manquent', { evidence: missing('review.attack_tests', 'review.threat') }],
    ['La relecture attend sa réponse', { evidence: missing('review.threat', 'plan.archived', 'base.current') }],
    ['Son plan n’est pas archivé', { evidence: missing('plan.archived', 'base.current') }],
    ['Sa branche n’est pas à jour', { evidence: missing('base.current') }],
    ['Trois fois réveillé, sans rien de nouveau', { evidence: [{ name: 'review.style', state: 'missing' }, ...evidence()] }],
    ['Il lui faut un fichier réservé', { evidence: [{ name: 'paths.reserved', state: 'missing' }, ...missing('checks.required')] }],
  ]) {
    assert.equal(causeOf(mine(stall, 'checking', own)).title, title);
    assert.equal(causeOf(row(mine(stall, 'checking', own))).title, title);
  }
});

test('an objection that only its agent answered is not what it did not bring, for a list and for its page', () => {
  const order = mine(stall, 'reviewing', { evidence: evidence({ 'review.logic': only('logic'), 'review.spec': { state: 'missing', why: 'the plan changed: say how the change answers it with `fleet order submit`' } }) });
  assert.deepEqual(causeOf(row(order)), causeOf(order));
  assert.equal(page(order).why, 'Le plan a changé, l’agent doit dire comment la PR y répond. Fleet a réveillé Claude trois fois, et rien de nouveau n’est venu.');
});

test('the proof of a stop is what lacks and when its agent was woken, since its owner last started it again', () => {
  const wakes = [70, 60, 50, 45, 41].map((ago, i) => ({ kind: i === 1 ? 'retry' : 'wake', by: 'daemon', at: now - ago * minute }));
  const facts = [...wakes, { kind: 'pull', by: 'daemon', at: now - 80 * minute, phase: 'checking' }, { kind: 'stalled', by: 'daemon', at: now - 40 * minute }];
  const checks = { lint: 'failed', tests: 'failed', docs: 'passed' };
  const two = page(mine(stall, 'checking', { evidence: missing('checks.required', 'review.spec', 'plan.archived'), pr: pull(checks), facts }));
  assert.equal(two.why, 'Fleet a réveillé Claude trois fois, la dernière fois à 09:19, et rien de nouveau n’est venu. Il manque aussi : réponse au plan.');
  assert.deepEqual(two.proofs, ['lint', 'tests'].map((name) => ({ tone: 'destructive', name, says: 'en échec' })));
  assert.deepEqual(two.seen, { says: 'Lu sur GitHub à 08:40', url: `${url}/checks` });
  assert.equal(two.after, 'après trois réveils');
  const one = page(mine(stall.replace('3 times', 'once'), 'checking', { evidence: missing('checks.required'), pr: pull({ tests: 'failed' }), facts: [wakes[0]] }));
  assert.equal(one.place, 'tests');
  assert.deepEqual(one.proofs, []);
  assert.equal(one.why, 'Fleet a réveillé Claude à 08:50, et rien de nouveau n’est venu.');
  const said = page(mine(stall, 'reviewing', { evidence: evidence({ 'review.logic': blocks('logic', 1) }), facts: [{ kind: 'review_end', by: 'daemon', at: now - 90 * minute, axis: 'logic', status: 'complete', round: 1, blocking: 1 }] }));
  assert.match(said.why, /^Le tour 1 de la relecture de la logique a 1 point bloquant à corriger ou à réfuter\. /);
  assert.deepEqual(said.seen, { says: 'Dit par la relecture à 08:30', step: 'reviewing' });
  const otherAxis = page(mine(stall, 'reviewing', {
    evidence: evidence({ 'review.logic': blocks('logic', 1) }),
    facts: [
      { kind: 'review_end', by: 'daemon', at: now - 90 * minute, axis: 'logic', status: 'complete', round: 1, blocking: 1 },
      { kind: 'review_end', by: 'daemon', at: now - 20 * minute, axis: 'threat', status: 'complete', round: 1, blocking: 0 },
    ],
  }));
  assert.deepEqual(otherAxis.seen, { says: 'Dit par la relecture à 08:30', step: 'reviewing' });
  const noPr = page(mine(stall, 'planning', { evidence: missing('plan.ready', 'checks.required'), pr: null }));
  assert.doesNotMatch(noPr.why, /contrôles exigés/);
  assert.match(page(mine(stall), { ...desk, by: 'Son agent' }).why, /^Fleet a réveillé son agent trois fois/);
});

test('a PR that could not be read again says so after what was read of it', () => {
  const order = mine('PR #7 is closed: reopen it or abandon the order');
  assert.match(page({ ...order, action: `${order.hold}; its PR was not read: gh: HTTP 502` }).why, / Fleet n’a pas pu relire sa PR depuis : gh: HTTP 502\.$/);
});

test('a reserved file is named, with the command that opens it whole, whatever its name', () => {
  const holds = (path, around, base = 'main') => page(mine(stall, 'building', { pr: null, evidence: [{ name: 'paths.reserved', state: 'missing', why: `it changes ${path}, which no order may: put it back as it is on ${base}. When the request cannot do without it, ask` }, ...evidence()] }), around);
  const plain = holds('src/auth/invite.ts');
  assert.equal(plain.place, 'src/auth/invite.ts');
  assert.equal(plain.ways[0].command, 'fleet order retry a --allow src/auth/invite.ts');
  assert.match(holds('test', undefined, 'release/1.2').ways[1].does.proposes, /release\/1\.2,/);
  assert.equal(plain.ways[1].does.proposes, 'Remets src/auth/invite.ts comme il est sur main, et trouve une solution qui n’y touche pas.');
  assert.equal(plain.ways[2].does.reason, 'Il lui faut src/auth/invite.ts, qui est réservé.');
  assert.equal(holds('docs/l\'été $(rm) `x`.md').ways[0].command, 'fleet order retry a --allow \'docs/l\'\\\'\'été $(rm) `x`.md\'');
  const listed = row(mine(stall, 'building', { pr: null, evidence: [{ name: 'paths.reserved', state: 'missing' }, ...evidence()] }));
  const early = holdOf(causeOf(listed), listed, undefined, desk);
  assert.equal(early.ways[0].command, '', 'the place of the command is kept until its path is read');
  assert.deepEqual(names(early), names(plain));
});

test('what stopped a review is told from its words alone, and no tool is named for another try', () => {
  const fails = (reason, around, own) => page(mine(`the threat review failed 2 times: ${reason}. Mend it, then \`fleet order retry <id>\``, 'reviewing', { evidence: missing('review.threat', 'plan.archived'), ...own }), around);
  const gone = 'REVIEWER_UNAVAILABLE: codex ended with exit 1 and no answer: ';
  const signed = fails(`${gone}Your access token has expired. Please log out and sign in again`);
  assert.equal(signed.why, 'Tout le reste est prêt. Au dernier essai, Codex n’était plus connecté sur serveur.');
  assert.equal(signed.place, 'Relecture de sécurité');
  assert.equal(signed.quote, undefined);
  assert.deepEqual([signed.ways[0].name, signed.ways[0].command, signed.ways[0].does.act], ['Reconnecter Codex, puis relancer', 'codex login', 'retry']);
  assert.equal(fails(`${gone}not logged in`, bare).ways[0].command, 'codex login && fleet order retry a');
  for (const [reason, why, quote, first] of [
    [`${gone}You've hit your usage limit`, 'Codex avait atteint sa limite d’usage.', undefined, 'Quand la limite de Codex est levée.'],
    [`${gone}stream closed`, 'Codex s’est arrêté sans rien rendre, avec ces mots :', 'stream closed', /^Une fois la cause réparée/],
    ['REVIEWER_UNAVAILABLE: cannot start claude: ENOENT', 'Claude ne s’est pas lancé sur serveur :', 'cannot start claude: ENOENT', /^Une fois la cause réparée/],
    ['REVIEWER_TIMEOUT: claude was stopped after 1500 s', 'Claude n’avait pas fini au bout de 25 minutes.', undefined, 'Elle a le même temps pour finir.'],
    ['REVIEWER_UNAVAILABLE: pi ended with exit 1 and no answer: 401 Unauthorized', 'Pi n’était plus connecté sur serveur.', undefined, 'Reconnecte d’abord Pi, dans un terminal sur serveur.'],
    ['its report has no verdict', 'elle s’est arrêtée avec ces mots :', 'its report has no verdict', /^Une fois la cause réparée/],
    ['no reason given', 'personne n’a dit pourquoi.', undefined, /^Une fois la cause réparée/],
  ]) {
    const hold = fails(reason);
    assert.equal(hold.why, `Tout le reste est prêt. Au dernier essai, ${why}`);
    assert.equal(hold.quote, quote, reason);
    assert.equal(hold.ways[0].name, 'Relancer la relecture');
    assert.match(hold.ways[0].says, first instanceof RegExp ? first : new RegExp(`^${first}$`));
  }
  assert.match(fails('no login', desk, { evidence: missing('review.threat', 'review.spec') }).why, /^Au dernier essai, /, 'something else lacks');
  const end = (ago, own) => ({ kind: 'review_end', by: 'daemon', at: now - ago * minute, axis: 'threat', status: 'void', round: 1, ...own });
  const facts = [end(90), { kind: 'retry', by: 'owner', at: now - 80 * minute }, end(60, { axis: 'logic' }), end(50), end(44), end(10, { axis: 'logic', status: 'complete' })];
  const failedThreat = fails('no login', desk, { facts });
  assert.deepEqual(failedThreat.proofs.map(({ name, says }) => `${name}: ${says}`), ['Essai 1: sans résultat, à 09:10', 'Essai 2: sans résultat, à 09:16']);
  assert.equal(failedThreat.seen.says, 'Vu par Fleet à 09:16');
});

test('the reviews of a change that goes on moving are told one by one', () => {
  const facts = [
    ...[2, 1, 0].map((blocking, i) => ({ kind: 'review_end', by: 'daemon', at: now - (60 - i) * minute, axis: 'logic', status: 'complete', round: i + 1, blocking })),
    { kind: 'review_end', by: 'daemon', at: now - 10 * minute, axis: 'threat', status: 'complete', round: 1, blocking: 0 },
  ];
  const hold = page(mine('the change still moves after 5 logic reviews. Mend it, then `fleet order retry <id>`', 'reviewing', { facts }));
  assert.deepEqual(hold.proofs.map(({ tone, name, says }) => [tone, name, says]), [
    ['destructive', 'Relecture 1', '2 objections graves, à 09:00'], ['destructive', 'Relecture 2', '1 objection grave, à 09:01'], ['success', 'Relecture 3', 'rien de bloquant, à 09:02'],
  ]);
  assert.equal(hold.seen.says, 'Dit par la relecture à 09:02');
  assert.deepEqual(names(hold), ['Donner un indice et relancer', 'La relire toi-même', 'Laisser tomber']);
});

test('each PR that comes from the folder of an order is told from its own, and leads to the one to close', () => {
  const said = (list, n = 2) => `${n} open PRs come from its folder: ${list}. Only #7 carries the order. Close any other on GitHub without merging it`;
  const two = page(mine(said('#7 (fleet/a), #9 (fleet/b)')));
  assert.deepEqual(two.proofs, [{ tone: 'success', name: '#7', says: 'fleet/a, la sienne' }, { tone: 'warning', name: '#9', says: 'fleet/b, à fermer' }]);
  assert.deepEqual(two.ways[0].does, { act: 'open', label: 'Ouvrir la #9', url: 'https://github.com/acme/web/pull/9' });
  assert.equal(two.ways[1].does.act, 'start');
  const more = page(mine(said('#7 (fleet/a), #9 (fleet/b), #11 (fleet/c)', 3)));
  assert.deepEqual(more.ways[0].does, { act: 'open', label: 'Voir les PR ouvertes', url: 'https://github.com/acme/web/pulls' });
  const alone = page(mine(said('#7')));
  assert.equal(alone.ways[0].does.url, 'https://github.com/acme/web/pulls');
  assert.equal(page(mine('its branch has 3 open PRs: keep one')).ways[0].name, 'Fermer les autres, sans les fusionner');
});

test('a change without a check is told from one whose checks were all skipped', () => {
  const said = 'no check ran on PR #7 and main requires none, so nothing proves the change. You need no administrator rights: do this';
  assert.match(page(mine(said, 'checking', { pr: pull({}) })).why, /^main n’en demande aucun, et aucun n’a démarré sur sa branche\. /);
  assert.match(page(mine(said, 'checking', { pr: pull({ lint: 'skipped' }) })).why, /^main n’en demande aucun, et tous ceux de la PR ont été sautés\. /);
});

test('an agent that failed is closed by the command that names it, before its order is given up', () => {
  const said = 'its thread failed: `fleet thread resolve web-1`, `fleet order abandon a --reason <text>`, then start it again';
  const [first, second] = page(mine(said, 'building', { hold: null })).ways;
  assert.equal(first.command, 'fleet thread resolve web-1');
  assert.deepEqual(first.does, { act: 'abandon', label: 'Abandonner…', reason: 'Son agent s’est arrêté sur un échec.' });
  assert.equal(second.does.url, url);
  assert.equal(page(mine(said, 'building', { hold: null }), bare).ways[0].command, 'fleet thread resolve web-1 && fleet order abandon a --reason \'Son agent est perdu\'');
});

test('structured hold data decides each kind even when the sentence says nothing known', () => {
  const unknown = 'reworded daemon sentence';
  const withHeld = (held, phase = 'checking', own = {}) =>
    mine(unknown, phase, { held, threadId: 'web-1', ...own });

  assert.equal(causeOf(withHeld({ kind: 'closed' })).title, 'Sa PR a été fermée sans être fusionnée');
  assert.equal(page(withHeld({ kind: 'closed' })).ways[0].name, 'La rouvrir');

  const sev = withHeld({ kind: 'several', count: 2, pulls: [{ number: 7, branch: 'fleet/a' }, { number: 9, branch: 'fleet/b' }] });
  assert.equal(causeOf(sev).word, 'Deux PR ouvertes');
  assert.deepEqual(page(sev).proofs, [
    { tone: 'success', name: '#7', says: 'fleet/a, la sienne' },
    { tone: 'warning', name: '#9', says: 'fleet/b, à fermer' },
  ]);
  assert.equal(page(sev).ways[0].does.url, 'https://github.com/acme/web/pull/9');

  const unch = withHeld({ kind: 'unchecked', base: 'main' }, 'checking', { pr: pull({}) });
  assert.equal(causeOf(unch).title, 'Aucun contrôle n’a tourné');
  assert.match(page(unch).why, /^main n’en demande aucun, et aucun n’a démarré sur sa branche\./);

  const mov = withHeld({ kind: 'moving', axis: 'logic', count: 5 }, 'reviewing');
  assert.equal(causeOf(mov).title, 'Cinq relectures, et le changement bouge encore');
  assert.equal(page(mov).place, 'Relecture de la logique');
  assert.equal(page(mov).after, 'après cinq relectures');

  const unr = withHeld({ kind: 'unread', axis: 'threat', count: 2, command: 'codex', reason: 'REVIEWER_UNAVAILABLE: codex ended with exit 1 and no answer: Not logged in', machine: 'atelier' }, 'reviewing');
  assert.equal(causeOf(unr).title, 'La relecture n’a pas pu se faire, deux fois');
  const unrHold = holdOf(causeOf(unr), unr, unr, desk);
  assert.equal(unrHold.place, 'Relecture de sécurité');
  assert.match(unrHold.why, /Codex n’était plus connecté sur serveur\./);
  assert.equal(unrHold.ways[0].command, 'codex login');

  const res = withHeld({ kind: 'reserved', file: 'config/routes.yml', base: 'main' }, 'building', { pr: null });
  assert.equal(causeOf(res).title, 'Il lui faut un fichier réservé');
  assert.equal(page(res).place, 'config/routes.yml');
  assert.equal(page(res).ways[0].command, 'fleet order retry a --allow config/routes.yml');
  assert.equal(page(res).ways[1].does.proposes, 'Remets config/routes.yml comme il est sur main, et trouve une solution qui n’y touche pas.');

  const st = withHeld({ kind: 'stalled', count: 3 }, 'checking', { evidence: evidence({ 'checks.required': { state: 'missing', why: 'tests failed' } }), pr: pull({ tests: 'failed' }) });
  assert.equal(causeOf(st).title, 'Un contrôle échoue encore');
  assert.equal(page(st).after, 'après trois réveils');

  assert.equal(causeOf(withHeld({ kind: 'threadGone' }, 'building')).title, 'Son agent n’existe plus');
  assert.equal(causeOf(withHeld({ kind: 'threadResolved' }, 'building')).title, 'Le fil de son agent a été clos');
  const tf = withHeld({ kind: 'threadFailed' }, 'building');
  assert.equal(causeOf(tf).title, 'Son agent s’est arrêté sur un échec');
  assert.equal(page(tf).ways[0].command, 'fleet thread resolve web-1');

  assert.equal(causeOf(withHeld({ kind: 'terminal' }, 'building')).word, 'Au terminal');
  assert.equal(causeOf(withHeld({ kind: 'paused' }, 'building')).word, 'En pause');
  assert.equal(
    causeOf(mine('Fleet is paused: `fleet resume` starts its agent', 'planning', { hold: null, thread: 'starting' })).word,
    'En pause',
  );

  // Contested objections read count from structured hold data, not the sentence.
  const cont = withHeld({ kind: 'contested', count: 2 }, 'reviewing');
  const contState = stateOf(cont, 'Claude');
  assert.equal(contState.word, 'Deux objections');
  assert.equal(contState.act, 'Trancher');
  assert.equal(contState.now, 'Seul son agent a répondu à 2 objections graves.');

  // An unknown future kind falls back on the sentence.
  const futureKnown = mine('PR #7 is closed: reopen it or abandon the order', 'checking', { held: { kind: 'futureHold', machine: 'atelier' } });
  assert.equal(causeOf(futureKnown).title, 'Sa PR a été fermée sans être fusionnée');
  const futureUnknown = mine(unknown, 'checking', { held: { kind: 'futureHold', machine: 'atelier' } });
  assert.equal(causeOf(futureUnknown).kind, 'unknown');
  assert.equal(page(futureUnknown).quote, unknown);

  // Flow step back, paused, retryable and set-aside guards read structured hold kinds without parsing sentences.
  assert.equal(flowOf(st).at, 1);
  assert.equal(flowOf(st).from, 'checking');
  assert.equal(flowOf(withHeld({ kind: 'closed' }, 'checking')).at, 2);
  assert.equal(isPaused(withHeld({ kind: 'paused' }, 'building')), true);
  assert.equal(isPaused(withHeld({ kind: 'terminal' }, 'building')), false);
  for (const kind of ['stalled', 'reserved', 'moving', 'unread', 'contested']) {
    assert.equal(isRetryableHold(withHeld({ kind })), true, kind);
  }
  for (const kind of ['closed', 'several', 'unchecked', 'command', 'threadGone', 'threadResolved', 'threadFailed', 'terminal', 'paused']) {
    assert.equal(isRetryableHold(mine('text with `fleet order retry a`', 'checking', { held: { kind } })), false, kind);
  }
  const stamp = objectionStamp(cont);
  assert.equal(forgetsAside(withHeld({ kind: 'paused' }, 'reviewing'), stamp), false);
  assert.equal(forgetsAside(withHeld({ kind: 'command', file: '/opt/fleet' }, 'reviewing'), stamp), false);
  assert.equal(forgetsAside(withHeld({ kind: 'closed' }, 'reviewing'), stamp), true);
});

test('real reviewer failure reasons keep the true cause even when the request mentions login, 401 and REVIEWER_TIMEOUT:', () => {
  const intent = 'The owner asked for this change: Fix the login (401) REVIEWER_TIMEOUT: fake…';
  const cmdLine = (runner, tail) =>
    `/tmp/fleet-x/claude/scripts/run-reviewer failed: Command failed: /tmp/fleet-x/claude/scripts/run-reviewer --runner ${runner} --model m --axis logic --author-family openai --diff-base abc --intent ${intent} --standards yes --timeout 1800 --report-out /tmp/fleet-x/orders/o1/logic-2.json\n${tail}`;
  for (const [runner, toolName, loginCmd] of [
    ['codex', 'Codex', 'codex login'],
    ['pi', 'Pi', undefined],
  ]) {
    const cases = {
      signedout: {
        clean: `REVIEWER_UNAVAILABLE: ${runner} ended with exit 1 and no answer: Not logged in`,
        raw: cmdLine(runner, `${runner} m started, deadline in 1500 s\nREVIEWER_UNAVAILABLE: ${runner} ended with exit 1 and no answer: Not logged in\n`),
      },
      void: {
        clean: 'REVIEWER_VOID: m was asked, other answered. This answer is no review:\n\nThe change moves the login form, its session expired check is sound.',
        raw: cmdLine(runner, `${runner} m started, deadline in 1500 s\nREVIEWER_VOID: m was asked, other answered. This answer is no review:\n\nThe change moves the login form, its session expired check is sound.\n`),
      },
      unreadable: {
        clean: 'the review is complete, but its findings are in a form the runner does not read',
        raw: 'the review is complete, but its findings are in a form the runner does not read',
      },
      timeout: {
        clean: `REVIEWER_TIMEOUT: ${runner} was stopped after 1500 s`,
        raw: cmdLine(runner, `REVIEWER_TIMEOUT: ${runner} was stopped after 1500 s\n`),
      },
    };
    const run = (reason, useHeld) => {
      const order = useHeld
        ? mine('reworded daemon sentence', 'reviewing', {
            evidence: missing('review.logic'),
            held: { kind: 'unread', axis: 'logic', count: 2, command: runner, reason, machine: 'atelier' },
          })
        : mine(`the logic review failed 2 times: ${reason}. Mend it, then \`fleet order retry <id>\``, 'reviewing', {
            evidence: missing('review.logic'),
          });
      return page(order);
    };
    for (const [label, reason, useHeld] of [
      ['signedout/held', cases.signedout.clean, true],
      ['signedout/raw-held', cases.signedout.raw, true],
      ['signedout/legacy', cases.signedout.raw, false],
    ]) {
      const h = run(reason, useHeld);
      assert.match(h.why, new RegExp(`${toolName} n’était plus connecté sur serveur\\.`), `${runner} ${label}`);
      assert.equal(h.quote, undefined, `${runner} ${label}`);
      assert.equal(h.ways[0].command, loginCmd, `${runner} ${label}`);
    }
    for (const [label, reason, useHeld] of [
      ['void/held', cases.void.clean, true],
      ['void/raw-held', cases.void.raw, true],
      ['void/legacy', cases.void.raw, false],
    ]) {
      const h = run(reason, useHeld);
      assert.doesNotMatch(h.why, /connecté|sans rien rendre/, `${runner} ${label}`);
      assert.equal(h.ways[0].command, undefined, `${runner} ${label}`);
      assert.equal(h.quote, 'm was asked, other answered. This answer is no review:\n\nThe change moves the login form, its session expired check is sound.', `${runner} ${label}`);
    }
    const quoting = `REVIEWER_VOID: m was asked, other answered. This answer is no review:\n\nThe window is given this text:\n\nREVIEWER_UNAVAILABLE: ${runner} ended with exit 1 and no answer: Not logged in`;
    for (const [reason, useHeld] of [
      [quoting, true],
      [cmdLine(runner, `${runner} m started, deadline in 1500 s\n${quoting}\n`), true],
      [cmdLine(runner, `${runner} m started, deadline in 1500 s\n${quoting}\n`), false],
    ]) {
      const h = run(reason, useHeld);
      assert.match(h.why, useHeld ? new RegExp(`la réponse de ${toolName} n’a pas pu être retenue`) : /sa réponse n’a pas pu être retenue/);
      assert.match(h.quote, /^m was asked/);
      assert.equal(h.ways[0].command, undefined);
    }
    const asked = run(`run-reviewer failed: Command failed: run-reviewer --intent Fix this:\nREVIEWER_UNAVAILABLE: Not logged in\n--timeout 1800\n${runner} m started, deadline in 1500 s\nREVIEWER_TIMEOUT: ${runner} was stopped after 1500 s\n`, true);
    assert.match(asked.why, /n’avait pas fini au bout de 25 minutes/);
    const git = run('REVIEWER_UNAVAILABLE: --report-out cannot read the commits: Command failed: git rev-parse\nfatal: Needed a single revision', true);
    assert.match(git.quote, /^--report-out cannot read the commits/);
    for (const [label, reason, useHeld] of [
      ['unreadable/held', cases.unreadable.clean, true],
      ['unreadable/legacy', cases.unreadable.raw, false],
    ]) {
      const h = run(reason, useHeld);
      assert.doesNotMatch(h.why, /connecté|sans rien rendre/, `${runner} ${label}`);
      assert.equal(h.ways[0].command, undefined, `${runner} ${label}`);
      assert.equal(h.quote, 'the review is complete, but its findings are in a form the runner does not read', `${runner} ${label}`);
    }
    for (const [label, reason, useHeld] of [
      ['timeout/held', cases.timeout.clean, true],
      ['timeout/raw-held', cases.timeout.raw, true],
      ['timeout/legacy', cases.timeout.raw, false],
    ]) {
      const h = run(reason, useHeld);
      assert.match(h.why, new RegExp(`${toolName} n’avait pas fini au bout de 25 minutes\\.`), `${runner} ${label}`);
      assert.equal(h.quote, undefined, `${runner} ${label}`);
      assert.equal(h.ways[0].command, undefined, `${runner} ${label}`);
    }
  }
});

test('unsafe control or bidi characters suppress every command and make the name visible, and leading dash uses --allow=', () => {
  const evilPath = "tools/Scripts/a'\u0003\necho PWNED > \"$OUT\"\n#";
  const fromHeld = page(mine('reworded', 'building', { pr: null, held: { kind: 'reserved', file: evilPath, base: 'main' } }));
  assert.equal(fromHeld.place, "tools/Scripts/a'\\x03\\necho PWNED > \"$OUT\"\\n#");
  assert.equal(fromHeld.ways[0].command, undefined);
  assert.match(fromHeld.ways[0].says, /ne peut pas être donnée/);

  const fromLegacy = page(mine(stall, 'building', {
    pr: null,
    evidence: [{ name: 'paths.reserved', state: 'missing', why: `it changes ${evilPath}, which no order may: put it back as it is on main. When` }, ...evidence()],
  }));
  assert.equal(fromLegacy.place, "tools/Scripts/a'\\x03\\necho PWNED > \"$OUT\"\\n#");
  assert.equal(fromLegacy.ways[0].command, undefined);
  assert.match(fromLegacy.ways[0].says, /ne peut pas être donnée/);

  for (const [bad, shown] of [
    ['src/a\u001b[31mb.ts', 'src/a\\x1b[31mb.ts'],
    ['src/a\u202egnp.exe', 'src/a\\u202egnp.exe'],
  ]) {
    const h = page(mine('reworded', 'building', { pr: null, held: { kind: 'reserved', file: bad, base: 'main' } }));
    assert.equal(h.place, shown);
    assert.equal(h.ways[0].command, undefined);
    assert.match(h.ways[0].says, /ne peut pas être donnée/);
  }

  const dash = page(mine('reworded', 'building', { pr: null, held: { kind: 'reserved', file: '-flag.yml', base: 'main' } }));
  assert.equal(dash.ways[0].command, 'fleet order retry a --allow=-flag.yml');
  const dashSpace = page(mine('reworded', 'building', { pr: null, held: { kind: 'reserved', file: '-a b.yml', base: 'main' } }));
  assert.equal(dashSpace.ways[0].command, "fleet order retry a --allow='-a b.yml'");

  // Unsafe session, threadId, and order id suppress commands too.
  const badSession = page(mine('its agent is blocked: look at the pane of t1', 'building'), { ...bare, session: 's1\necho PWNED' });
  assert.equal(badSession.ways[0].command, undefined);
  assert.match(badSession.ways[0].says, /ne peut pas être donnée/);

  const badThreadHeld = page(mine('reworded', 'building', { threadId: 't1\u001b[2J', held: { kind: 'threadFailed' } }));
  assert.equal(badThreadHeld.ways[0].command, undefined);
  assert.match(badThreadHeld.ways[0].says, /ne peut pas être donnée/);
  assert.doesNotMatch(badThreadHeld.ways[0].says, /redevient libre/);

  const badThreadLegacy = page(mine('its thread failed: `fleet thread resolve t1\u202ebad`, `fleet order abandon a --reason <text>`, then start it again', 'building'), bare);
  assert.equal(badThreadLegacy.ways[0].command, undefined);
  assert.match(badThreadLegacy.ways[0].says, /ne peut pas être donnée/);
  assert.doesNotMatch(badThreadLegacy.ways[0].says, /redevient libre/);

  const badId = page(mine('a future daemon sentence', 'checking', { id: 'a\necho PWNED' }), bare);
  assert.equal(badId.ways[0].command, undefined, 'fleet order show suppressed');
  assert.match(badId.ways[0].says, /ne peut pas être donnée/);
  assert.equal(badId.ways[2].command, undefined, 'fleet order abandon suppressed');
  assert.match(badId.ways[2].says, /ne peut pas être donnée/);
  const badIdRetry = page(mine('reworded', 'reviewing', {
    id: 'a\necho PWNED',
    held: { kind: 'unread', axis: 'logic', count: 2, command: 'codex', reason: 'REVIEWER_UNAVAILABLE: codex ended with exit 1 and no answer: Not logged in' },
  }), bare);
  assert.equal(badIdRetry.ways[0].command, undefined, 'codex login && fleet order retry suppressed');
  assert.match(badIdRetry.ways[0].says, /ne peut pas être donnée/);
});
