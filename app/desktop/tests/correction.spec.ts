import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { DecidedItem } from '../src/dialogue';
import { beside, day, list, name, night, now, place, put, rule } from './beside';
import { about, faint, filled, poll, raw, request, shapes, tinted, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

const asked = (id: string, thread: string | null, asker: string | null, question: string, answer: string) => ({ id, thread, asker, question, answer });
/** Decided yesterday from 21:05, one a minute. Nora works on the filters, the agent of the keys has finished, `old` was deleted. */
const items = [
  asked('address', 't2', 'filtres-de-recherche', 'Les deux marchent.\n\nJe garde les filtres dans l’adresse de la page ?', 'Oui, garde-les dans l’adresse.'),
  asked('order', 't2', 'filtres-de-recherche', 'Je trie par date, ou par nom ?', 'Par date.'),
  asked('escape', 't5', 'navigation-au-clavier', 'Échap ferme le panneau, ou vide d’abord la recherche ?', 'Il ferme le panneau.'),
  asked('export', 'old', null, 'Je garde l’ancien export une semaine ?', 'Oui, une semaine.'),
  asked('sort', null, 'triage', 'Je range les demandes par date ?', 'Oui.'),
  asked('night', null, null, 'Je coupe les essais cette nuit ?', 'Oui, jusqu’à 8 h.'),
].map((item, i): DecidedItem => ({ why: null, by: 'chief', at: new Date(now - (700 - i) * 60_000).toISOString(), ...item }));

/** A morning when these questions were settled for the owner. An agent without a terminal has no session. */
const start = (page: Page, decided = items, adjust: (board: Reading) => void = () => {}, asks = night().asks) =>
  day(page, {
    ...night(),
    asks,
    decided: { proposals: 0, items: decided },
    adjust: (board) => {
      board.desktop.missions.forEach(({ members }) => members.forEach((one) => Object.assign(one, one.pane ? {} : { session: null })));
      adjust(board);
    },
  });
/** The agent that works on the filters ends its work while the window is open. */
async function ends(page: Page, { subjects }: Day) {
  put('merged', subjects.find(({ id }) => id === 't2')!);
  await poll(page);
  await expect(field(page)).toHaveCount(0);
}

/** The connection drops, or is back, and the window knows. */
async function connected(rig: Day, on: boolean) {
  await rig.refresh();
  rig.state.offline = !on;
  await rig.refresh();
}

/** The owner leaves the window for half an hour. */
async function away(page: Page) {
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(30 * 60_000);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
}

/** The field for the Chief, live or at rest. */
const chief = (page: Page) => page.locator('[data-part=composer] textarea');
const chiefAtRest = (page: Page) => page.getByRole('button', { name: /^Message à Fleet/ });
/** What a finished agent offers for the text that it did not get. */
const goesOn = (page: Page) => stop(page).getByRole('button', { name: 'Le reprendre avec le Chief' });
const field = (page: Page) => page.getByRole('textbox', { name: /^Message direct à / });
const line = (page: Page) => beside(page).locator('.composer-box [data-part=about]');
/** The line over the field of an agent: what stops the owner. */
const stop = (page: Page) => beside(page).locator('[data-part=line]:not([hidden] *)');
const stops = (page: Page, words: string) => expect(stop(page)).toHaveText(words, { useInnerText: true });
const cross = (line: Locator) => line.getByRole('button', { name: 'Retirer, et reprendre ton brouillon' });
const talk = (page: Page) => beside(page).getByRole('region', { name: 'Conversation de l’agent' });
/** In the words of the Chief, or in the third column. */
const door = (page: Page) => page.getByRole('button', { name: /^\S+ questions?$/ }).filter({ visible: true });
const decisions = (page: Page) => page.getByRole('complementary', { name: 'Tranché pour toi' });
const back = (place: Locator, words: string) =>
  place.getByRole('listitem').filter({ hasText: words }).getByRole('button', { name: 'Revenir dessus' });

async function takesBack(page: Page, words: string) {
  if (!(await decisions(page).isVisible())) await door(page).click();
  await back(decisions(page), words).click();
}

/** The text of the live field: the owner goes on at its end, and writes nowhere else. */
async function holds(field: Locator, text: string) {
  await expect(field).toHaveValue(text);
  await expect(field).toBeFocused();
  const caret = await field.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd]);
  expect(caret).toEqual([text.length, text.length]);
  const { width } = field.page().viewportSize()!;
  if (width >= 1200) await expect(field.page().locator('textarea:not([inert])').filter({ visible: true })).toHaveCount(1);
}

async function opens(page: Page, agent: string) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  const found = page.getByRole('group', { name: 'Agents' }).getByRole('option');
  await expect(found).toHaveCount(1);
  await found.click();
  await expect(name(page)).toHaveText(agent);
  await expect(name(page)).toBeFocused();
}

/** Escape leaves the field, then the page. */
async function leaves(page: Page) {
  await page.keyboard.press('Escape');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Escape');
}

/** Leaves a text in the field of an agent, and closes its page. */
async function writes(page: Page, agent: string, text: string) {
  await opens(page, agent);
  await page.keyboard.press('Enter');
  await field(page).fill(text);
  await leaves(page);
}

/** What sends the text of the live field. */
const sender = (page: Page) => page.locator('.composer-box:has(textarea:focus)').getByRole('button', { name: /^Envoyer/ });
/** Sends from the live field with Enter, once it can send. */
async function sends(page: Page) {
  await expect(sender(page)).toBeEnabled();
  await page.keyboard.press('Enter');
}

/** Every message that left, and who got it. */
const left = ({ calls }: Day) =>
  calls.flatMap(({ message, 'agent-message': direct }) =>
    message ? [['chief', message.message]] : direct?.message ? [[direct.target.thread, direct.message]] : [],
  );
/** Fleet says this of each message to an agent, or of each reading, until the flow gives its own handling back. */
function says(rig: Day, answer: unknown, what: 'agent-message' | 'agent-history' = 'agent-message') {
  const { handle } = rig.chat;
  rig.chat.handle = ((q) => (q[what] ? answer : handle(q))) as typeof handle;
  return () => void (rig.chat.handle = handle);
}

const address = '« Je garde les filtres dans l’adresse de la page ? »';
/** Who reads the message gets the whole question, the bubble tells what it asks. */
const addressed = 'Réf : question:address « Les deux marchent. Je garde les filtres dans l’adresse de la page ? », répondu pour moi : « Oui, garde-les dans l’adresse. »\n\n';
const order = '« Je trie par date, ou par nom ? »';
const escape = '« Échap ferme le panneau, ou vide d’abord la recherche ? »';
const escaped = `Réf : question:escape ${escape}, répondu pour moi : « Il ferme le panneau. »\n\n`;
const mine = 'Range la page d’accueil';

const sizes = [
  [390, 844],
  [1512, 944],
  [2560, 1440],
];

for (const [width, height] of sizes)
  test(`AC-12 · a decision taken back is a message to its agent, the drafts of the owner wait and come back, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await start(page);
    await chief(page).fill(mine);
    await writes(page, 'Nora', 'Où en es-tu ?');

    await takesBack(page, 'Je garde les filtres');
    await expect(name(page)).toHaveText('Nora');
    await holds(field(page), 'Finalement, ');
    await expect(line(page)).toHaveText('À propos de ' + address);
    await expect(field(page)).toHaveAccessibleDescription(new RegExp('^À propos de ' + address.replace('?', '\\?')));
    await field(page).blur();
    await line(page).getByText('À propos de').click();
    await expect(field(page), 'the line is in the box of the field').toBeFocused();
    await cross(line(page)).click();
    await expect(line(page)).toHaveCount(0);
    await holds(field(page), 'Où en es-tu ?');
    expect(left(rig), 'nothing leaves before the owner sends').toEqual([]);

    await leaves(page);
    await expect(back(decisions(page), 'Je garde les filtres')).toBeFocused();
    await page.keyboard.press('Enter');
    await holds(field(page), 'Finalement, ');
    await page.keyboard.type('garde-les dans la session.');
    expect(left(rig)).toEqual([]);
    await sends(page);
    const correction = ['t2', addressed + 'Finalement, garde-les dans la session.'];
    await expect.poll(() => left(rig)).toEqual([correction]);
    await expect(line(page)).toHaveCount(0);
    await holds(field(page), 'Où en es-tu ?');
    const said = talk(page).getByRole('article').last();
    await expect(said).toContainText(`À propos de ${address}, répondu pour moi : « Oui, garde-les dans l’adresse. »`);
    await expect(said).toContainText('Finalement, garde-les dans la session.');
    await expect(said).not.toContainText('Réf');

    await sends(page);
    await expect.poll(() => left(rig)).toEqual([correction, ['t2', 'Où en es-tu ?']]);
    await holds(field(page), '');
    await expect(chief(page)).toHaveValue(mine);
  });

for (const [width, height] of sizes)
  test(`AC-12 · the Chief hears it once the agent has finished, and the line and the field say so, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await start(page);
    await chief(page).fill(mine);
    await takesBack(page, 'Échap ferme le panneau');
    await holds(chief(page), 'Finalement, ');
    const says = `À propos de ${escape} Son agent a fini.`;
    await expect(about(page)).toHaveText(says);
    await expect(about(page).getByText('Son agent a fini.')).toBeInViewport({ ratio: 1 });
    await expect(decisions(page), 'the page stays beside the conversation').toBeVisible({ visible: width >= 1200 });
    await cross(about(page)).click();
    await holds(chief(page), mine);

    await takesBack(page, 'Échap ferme le panneau');
    await expect(about(page)).toHaveText(says);
    await page.reload();
    await expect(about(page), 'it still says so in the next window').toHaveText(says);
    await chief(page).press('Enter');
    await expect(chief(page), 'and still waits for the words of the owner').toHaveValue('Finalement, ');
    await chief(page).fill('');
    await expect(chief(page)).toHaveAttribute('placeholder', 'Demander une suite au Chief…');
    await chief(page).fill('Finalement, vide d’abord la recherche.');
    expect(left(rig)).toEqual([]);
    await sends(page);
    await expect.poll(() => left(rig)).toEqual([['chief', escaped + 'Finalement, vide d’abord la recherche.']]);
    await expect(about(page)).toHaveCount(0);
    await expect(chief(page)).toHaveValue(mine);
  });

for (const [who, words, live, to, reference] of [
  ['its agent', 'Je garde les filtres', field, 't2', addressed],
  ['the Chief', 'Échap ferme le panneau', chief, 'chief', escaped],
] as const)
  test(`AC-12 · a second Enter on « Revenir dessus » sends nothing to ${who}: what the app started leaves with the words of the owner`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page);
    const sendsNothing = async () => {
      await page.keyboard.press('Enter');
      await expect(sender(page)).toBeDisabled();
      expect(await filled(page), 'outlined until there is a text').not.toContainEqual(expect.stringMatching(/^Envoyer/));
    };
    await door(page).click();
    await back(decisions(page), words).press('Enter');
    await holds(live(page), 'Finalement, ');
    await sendsNothing();
    await holds(live(page), 'Finalement, ');
    await page.keyboard.type('  ');
    await sendsNothing();
    for (const _ of 'xxxx') await page.keyboard.press('Backspace');
    await holds(live(page), 'Finalement');
    await sendsNothing();

    await page.keyboard.type(', non.');
    expect(await filled(page)).toContainEqual(expect.stringMatching(/^Envoyer/));
    await sends(page);
    await expect.poll(() => left(rig)).toEqual([[to, reference + 'Finalement, non.']]);
  });

test('A file leaves for the Chief without the words that the app started', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Échap ferme le panneau');
  await holds(chief(page), 'Finalement, ');
  await page.locator('[data-part=composer] input[type=file]').setInputFiles({ name: 'essais.log', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await sends(page);
  const said = escaped + 'Analyse les pièces jointes.\n\n[Pièce jointe : essais.log';
  await expect.poll(() => left(rig)).toEqual([['chief', expect.stringContaining(said)]]);
  await expect(about(page)).toHaveCount(0);
  await holds(chief(page), '');
});

test('AC-12 · the Chief hears it for an agent that Fleet deleted, and for one that has no thread', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  for (const [words, label] of [
    ['Je garde l’ancien export', '« Je garde l’ancien export une semaine ? »'],
    ['Je range les demandes', '« Je range les demandes par date ? »'],
  ]) {
    await takesBack(page, words);
    await holds(chief(page), 'Finalement, ');
    await expect(about(page)).toHaveText(`À propos de ${label} Son agent n’est plus joignable.`);
  }
  await cross(about(page)).click();
  await expect(about(page), 'nobody touched the first one: it made room').toHaveCount(0);
});

test('AC-12 · with three columns the third one takes a decision back too, over the text of the owner, and gets the focus again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await start(page, items.slice(1, 3));
  await chief(page).fill(mine);
  const row = (words: string) => back(list(page), words);
  await expect(row('Je trie par date')).toHaveAccessibleDescription('Je trie par date, ou par nom ?');
  await row('Je trie par date').click();
  await expect(name(page)).toHaveText('Nora');
  await holds(field(page), 'Finalement, ');
  await expect(line(page)).toHaveText('À propos de ' + order);
  await cross(line(page)).click();
  await page.keyboard.type('Où en es-tu ?');
  await row('Je trie par date').click();
  await holds(field(page), 'Finalement, ');
  await cross(line(page)).click();
  await holds(field(page), 'Où en es-tu ?');
  await leaves(page);
  await expect(row('Je trie par date')).toBeFocused();
  await expect(name(page)).not.toHaveText('Nora');

  await row('Échap ferme le panneau').click();
  await holds(chief(page), 'Finalement, ');
  await expect(about(page)).toHaveText(`À propos de ${escape} Son agent a fini.`);
  expect(left(rig)).toEqual([]);
});

test('When the third column tells two decisions of many, their page takes them back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await start(page);
  await expect(list(page).getByRole('listitem').filter({ hasText: 'Je garde les filtres' })).toBeVisible();
  await expect(list(page).getByRole('button', { name: 'Voir les quatre autres' })).toBeVisible();
  await expect(back(list(page), 'Je garde les filtres')).toHaveCount(0);
  await door(page).click();
  await expect(back(decisions(page), 'Je garde les filtres')).toBeVisible();
});

test('A decision names who asked it, and « Revenir dessus » shows when an agent did', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await door(page).click();
  const last = decisions(page).getByRole('listitem').locator('p:last-child');
  await expect(last).toHaveText([
    'Filtres de recherche, hier, 21:05. Revenir dessus',
    'Filtres de recherche, hier, 21:06. Revenir dessus',
    'Navigation au clavier, hier, 21:07. Revenir dessus',
    'Un agent, hier, 21:08. Revenir dessus',
    'Triage, hier, 21:09. Revenir dessus',
  ]);
  await expect(back(decisions(page), 'Je trie par date')).toHaveAccessibleDescription('Je trie par date, ou par nom ?');
  await decisions(page).getByRole('button', { name: 'Voir l’autre' }).click();
  await expect(last.last()).toHaveText('On demandait, hier, 21:10.');
});

test('By the keyboard alone, Escape leaves the field, the agent, then the decisions, and what was written stays', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await chief(page).fill(mine);
  const reaches = async () => {
    await door(page).press('Enter');
    await expect(decisions(page).getByRole('heading', { level: 2 })).toBeFocused();
    for (const _ of 'xx') await page.keyboard.press('Tab');
    await expect(back(decisions(page), 'Je garde les filtres')).toBeFocused();
    await page.keyboard.press('Enter');
  };
  await reaches();
  await holds(field(page), 'Finalement, ');
  await page.keyboard.type('garde');
  await page.keyboard.press('Escape');
  await expect(name(page)).toBeFocused();
  await expect(field(page)).toHaveValue('Finalement, garde');
  await page.keyboard.press('Escape');
  await expect(back(decisions(page), 'Je garde les filtres')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(decisions(page)).toHaveCount(0);
  await expect(door(page)).toBeFocused();
  await expect(chief(page)).toHaveValue(mine);

  await reaches();
  await holds(field(page), 'Finalement, garde');
  await page.keyboard.press('Shift+Tab');
  await expect(cross(line(page))).toBeFocused();
  await page.keyboard.press('Enter');
  await holds(field(page), '');
  await expect(line(page)).toHaveCount(0);
  expect(left(rig)).toEqual([]);
});

test('A draft longer than the field of an agent comes back at its end, where the owner goes on', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const long = Array.from({ length: 40 }, (_, i) => `Point ${i + 1}`).join('\n');
  await writes(page, 'Nora', long);
  await takesBack(page, 'Je garde les filtres');
  await cross(line(page)).click();
  await holds(field(page), long);
  const box = await field(page).evaluate((el) => ({ hidden: el.scrollHeight - el.clientHeight, under: el.scrollHeight - el.clientHeight - el.scrollTop }));
  expect(box.hidden).toBeGreaterThan(100);
  expect(box.under).toBeLessThanOrEqual(1);
});

test('On its way, a message says what it is about where it goes, and comes back whole when it could not leave', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await writes(page, 'Nora', 'Où en es-tu ?');
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  const held = rig.holdRequest('agent-message');
  await sends(page);
  const said = talk(page).getByRole('article').filter({ hasText: 'Finalement, non.' });
  await expect(said).toContainText('Envoi…');
  await expect(said).toContainText('À propos de ' + address);
  await expect(said).not.toContainText('Réf');
  await expect(field(page)).toHaveValue('');
  await expect(line(page)).toHaveCount(0);
  held.release('rejected');
  await stops(page, 'Envoi refusé. Vérifie le destinataire.');
  await holds(field(page), 'Finalement, non.');
  await expect(line(page)).toHaveText('À propos de ' + address);
  await expect(said).toHaveCount(0);
  await sends(page);
  await holds(field(page), 'Où en es-tu ?');
  expect(left(rig)).toEqual([['t2', addressed + 'Finalement, non.']]);
});

test('The next text waits for the message on its way, and says that it was refused', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  const held = rig.holdRequest('agent-message');
  await sends(page);
  await expect(talk(page).getByRole('article').last()).toContainText('Envoi…');
  await leaves(page);
  await takesBack(page, 'Je trie par date');
  await expect(field(page)).toHaveValue('');
  await expect(line(page)).toHaveCount(0);
  held.release('rejected');
  await holds(field(page), 'Finalement, ');
  await expect(line(page)).toHaveText('À propos de ' + order);
  await stops(page, 'Envoi refusé. Vérifie le destinataire.');
  await line(page).getByRole('button', { name: 'Retirer', exact: true }).click();
  await expect(line(page)).toHaveText('À propos de ' + address);
  await holds(field(page), 'Finalement, non.');
  expect(left(rig)).toEqual([]);
});

test('What is typed while a message leaves waits under the next text', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  const held = rig.holdRequest('agent-message');
  await sends(page);
  await expect(field(page)).toHaveValue('');
  await page.keyboard.type('Où en es-tu ?');
  await leaves(page);
  await takesBack(page, 'Je trie par date');
  held.release('rejected');
  await expect(line(page)).toHaveText('À propos de ' + order);
  await holds(field(page), 'Finalement, ');
  await line(page).getByRole('button', { name: 'Retirer', exact: true }).click();
  await expect(line(page)).toHaveText('À propos de ' + address);
  await holds(field(page), 'Finalement, non.\n\nOù en es-tu ?');
});

test('A message that was refused waits under the next one', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  const again = says(rig, 'rejected');
  await sends(page);
  await stops(page, 'Envoi refusé. Vérifie le destinataire.');
  again();
  await leaves(page);
  await takesBack(page, 'Je trie par date');
  await expect(line(page)).toHaveText('À propos de ' + order);
  await line(page).getByRole('button', { name: 'Retirer', exact: true }).click();
  await expect(line(page)).toHaveText('À propos de ' + address);
  await holds(field(page), 'Finalement, non.');
  await cross(line(page)).click();
  await holds(field(page), '');
});

test('A message to verify stays where it was sent, sent again it is the same, and the next one waits for it', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await writes(page, 'Nora', 'Où en es-tu ?');
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  const again = says(rig, 'timeout');
  await sends(page);
  await stops(page, 'Envoi à vérifier. Vérifier le reçu');
  const waits = async () => {
    await expect(talk(page).getByRole('article').last()).toContainText('Finalement, non.');
    await expect(talk(page).getByRole('article').last().getByRole('status')).toHaveText('À vérifier');
    await expect(line(page)).toHaveCount(0);
    await expect(field(page)).toHaveValue('');
  };
  await waits();
  again();

  await leaves(page);
  await takesBack(page, 'Je trie par date');
  await waits();
  await stop(page).getByRole('button', { name: 'Vérifier le reçu' }).click();
  await stop(page).getByRole('button', { name: 'Réessayer le même envoi' }).click();
  await expect(line(page)).toHaveText('À propos de ' + order);
  await expect(field(page)).toHaveValue('Finalement, ');
  expect(left(rig)).toEqual([['t2', addressed + 'Finalement, non.']]);
  await cross(line(page)).click();
  await holds(field(page), 'Où en es-tu ?');
});

test('A draft that another window changed does not leave from this one', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage))
      if (key.includes(':agent:') && key.endsWith(':about:draft')) localStorage.removeItem(key);
  });
  await sends(page);
  await expect(stop(page)).toContainText('Ce brouillon a changé sur ce poste.');
  await holds(field(page), 'Finalement, non.');
  expect(left(rig)).toEqual([]);
});

test('What another window wrote to an agent is still there once the message over it was refused', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage))
      if (key.includes(':agent:') && key.endsWith(':about:draft')) localStorage.setItem(key.replace(':about', ''), 'Où en es-tu ?');
  });
  says(rig, 'rejected');
  await sends(page);
  await stops(page, 'Envoi refusé. Vérifie le destinataire.');
  await page.keyboard.type(' Garde-les.');
  await holds(field(page), 'Finalement, non. Garde-les.');
  await cross(line(page)).click();
  await holds(field(page), 'Où en es-tu ?');
});

test('What this device refuses to keep stays in the field of the agent, with what it is about', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const { setItem } = Storage.prototype;
    Storage.prototype.setItem = function (key, value) {
      if (/:agent:.*:draft$/.test(key)) throw new DOMException('full', 'QuotaExceededError');
      setItem.call(this, key, value);
    };
  });
  const rig = await start(page);
  await writes(page, 'Nora', 'Où en es-tu ?');
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await stops(page, 'Brouillon en mémoire uniquement.');
  await leaves(page);
  await opens(page, 'Nora');
  await page.keyboard.press('Enter');
  await holds(field(page), 'Finalement, non.');
  await expect(line(page)).toHaveText('À propos de ' + address);
  await cross(line(page)).click();
  await holds(field(page), 'Où en es-tu ?');
  expect(left(rig)).toEqual([]);
});

for (const [width, height] of sizes)
  test(`What was being written to an agent that finishes leaves for nobody, and goes on with the Chief once the owner says so, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await start(page);
    await chief(page).fill(mine);
    await writes(page, 'Nora', 'Où en es-tu ?');
    await takesBack(page, 'Je garde les filtres');
    await page.keyboard.type('non.');
    await expect(chiefAtRest(page)).toHaveCount(width < 1200 ? 0 : 1);
    await ends(page, rig);
    await stops(page, 'Cet agent a fini. Ton brouillon est gardé. Le reprendre avec le Chief');
    await expect(name(page)).toBeFocused();
    const follows = beside(page).getByRole('button', { name: 'Demander une suite au Chief…' });
    await expect(follows).toBeVisible();
    await expect(chiefAtRest(page), 'the field for the Chief is alive again, with its own draft').toHaveCount(0);
    await expect(chief(page)).toHaveValue(mine);

    await goesOn(page).click();
    await holds(chief(page), 'Finalement, non.');
    await expect(about(page)).toHaveText(`À propos de ${address} Son agent a fini.`);
    if (width < 1200) await opens(page, 'Filtres de recherche');
    await expect(goesOn(page)).toBeVisible();
    await goesOn(page).click();
    await holds(chief(page), 'Où en es-tu ?');
    await expect(about(page)).toHaveText('À propos de Filtres de recherche Son agent a fini.');
    expect(left(rig)).toEqual([]);

    await sends(page);
    const written = ['chief', 'Réf : thread:t2 portail/filtres-de-recherche\n\nOù en es-tu ?'];
    await expect.poll(() => left(rig)).toEqual([written]);
    await expect(chief(page)).toHaveValue('Finalement, non.');
    await expect(about(page)).toHaveText(`À propos de ${address} Son agent a fini.`);
    await cross(about(page)).click();
    await holds(chief(page), mine);
    if (width < 1200) await opens(page, 'Filtres de recherche');
    await expect(follows).toBeVisible();
    await expect(stop(page), 'it has nothing left to take').toHaveText('');
    expect(left(rig)).toEqual([written]);
  });

/** Of the agent that is at rest beside the conversation: its pull request failed. */
const round = [{ ...items[0], id: 'round', thread: 't4', asker: 'factures-en-double', question: 'J’arrondis au centime ?' }];
/** The page at rest shows, and another agent asks. */
async function rests(page: Page, rig: Day) {
  await leaves(page);
  await page.keyboard.press('Escape');
  await expect(decisions(page)).toHaveCount(0);
  if (!rig.asks.length) rig.asks.push(rule);
  await poll(page);
  await expect(request(page)).toBeVisible();
}

test('What « Revenir dessus » left with the agent at rest keeps its page for an owner who is back, even under a text that they emptied', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, round, undefined, []);
  await expect(name(page)).toHaveText('Maud');
  await takesBack(page, 'J’arrondis');
  await page.keyboard.type('non.');
  await rests(page, rig);
  await away(page);
  await expect(name(page)).toHaveText('Maud');
  await beside(page).getByRole('button', { name: 'Écrire à l’agent : Finalement, non.' }).click();
  await cross(line(page)).click();
  await holds(field(page), '');
  await page.keyboard.type('Où en es-tu ?');
  await takesBack(page, 'J’arrondis');
  await field(page).fill('');
  await rests(page, rig);
  await away(page);
  await expect(name(page)).toHaveText('Maud');
  await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
  await cross(line(page)).click();
  await field(page).fill('');
  await chiefAtRest(page).click();
  await away(page);
  await expect(name(page)).toHaveText('Droits des invites');
});

test('An agent that finishes while the owner takes a decision back leaves the field to the Chief and its place to the next visit, and keeps their words', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, round, undefined, []);
  await takesBack(page, 'J’arrondis');
  await rests(page, rig);
  await beside(page).getByRole('button', { name: 'Écrire à l’agent : Finalement,' }).click();
  await page.keyboard.type('non.');
  put('merged', rig.subjects.find(({ id }) => id === 't4')!);
  await poll(page);
  await stops(page, 'Cet agent a fini. Ton brouillon est gardé. Le reprendre avec le Chief');
  await expect(chiefAtRest(page)).toHaveCount(0);
  await away(page);
  await expect(name(page)).toHaveText('Droits des invites');
  await opens(page, 'Factures en double');
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  await page.keyboard.press('Escape');
  await away(page);
  await expect(chief(page), 'the draft for the Chief holds the opening as it is').toHaveValue('Finalement, non.');
  await expect(about(page)).toHaveText('À propos de « J’arrondis au centime ? » Son agent a fini.');
  expect(left(rig)).toEqual([]);
});

test('What an agent gave back for the Chief stays when another window writes over what the device keeps', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await ends(page, rig);
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  const base = `fleet:dialogue:local:${rig.state.epoch}:global`;
  const message = { epoch: rig.state.epoch, conversation: 'global', operation: 'autre', previous: 0, message: 'Où en est la démo ?' };
  rig.chat.handle({ message });
  await page.evaluate(([base, sent]) => {
    localStorage.setItem(base + ':about:draft', '[]');
    localStorage.setItem(base + ':pending', sent);
  }, [base, JSON.stringify({ ...message, draft: message.message })] as const);
  await poll(page);
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), base + ':pending')).toBe(null);
  await expect(chief(page)).toHaveValue('Finalement, non.');
  await expect(about(page)).toHaveText(`À propos de ${address} Son agent a fini.`);
  await page.reload();
  await expect(chief(page), 'and the device has it again').toHaveValue('Finalement, non.');
});

test('A message to verify is not taken to the Chief when its agent finishes', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  says(rig, 'timeout');
  await sends(page);
  await stops(page, 'Envoi à vérifier. Vérifier le reçu');
  await ends(page, rig);
  await stops(page, 'Envoi à vérifier. Vérifier le reçu');
});

test('A proposal that the owner emptied hides nothing that they wrote to an agent that finishes', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await writes(page, 'Nora', 'Où en es-tu ?');
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await leaves(page);
  await takesBack(page, 'Je trie par date');
  await field(page).fill('');
  await ends(page, rig);
  await stops(page, 'Cet agent a fini. Ton brouillon est gardé. Le reprendre avec le Chief');
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  await expect(about(page)).toHaveText(`À propos de ${address} Son agent a fini.`);
  await goesOn(page).click();
  await holds(chief(page), 'Où en es-tu ?');
  await expect(about(page)).toHaveText('À propos de Filtres de recherche Son agent a fini.');
  await expect(stop(page), 'nothing waits there any more').toHaveText('');
  expect(left(rig)).toEqual([]);
});

test('What stops an agent says that a draft waits under a text that the owner emptied, and the field at rest shows it', { tag: '@flow' }, async ({ page }) => {
  let host: object = {};
  const rig = await start(page, items, ({ desktop }) => void Object.assign(desktop, host));
  await writes(page, 'Nora', 'Où en es-tu ?');
  await takesBack(page, 'Je garde les filtres');
  await field(page).fill('');
  host = { agentSend: false };
  await poll(page);
  await stops(page, 'Envoi indisponible · Lecture seule. Ton brouillon est gardé.');
  const reads = says(rig, 'timeout', 'agent-history');
  await page.clock.runFor(2000);
  await stops(page, 'Lecture du fil privé impossible. Ton brouillon est gardé. Actualiser le fil');
  reads();
  const works = says(rig, { version: 1, live: false, messages: [], more: false }, 'agent-history');
  await page.clock.runFor(2000);
  await stops(page, 'Travail terminé ou indisponible · Lecture seule. Ton brouillon est gardé.');
  works();

  host = {};
  await connected(rig, false);
  await stops(page, 'Hors connexion · Discussion suspendue. Ton brouillon est gardé.');
  await expect(field(page), 'the field stays as the owner left it').toHaveValue('');
  await connected(rig, true);
  const nora = rig.subjects.findIndex(({ id }) => id === 't2');
  const [gone] = rig.subjects.splice(nora, 1);
  await poll(page);
  await expect(stop(page)).toContainText('Cette activité a changé ou ne figure plus dans le dernier relevé.');
  await expect(beside(page).getByRole('button', { name: 'Écrire à l’agent : Où en es-tu ?' })).toHaveAttribute('aria-disabled', 'true');
  rig.subjects.splice(nora, 0, gone);
  await poll(page);
  await expect(field(page), 'the field comes back as the owner left it').toHaveValue('');
  await page.getByRole('button', { name: 'Message à Fleet' }).click();
  await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
  await holds(field(page), '');
  await cross(line(page)).click();
  await holds(field(page), 'Où en es-tu ?');
});

for (const wrote of ['', 'oui.'])
  test(`The words that the app started for an agent that finishes ${wrote ? 'join nothing that the owner wrote to the Chief' : 'leave no more alone for the Chief'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page);
    await takesBack(page, 'Je garde les filtres');
    await holds(field(page), 'Finalement, ');
    await ends(page, rig);
    if (wrote) {
      await takesBack(page, 'Je garde les filtres');
      await holds(chief(page), 'Finalement, ');
      await page.keyboard.type(wrote);
      await opens(page, 'Filtres de recherche');
    }
    await goesOn(page).click();
    await holds(chief(page), 'Finalement, ' + wrote);
    await expect(stop(page)).toHaveText('');
    if (!wrote) {
      await page.keyboard.press('Enter');
      await page.keyboard.type('oui.');
    }
    await sends(page);
    await expect.poll(() => left(rig)).toEqual([['chief', addressed + 'Finalement, oui.']]);
  });

test('What was being written to an agent stays there when the device refuses to keep it for the Chief', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const { setItem } = Storage.prototype;
    Storage.prototype.setItem = function (key, value) {
      if (key.endsWith(':about:draft') && !key.includes(':agent:')) throw new DOMException('full', 'QuotaExceededError');
      setItem.call(this, key, value);
    };
  });
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await ends(page, rig);
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  await expect(page.getByRole('alert')).toHaveText('Stockage local indisponible. Le brouillon ne sera pas conservé.');
  await expect(goesOn(page), 'the only copy that the next window finds').toBeVisible();
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  await page.reload();
  await expect(page.getByRole('navigation'), 'the keys of the app work').toBeVisible();
  await opens(page, 'Filtres de recherche');
  await goesOn(page).click();
  await holds(chief(page), 'Finalement, non.');
  expect(left(rig)).toEqual([]);
});

test('A finished agent has nothing to take when the owner emptied all that waited', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await takesBack(page, 'Je garde les filtres');
  await field(page).fill('');
  await ends(page, rig);
  await expect(beside(page).getByRole('button', { name: 'Demander une suite au Chief…' })).toBeVisible();
  await expect(stop(page)).toHaveText('');
});

/** What was written to an agent that has finished waits for the Chief, who has a message about the same question on its way. */
async function meets(page: Page, rig: Day, end: string) {
  await takesBack(page, 'Je garde les filtres');
  await page.keyboard.type('non.');
  await ends(page, rig);
  await takesBack(page, 'Je garde les filtres');
  await holds(chief(page), 'Finalement, ');
  await page.keyboard.type('oui.');

  const { handle } = rig.chat;
  let settle = () => {};
  const settled = new Promise<void>((done) => (settle = done));
  rig.chat.handle = ((q) => {
    if (q.message && end === 'has its receipt') return handle(q) && 'timeout';
    if (q.message && end === 'is refused') return settled.then(() => 'rejected');
    return q.message || q.operation ? settled.then(() => handle(q)) : handle(q);
  }) as typeof handle;
  await sends(page);
  await expect(chief(page)).toHaveValue('');
  await opens(page, 'Filtres de recherche');
  await goesOn(page).click();
  await expect(chief(page)).toBeFocused();
  await expect(page.locator('[data-part=message]').last(), 'its words show in the thread').toContainText('Finalement, oui.');
  await expect(chief(page), 'its receipt holds its own words and no other').toHaveValue('');
  await expect(goesOn(page), 'the text stays where it is until the field for the Chief has it').toBeVisible();
  return settle;
}

for (const [end, then] of [
  ['arrives', 'Finalement, non.'],
  ['has its receipt', 'Finalement, non.'],
  ['is refused', 'Finalement, oui.\n\nFinalement, non.'],
])
  test(`What was being written to an agent waits until the message to the Chief about the same question ${end}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page);
    const settle = await meets(page, rig, end);
    settle();
    await expect(chief(page)).toHaveValue(then);
    await expect(about(page)).toHaveText(`À propos de ${address} Son agent a fini.`);
    await expect(stop(page)).toHaveText('');
    expect(left(rig)).toEqual(end === 'is refused' ? [] : [['chief', addressed + 'Finalement, oui.']]);
    await cross(about(page)).click();
    await holds(chief(page), '');
  });

test('A page that was opened again while its text waited for the Chief does not give it twice', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const settle = await meets(page, rig, 'arrives');
  const filters = rig.subjects.findIndex(({ id }) => id === 't2');
  const itsPage = page.locator('aside[aria-label="Discussion · Filtres de recherche"]');
  await opens(page, 'Atlas');
  await expect(itsPage, 'out of sight, it stays').toHaveCount(1);
  const [gone] = rig.subjects.splice(filters, 1);
  await poll(page);
  await expect(itsPage, 'it leaves with its agent').toHaveCount(0);
  rig.subjects.splice(filters, 0, gone);
  await poll(page);
  await page.getByRole('main').getByRole('button', { name: 'Filtres de recherche' }).click();
  await expect(goesOn(page)).toBeVisible();

  settle();
  await expect(chief(page)).toHaveValue('Finalement, non.');
  await chief(page).press('End');
  await page.keyboard.type(' Range-les.');
  await goesOn(page).click();
  await expect(stop(page), 'nothing waits there any more').toHaveText('');
  await expect(name(page)).toBeFocused();
  await expect(chief(page)).toHaveValue('Finalement, non. Range-les.');
  expect(left(rig)).toEqual([['chief', addressed + 'Finalement, oui.']]);
});

test('What the owner goes on writing to an agent that works again is not taken from it with what waited for the Chief', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const filters = rig.subjects.findIndex(({ id }) => id === 't2');
  const works = { ...rig.subjects[filters] };
  const settle = await meets(page, rig, 'has its receipt');
  rig.subjects[filters] = works;
  await poll(page);
  await beside(page).getByRole('button', { name: 'Écrire à l’agent : Finalement, non.' }).click();
  await holds(field(page), 'Finalement, non.');
  await page.keyboard.type(' Range-les.');

  settle();
  await expect(chief(page), 'the Chief gets the words that were given').toHaveValue('Finalement, non.');
  await holds(field(page), 'Finalement, non. Range-les.');
  await page.reload();
  await expect(page.getByRole('navigation'), 'the keys of the app work').toBeVisible();
  await opens(page, 'Nora');
  await expect(beside(page).getByRole('button', { name: 'Écrire à l’agent : Finalement, non. Range-les.' })).toBeVisible();
  expect(left(rig)).toEqual([['chief', addressed + 'Finalement, oui.']]);
});

test('A long question leaves whole, and the bubble stays short', { tag: '@flow' }, async ({ page }) => {
  const long = 'Je garde les filtres dans l’adresse de la page, et je range la liste par date. '.repeat(20).trim();
  const rig = await start(page, [{ ...items[0], question: long }, { ...items[2], question: long }]);
  const reference = (id: string, answer: string) => `Réf : question:${id} « ${long} », répondu pour moi : « ${answer} »\n\nFinalement, non.`;
  const told = /^À propos de « Je garde les filtres dans .{100,190}… », répondu pour moi : « (Oui, garde-les dans l’adresse|Il ferme le panneau)\. »$/;
  await takesBack(page, 'Oui, garde-les');
  await page.keyboard.type('non.');
  await sends(page);
  await expect.poll(() => left(rig)).toEqual([['t2', reference('address', 'Oui, garde-les dans l’adresse.')]]);
  await expect(talk(page).getByRole('article').last().locator('[data-part=about]')).toHaveText(told);
  await takesBack(page, 'Il ferme le panneau.');
  await page.keyboard.type('non.');
  await sends(page);
  await expect.poll(() => left(rig).slice(1)).toEqual([['chief', reference('escape', 'Il ferme le panneau.')]]);
  await expect(page.locator('[data-part=message] [data-part=about]')).toHaveText(told);

  await takesBack(page, 'Oui, garde-les');
  await field(page).fill('Finalement, ' + 'range la liste '.repeat(460));
  await sends(page);
  await expect(line(page), 'its question was cut to let the words of the owner leave').toHaveCount(0);
  await expect(talk(page).getByRole('article').last().locator('[data-part=about]')).toHaveText(/^À propos de « Je garde les filtres dans .{100,190}… »$/);
});

test('Once the conversation is turned off, the decisions that show are only told', { tag: '@flow' }, async ({ page }) => {
  let off = false;
  await start(page, items, ({ desktop }) => void (off && (desktop.dialogue = false)));
  await door(page).click();
  const rows = decisions(page).getByRole('listitem');
  await expect(back(decisions(page), 'Échap ferme le panneau')).toBeVisible();
  off = true;
  await poll(page);
  await expect(decisions(page).getByRole('button', { name: 'Revenir dessus' })).toHaveCount(0);
  await expect(rows.nth(2).locator('p:last-child')).toHaveText('Navigation au clavier, hier, 21:07.');
});

test('Once the conversation is turned off, the third column takes no decision back either', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  let off = false;
  await start(page, items.slice(1, 3), ({ desktop }) => void (off && (desktop.dialogue = false)));
  await expect(back(list(page), 'Échap ferme le panneau')).toBeVisible();
  off = true;
  await poll(page);
  await expect(page.getByRole('button', { name: 'Revenir dessus' })).toHaveCount(0);
});

test('While nothing can leave, the owner goes on with what the app started, and it waits for the connection', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await start(page, items.slice(0, 2));
  await expect(back(list(page), 'Je garde les filtres')).toBeVisible();
  await connected(rig, false);
  await back(list(page), 'Je garde les filtres').click();
  await expect(name(page)).toHaveText('Nora');
  await holds(field(page), 'Finalement, ');
  await page.keyboard.type('non.');
  await page.keyboard.press('Enter');
  await connected(rig, true);
  await expect(field(page)).toHaveValue('Finalement, non.');
  await expect(line(page)).toHaveText('À propos de ' + address);
  expect(left(rig)).toEqual([]);
  await field(page).focus();
  await sends(page);
  await expect.poll(() => left(rig)).toEqual([['t2', addressed + 'Finalement, non.']]);
});

test('The agent that asks now is written to beside its question, which stays', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, [{ ...items[0], thread: 't0', asker: 'reparer-la-ci' }]);
  await takesBack(page, 'Je garde les filtres');
  await expect(name(page)).toHaveText('Reparer la ci');
  await holds(field(page), 'Finalement, ');
  await page.keyboard.type('1');
  await expect(field(page)).toHaveValue('Finalement, 1');
  await expect(request(page).getByRole('heading')).toHaveText('On corrige la cause de la panne, ou on retire le test ?');
  await expect(request(page).getByRole('radio', { checked: false })).toHaveCount(2);
  await expect(beside(page).locator('[data-target=top]')).toContainText('On corrige la cause de la panne, ou on retire le test ?');
  await sends(page);
  await expect(line(page)).toHaveCount(0);
  await expect.poll(() => left(rig)).toEqual([['t0', addressed + 'Finalement, 1']]);
  expect(rig.chat.decisions.calls, 'no answer left').toEqual([]);
});

test('« Y répondre » is filled beside the words that the app started, and gives way to those of the owner', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  rig.asks.push(place);
  await poll(page);
  await takesBack(page, 'Je garde les filtres');
  await holds(field(page), 'Finalement, ');
  await expect(beside(page).getByRole('button', { name: 'Y répondre' })).toBeVisible();
  expect(await filled(page)).toEqual(['Y répondre']);
  await page.keyboard.type('non.');
  expect(await filled(page)).toEqual(['Envoyer à Nora']);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`The decisions, the drafts and what they are about keep the shapes of the app, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    test.slow();
    await page.emulateMedia({ colorScheme });
    const rig = await start(page);
    const holdsItsShape = async (what: string, box: Locator) => {
      for (const [width, height] of sizes) {
        await page.setViewportSize({ width, height });
        await poll(page);
        const where = `${what}, ${width} px`;
        await expect(box, where).toBeVisible();
        for (const check of [shapes, tinted, faint, unmarked, raw]) expect(await check(page), `${where}, ${check.name}`).toEqual([]);
        expect(await faint(page, 'texts'), where).toEqual([]);
        expect((await filled(page)).length, where).toBeLessThanOrEqual(1);
        const wide = await box.evaluate((el) => [el, el.parentElement!].some((x) => x.scrollWidth > x.clientWidth + 1));
        expect(wide, where).toBe(false);
        const heights = await box
          .getByRole('button')
          .filter({ visible: true, hasNotText: 'Revenir dessus' })
          .evaluateAll((all) => all.map((el) => el.getBoundingClientRect().height));
        if (width < 521) expect(Math.min(44, ...heights), `${where}: a finger needs 44 px`).toBe(44);
      }
    };
    await door(page).click();
    await holdsItsShape('the page', decisions(page).getByRole('list'));
    await takesBack(page, 'Échap ferme le panneau');
    await decisions(page).getByRole('button', { name: 'Fermer Tranché pour toi' }).click();
    await holdsItsShape('the Chief', about(page));
    await takesBack(page, 'Je garde les filtres');
    await holdsItsShape('the agent', line(page));
    await page.keyboard.type('non.');
    await sends(page);
    await holdsItsShape('what was sent', talk(page).getByRole('article').last());
    await takesBack(page, 'Je trie par date');
    put('merged', rig.subjects.find(({ id }) => id === 't2')!);
    await holdsItsShape('the agent that has finished', stop(page));
  });
