import { expect, test, type Page } from '@playwright/test';
import { order, type factoryPeer } from './factory';
import { pocket, small } from './phone';
import { here, menu, open, places, visit } from './rig';
import { title } from './sheet';

const now = Date.parse('2026-12-15T10:00:00Z');
const view = (page: Page) => page.locator('[data-part=day]');
const newPage = (page: Page) => page.locator('[data-part=new-work-page]');
const row = (page: Page, title: string) => view(page).locator('[data-item]').filter({ hasText: title });
const form = (page: Page) => page.getByRole('form', { name: 'Nouveau travail' });
const request = (page: Page) => form(page).getByRole('textbox', { name: 'Demande' });
const project = (page: Page) => form(page).getByRole('combobox', { name: 'Projet' });
const name = (page: Page) => form(page).getByRole('button', { name: /^Nom du travail/ });
const renaming = (page: Page) => form(page).getByRole('textbox', { name: 'Nom du travail' });
/** The filled button of the page: what it does is what it says. */
const act = (page: Page) => form(page).locator('[type=submit]');

const csv = order('csv', 'building', now, { title: 'Exporter les factures en CSV', project: 'api' });
const start = (page: Page, peer: Partial<ReturnType<typeof factoryPeer>> = {}) =>
  open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, expects: true, projects: ['web', 'api'], orders: [csv], ...peer }),
  });
/** To the place of a work along the top, with the focus on the title of its sheet. */
async function leads(page: Page, words: string) {
  await expect(here(page)).toContainText(words);
  await expect(title(page)).toHaveText(words);
  await expect(title(page)).toBeFocused();
}
async function begin(page: Page, words: string) {
  await page.keyboard.press('n');
  await expect(request(page)).toBeFocused();
  await page.keyboard.type(words);
}

test('N opens the page of a new work from every space, ready to be written', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  for (const go of [() => visit(page, 'Aujourd’hui'), async () => { await visit(page, 'Aujourd’hui'); await page.keyboard.press('f'); }] as const) {
    await go();
    await page.keyboard.press('n');
    await expect(request(page)).toBeFocused();
    await expect(request(page)).toHaveValue('');
  }
  const box = request(page).locator('..');
  for (const one of [request(page), box]) await expect(one, 'its line alone tells it').toHaveCSS('outline-style', 'none');
  await page.emulateMedia({ contrast: 'more' });
  await expect(box, 'a whole ring for who asked for contrast').toHaveCSS('outline-style', 'solid');
});

test('Leaving a new work for Aujourd’hui and returning keeps what was written', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await begin(page, 'Trier la liste');
  await expect(here(page)).toHaveText(/^Nouveau travail/);
  await visit(page, 'Aujourd’hui');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await expect(request(page)).toHaveCount(0);
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue('Trier la liste');
});

test('N pressed while the space before is still being drawn has the sentence ready all the same', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await expect(page.getByRole('main')).toBeVisible();
  /** Its first drawing is on screen, and the rest comes in another task. */
  await page.evaluate(async () => {
    const press = (key: string) => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    press('f');
    await null;
    press('n');
  });
  await expect(request(page)).toBeFocused();
});

/** A key pressed once the menu is closed: it is still drawn, and still has the focus. In an object, the promise is not waited for: the watch is on before the key. */
const armed = async (page: Page, key: string) =>
  (await menu(page)).evaluateHandle((menu, key) => ({ pressed: new Promise<boolean>((done) => {
    new MutationObserver((_, watch) => {
      if (!menu.matches('[data-closed]')) return;
      watch.disconnect();
      const held = menu.contains(document.activeElement);
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
      done(held);
    }).observe(menu, { attributes: true });
  }) }), key);

test('N pressed while a menu leaves has the sentence ready all the same', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const watch = await armed(page, 'n');
  await page.keyboard.press('Escape');
  expect(await watch.evaluate(({ pressed }) => pressed), 'the menu had the focus').toBe(true);
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(request(page)).toBeFocused();
});

for (const [key, does] of [['n', 'goes before what was chosen'], ['x', 'leaves what was chosen to open']] as const)
  test(`${key.toUpperCase()} pressed while a menu leaves on a choice ${does}`, { tag: '@flow' }, async ({ page }) => {
    await start(page);
    const watch = await armed(page, key);
    await page.getByRole('menuitem', { name: 'Ce poste' }).press('Enter');
    expect(await watch.evaluate(({ pressed }) => pressed), 'the menu had the focus').toBe(true);
    await expect(page.getByRole('menu')).toHaveCount(0);
    const machine = page.getByRole('heading', { name: 'Ce poste', level: 1 });
    if (key === 'n') {
      await expect(request(page)).toBeFocused();
      await page.keyboard.type('Trier la liste');
      await expect(request(page)).toHaveValue('Trier la liste');
      await expect(machine).toHaveCount(0);
    } else {
      await expect(machine).toBeVisible();
      await expect(form(page)).toHaveCount(0);
    }
  });

test('N brings the sentence back in sight, from the end of a list and from the end of its page', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 420 });
  await start(page, { orders: Array.from({ length: 20 }, (_, i) => order(`o${i}`, 'building', now, { title: `Ordre ${i}`, project: 'api' })) });
  await row(page, 'Ordre').last().focus();
  await begin(page, 'Trier la liste de api');
  await expect(request(page), 'from the list').toBeInViewport({ ratio: 1 });
  await name(page).focus();
  await newPage(page).evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await expect(request(page)).not.toBeInViewport({ ratio: 1 });
  await page.keyboard.press('n');
  await expect(request(page)).toBeFocused();
  await expect(request(page), 'from its page').toBeInViewport({ ratio: 1 });
});

test('N stays a letter where one writes, and opens nothing behind a dialog or once the single keys are off', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const message = page.getByRole('textbox', { name: 'Message au Chief' });
  await message.press('n');
  await expect(message).toHaveValue('n');
  await page.getByRole('main').focus();
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help).toContainText('Nouveau travail');
  await page.keyboard.press('n');
  await expect(form(page)).toHaveCount(0);
  await help.getByRole('checkbox', { name: /Raccourcis à une touche/ }).uncheck();
  await page.keyboard.press('Escape');
  await expect(help).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('n');
  await expect(form(page)).toHaveCount(0);
});

test('The page says which project the sentence names, and the work starts there', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await page.keyboard.press('n');
  await expect(project(page)).toHaveValue('');
  await expect(act(page)).toBeDisabled();
  await page.keyboard.type('Dans api, trier la liste');
  await expect(project(page)).toHaveValue('api');
  await expect(form(page)).toContainText('lu dans ta phrase');
  await page.keyboard.press('Control+Enter');
  await leads(page, 'Dans api, trier la liste');
  expect(chat.factory.acted).toEqual([{ act: 'start', project: 'api', slug: 'dans-api-trier-la-liste', task: 'Dans api, trier la liste' }]);
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue('');
  await expect(project(page), 'the next one is asked about again').toHaveValue('');
});

test('A sentence that names no project, or two, is asked about, and starts nothing', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await begin(page, 'Trier la liste');
  await expect(form(page)).toContainText('ta phrase ne le dit pas');
  await expect(act(page)).toHaveAccessibleName('Choisir le projet');
  await page.keyboard.press('Control+Enter');
  await expect(project(page)).toBeFocused();
  await expect(project(page)).toHaveValue('');
  expect(chat.factory.acted).toEqual([]);
  await request(page).fill('Trier la liste de web et de api');
  await expect(form(page)).toContainText('ta phrase nomme web et api');
  await act(page).click();
  await expect(project(page)).toBeFocused();
  await expect(project(page)).toHaveValue('');
  expect(chat.factory.acted).toEqual([]);
  /** Leave the system picker before selecting by value. On macOS the page cannot direct keys to it. */
  await project(page).blur();
  await project(page).selectOption('web');
  await expect(project(page)).toHaveValue('web');
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
  expect(chat.factory.acted).toEqual([]);
  await act(page).press('Enter');
  await expect.poll(() => chat.factory.acted).toMatchObject([{ act: 'start', project: 'web' }]);
});

test('The project that the owner takes stays, and the page says when the sentence names another', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await page.keyboard.press('n');
  await project(page).selectOption('web');
  await request(page).fill('Trier la liste de api');
  await expect(form(page)).toContainText('ta phrase nomme api');
  await expect(project(page)).toHaveValue('web');
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
  await request(page).fill('Porter la liste de api dans web');
  await expect(form(page)).not.toContainText('ta phrase');
});

test('The words of an order that goes on lead to it, and start nothing', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await begin(page, csv.title!);
  await expect(act(page)).toHaveAccessibleName('Voir ce travail');
  await expect(form(page)).toContainText(`Déjà lancé avec ces mots dans api : ${csv.title}`);
  await page.keyboard.press('Control+Enter');
  await leads(page, csv.title!);

  await begin(page, csv.title!);
  await form(page).getByLabel('Résultat attendu').fill('Un fichier par mois');
  await act(page).click();
  await leads(page, csv.title!);
  await page.keyboard.press('n');
  await expect(request(page), 'what only this page has stays there').toHaveValue(csv.title!);
  await project(page).selectOption('web');
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
  expect(chat.factory.acted).toEqual([]);
});

test('The words of an order that was merged lead to it, until the work has another name', { tag: '@flow' }, async ({ page }) => {
  const menu = order('menu', 'delivered', now, { title: 'Garder le menu ouvert' });
  const { chat } = await start(page, { projects: ['web'], orders: [csv, menu] });
  await begin(page, menu.title!);
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
  await name(page).click();
  await renaming(page).fill('menu');
  await expect(form(page)).toContainText('Déjà fusionné sous ce nom.');
  await act(page).click();
  await leads(page, menu.title!);
  expect(chat.factory.acted).toEqual([]);
  await begin(page, menu.title!);
  await name(page).click();
  await renaming(page).fill('menu 2');
  await act(page).click();
  await expect.poll(() => chat.factory.acted).toMatchObject([{ act: 'start', slug: 'menu-2', task: menu.title }]);
});

test('A work that is close is said beside the act, which starts this one all the same', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page);
  const near = `Un travail proche avance déjà : ${csv.title}`;
  await begin(page, 'Exporter les factures de api en PDF');
  await expect(form(page)).toContainText(near);
  await expect(act(page)).toHaveAccessibleName('Lancer sur api');
  await form(page).getByRole('button', { name: csv.title! }).click();
  await leads(page, csv.title!);
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue('Exporter les factures de api en PDF');
  const held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect(act(page)).toHaveAccessibleName('Lancement…');
  await expect(form(page), 'the act keeps its place while it starts').toContainText(near);
  held.pass();
  await leads(page, 'Exporter les factures de api en PDF');
});

/** A launch from the page, whose answer the test holds. */
async function launched(page: Page) {
  const rig = await start(page, { follows: true });
  await begin(page, 'Trier la liste de api');
  const held = rig.holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.waiting).toBe(true);
  return { ...rig, held, arrives: () => rig.chat.factory.act({ act: 'start', project: 'api', slug: 'trier-la-liste-de-api', task: 'Trier la liste de api' }) };
}

test('An order opened before its confirmation still leads there when the owner returns to the launch', { tag: '@flow' }, async ({ page }) => {
  const { held, arrives } = await launched(page);
  arrives();
  await visit(page, 'Aujourd’hui');
  await row(page, 'Trier la liste').click();
  await leads(page, 'Trier la liste de api');
  await page.keyboard.press('n');
  await expect(act(page)).toHaveAccessibleName('Lancement…');
  held.pass();
  await leads(page, 'Trier la liste de api');
});

test('A launch whose answer was lost has its page all the same, once Fleet has it', { tag: '@flow' }, async ({ page }) => {
  const { chat, held, arrives } = await launched(page);
  arrives();
  await expect(act(page)).toHaveAccessibleName('Lancement…');
  await expect(form(page), 'nothing is said of the one that starts').not.toContainText('Déjà lancé');
  held.release('timeout');
  await leads(page, 'Trier la liste de api');
  expect(chat.factory.acted, 'it is not started again').toHaveLength(1);
});

test('A launch whose answer was lost is found again by its words', { tag: '@flow' }, async ({ page }) => {
  const { chat, held, arrives } = await launched(page);
  held.release('timeout');
  const lost = form(page).getByRole('alert').getByText('Pas parti : Fleet ne répond pas. Ta demande reste ici.');
  await expect(lost).toBeVisible();
  arrives();
  await expect(form(page), 'Fleet had it after all').toContainText('Déjà lancé avec ces mots');
  await expect(lost).toHaveCount(0);
  await project(page).selectOption('web');
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
  await expect(lost, 'the other project can have it all the same').toBeVisible();
  await project(page).selectOption('api');
  await expect(act(page)).toHaveAccessibleName('Voir ce travail');
  await request(page).focus();
  const starts = chat.factory.acted.length;
  await page.keyboard.press('Control+Enter');
  await leads(page, 'Trier la liste de api');
  expect(chat.factory.acted, 'it is opened, and not started again').toHaveLength(starts);
});

test('A request that starts with a line of signs alone goes by the name that its owner writes', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page);
  await begin(page, '');
  await request(page).fill('###\nTrier la liste de web');
  await name(page).click();
  await renaming(page).fill('Tri des listes');
  const list = holdRequest('orders');
  await renaming(page).press('Control+Enter');
  const tab = places(page).locator('[data-part=tabs] [data-part=tab-name]');
  await expect(tab, 'before the list has it').toHaveText('tri-des-listes');
  list.pass();
  await leads(page, 'tri-des-listes');
  await expect(tab).toHaveText('tri-des-listes');
});

test('Who comes back before the answer finds the launch on its way, then what came of it', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page);
  const away = () => visit(page, 'Aujourd’hui');
  await begin(page, 'Trier la liste de api');
  let held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.waiting).toBe(true);
  await away();
  await expect(form(page)).toHaveCount(0);
  await page.keyboard.press('n');
  await expect(act(page)).toHaveAccessibleName('Lancement…');
  await expect(name(page), 'under another name it would start twice').toBeDisabled();
  await away();
  held.release({ version: 1, order: null, refused: 'project api has 2 repos: pass --repo' });
  await page.keyboard.press('n');
  await expect(form(page).getByRole('alert')).toContainText('Ce projet a plusieurs dépôts');
  await expect(request(page)).toHaveValue('Trier la liste de api');
  await away();
  await page.keyboard.press('n');
  await expect(request(page)).toBeFocused();
  await expect(form(page).getByRole('alert'), 'it was read').toHaveCount(0);

  held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.waiting).toBe(true);
  await away();
  await row(page, csv.title!).click();
  held.pass();
  await expect(places(page).locator('[data-tab]').filter({ hasText: 'Trier la liste de api' })).toBeVisible();
  await leads(page, csv.title!);
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue('');
  expect(chat.factory.acted).toHaveLength(1);
});

test('A work that starts takes no word away from who writes to the Chief meanwhile', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 420 });
  const { holdRequest } = await start(page, { orders: Array.from({ length: 20 }, (_, i) => order(`o${i}`, 'building', now, { title: `Ordre ${i}`, project: 'api' })) });
  await begin(page, 'Trier la liste de api');
  const held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.waiting).toBe(true);
  await newPage(page).evaluate((el) => el.scrollTo(0, el.scrollHeight));
  const message = page.getByRole('textbox', { name: 'Message au Chief' });
  await message.click();
  held.pass();
  await expect(places(page).locator('[data-tab]').filter({ hasText: 'Trier la liste de api' })).toBeVisible();
  await expect(view(page)).toBeVisible();
  await page.keyboard.type('Où en est la liste ?');
  await expect(message).toHaveValue('Où en est la liste ?');
});

for (const writes of [false, true])
  test(`Until what has just started is read, the page around its sentence stays${writes ? ', and after it for who writes to the Chief' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { chat } = await start(page);
    let read = () => {};
    const held = new Promise<void>((done) => (read = done));
    const { handle } = chat.factory;
    chat.factory.handle = async (q) => {
      await held;
      return handle(q);
    };
    await begin(page, 'Trier la liste de api');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByText('Lecture de l’ordre…')).toBeVisible();
    const message = page.getByRole('textbox', { name: 'Message au Chief' });
    await expect(message, 'the Chief beside too').toBeVisible();
    if (writes) {
      await message.click();
      await page.keyboard.type('Où en est');
    }
    read();
    if (writes) {
      await expect(row(page, 'Trier la liste')).toBeVisible();
      await page.keyboard.type(' la liste ?');
      await expect(message).toHaveValue('Où en est la liste ?');
      await expect(places(page).locator('[data-tab]').filter({ hasText: 'Trier la liste de api' })).toBeVisible();
      return;
    }
    await leads(page, 'Trier la liste de api');
    await expect(message).toBeHidden();
  });

test('A launch from the name of the work goes on when the field of the name is left', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page);
  await begin(page, 'Trier la liste de api');
  await name(page).click();
  await renaming(page).fill('Tri');
  const held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await expect(renaming(page), 'the focus waits there for the answer').toBeFocused();
  await page.keyboard.press('Tab');
  await expect(renaming(page)).toHaveCount(0);
  held.pass();
  await leads(page, 'Trier la liste de api');
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue('');
});

test('A request written for a project that takes no more asks for another one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page);
  await begin(page, 'Copier le logo de web');
  await project(page).selectOption('api');
  await expect(act(page)).toHaveAccessibleName('Lancer sur api');
  chat.factory.projects = ['web'];
  await page.clock.runFor(61_000);
  await expect(act(page), 'the sentence does not take over from its owner').toHaveAccessibleName('Choisir le projet');
  await expect(form(page)).toContainText('api ne prend plus de travail');
  await project(page).selectOption('web');
  await expect(act(page)).toHaveAccessibleName('Lancer sur web');
});

test('While it starts, the page stays as it was sent, and its request is there once refused', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, holdRequest } = await start(page, { follows: true });
  await begin(page, csv.title!);
  await project(page).selectOption('web');
  await page.clock.pauseAt(now + 60_000);
  const held = holdRequest('order');
  await act(page).click();
  await expect.poll(held.waiting).toBe(true);
  chat.factory.projects = ['api'];
  chat.factory.orders.push(order('menu', 'building', now, { title: 'Garder le menu ouvert' }));
  await page.clock.runFor(2000);
  await expect(project(page)).toHaveValue('web');
  await expect(form(page)).toContainText(`Un travail proche avance déjà dans api : ${csv.title}`);
  await form(page).getByRole('button', { name: csv.title! }).click();
  await leads(page, csv.title!);
  held.release({ version: 1, order: null, refused: 'order start refused: project web takes no order; set `orders: true` in its file' });
  await page.keyboard.press('n');
  await expect(request(page)).toHaveValue(csv.title!);
});

test('What is written stays as it is while it starts, and once it is refused', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page);
  await begin(page, 'Trier la liste de api');
  const held = holdRequest('order');
  await page.keyboard.press('Control+Enter');
  await expect(act(page)).toHaveAccessibleName('Lancement…');
  await page.keyboard.type(' par nom');
  await expect(request(page)).toHaveValue('Trier la liste de api');
  held.release({ version: 1, order: null, refused: 'project api has 2 repos: pass --repo' });
  await expect(form(page).getByRole('alert')).toHaveText(/^Fleet ne l’a pas lancé\. Ce projet a plusieurs dépôts.*\. Ta demande reste ici\.$/);
  await expect(form(page).getByRole('alert').locator('[data-tone=destructive]'), 'its sign alone is red').toHaveText('');
  await page.keyboard.type(' par nom');
  await expect(request(page)).toHaveValue('Trier la liste de api par nom');
  await project(page).selectOption('web');
  await expect(form(page).getByRole('alert'), 'it was said of the other project').toHaveCount(0);
});

test('Offline, the request stays and its act waits', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { state } = await start(page);
  await begin(page, 'Trier la liste de api');
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(form(page)).toContainText('Fleet ne répond plus : ta demande reste ici.');
  await expect(act(page)).toBeDisabled();
  state.offline = false;
  await page.clock.runFor(61_000);
  await expect(act(page)).toBeEnabled();
  await expect(request(page)).toHaveValue('Trier la liste de api');
});

test('The name follows the sentence until the owner writes another', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await begin(page, 'Trier la liste');
  await expect(name(page)).toHaveText('trier-la-liste');
  await name(page).click();
  await renaming(page).fill('Clients');
  await renaming(page).press('Escape');
  await expect(name(page)).toHaveText('trier-la-liste');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await renaming(page).fill('Clients à trier');
  await renaming(page).press('Enter');
  await request(page).fill('Trier les clients de web');
  await expect(name(page)).toHaveText('clients-a-trier');
  await name(page).click();
  await renaming(page).fill('clients--v2');
  await renaming(page).press('Enter');
  await expect(name(page), 'a name that Fleet takes stays as it is').toHaveText('clients--v2');
  await name(page).click();
  await renaming(page).fill('');
  await request(page).focus();
  await expect(name(page)).toHaveText('trier-les-clients-de-web');
  await name(page).click();
  await renaming(page).fill('');
  await renaming(page).press('Control+Enter');
  await expect.poll(() => chat.factory.acted).toMatchObject([{ act: 'start', slug: 'trier-les-clients-de-web' }]);
});

test.describe('On a phone', () => {
  test.use(small);
  test('what is under the sentence keeps its place when its words come', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await steady(page);
  });
  for (const [width, height] of [[360, 456], [780, 160]])
    test(`a long request ends over its line in ${width} x ${height}`, { tag: '@flow' }, async ({ page }) => {
      await pocket(page);
      await page.setViewportSize({ width, height });
      await start(page);
      await page.keyboard.press('n');
      await request(page).tap();
      await page.keyboard.insertText('Une ligne de la demande\n'.repeat(20) + 'La dernièr');
      /** WebKit follows the caret of a key, and not the one of a text put there by the test. */
      await page.keyboard.type('e');
      const read = () =>
        request(page).evaluate((el: HTMLElement) => ({
          ended: el.scrollHeight - el.clientHeight - el.scrollTop < 2,
          gap: el.parentElement!.offsetHeight - el.clientHeight,
          lines: el.clientHeight / parseFloat(getComputedStyle(el).lineHeight),
        }));
      await expect.poll(read).toMatchObject(height < 320 ? { ended: true, gap: 4, lines: 3 } : { ended: true, gap: 10, lines: 9 });
    });
});
test('What is under the sentence keeps its place when its words come', { tag: '@flow' }, ({ page }) => steady(page));
/** From the page that waits for its first word, to one whose project is read and whose name is being changed. */
async function steady(page: Page) {
  await start(page);
  await page.keyboard.press('n');
  const place = () =>
    form(page).locator('[data-part=phrase]').evaluate((el) => {
      const { top, bottom } = el.getBoundingClientRect();
      return [top, bottom].map(Math.round);
    });
  await expect(request(page)).toBeVisible();
  const before = await place();
  await request(page).fill('Trier la liste');
  await expect(name(page)).toHaveText('trier-la-liste');
  expect(await place(), 'named').toEqual(before);
  await request(page).fill('Trier la liste de api');
  await expect(project(page)).toHaveValue('api');
  expect(await place(), 'read').toEqual(before);
  await name(page).click();
  await expect(renaming(page)).toBeFocused();
  expect(await place(), 'renamed').toEqual(before);
}

test('A long request leaves its act in sight in a low window', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 420 });
  await start(page);
  await page.keyboard.press('n');
  await request(page).fill('Une ligne de la demande\n'.repeat(40));
  await expect(act(page)).toBeInViewport({ ratio: 1 });
  expect(await act(page).evaluate((el) => el.contains(document.elementFromPoint(el.getBoundingClientRect().x + 8, el.getBoundingClientRect().y + 8)))).toBe(true);
});

for (const reducedMotion of ['no-preference', 'reduce'] as const)
  test(`The page of what has just started ${reducedMotion === 'reduce' ? 'is there at once for who asked for stillness' : 'rises from under the sentence'}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await page.addInitScript(() => {
      const moves: unknown[] = [];
      Object.assign(window, { moves });
      const animate = Element.prototype.animate;
      Element.prototype.animate = function (frames, how) {
        if (this.matches('[data-part=sheet]')) moves.push([(frames as Keyframe[])[0], (how as KeyframeAnimationOptions).duration]);
        return animate.call(this, frames, how);
      };
    });
    await start(page);
    await begin(page, 'Trier la liste de api');
    await page.keyboard.press('Control+Enter');
    await leads(page, 'Trier la liste de api');
    expect(await page.evaluate(() => (window as unknown as { moves: unknown[] }).moves)).toEqual(reducedMotion === 'reduce' ? [] : [[{ opacity: 0.3, translate: '0 1.5rem' }, 240]]);
  });
