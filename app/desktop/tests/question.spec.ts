import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Detail, Prompt } from '../src/decisions';
import { cause, day, every, morning, name, now, place, rule, type Ask } from './beside';
import { finger, pocket } from './phone';
import { entries } from './queue';
import { appWindow, awake, call, clear, faint, poll, precision, raw, shapes, tinted, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1440, height: 900 } });

type Rig = Awaited<ReturnType<typeof day>>;

const card = (page: Page) => page.locator('[data-part=ask-decision]');
const asked = (page: Page) => card(page).getByRole('heading', { level: 2 });
const answers = (page: Page) => card(page).getByRole('radio');
const picked = (page: Page) => card(page).getByRole('radio', { checked: true });
const other = (page: Page) => card(page).getByRole('button', { name: /^Autre réponse/ });
const box = (page: Page) => card(page).getByRole('textbox');
/** The button that answers. */
const act = (page: Page) => card(page).locator('[data-part=request-acts]').getByRole('button').first();
/** What has become of the question. */
const told = (page: Page) => card(page).locator('[data-part=request-news]');
/** The question again, in the line of the button. */
const line = (page: Page) => card(page).locator('[data-part=asked-again]');
const top = async (part: Locator) => Math.round((await part.boundingBox())!.y);
const sent = ({ chat }: Rig) =>
  chat.decisions.calls.map(({ id, answers: [{ keys, text }] }) => ({ id, keys, ...(text && { text }) }));

const first = 'On corrige la cause de la panne, ou on retire le test ?';
const last = 'On met les filtres au-dessus de la liste, ou à gauche ?';
/** The button that names it has no room for the whole of it. */
const long = 'Corriger la cause de la panne, puis relancer la vérification complète';
const asks = (...all: Ask[]) => ({ ...morning(), asks: all.map((ask, i) => ({ ...ask, minutes: 45 - i })) });

/** What the daemon has of one question from now on. It refuses an answer to what it was. */
function becomes({ chat: { decisions } }: Rig, id: string, how: (question: Prompt, detail: Detail) => void) {
  const { handle } = decisions;
  decisions.handle = (q) => {
    const reply = handle(q.answer?.id === id ? { decision: { epoch: 'test', id } } : q);
    if (typeof reply !== 'object' || !('questions' in reply) || reply.id !== id) return reply;
    const detail = structuredClone(reply);
    detail.revision += '-2';
    how(detail.questions[0], detail);
    if (!q.answer) return detail;
    return q.answer.revision === detail.revision ? handle(q) : { ...detail, state: 'conflict' };
  };
}

/** Holds the move of a question at its start, where a test can read it. */
const still = (page: Page) =>
  page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...how) {
      const move = animate.apply(this, how);
      if (this.matches('[data-part=asking]')) move.pause();
      return move;
    };
  });
const moves = (page: Page) =>
  page.locator('[data-part=asking]').evaluate((el) =>
    el.getAnimations().map(({ effect }) => {
      const [{ opacity, translate }] = (effect as KeyframeEffect).getKeyframes();
      return `from ${translate} and ${opacity} in ${effect!.getTiming().duration} ms`;
    }),
  );

for (const today of [true, false])
  test(`Once a question of ${today ? 'the day' : 'Fleet'} has its answer, the next one rises to its place, and at once for who asked for stillness`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await still(page);
    const rig = await day(page, { ...asks(cause, place, rule), today });
    await expect(asked(page)).toHaveText(first);
    expect(await moves(page), 'the one that the window opens on is there').toEqual([]);
    await answers(page).first().check();
    await act(page).click();
    await expect(asked(page)).toHaveText(last);
    expect(await moves(page)).toEqual(['from 0px 140px and 0.6 in 240 ms']);
    await page.locator('[data-part=asking]').evaluate((el) => el.getAnimations().forEach((move) => move.finish()));

    await page.emulateMedia({ reducedMotion: 'reduce' });
    await awake(page);
    await answers(page).last().check();
    await act(page).click();
    await expect(asked(page)).toHaveText('Droits des invites attend ta décision.');
    expect(await moves(page)).toEqual([]);
    expect(sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }, { id: 'place', keys: ['k1'] }]);
  });

test('The next question has its act under the pointer that has just pressed one, and takes its own height once this one goes', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...asks(cause, place), today: true });
  await answers(page).first().check();
  const before = await top(act(page));
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  await expect(answers(page)).toHaveCount(2);
  await awake(page);
  expect(await top(act(page))).toBe(before);
  await page.mouse.move(2, 2);
  await expect.poll(() => top(act(page))).toBeLessThan(before);
});

test('A question still opens when the window has no storage', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('denied', 'SecurityError');
      },
    });
  });
  await day(page, { ...asks(cause), today: true });
  await expect(asked(page)).toHaveText(first);
});

test('Space on the next send button waits for the question to wake up', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await page.clock.pauseAt(now + 60_000);
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  await page.keyboard.press('2');
  await expect(act(page)).toBeEnabled();
  await act(page).press('Space');
  await expect(answers(page).last()).toBeChecked();
  await page.clock.runFor(400);
  await awake(page);
  await expect(asked(page)).toHaveText(last);
  await act(page).press('Space');
  await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }, { id: 'place', keys: ['k1'] }]);
});

for (const key of ['Enter', 'Space', '2', 'ArrowDown', 'ArrowUp'])
  test(`A control still covered after scrolling ignores ${key}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, asks(cause, place));
    await answers(page).first().check();
    await awake(page);
    const focused = key === 'Enter' || key === 'Space' ? act(page) : answers(page).first();
    await focused.focus();
    await page.addStyleTag({ content: 'body::after { content: ""; position: fixed; inset: 0; z-index: 9999 }' });
    await page.keyboard.press(key);
    await expect(answers(page).first()).toBeChecked();
    await expect(focused).toBeFocused();
    expect(sent(rig)).toEqual([]);
  });

test('A press and an Enter that were for one question do nothing to the next, and its digits answer at once', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await page.clock.pauseAt(now + 60_000);
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  await expect(answers(page)).toHaveCount(2);
  await answers(page).first().click();
  await expect(picked(page)).toHaveCount(0);
  await page.keyboard.press('2');
  await expect(answers(page).last()).toBeChecked();
  await page.clock.runFor(350);
  await answers(page).first().click();
  await expect(answers(page).first()).toBeChecked();
  await page.keyboard.press('Enter');
  expect(sent(rig)).toHaveLength(1);
  await page.clock.runFor(50);
  await awake(page);
  await page.keyboard.press('Enter');
  await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }, { id: 'place', keys: ['k0'] }]);
});

const single = { width: 800, height: 900 };
const narrow = { width: 390, height: 844 };

for (const [where, viewport] of Object.entries({ 'beside its agent': appWindow, 'on one page': single, 'on a phone': narrow }))
  test(`« Réponse remise » comes with the next question once the agent has its answer, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(viewport);
    await day(page, asks(cause, place));
    await answers(page).first().check();
    await expect(card(page)).not.toContainText('Réponse remise');
    await awake(page);
    await act(page).click();
    await expect(asked(page)).toHaveText(last);
    await expect(card(page).getByText('Réponse remise')).toBeInViewport({ ratio: 1 });
    await expect(page.getByText('C’est transmis à Reparer la ci.'), 'it is told once').toHaveCount(0);
  });

for (const [where, viewport, today] of [['in Fleet', single], ['on a phone', narrow], ['on the day', single, true]] as const)
  test(`An answer that waits for its agent is told in a sentence, which keeps its place once it is handed over, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(viewport);
    const rig = await day(page, { ...asks(cause, place), today });
    const { decisions } = rig.chat;
    const { handle } = decisions;
    decisions.handle = (q) => {
      const reply = handle(q);
      if (typeof reply !== 'object' || !('recipients' in reply) || !reply.recipients) return reply;
      return { ...reply, recipients: reply.recipients.map((one) => ({ ...one, state: 'pending' as const })) };
    };
    await answers(page).first().check();
    await awake(page);
    await act(page).click();
    await expect(asked(page)).toHaveText(last);
    await expect(answers(page)).toHaveCount(2);
    await expect(page.getByText('Reparer la ci aura ta réponse à son réveil.')).toBeVisible();
    await page.mouse.move(2, 2);
    await awake(page);
    const places = async () => [await top(asked(page)), await top(answers(page).first()), await top(act(page))];
    const before = await places();
    decisions.handle = handle;
    await poll(page);
    await expect(page.getByText('C’est transmis à Reparer la ci.')).toBeVisible();
    await expect(card(page)).not.toContainText('Réponse remise');
    expect(await places()).toEqual(before);
  });

test('« Lire pourquoi » comes and goes in the head of the question, and moves nothing', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  await day(page, asks(cause));
  const why = card(page).getByRole('button', { name: 'Lire pourquoi' });
  await expect(asked(page)).toHaveText(first);
  await expect(why).toHaveCount(0);
  const places = async () => [await top(asked(page)), await top(answers(page).first())];
  const before = await places();
  await (await every(page)).getByRole('listitem').getByRole('button').filter({ hasText: 'Nora' }).click();
  await expect(why).toBeInViewport({ ratio: 1 });
  expect(await places()).toEqual(before);
  await why.click();
  await expect(why).toHaveCount(0);
  expect(await places()).toEqual(before);
});

test('What is written is one text: it goes with an answer that is picked, or is the answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause));
  await expect(act(page)).toHaveText('Choisis une réponse');
  await expect(act(page)).toBeDisabled();
  await other(page).click();
  await expect(act(page)).toHaveText('Écris ta réponse');
  await box(page).fill('Sans toucher aux tarifs.');
  await expect(act(page)).toHaveText('Envoyer ma réponse');
  await answers(page).first().check();
  await expect(card(page).getByLabel(precision)).toHaveValue('Sans toucher aux tarifs.');
  await expect(act(page)).toHaveText('Envoyer « Corriger la cause »');
  await other(page).click();
  await expect(picked(page)).toHaveCount(0);
  await expect(card(page).getByLabel('Autre réponse')).toHaveValue('Sans toucher aux tarifs.');
  await expect(act(page)).toHaveText('Envoyer ma réponse');
  await answers(page).last().check();
  await act(page).click();
  await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k1'], text: 'Sans toucher aux tarifs.' }]);
});

test('An answer is named by its first words, as they were written', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks({ ...cause, options: ['\n\n  make check\nDeux jours de plus.', 'make check'] }), today: true });
  const names = card(page).locator('[data-part=option] .font-medium');
  await expect(names).toHaveCount(2);
  expect(await names.allTextContents()).toEqual(['  make check', 'make check']);
  await answers(page).first().check();
  await expect.poll(() => act(page).textContent()).toContain('Envoyer «\u00a0  make check\u00a0»');
  rig.asks.pop();
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(card(page).getByText('make check')).toBeVisible();
});

/** Fleet holds other words than the ones that the owner answers. */
const rewrite = (rig: Rig) =>
  becomes(rig, 'cause', (question) => {
    question.seen = 'v2';
    question.options[0].label = question.options[0].label.replace('Une demi-journée', 'Deux jours');
  });

test('A question that changed says what it said and what it says, and nothing leaves until its owner has chosen again', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await box(page).fill('Préviens le support avant.');
  rewrite(rig);
  await act(page).click();
  await expect(told(page).getByRole('heading')).toHaveText('Ta réponse n’est pas partie : la question a changé pendant que tu lisais');
  await expect(told(page)).toContainText('Tu avais choisi « Corriger la cause », et écrit « Préviens le support avant. ».');
  await expect(told(page)).toContainText('Il était écrit « Une demi-journée », c’est maintenant « Deux jours ».');
  await expect(card(page).getByText('Voir les changements'), 'that is all that changed').toHaveCount(0);
  await expect(asked(page)).toHaveText(first);
  await expect(card(page)).toContainText('Deux jours de plus, mais la panne ne revient pas.');
  await expect(picked(page)).toHaveCount(0);
  await expect(act(page)).toBeDisabled();
  expect(sent(rig)).toEqual([]);

  await awake(page);
  await told(page).getByRole('button', { name: 'Reprendre mon texte' }).click();
  await expect(box(page)).toHaveValue('Préviens le support avant.');
  await answers(page).first().check();
  await expect(told(page)).not.toContainText('Choisis à nouveau');
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  expect(sent(rig)).toEqual([{ id: 'cause', keys: ['k0'], text: 'Préviens le support avant.' }]);
});

for (const [what, how, is, rest] of [
  [
    'two answers changed',
    (question: Prompt) => {
      question.options[0].label = question.options[0].label.replace('Une demi-journée', 'Deux jours');
      question.options[1].label = 'Mettre le test de côté';
    },
    'c’est maintenant « Deux jours »',
    'Mettre le test de côté',
  ],
  [
    'its notice cuts what it was',
    (question: Prompt) => void (question.text = question.text.replace(/^.*casse\. /, 'Le serveur a changé d’adresse. ')),
    'c’est maintenant « Le serveur a changé d’adresse. »',
    'J’ai vérifié que rien d’autre ne casse.',
  ],
] as const)
  test(`A question that changed more than its notice says shows the rest on demand: ${what}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, asks(cause, place));
    await answers(page).first().check();
    becomes(rig, 'cause', (question) => {
      question.seen = 'v2';
      how(question);
    });
    await poll(page);
    await expect(told(page)).toContainText(is);
    await expect(told(page)).not.toContainText(rest);
    await card(page).getByText('Voir les changements').click();
    await expect(card(page).locator('[data-part=change]')).toContainText(rest);
  });

test('A question asked alone after it had come with another shows what became of both', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks({ ...cause, id: 'pair', linked: [place] }));
  await answers(page).first().check();
  const { decisions } = rig.chat;
  const { handle } = decisions;
  decisions.handle = (q) => {
    const reply = structuredClone(handle(q));
    if (typeof reply !== 'object' || !('questions' in reply) || reply.id !== 'cause') return reply;
    const [question] = reply.questions;
    Object.assign(question, { id: 'pair-0', seen: 'v2' });
    question.options[0].label = question.options[0].label.replace('Une demi-journée', 'Deux jours');
    return { ...reply, replaces: 'pair' };
  };
  rig.asks.splice(0, 1, cause);
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await awake(page);
  await act(page).click();
  await expect(told(page)).toContainText('c’est maintenant « Deux jours »');
  await card(page).getByText('Voir les changements').click();
  await expect(card(page).locator('[data-part=change]').filter({ hasText: 'Retirée' })).toContainText(last);
});

const at = new Date(now - 4 * 60_000).toISOString();
const elsewhere: [what: string, how: (question: Prompt) => void, says: string][] = [
  ['the Chief answered', (question) => Object.assign(question, { status: 'answered', by: 'interlocutor', answer: { key: 'k1', at } }), 'Le Chief y a déjà répondu à 08:41La réponse est « Retirer le test ». '],
  ['its owner answered on another device', (question) => Object.assign(question, { status: 'answered', by: 'owner', answer: { key: 'k0', at } }), 'Tu y as déjà répondu à 08:41La réponse est « Corriger la cause ». '],
  ['its agent took back', (question) => Object.assign(question, { status: 'withdrawn', canReview: false }), 'L’agent a retiré sa question'],
];
/** The daemon keeps such a question, and refuses an answer to it. */
const over = (how: (question: Prompt) => void) => (question: Prompt, detail: Detail) => {
  detail.state = 'conflict';
  how(question);
};
for (const [what, how, says] of elsewhere)
  test(`A question that ${what} says so in plain words over what its owner had chosen, and Enter goes on`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, asks(cause, place, rule));
    await answers(page).first().check();
    becomes(rig, 'cause', over(how));
    await poll(page);
    await expect(told(page)).toHaveText(`${says}Tu avais choisi « Corriger la cause ». Rien n’est parti d’ici, et tu n’as plus rien à faire.`);
    await expect(answers(page)).toHaveCount(says.includes('La réponse est') ? 2 : 0);
    await expect(answers(page).and(page.locator(':not([aria-disabled=true])')), 'none of them can be picked').toHaveCount(0);
    await expect(act(page)).toHaveText('Suivant : Filtres de recherche');
    await expect(card(page).locator('[data-part=request-next]'), 'the act has named the first one').toHaveText('Ensuite : Droits des invites.');
    await awake(page);
    await page.keyboard.press('Enter');
    await expect(asked(page)).toHaveText(last);
    expect(sent(rig)).toEqual([]);
  });

for (const [where, answer, given] of [
  ['one of them', { key: 'k1' }, ['Corriger la cause Conseillé', 'Retirer le test Réponse donnée', 'Autre réponse']],
  ['the advised one', { key: 'k0' }, ['Corriger la cause Réponse donnée', 'Retirer le test', 'Autre réponse']],
  ['other words', { text: 'Attends lundi.' }, ['Corriger la cause Conseillé', 'Retirer le test', 'Autre réponse Réponse donnée']],
] as const)
  test(`A question answered elsewhere keeps all its answers and says which one was given: ${where}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, asks(cause, place));
    await answers(page).first().check();
    await expect(card(page).getByRole('button', { name: 'Ajouter une précision' })).toBeVisible();
    becomes(rig, 'cause', over((question) => Object.assign(question, { status: 'answered', by: 'interlocutor', answer: { ...answer, at } })));
    await poll(page);
    await expect(told(page)).toContainText('Le Chief y a déjà répondu');
    const rows = card(page).locator('[data-part=option], [data-part=option-other]');
    await expect(rows).toHaveText(given.map((words) => new RegExp(`^${words}`)));
    await expect(picked(page)).toHaveCount('key' in answer ? 1 : 0);
    if ('text' in answer) await expect(card(page).getByRole('textbox', { name: 'Autre réponse' })).toHaveValue(answer.text);
    else await expect(box(page)).toHaveCount(0);
    await expect(card(page).getByRole('button', { name: 'Ajouter une précision' })).toHaveCount(0);
  });

test('A settled multiple choice shows its exact choices and the remaining note', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  becomes(rig, 'cause', over((q) => {
    const text = `[k1] ${q.options[1].label}\n[k0] ${q.options[0].label}\nPréviens le support.`;
    Object.assign(q, { mode: 'multiple', min: 1, max: 2, status: 'answered', answer: { text, at } });
  }));
  await poll(page);
  await expect(card(page).getByRole('checkbox', { checked: true })).toHaveCount(2);
  await expect(told(page)).toContainText('La réponse est « Retirer le test », « Corriger la cause », « Préviens le support. ».');
  await expect(box(page)).toHaveValue('Préviens le support.');
});

test('A former multiple choice with an explicit answer key keeps the note separate', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  becomes(rig, 'cause', over((q) => {
    Object.assign(q, { mode: 'multiple', status: 'answered', answer: { key: 'k1', text: 'Préviens le support.', at } });
  }));
  await poll(page);
  await expect(card(page).getByRole('checkbox').last()).toBeChecked();
  await expect(box(page)).toHaveValue('Préviens le support.');
});

test('A revised question settled elsewhere recalls the answer to the earlier wording', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  rewrite(rig);
  await poll(page);
  await expect(told(page)).toContainText('Choisis à nouveau');
  await expect(picked(page)).toHaveCount(0);
  becomes(rig, 'cause', over(elsewhere[0][1]));
  await poll(page);
  await expect(told(page)).toContainText('Le Chief y a déjà répondu');
  await expect(told(page)).toContainText('Tu avais choisi « Corriger la cause ».');
  expect(sent(rig)).toEqual([]);
});

test('A text that was given elsewhere is said to be the answer, where there was no other one', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks({ ...cause, options: [] }, place));
  await box(page).fill('Attends mardi.');
  becomes(rig, 'cause', over((question) => Object.assign(question, { status: 'answered', by: 'interlocutor', answer: { text: 'Attends lundi.', at } })));
  await poll(page);
  await expect(card(page).locator('[data-part=option-other]')).toContainText('Réponse donnée');
  await expect(box(page)).toHaveValue('Attends lundi.');
});

test('A question opened from the whole list is counted once, and says that it was settled elsewhere', { tag: '@flow' }, async ({ page }) => {
  let more = 1;
  const rig = await day(page, {
    ...asks(cause, place),
    adjust: ({ needsYou: { questions } }) => {
      questions.items = questions.items.filter(({ id }) => id !== 'place');
      questions.more = more;
    },
    prepare: ({ queue }) => void Object.assign(queue, { enabled: true, items: entries('question', 1, now, 'x').map((one) => ({ ...one, ids: ['place'] })) }),
  });
  await expect(asked(page)).toHaveText(first);
  await page.getByRole('button', { name: 'Toutes les demandes' }).first().click();
  await page.getByRole('dialog', { name: 'Toutes les demandes' }).locator('[data-reference]').click();
  await expect(asked(page)).toHaveText(last);
  await expect(card(page)).toContainText('Question 1 sur 2');
  more = 0;
  becomes(rig, 'place', over(elsewhere[0][1]));
  await poll(page);
  await expect(told(page)).toContainText('Le Chief y a déjà répondu');
  await expect(picked(page)).toHaveCount(1);
});

test('A choice prepared while Fleet checks the question stays with the outcome', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, asks(cause, place));
  await expect(answers(page)).toHaveCount(2);
  await page.clock.pauseAt(now + 60_000);
  const held = rig.holdRequest('decision');
  await expect(async () => {
    await poll(page);
    expect(held.waiting()).toBe(true);
  }).toPass();
  await answers(page).first().check();
  becomes(rig, 'cause', over(elsewhere[0][1]));
  held.release(rig.chat.decisions.handle({ decision: { epoch: 'test', id: 'cause' } }));
  await expect(told(page)).toContainText('Tu avais choisi « Corriger la cause ».');
  expect(sent(rig)).toEqual([]);
});

test('A question settled elsewhere takes the keyboard once: what fails later leaves it where its owner writes', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  becomes(rig, 'cause', over(elsewhere[0][1]));
  await poll(page);
  await expect(told(page)).toContainText('Le Chief y a déjà répondu');
  await expect(asked(page)).toBeFocused();
  const { decisions } = rig.chat;
  const { handle } = decisions;
  let [reads, fails] = [0, false];
  decisions.handle = (q) => {
    if (q.decision) reads++;
    return q.decision && fails ? 'timeout' : handle(q);
  };
  /** The one before the last has been drawn: none leaves while another is on its way. */
  const twice = async () => {
    const from = reads;
    await expect(async () => {
      await poll(page);
      expect(reads - from).toBeGreaterThan(1);
    }).toPass();
  };
  await twice();
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.focus();
  fails = true;
  await twice();
  await expect(field).toBeFocused();
});

test('A question settled elsewhere makes way for the next one when nothing was prepared for it, and says nothing before', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks(cause, place), today: true });
  await expect(answers(page)).toHaveCount(2);
  becomes(rig, 'cause', over(elsewhere[0][1]));
  await poll(page);
  await expect(asked(page)).toHaveText(first);
  await expect(told(page)).toHaveCount(0);
  rig.asks.shift();
  await poll(page);
  await expect(asked(page)).toHaveText(last);
  await expect(told(page)).toHaveCount(0);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`What has become of a question keeps the shapes, the contrasts and the words of the app, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const rig = await day(page, asks(cause, place));
    const looks = async (where: string) => {
      for (const check of [shapes, tinted, faint, unmarked, raw]) expect(await check(page), `${where}, ${check.name}`).toEqual([]);
      expect(await faint(page, 'texts'), where).toEqual([]);
    };
    await answers(page).first().check();
    rewrite(rig);
    await act(page).click();
    await expect(card(page).locator('label ins')).toHaveText('Deux jours');
    for (const viewport of [appWindow, narrow]) {
      await page.setViewportSize(viewport);
      await looks(`changed, ${viewport.width}`);
    }
    await awake(page);
    await answers(page).first().check();
    becomes(rig, 'cause', over(elsewhere[0][1]));
    await poll(page);
    await expect(told(page)).toContainText('Le Chief y a déjà répondu');
    for (const viewport of [narrow, appWindow]) {
      await page.setViewportSize(viewport);
      await looks(`answered, ${viewport.width}`);
    }
  });

test('The hand leaves no ring on the answer that it picks, nor on the question that it is shown again, and a key brings it back', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks(cause, place), today: true });
  const rows = card(page).locator('[data-part=option]');
  await rows.first().click();
  await expect(answers(page).first()).toBeFocused();
  await expect(rows.first()).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('ArrowDown');
  await expect(rows.last()).toHaveCSS('outline-style', 'solid');
  await rows.first().click();
  await expect(rows.first()).toHaveCSS('outline-style', 'none');
  rewrite(rig);
  await act(page).click();
  await expect(told(page)).toBeVisible();
  await expect(asked(page)).toBeFocused();
  await expect(asked(page)).toHaveCSS('outline-style', 'none');
  await page.keyboard.press('Shift');
  await expect(asked(page)).toHaveCSS('outline-style', 'solid');
});

test('An answer that nobody has confirmed is said to have left, and is asked after, never sent again', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  const { decisions } = rig.chat;
  const { handle } = decisions;
  decisions.handle = (q) => {
    if (q.answer) handle(q);
    return q.answer || (q.decision && 'operation' in q.decision) ? 'timeout' : handle(q);
  };
  await answers(page).first().check();
  await act(page).click();
  const frozen = async () => {
    await expect(told(page)).toHaveText('Ta réponse est peut-être arrivéeTu as répondu « Corriger la cause », mais Fleet n’a pas confirmé l’avoir reçu. Rien ne sera renvoyé tout seul.');
    await expect(answers(page).first()).toBeChecked();
    await expect(answers(page).and(page.locator('[aria-disabled=true]'))).toHaveCount(2);
  };
  await frozen();
  await answers(page).first().focus();
  await expect(card(page).locator('[data-part=choice-key]:visible'), 'no digit picks an answer that left').toHaveCount(0);
  await expect(card(page).getByRole('button', { name: 'Ajouter une précision' }), 'nor is there anything to add to it').toHaveCount(0);
  await expect(act(page)).toHaveText('Vérifier l’envoi');
  await page.reload();
  await frozen();
  await expect(card(page).getByRole('button', { name: 'Vérifier l’envoi' })).toHaveCount(1);
  decisions.handle = handle;
  await awake(page);
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  expect(sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }]);
});

test('An answer that a decision takes over from the one before stays in sight when this one leaves too', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks(cause), today: true });
  await other(page).click();
  await box(page).fill('Sans toucher aux tarifs.');
  const { decisions } = rig.chat;
  const { handle } = decisions;
  decisions.handle = (q) => {
    const reply = handle(q);
    if (typeof reply !== 'object' || !('questions' in reply) || reply.id !== 'again') return reply;
    return { ...reply, replaces: 'cause', questions: reply.questions.map((question) => ({ ...question, id: 'cause' })) };
  };
  rig.asks.splice(0, 1, { ...cause, id: 'again' });
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await awake(page);
  await act(page).click();
  await expect(card(page)).toContainText('Ancienne saisie · Sans toucher aux tarifs.');
  await page.mouse.move(2, 2);
  rig.asks.pop();
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(card(page)).toContainText('Sans toucher aux tarifs.');
});

test('A lost draft keeps the earlier wording beside its answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks({ ...cause, text: first }, place), today: true });
  await answers(page).first().check();
  rig.asks[0].text = 'On corrige la panne avant lundi ?';
  becomes(rig, 'cause', (q) => void (q.seen = 'v2'));
  await page.reload();
  await expect(asked(page)).toHaveText(rig.asks[0].text);
  rig.asks.shift();
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(card(page).getByText(first, { exact: true })).toBeVisible();
  await expect(card(page).getByText('Corriger la cause', { exact: true })).toBeVisible();
});

test('A question that is gone still leads to its work, with what was prepared for it', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks(cause, place), today: true });
  await answers(page).first().check();
  rig.asks.shift();
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(card(page).getByText('Corriger la cause', { exact: true })).toBeVisible();
  await awake(page);
  await card(page).getByRole('button', { name: 'Reparer la ci' }).click();
  await expect(name(page)).toHaveText('Reparer la ci');
});

test('A question that the list leaves out is not said to be over, and leads to the whole list', { tag: '@flow' }, async ({ page }) => {
  let more = 0;
  const rig = await day(page, {
    ...asks(cause),
    today: true,
    adjust: (board) => void (board.needsYou.questions.more = more),
    prepare: ({ queue }) => void (queue.enabled = true),
  });
  await answers(page).first().check();
  more = 4;
  await poll(page);
  await expect(card(page)).toContainText('Question 1 sur 5');
  rig.asks.pop();
  await poll(page);
  await expect(told(page)).toHaveText('Cette question n’est plus parmi les premières de la listeElle attend peut-être encore ta réponse. Rien n’est parti d’ici.');
  await awake(page);
  await card(page).getByRole('button', { name: 'Toutes les demandes' }).click();
  await expect(page.getByRole('dialog', { name: 'Toutes les demandes' })).toBeVisible();
});

test('A question that leaves under the pointer brings no other act there while it is shorter', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...asks(cause), today: true });
  await other(page).hover();
  const spot = (await other(page).boundingBox())!;
  rig.asks.pop();
  await poll(page);
  await expect(told(page)).toContainText('Cette question n’attend plus ta réponse');
  const under = () => page.evaluate(([x, y]) => !!document.elementFromPoint(x, y)?.closest('[data-part=top]'), [spot.x + 20, spot.y + spot.height / 2]);
  expect(await under()).toBe(true);
  await page.mouse.move(2, 2);
  await expect(card(page)).toHaveCount(0);
});

test('While a text has the keyboard the act shows the keys that send it, and is as wide once they leave', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause));
  const keys = act(page).locator('[data-part=act-key]');
  await other(page).click();
  await expect(box(page)).toBeFocused();
  await expect(keys, 'nothing would leave').toHaveCount(0);
  await box(page).fill('Sans toucher aux tarifs.');
  await expect(keys).toBeVisible();
  await expect(act(page)).toHaveAccessibleName('Envoyer ma réponse');
  const width = async () => Math.round((await act(page).boundingBox())!.width);
  const before = await width();
  await asked(page).focus();
  await expect(keys, 'they do nothing from there').toBeHidden();
  expect(await width()).toBe(before);
  await box(page).press('Control+Enter');
  await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: [], text: 'Sans toucher aux tarifs.' }]);
});

/** Enough lines to send the question out of a low window. */
const lines = Array.from({ length: 9 }, (_, i) => `Ligne ${i + 1}`).join('\n');

for (const [where, width, height, today] of [['in Fleet', 1280, 560], ['on the day', 900, 560, true]] as const)
  test(`The act stays where it is at the foot of a low window, however long the answer that it names, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, { ...asks({ ...cause, options: [long, 'Retirer le test'] }, place), today });
    const before = await top(act(page));
    for (const [i, name] of [long, 'Retirer le test'].entries()) {
      await answers(page).nth(i).check();
      await expect(act(page)).toHaveText(`Envoyer « ${name} »`);
      expect(await top(act(page))).toBe(before);
    }
  });

test('An act that names a long answer has its words whole in it once it checks what became of it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, asks({ ...cause, options: [long, 'Retirer le test'] }, place));
  await answers(page).first().check();
  await page.clock.pauseAt(now + 60_000);
  const held = rig.holdRequest('answer');
  await act(page).click();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(15_000);
  const [words, button] = await Promise.all([act(page).getByText('Vérifier l’envoi'), act(page)].map(async (part) => (await part.boundingBox())!));
  expect(words.x).toBeGreaterThan(button.x);
  expect(words.x + words.width).toBeLessThan(button.x + button.width);
});

for (const [width, height] of [[1440, 900], [1280, 640], [1024, 768]])
  test(`What waits next shows whole under the act of a text as long as its field: ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, asks(cause, place));
    await other(page).click();
    await page.keyboard.insertText(lines.repeat(4));
    await expect(asked(page)).not.toBeInViewport({ ratio: 1 });
    /** What scrolls fades over the message to Fleet, in 24 px. */
    const over = () =>
      card(page).locator('[data-part=request-next]').evaluate((el) => {
        const foot = document.querySelector('[data-part=composer]')!.getBoundingClientRect().top;
        return Math.round(foot - el.getBoundingClientRect().bottom);
      });
    await expect.poll(over).toBeGreaterThanOrEqual(24);
  });

test('The sticky send button fits a short day window', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 400 });
  await day(page, { ...asks({ ...cause, options: Array(9).fill('Essayer encore') }, place), today: true });
  await answers(page).first().check();
  await expect(act(page)).toBeEnabled();
  await page.locator('[data-part=day]').evaluate(el => el.scrollTop = 0);
  await expect(act(page)).toBeInViewport({ ratio: 1 });
});

test('On the day, which hides what waits next, a long text stands right over its act', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...asks(cause, place), today: true });
  await other(page).click();
  await page.keyboard.insertText(lines.repeat(4));
  await expect(act(page)).toBeInViewport({ ratio: 1 });
  const under = async () => (await top(act(page))) - Math.round(await card(page).locator('.choice-row').last().evaluate((el) => el.getBoundingClientRect().bottom));
  await expect.poll(under).toBeLessThan(32);
});

/** Whether the last line of the text shows: its act stays at the foot of the page, over what scrolls. */
const written = (page: Page) =>
  box(page).evaluate((el) => {
    const { left, bottom } = el.getBoundingClientRect();
    return document.elementFromPoint(left + 8, bottom - parseFloat(getComputedStyle(el).paddingBottom) - 12) === el;
  });
/** How far down what scrolls the question is. */
const scrolled = (page: Page) =>
  card(page).evaluate((el) => {
    let at = el.parentElement!;
    while (!/auto|scroll/.test(getComputedStyle(at).overflowY) || at.scrollHeight <= at.clientHeight) at = at.parentElement!;
    return at.scrollTop;
  });
for (const [where, today, width, height] of [
  ['the day', true, 1280, 640],
  ['Fleet', false, 1280, 640],
  ['Fleet on one page', false, 1024, 600],
  ['Fleet on one page, over the end of its answers', false, 1199, 700],
] as const)
  test(`In a low window the line that one writes never goes under its act: ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, { ...asks(cause, place), today });
    await answers(page).first().check();
    await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
    await expect(box(page)).toBeFocused();
    await expect.poll(() => written(page), 'the field that opens').toBe(true);
    await page.keyboard.insertText(lines.repeat(4));
    await expect.poll(() => written(page), 'a text longer than its field').toBe(true);
    await answers(page).last().hover();
    await page.mouse.wheel(0, -600);
    /** The hover alone can hide the line: a wheel that comes after the keys would take the page away from them. */
    await expect.poll(() => scrolled(page), 'the wheel has gone up to the top').toBe(0);
    expect(await written(page), 'the question is read again').toBe(false);
    await page.keyboard.type(' et la suite');
    await expect.poll(() => written(page), 'then the text goes on').toBe(true);
  });

test('A question out of sight is told beside its act, and a press on it brings it back under the keys', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  const rig = await day(page, asks(cause, place));
  await expect(line(page)).toHaveCount(0);
  await answers(page).first().check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await box(page).fill(lines);
  await expect(asked(page)).not.toBeInViewport();
  await expect(line(page)).toHaveText(first);
  await expect(act(page)).toBeInViewport({ ratio: 1 });
  await expect(call(page)).toHaveCount(0);
  await line(page).click();
  await expect(asked(page)).toBeInViewport({ ratio: 1 });
  await expect(asked(page)).toBeFocused();
  await expect(line(page)).toHaveCount(0);
  await page.keyboard.press('2');
  await expect(answers(page).last()).toBeChecked();
  await page.keyboard.press('Enter');
  await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k1'], text: lines }]);
});

test('An answer never leaves with its question out of sight: the first Enter brings it back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await box(page).fill(lines);
  await expect(asked(page)).not.toBeInViewport();
  await box(page).press('Control+Enter');
  await expect(asked(page)).toBeInViewport({ ratio: 1 });
  expect(sent(rig)).toEqual([]);
  await expect(box(page)).toBeFocused();
  await box(page).press('Control+Enter');
  await expect.poll(() => sent(rig)).toHaveLength(1);
});

test('What was written for one question is never offered for another that came with it in a decision', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await other(page).click();
  await box(page).fill('Sans toucher aux tarifs.');
  becomes(rig, 'place', (_, detail) => void (detail.ancestors = ['cause']));
  await card(page).getByRole('button', { name: 'Filtres de recherche' }).click();
  await expect(card(page)).toContainText('Ancienne saisie · Sans toucher aux tarifs.');
  await expect(told(page)).toHaveCount(0);
  await awake(page);
  await card(page).getByRole('button', { name: 'Vérifier et continuer' }).click();
  await expect(asked(page)).toHaveText(last);
  await expect(act(page)).toBeDisabled();
  await expect(told(page)).toHaveCount(0);
});

test('The first question of the window comes back as deaf to what was for another as the ones after it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await card(page).getByRole('button', { name: 'Filtres de recherche' }).click();
  await expect(asked(page)).toHaveText(last);
  await page.clock.runFor(400);
  await awake(page);
  await answers(page).last().check();
  await page.clock.pauseAt(now + 60_000);
  await act(page).click();
  await expect(asked(page)).toHaveText(first);
  await expect(act(page)).toHaveText('Envoyer « Corriger la cause »');
  await act(page).click();
  await page.keyboard.press('Enter');
  expect(sent(rig)).toEqual([{ id: 'place', keys: ['k1'] }]);
  await page.clock.runFor(400);
  await awake(page);
  await page.keyboard.press('Enter');
  await expect.poll(() => sent(rig)).toEqual([{ id: 'place', keys: ['k1'] }, { id: 'cause', keys: ['k0'] }]);
});

test('An answer refused for its deadline alone waits again in the comparison that holds its question', { tag: '@flow' }, async ({ page }) => {
  let moved = false;
  const rig = await day(page, {
    ...asks(cause, place),
    prepare({ decisions }) {
      const { handle } = decisions;
      decisions.handle = (q) => {
        const id = q.answer?.id ?? (q.decision && 'id' in q.decision ? q.decision.id : undefined);
        if (id !== 'cause' && id !== 'member') return handle(q);
        const detail = structuredClone(handle({ decision: { epoch: 'test', id: 'cause' } })) as Detail & { version: number };
        detail.questions[0].id = 'member';
        Object.assign(detail, { waiting: [] }, moved && { revision: 'rev-2', deadline: now + 3_600_000 });
        if (id === 'member') return { ...detail, id, state: 'conflict', successor: 'cause' };
        if (!q.answer) return detail;
        return q.answer.revision === detail.revision ? handle(q) : { ...detail, state: 'conflict' };
      };
    },
  });
  await answers(page).first().check();
  moved = true;
  await act(page).click();
  await expect(card(page)).toContainText('Ta réponse n’est pas partie : l’échéance ou ceux qui attendent ont changé. Relis, puis envoie.');
  await expect(asked(page)).toHaveText(first);
  await expect(answers(page).first()).toBeChecked();
  await awake(page);
  await act(page).click();
  await expect(asked(page)).toHaveText(last);
  expect(sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }]);
});

test('A question that changes under the keyboard keeps it: a digit answers what it says now', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  await expect(answers(page).first()).toBeFocused();
  rewrite(rig);
  await poll(page);
  await expect(told(page)).toContainText('c’est maintenant « Deux jours »');
  await expect(asked(page)).toBeFocused();
  await page.keyboard.press('2');
  await expect(answers(page).last()).toBeChecked();
});

test('An answer refused while its owner is elsewhere leaves them there, and its question waits with what it became', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks(cause, place));
  await answers(page).first().check();
  const held = rig.holdRequest('answer');
  await act(page).click();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Control+k');
  const search = page.getByRole('searchbox', { name: 'Rechercher une destination' });
  await search.fill('tarif');
  becomes(rig, 'cause', (_, detail) => void Object.assign(detail, { state: 'conflict', successor: 'place' }));
  held.pass();
  await expect(card(page)).toContainText('Envoi suspendu');
  await expect(search).toHaveValue('tarif');
  await expect(search).toBeFocused();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await awake(page);
  await card(page).getByRole('button', { name: 'Ouvrir la version actuelle' }).click();
  await expect(asked(page)).toHaveText(last);
});

for (const [where, viewport, today] of [['on one page of Fleet', { width: 800, height: 560 }, false], ['on the day', { width: 1280, height: 560 }, true]] as const)
  test(`A question out of sight is told with what stops its answer, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(viewport);
    const rig = await day(page, { ...asks(cause, place), today });
    await answers(page).first().check();
    await asked(page).evaluate((el) => {
      let page = el.parentElement!;
      while (!/auto|scroll/.test(getComputedStyle(page).overflowY) || page.scrollHeight <= page.clientHeight + 4) page = page.parentElement!;
      page.scrollBy(0, el.getBoundingClientRect().bottom - page.getBoundingClientRect().top + 20);
    });
    await expect(line(page)).toHaveText(first);
    rig.options.failure = 'timeout';
    await poll(page);
    await expect(card(page).locator('[data-part=request-acts]')).toContainText('ta réponse reste ici');
    await expect(line(page)).toHaveText(first);
    await line(page).click();
    await expect(asked(page)).toBeInViewport({ ratio: 1 });
  });

for (const mode of ['single', 'multiple'] as const)
  test(`Escape leaves an empty precision for the way to it, ${mode}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, asks(cause));
    if (mode === 'multiple') {
      becomes(rig, 'cause', (question) => void Object.assign(question, { mode, min: 1, max: 2, seen: 'v2' }));
      await poll(page);
      await expect(card(page).getByRole('checkbox')).toHaveCount(2);
      await awake(page);
    }
    await card(page).getByRole(mode === 'multiple' ? 'checkbox' : 'radio').first().check();
    const adds = card(page).getByRole('button', { name: 'Ajouter une précision' });
    await adds.click();
    await expect(box(page)).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(adds).toBeFocused();
  });

test('Choices that are too long without a word more wait as a text does, and their act says of what', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, asks({ ...cause, options: Array.from({ length: 5 }, (_, i) => `${i}`.repeat(900)) }));
  becomes(rig, 'cause', (question) => void Object.assign(question, { mode: 'multiple', min: 1, max: 5, seen: 'v2' }));
  await poll(page);
  const choices = card(page).getByRole('checkbox');
  await expect(choices).toHaveCount(5);
  await awake(page);
  for (const choice of await choices.all()) await choice.check();
  const room = card(page).locator('[data-part=limit]');
  await expect(room).toHaveText('433 caractères de trop, 4 096 au plus');
  await expect(act(page)).toHaveText('Réponse trop longue');
  await expect(act(page)).toBeDisabled();
  await choices.last().uncheck();
  await expect(room).toHaveCount(0);
  await expect(act(page)).toHaveText('Envoyer les 4 réponses');
  await expect(act(page)).toBeEnabled();
});

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test('The act rests under the answers until one is chosen, then keeps to the thumb with its question', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 740 });
    await pocket(page);
    await day(page, asks(cause, place));
    await expect(asked(page)).toBeInViewport({ ratio: 1 });
    await expect.poll(() => clear(page.locator('[data-part=composer] .composer-box')), 'what rests goes under the field').toBe(true);
    /** How far the act is under the last line of the answers. */
    const under = async () => {
      const [row, button] = [(await other(page).boundingBox())!, (await act(page).boundingBox())!];
      return button.y - row.y - row.height;
    };
    expect(await under()).toBeGreaterThan(0);
    await page.getByRole('main').evaluate((el) => el.scrollTo(0, 0));
    await expect(line(page)).toBeHidden();

    await answers(page).last().tap();
    await expect(act(page)).toBeInViewport({ ratio: 1 });
    expect(await under(), 'it comes over them').toBeLessThan(0);
    await page.getByRole('main').evaluate((el, title) => el.scrollBy(0, title!.getBoundingClientRect().bottom - el.getBoundingClientRect().top + 40), await asked(page).elementHandle());
    await expect(line(page)).toHaveText(first);
    await expect(act(page)).toBeInViewport({ ratio: 1 });
    await expect(call(page)).toHaveCount(0);
    await awake(page);
    await line(page).tap();
    await expect(asked(page)).toBeInViewport({ ratio: 1 });
  });

  test('Over the keyboard the question stands in a line between what is written and its act, and covers neither', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, asks(cause, place));
    await other(page).tap();
    await page.setViewportSize({ width: 390, height: 500 });
    await expect(box(page)).toBeFocused();
    await page.keyboard.insertText(lines);
    await expect(line(page)).toHaveText(first);
    const order = async () => {
      const [text, question, button] = await Promise.all([box(page), line(page), act(page)].map(async (part) => (await part.boundingBox())!));
      return text.y >= 0 && text.y + text.height <= question.y && question.y + question.height <= button.y && button.y + button.height <= 500;
    };
    await expect.poll(order).toBe(true);
    await awake(page);
    await line(page).tap();
    await expect(asked(page)).toBeInViewport({ ratio: 1 });
  });

  test('Over the keyboard, the room that a text has left, then how much of it is too much, are told over its act', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, asks(cause, place));
    await other(page).tap();
    await page.setViewportSize({ width: 390, height: 500 });
    const room = card(page).locator('[data-part=limit]');
    const order = async () => {
      const [text, count, question, button] = await Promise.all([box(page), room, line(page), act(page)].map(async (part) => (await part.boundingBox())!));
      return text.y + text.height <= count.y && count.y < question.y && question.y < button.y && button.y + button.height <= 500;
    };
    await box(page).fill('a'.repeat(3850));
    await expect(line(page)).toHaveText(first);
    await expect(room).toHaveCount(0);
    await page.keyboard.insertText('a');
    await expect(room).toHaveText('Encore 245 caractères');
    await expect(act(page)).toHaveText('Envoyer ma réponse');
    await expect.poll(order, 'the end of the text goes up by as much').toBe(true);
    await page.keyboard.insertText('b'.repeat(246));
    await expect(room).toHaveText('1 caractère de trop, 4 096 au plus');
    await expect(act(page)).toHaveText('Réponse trop longue');
    await expect(act(page)).toBeDisabled();
    await expect(line(page)).toHaveText(first);
    await expect.poll(order).toBe(true);
  });

  test('What keeps an answer here, said while it is written, covers none of its lines', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await day(page, asks(cause, place));
    await other(page).tap();
    await page.setViewportSize({ width: 390, height: 500 });
    await page.keyboard.insertText(lines);
    await expect(line(page)).toHaveText(first);
    rig.options.failure = 'timeout';
    await poll(page);
    const acts = card(page).locator('[data-part=request-acts]');
    await expect(acts).toContainText('ta réponse reste ici');
    const above = async () => {
      const [text, under] = await Promise.all([box(page), acts].map(async (part) => (await part.boundingBox())!));
      return text.y + text.height <= under.y;
    };
    await expect.poll(above).toBe(true);
  });

  /** The middle of the last answer, in a window where the act comes over it, right above the field for the Chief. */
  async function under(page: Page) {
    const middle = async () => {
      const { x, y, width, height } = (await card(page).locator('[data-part=option]').last().boundingBox())!;
      return [x + width / 2, y + height / 2] as const;
    };
    await page.setViewportSize({ width: 390, height: 700 });
    const [field, [, at]] = [await top(page.locator('[data-part=composer]')), await middle()];
    await page.setViewportSize({ width: 390, height: Math.round(700 - (field - 42 - at)) });
    return middle();
  }
  const covers = (page: Page, spot: readonly [number, number]) =>
    act(page).evaluate((el, [x, y]) => el.contains(document.elementFromPoint(x, y)), spot);

  test('A double tap on an answer that lies where the act comes picks it, and sends nothing', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await day(page, asks(cause, place));
    const spot = await under(page);
    await page.touchscreen.tap(...spot);
    await page.touchscreen.tap(...spot);
    await expect(answers(page).last()).toBeChecked();
    expect(await covers(page, spot), 'the act has come there').toBe(true);
    await expect(asked(page)).toHaveText(first);
    expect(sent(rig)).toEqual([]);
  });

  test('A finger on its way to the answer that the act has just covered sends nothing', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await pocket(page);
    const rig = await day(page, asks(cause, place));
    const spot = await under(page);
    await page.clock.pauseAt(now + 60_000);
    await answers(page).first().tap();
    await expect.poll(() => covers(page, spot)).toBe(true);
    await page.clock.runFor(250);
    const { down, up } = await finger(page);
    await down({ x: spot[0], y: spot[1] });
    await page.clock.runFor(150);
    await up();
    await expect(answers(page).first()).toBeChecked();
    expect(sent(rig)).toEqual([]);
    await act(page).tap({ position: { x: 20, y: 20 } });
    await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }]);
  });

  test('An act that covers no answer hears the finger at once', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await pocket(page);
    const rig = await day(page, asks({ ...cause, text: first }, place));
    await expect(answers(page)).toHaveCount(2);
    await page.clock.pauseAt(now + 60_000);
    await answers(page).first().tap();
    await expect(act(page)).toHaveText('Envoyer « Corriger la cause »');
    await act(page).tap();
    await expect.poll(() => sent(rig)).toEqual([{ id: 'cause', keys: ['k0'] }]);
  });

  test('With no answer chosen, a new question calls only once it leaves the view', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const rig = await day(page, asks());
    rig.asks.push({ ...cause, of: place.of });
    await poll(page);
    await expect(asked(page)).toBeInViewport();
    await expect(call(page)).toHaveCount(0);
    await page.getByRole('main').evaluate((el) => el.scrollTo(0, el.scrollHeight));
    await expect(asked(page)).not.toBeInViewport();
    await expect(line(page)).toBeHidden();
    await expect(call(page)).toHaveCount(1);
    await expect(async () => {
      await call(page).locator('[data-part=call-open]').tap({ timeout: 500 });
      await expect(asked(page)).toBeInViewport({ timeout: 500 });
    }).toPass();
    await expect(call(page)).toHaveCount(0);
    expect(sent(rig)).toEqual([]);
  });
});
