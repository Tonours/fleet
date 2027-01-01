import { expect, test, type Page } from '@playwright/test';
import { referenceIndex, textReferences } from '../src/references';
import { every } from './beside';
import { afterWorkspaceResize, headline, open, request, seedMessages } from './rig';
import { personal, personalPage } from './personal';

type LinkWindow = Window & {
  __TAURI_INTERNALS__: { invoke(name: string, args: Record<string, unknown>): Promise<unknown> };
  opened: string[];
};

async function observeLinks(page: Page) {
  await page.evaluate(() => {
    const host = window as unknown as LinkWindow;
    const native = host.__TAURI_INTERNALS__;
    const invoke = native.invoke;
    host.opened = [];
    native.invoke = (name, args) => name === 'open_web_link'
      ? Promise.resolve(host.opened.push(String(args.url)))
      : invoke(name, args);
  });
}
const opened = (page: Page) => page.evaluate(() => (window as unknown as LinkWindow).opened);

test('Fleet resolves lists in their repository, previews current facts and never fetches a preview', { tag: '@flow' }, async ({ page }) => {
  const requests: string[] = [];
  page.on('request', r => { if (!r.url().startsWith('https://fleet.test/') && !r.url().startsWith('data:')) requests.push(r.url()); });
  let title = 'Affiner les droits';
  const rig = await open(page, b => {
    b.needsYou.questions.items = [];
    b.prs!.groups![0].items[0].title = title;
  }, true, true);
  await observeLinks(page);
  seedMessages(rig.chat, 1);
  rig.chat.turns[0].message = 'Regarde atelier/docs#42 et PRD-19';
  rig.chat.turns[0].reply = [
    'Indécis #42, puis `#42`.',
    '**atelier/portail (29)** : voir #42, #95.',
    '- Suite : #94, #43',
    '**atelier/docs**',
    '- Vérifier #42.',
    '[Ma PR](https://github.com/atelier/portail/pull/42#discussion_r42)',
    'https://linear.app/atelier/issue/ENG-12/revoir-le-menu',
    '[guide](https://example.org/help) [non](javascript:alert(1)) ![image](https://example.org/a)',
    '~~~\nPRD-19 #95\n~~~',
  ].join('\n\n');
  await rig.refresh();
  const turn = page.locator('[data-part=message]');
  const refs = turn.getByRole('link');
  await expect(refs).toHaveCount(10);
  await expect(turn.locator('img,a,iframe,script')).toHaveCount(0);
  await expect(turn.getByRole('link', { name: /Revoir le menu/i })).toBeVisible();
  const first = turn.getByRole('link', { name: '#42', exact: true }).first();
  await turn.getByRole('link', {name: 'PRD-19', exact: true}).focus();
  await page.keyboard.press('Tab');
  await expect(first).toBeFocused();
  await expect(page.getByRole('tooltip')).toContainText(title);
  title = 'Droits mis à jour';
  await page.keyboard.press('Escape');
  await expect(page.locator('[role=tooltip]')).toHaveCount(0);
  await rig.refresh();
  await first.hover();
  await expect(page.getByRole('tooltip')).toContainText(title);
  expect(await opened(page)).toEqual([]);
  await first.press('Enter');
  await turn.getByRole('link', { name: '#42', exact: true }).last().click();
  await turn.getByRole('link', { name: /Ma PR/ }).click();
  await turn.getByRole('link', { name: /PRD-19/ }).click();
  await turn.getByRole('link', { name: /guide/ }).click();
  expect(await opened(page)).toEqual([
    'https://github.com/atelier/portail/pull/42', 'https://github.com/atelier/docs/pull/42',
    'https://github.com/atelier/portail/pull/42#discussion_r42',
    'https://linear.app/issue/PRD-19', 'https://example.org/help',
  ]);
  expect(requests).toEqual([]);
});

test('A link is a card when it has a whole line, and a word in the cell of a table or in a sentence', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await open(page, (b) => { b.needsYou.questions.items = []; }, true, true);
  await observeLinks(page);
  seedMessages(rig.chat, 1);
  const pull = (n: number) => `https://github.com/atelier/portail/pull/${n}`;
  const reason = 'Elle attend une release en production, et je ne peux pas confirmer ce déploiement depuis ici. '.repeat(2);
  rig.chat.turns[0].reply = [
    `| PR | Raison |\n| --- | --- |\n| [#42](${pull(42)}) | ${reason} |\n| **[#43](${pull(43)})** | ${reason} |\n| ${pull(44)} | ${reason} |`,
    `La suite est dans **[#45](${pull(45)})**, puis on verra.`,
    `[Ma PR](${pull(46)})`,
    `- **[La tienne](${pull(47)})**`,
  ].join('\n\n');
  await rig.refresh();
  const turn = page.locator('[data-part=message]');
  const cells = turn.getByRole('cell').getByRole('link');
  await expect(cells).toHaveText(['#42', '#43', 'atelier/portail#44']);
  for (const link of [...await cells.all(), turn.getByRole('link', { name: '#45', exact: true })])
    expect(await link.evaluate((el) => el.getClientRects().length), 'on one line').toBe(1);
  await expect(turn.getByRole('link', { name: 'GitHub · ' })).toHaveText([/Ma PR/, /La tienne/]);
  await cells.first().hover();
  await expect(page.getByRole('tooltip')).toContainText('atelier/portail#42');
  await cells.first().click();
  expect(await opened(page)).toEqual([pull(42)]);
});

test('GitHub task lists keep nested checked and unchecked states in PRs, comments and reviews', { tag: '@flow' }, async ({ page }) => {
  const tasks = '- [x] Livré **hier**\n- [ ] À faire\n  - [X] Tester #57\n- Normal';
  const rig = await open(page, b => {
    personal(b);
    b.desktop.history.items[0].note = tasks;
  }, true);
  await observeLinks(page);
  const request = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect.poll(request.calls).toBe(1);
  const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
  if (!('detail' in reply)) throw new Error('missing fixture');
  reply.detail.body = tasks;
  reply.detail.comments.items[0].text = tasks;
  request.release(reply);
  const panel = page.getByRole('region', { name: 'Détail GitHub' });
  const review = page.getByRole('region', { name: 'Détail de la review' });
  for (const [step, section] of [
    panel.locator('[data-step=description]'),
    panel.locator('[data-step=reviewing]'),
    review,
  ].entries()) {
    const boxes = section.getByRole('checkbox');
    await expect(boxes).toHaveCount(3);
    await expect(boxes.nth(0)).toBeChecked();
    await expect(boxes.nth(1)).not.toBeChecked();
    await expect(boxes.nth(2)).toBeChecked();
    await expect(boxes.nth(0)).toBeDisabled();
    await expect(section).not.toContainText('[x]');
    await section.getByRole('link', { name: '#57' }).click();
    if (step === 1) {
      await page.keyboard.press('3');
      await page.locator('[data-part=reviews-desk] button[data-item]').first().click();
    }
  }
  expect(await opened(page)).toEqual(['portail','portail','docs'].map(repo => 'https://github.com/atelier/' + repo + '/pull/57'));
});

test('A running step can grow in place, and the reader can resume following', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, b => { b.needsYou.questions.items = []; }, true, true);
  seedMessages(rig.chat, 10);
  let detail = 'Début';
  const handle = rig.chat.handle;
  rig.chat.handle = q => {
    const response = handle(q);
    if (q.conversation && response && typeof response === 'object' && 'turns' in response) {
      const data = structuredClone(response) as { turns: Record<string, unknown>[] };
      Object.assign(data.turns.at(-1)!, { state: 'pending', live: { text: 'Analyse', steps: [
        { id: 'thought', kind: 'thinking', status: 'running', title: 'Réflexion', detail },
      ] } });
      return data as unknown as typeof response;
    }
    return response;
  };
  await rig.refresh();
  const main = page.getByRole('main');
  const gap = () => main.evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop);
  await expect(page.getByText('Début', {exact:true})).toBeVisible();
  await expect.poll(gap).toBeLessThan(2);
  detail = 'Vérification\n'.repeat(9);
  await expect(page.locator('[data-part=turn-steps]')).toContainText('Vérification Vérification');
  await expect.poll(gap).toBeLessThan(2);
  await main.evaluate(el => el.scrollTop -= 250);
  const held = await main.evaluate(el => el.scrollTop);
  detail = 'Terminé';
  await expect(page.locator('[data-part=turn-steps]')).toContainText(detail);
  expect(await main.evaluate(el => el.scrollTop)).toBeCloseTo(held, 0);
  await page.getByRole('button', { name: 'Dernier message' }).click();
  await expect.poll(gap).toBeLessThan(2);
});

test('From the middle of a long last message, « Dernier message » shows its end', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 700 });
  const rig = await open(page, b => { b.needsYou.questions.items = []; }, true, true, { prepare: chat => seedMessages(chat, 3) });
  const handle = rig.chat.handle;
  rig.chat.handle = q => {
    const response = handle(q);
    if (q.message) rig.chat.turns.at(-1)!.reply = Array.from({ length: 40 }, (_, i) => `Ligne ${i + 1}`).join('\n\n');
    return response;
  };
  await page.getByRole('textbox', { name: 'Message à Fleet' }).fill('Tout le détail ?');
  await page.keyboard.press('Enter');
  const last = page.locator('[data-part=message]').last();
  await expect(last).toContainText('Ligne 40');
  await last.getByText('Ligne 15', { exact: true }).evaluate(el => el.scrollIntoView({ block: 'center' }));
  await expect(last.getByText('Ligne 40', { exact: true })).not.toBeInViewport();
  const resume = page.getByRole('button', { name: 'Dernier message' });
  await resume.click();
  await expect(last.getByText('Ligne 40', { exact: true })).toBeInViewport({ ratio: 1 });
  await expect(resume).toHaveCount(0);
});

test('Revealing the resume control never moves the reader', { tag: '@flow' }, async ({ page }) => {
  await open(page, b => { b.needsYou.questions.items = []; }, true, true, { prepare: chat => seedMessages(chat, 10) });
  const main = page.getByRole('main');
  // An empty transcript cannot scroll, and the messages then open at the end: nobody has left it yet.
  await expect(page.locator('[data-part=message]').last()).toContainText('Tour 9');
  await expect(page.locator('[data-part=return]')).toBeAttached();
  const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
  const resume = page.getByRole('button', { name: 'Dernier message' });
  const long = 'Ligne\n'.repeat(12);
  for (const [height, draft, file] of [[720, ''], [480, ''], [480, long], [480, long, 'notes.txt']] as const) {
    await page.setViewportSize({ width: 1280, height });
    await composer.fill(draft);
    if (file) {
      await page.locator('input[type=file]').setInputFiles({ name: file, mimeType: 'text/plain', buffer: Buffer.from('x') });
      await expect(page.locator('[data-part=composer]')).toContainText(file);
    }
    await composer.blur();
    /** The app learns the new sizes with the next frame. Before it, the place aimed at is the end that it still knows. */
    await afterWorkspaceResize(page);
    /** The return comes after the last message: past both. */
    const held = await main.evaluate(el => el.scrollTop = el.scrollHeight - el.clientHeight - 240);
    await expect(resume).toBeVisible();
    await resume.scrollIntoViewIfNeeded();
    expect(await main.evaluate(el => el.scrollTop)).toBeCloseTo(held, 0);
    await expect(resume).toBeInViewport({ ratio: 1 });
    await resume.focus();
    expect(await main.evaluate(el => el.scrollTop)).toBeCloseTo(held, 0);
    await expect(resume).toBeInViewport({ ratio: 1 });
  }
  /**
   * One pixel shorter, the field scrolls away with the text: nothing hangs over it, and the reader stays. The opening
   * goes from over the messages to under them, before this scroll or just after it: the place of a message tells
   * whether the reader has moved, the scroll alone does not.
   */
  await page.setViewportSize({ width: 1280, height: 479 });
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  const read = page.locator('[data-part=message]').nth(2);
  const held = await read.evaluate(el => {
    el.closest('main')!.scrollTop = 200;
    return el.getBoundingClientRect().top;
  });
  await expect(page.locator('[data-part=message]').last()).not.toBeInViewport();
  await expect(resume).toHaveCount(0);
  await expect(read).toBeInViewport();
  expect(await read.evaluate(el => el.getBoundingClientRect().top)).toBeCloseTo(held, 0);
});

test('Revealing a control of the foot or of the head leaves the reader in place while a decision is on screen', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1240 });
  const rig = await open(page, undefined, true, true);
  seedMessages(rig.chat, 3);
  await rig.refresh();
  const main = page.getByRole('main');
  const composer = page.locator('[data-part=composer]');
  await page.getByRole('textbox', { name: 'Message à Fleet' }).fill('Ligne\n'.repeat(12));
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await expect(composer).toContainText('notes.txt');
  await composer.getByRole('textbox').blur();
  const still = () => expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(60);
  await main.evaluate((el) => (el.scrollTop = 60));
  await still();
  for (const control of [
    page.getByRole('button', { name: 'Dernier message' }),
    composer.getByRole('button', { name: 'Envoyer', exact: true }),
    composer.getByRole('textbox'),
    headline(page),
    request(page).getByRole('button', { name: 'Interface', exact: true }),
  ]) {
    await expect(control).toBeInViewport({ ratio: 1 });
    await control.scrollIntoViewIfNeeded();
    await still();
    await control.evaluate((el) => el.scrollIntoView({ block: 'nearest' }));
    await still();
  }
  /** By keyboard, even when the field is higher than what shows of the conversation. */
  await page.setViewportSize({ width: 1440, height: 1080 });
  await page.getByRole('button', { name: 'Dernier message' }).focus();
  for (let i = 0; i < 5; i++) {
    await page.keyboard.press('Tab');
    await still();
  }
  await expect(composer.getByRole('button', { name: 'Agrandir le champ' })).toBeFocused();
  await page.keyboard.press('Tab');
  await still();
  await expect(composer.getByRole('button', { name: 'Envoyer', exact: true })).toBeFocused();
  await headline(page).focus();
  await page.keyboard.press('/');
  await expect(composer.getByRole('textbox')).toBeFocused();
  await still();
  /** Under 40 px of conversation the return would be cut in two: it waits for its room. */
  await page.setViewportSize({ width: 1440, height: 860 });
  await expect(page.getByRole('button', { name: 'Dernier message' })).toHaveCount(0);
});

test('« Tous les sujets » follows the agents without moving the conversation', { tag: '@flow' }, async ({ page }) => {
  let running = true;
  await page.setViewportSize({width: 2560,height:1440});
  const rig = await open(page, b => {
    b.desktop.agents = [
      {name:'Iris',project:'Portail',state:running ? 'running' : 'ok',fact:'Analyse CI'},
      {name:'Oscar',project:'Docs',state:'none',fact:'Jamais exécuté'},
    ];
    b.desktop.missions = [];
  }, true, true);
  const agents = await every(page);
  await expect(agents).toContainText('Iris');
  await expect(agents).not.toContainText('Oscar');
  await expect(page.getByRole('radio').first()).toBeAttached();
  await expect(page.locator('[data-part=return]')).toBeAttached();
  const chat = page.locator('[data-part=transcript]');
  const before = (await chat.boundingBox())!;
  const frame = (await agents.boundingBox())!;
  expect(frame.x).toBeGreaterThan(before.x + before.width);
  expect(frame.x + frame.width).toBe(2560);
  running = false;
  await rig.refresh();
  await expect(agents).not.toContainText('Iris');
  expect([await chat.boundingBox(), await agents.boundingBox()]).toEqual([before, frame]);
  await page.keyboard.press('p');
  await expect(agents).toBeHidden();
  await page.keyboard.press('1');
  await expect(agents).toBeVisible();
  await page.setViewportSize({width:2199,height:1300});
  await expect(agents).toBeVisible();
  // The column hears of the new size after the window does.
  await expect.poll(async () => { const { x, width } = (await agents.boundingBox())!; return x + width; }).toBe(2199);
  const { x } = (await agents.boundingBox())!;
  const split = page.locator('[data-part=split]');
  expect((await split.locator(':scope > :first-child').boundingBox())!.width).toBeLessThanOrEqual(x);
});

test('Inline and inherited GitHub references outside the work scope stay plain text', { tag: '@component' }, () => {
  const index = referenceIndex();
  index.owners.add('atelier');
  index.numbers.set('5', 'atelier/docs');
  expect(textReferences('#5', index, 'outside/docs')).toEqual(['#5']);
  expect(textReferences('outside/docs #4 et #5, puis Atelier/api#6', index, 'atelier/docs')).toEqual([
    'outside/docs #4 et #5, puis ',
    { text: 'Atelier/api#6', url: 'https://github.com/Atelier/api/pull/6' },
  ]);
});

test('Work scope keeps only exact owners clickable, including historical messages', { tag: '@flow' }, async ({page}) => {
  const rig = await open(page, b => {
    b.needsYou.questions.items = [];
    b.desktop.githubOrgs = ['ForestAdmin'];
  }, true, true);
  seedMessages(rig.chat, 1);
  rig.chat.turns[0].reply = [
    '**ForestAdmin/api (2)**',
    '- Vérifier #17 et #18.',
    '**Tonours/fleet (1)**',
    '- Personnel #17.',
    '[Externe](https://github.com/ForestAdmin-labs/api/pull/42)',
    'forestadmin/docs#25 et prd-27.',
    'À part, Tonours/fleet #19 et #20, puis ForestAdmin-labs/api#21.',
    'UTF-8 SHA-256 ISO-8601 HTTP-2 ES-2022.',
  ].join('\n\n');
  await observeLinks(page);
  await rig.refresh();
  const turn = page.locator('[data-part=message]');
  await expect(turn).toContainText('Personnel #17');
  await expect(turn).toContainText('https://github.com/ForestAdmin-labs/api/pull/42');
  const links = turn.getByRole('link');
  await expect(links).toHaveCount(4);
  for (const link of await links.all()) await link.click();
  expect(await opened(page)).toEqual([
    'https://github.com/ForestAdmin/api/pull/17', 'https://github.com/ForestAdmin/api/pull/18',
    'https://github.com/forestadmin/docs/pull/25', 'https://linear.app/issue/PRD-27',
  ]);
});

test('Readable transcript and motion preferences on a wide window', { tag: '@component' }, async ({page}) => {
  await page.setViewportSize({ width: 1920, height: 980 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const rig = await open(page, b => {
    b.needsYou.questions.items = [];
    b.desktop.agents = [];
    b.desktop.missions = b.desktop.missions.slice(0, 1);
    b.desktop.agentDialogue = true;
    const worker = b.desktop.missions[0].members[0];
    Object.assign(worker, {generation: 'a'.repeat(64), privateRoot: 'parent'});
    worker.pane = {agent: 'Iris', state: 'working', harness: 'Codex'};
    worker.stage = 'code';
    worker.state = 'working';
  }, true, true);
  seedMessages(rig.chat, 1);
  rig.chat.turns[0].reply = 'Une réponse.\n\nUn autre paragraphe avec PRD-101.';
  await rig.refresh();
  const text = page.locator('[data-part=message] .reading-copy p').last();
  await expect(text).toHaveCSS('font-size', '16px');
  await expect(text).toHaveCSS('line-height', '24px');
  await expect(text.getByRole('link')).toHaveCSS('transition-duration', '0s');
  await page.setViewportSize({ width: 2560, height: 1440 });
  const list = await every(page);
  await expect(list).toHaveCSS('animation-name', 'none');
  await expect(list.getByRole('button', { name: /^Iris/ })).toHaveCSS('transition-duration', '0s');
});

test('Linear previews use the matching workspace ticket and refuse ambiguous keys', { tag: '@flow' }, async ({page}) => {
  let ambiguous = false;
  let unscoped = false;
  const url = 'https://linear.app/atelier/issue/NAV-17/export';
  const rig = await open(page, b => {
    b.needsYou.questions.items = [];
    b.desktop.missions[0].ticket = {identifier: 'NAV-17', title: 'Exporter une vue', url};
    if (ambiguous) {
      b.desktop.missions[1].ticket = {
        identifier: 'NAV-17', title: 'Autre équipe', url: 'https://linear.app/ailleurs/issue/NAV-17',
      };
    }
    // A later URL without a workspace cannot resolve the conflict.
    if (unscoped) {
      b.desktop.missions.push({
        ...b.desktop.missions[0], id: 'third', members: [],
        ticket: {identifier: 'NAV-17', title: 'Sans espace', url: 'https://linear.app/issue/NAV-17'},
      });
    }
  }, true, true);
  await observeLinks(page);
  seedMessages(rig.chat, 1);
  rig.chat.turns[0].reply = 'Suivre NAV-17.';
  await rig.refresh();
  const link = page.locator('[data-part=message]').getByRole('link');
  await link.hover();
  await expect(page.getByRole('tooltip')).toContainText('Exporter une vue');
  await link.click();
  expect(await opened(page)).toEqual([url]);
  ambiguous = true;
  await rig.refresh();
  await expect(link).toHaveCount(0);
  unscoped = true;
  await rig.refresh();
  await expect(link).toHaveCount(0);
});
