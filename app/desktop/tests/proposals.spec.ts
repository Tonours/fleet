import { expect, test, type Page } from '@playwright/test';
import type { Proposal } from '../src/proposals';
import { entries } from './queue';
import { find, open, poll } from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const view = (page: Page) => page.getByRole('dialog', { name: 'Toutes les demandes' });
const rows = (page: Page) => view(page).locator('[data-reference]');
const detail = (page: Page) => view(page).getByRole('region', { name: 'Proposition' });
const ask = (page: Page) => page.getByRole('alertdialog');

const proposal = (id: string, over: Partial<Proposal> = {}): Proposal => ({
  id,
  agent: 'ops',
  project: 'portail',
  tool: 'github.comment',
  args: { repo: 'atelier/portail', number: 42, body: 'Première ligne\nSeconde ligne' },
  summary: 'Répondre à la review',
  preconditions: [{ kind: 'pr-open', repo: 'atelier/portail', number: 42 }],
  status: 'pending',
  createdAt: new Date(now - 60_000).toISOString(),
  expiresAt: new Date(now + 3_600_000).toISOString(),
  ...over,
});

async function start(page: Page, over: Partial<Proposal> = {}, { decides = true } = {}) {
  const rig = await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 3, now, 'p');
      if (decides) queue.proposals = Object.fromEntries(['p0', 'p1', 'p2'].map((id) => [id, proposal(id, over)]));
    },
  });
  await find(page, 'Toutes les demandes');
  await expect(rows(page)).toHaveCount(3);
  return { ...rig, queue: rig.chat.queue };
}

async function read(page: Page) {
  await rows(page).nth(1).click();
  await expect(view(page).getByRole('heading', { name: /^Autoriser l’action/ })).toBeFocused();
}

async function approve(page: Page) {
  await detail(page).getByRole('radio', { name: /Approuver/ }).check();
  await detail(page).getByRole('button', { name: 'Approuver…' }).click();
  await ask(page).getByRole('button', { name: 'Approuver' }).click();
}

test('An agreement starts without a choice and a digit only prepares the confirmation', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  const proposal = detail(page);
  await expect(proposal.getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(proposal.getByRole('button', { name: 'Choisis une réponse' })).toBeDisabled();
  // On AZERTY, the number row needs Shift to produce a digit.
  await proposal.getByRole('heading', { level: 2 }).dispatchEvent('keydown', { key: '2', code: 'Digit2', shiftKey: true });
  await expect(proposal.getByRole('radio', { name: /Refuser/ })).toBeChecked();
  await page.keyboard.press('1');
  await expect(proposal.getByRole('radio', { name: /Approuver/ })).toBeChecked();
  await page.keyboard.press('Shift+Enter');
  await expect(ask(page)).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(ask(page).getByRole('button', { name: 'Annuler' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(ask(page)).toHaveCount(0);
  expect(queue.verdicts).toEqual([{ act: 'read', id: 'p1' }]);
});

test('A refusal keeps its reason and note after a restart and a failed send', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  const proposal = detail(page);
  await proposal.getByRole('radio', { name: /Refuser/ }).check();
  await proposal.getByRole('combobox').selectOption('unneeded');
  await proposal.getByRole('textbox').fill('Déjà fait hier.');
  queue.restart();
  await poll(page);
  await expect(view(page)).toContainText('Fleet a redémarré');
  await view(page).getByRole('button', { name: 'Recharger la liste' }).click();
  await read(page);
  await expect(proposal.getByRole('radio', { checked: true })).toHaveCount(0);
  await proposal.getByRole('radio', { name: /Refuser/ }).check();
  const kept = async () => {
    await expect(proposal.getByRole('combobox')).toHaveValue('unneeded');
    await expect(proposal.getByRole('textbox')).toHaveValue('Déjà fait hier.');
  };
  await kept();
  const { decide } = queue;
  queue.decide = (q) => (q.act === 'read' ? decide(q) : 'rejected');
  await proposal.getByRole('textbox').press('Control+Enter');
  await ask(page).getByRole('button', { name: 'Refuser' }).click();
  const why = 'Fleet n’a pas pris cette décision. La proposition attend toujours.';
  await expect(ask(page)).toContainText(why);
  await ask(page).getByRole('button', { name: 'Annuler' }).click();
  await expect(view(page)).toContainText(why);
  await kept();
  queue.decide = decide;
  await proposal.getByRole('button', { name: 'Refuser…' }).click();
  await ask(page).getByRole('button', { name: 'Refuser' }).click();
  await expect(view(page)).toContainText('Proposition refusée.');
  await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.endsWith('proposal:p1:draft')))).toBe(false);
});

test('a proposal is read whole before it is approved, once', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await expect(rows(page).nth(1)).toContainText('Lire et décider');
  await read(page);
  await expect(detail(page)).toContainText('github.comment');
  await expect(detail(page).getByText('Ce que dit l’agent, sans vérification')).toBeVisible();
  await expect(detail(page).locator('[data-part=arguments] dt')).toHaveText(['repo', 'number', 'body']);
  await expect(detail(page).locator('[data-part=arguments] dd')).toHaveText([
    'atelier/portail',
    '42',
    /Première ligne\s+Seconde ligne/,
  ]);
  await expect(detail(page)).toContainText('pr-open');
  await expect.poll(() => detail(page).evaluate((section) => {
    const top = (el: Element) => el.getBoundingClientRect().top;
    const button = section.querySelector('input[type=radio]')!;
    return top(button) > Math.max(...[...section.querySelectorAll('pre')].map(top));
  })).toBe(true);

  await detail(page).getByRole('radio', { name: /Approuver/ }).check();
  await detail(page).getByRole('button', { name: 'Approuver…' }).click();
  await expect(ask(page).getByRole('button', { name: 'Annuler' })).toBeFocused();
  await expect(ask(page)).toContainText('github.comment');
  expect(queue.verdicts).toEqual([{ act: 'read', id: 'p1' }]);
  await ask(page).getByRole('button', { name: 'Approuver' }).click();
  await expect(view(page).getByText('Proposition approuvée. Son action attend que Fleet l’exécute.')).toBeVisible();
  await expect(rows(page)).toHaveCount(2);
  expect(queue.verdicts).toEqual([{ act: 'read', id: 'p1' }, { act: 'approve', id: 'p1' }]);
  expect(queue.proposals!.p0.status).toBe('pending');
  expect(queue.proposals!.p2.status).toBe('pending');
});

test('a verdict on its way waits on its button and holds the other one', { tag: '@flow' }, async ({ page }) => {
  const { queue, holdRequest } = await start(page);
  await read(page);
  const held = holdRequest('proposal');
  await approve(page);
  await ask(page).getByRole('button', { name: 'Fermer' }).click();
  const waits = detail(page).locator('button[data-waiting]');
  await expect(waits).toHaveAccessibleName('Envoi…');
  await expect(waits).toBeFocused();
  const other = detail(page).getByRole('radio', { name: /Refuser/ });
  await expect(other).toBeDisabled();
  await other.click({ force: true });
  await expect(ask(page)).toHaveCount(0);
  held.pass();
  await expect(view(page).getByText('Proposition approuvée. Son action attend que Fleet l’exécute.')).toBeVisible();
  expect(queue.verdicts).toEqual([{ act: 'read', id: 'p1' }, { act: 'approve', id: 'p1' }]);
});

test('a rejection needs a reason and carries the note', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  await detail(page).getByRole('radio', { name: /Refuser/ }).click();
  const confirm = detail(page).getByRole('button', { name: 'Refuser…' });
  await expect(confirm).toBeDisabled();
  await detail(page).getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
  await detail(page).getByRole('textbox').fill('  Déjà fait  ');
  await confirm.click();
  await ask(page).getByRole('button', { name: 'Refuser' }).click();
  await expect(view(page).getByText('Proposition refusée.')).toBeVisible();
  await expect(rows(page)).toHaveCount(2);
  await expect(view(page).getByText('Déjà fait')).toHaveCount(0);
  expect(queue.verdicts.at(-1)).toEqual({ act: 'reject', id: 'p1', reason: 'unneeded', note: 'Déjà fait' });
});

test('nothing in an argument stays hidden', { tag: '@flow' }, async ({ page }) => {
  await start(page, { args: { file: 'a\u202Egpj.exe', tab: 'x\ty', text: '5', real: 5, none: '', deep: { k: ['\u200B'] } } });
  await read(page);
  const args = detail(page).locator('[data-part=arguments]');
  await expect(args.locator('[data-part=invisible]')).toHaveText(['U+202E', 'U+0009', 'U+200B']);
  await expect(args.locator('dt')).toHaveText(['file', 'tab', /^text\s*texte$/, 'real', /^none\s*texte vide$/, 'deep']);
  await expect(args.locator('dt code')).toHaveText(['file', 'tab', 'text', 'real', 'none', 'deep']);
});

test('the blanks of a name and of a text show', { tag: '@flow' }, async ({ page }) => {
  await start(page, { args: { 'target ': 'prod', target: 'prod ', '"target"': 'prod', 'a\nb': 'x' } });
  await read(page);
  const args = detail(page).locator('[data-part=arguments]');
  expect(await args.locator('dt code').allTextContents()).toEqual(['"target "', 'target', '"\\"target\\""', '"a\\nb"']);
  await expect(args.getByText('espaces en fin de ligne')).toHaveCount(1);
});

for (const [status, said] of [
  ['rejected', 'Cette proposition est refusée. Rien ne confirme que ta raison a été gardée.'],
  ['approved', 'Cette proposition avait déjà été approuvée. Le refus n’a rien changé.'],
  ['expired', 'Cette proposition a expiré. Rien n’a été décidé.'],
] as const)
  test(`a rejection of what was ${status} meanwhile does not pass for one, and gives its words back`, { tag: '@flow' }, async ({ page }) => {
    const { queue } = await start(page);
    await read(page);
    queue.proposals!.p1.status = status;
    queue.items = queue.items.filter(({ ids }) => !ids.includes('p1'));
    await detail(page).getByRole('radio', { name: /Refuser/ }).click();
    await detail(page).getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
    await detail(page).getByRole('textbox').fill('Déjà fait.\n  Vois la #41.');
    await detail(page).getByRole('button', { name: 'Refuser…' }).click();
    await ask(page).getByRole('button', { name: 'Refuser' }).click();
    await expect(view(page).getByText(said)).toBeVisible();
    await expect(rows(page)).toHaveCount(2);
    const words = view(page).getByText('Déjà fait. Vois la #41.', { exact: true });
    await expect(words).toBeVisible();
    expect(await words.evaluate((el: HTMLElement) => el.innerText)).toBe('Déjà fait.\n  Vois la #41.');
  });

for (const [name, args, names, said] of [
  ['a list', [], [], 'valeur seule, sans nom d’argument'],
  ['an argument that holds a list', { arguments: [] }, ['arguments'], undefined],
  ['no argument', {}, [], 'Aucun argument.'],
] as const)
  test(`${name} is not read as another shape`, { tag: '@flow' }, async ({ page }) => {
    await start(page, { args });
    await read(page);
    await expect(detail(page).locator('[data-part=arguments] code')).toHaveText([...names]);
    if (said) await expect(detail(page).getByText(said, { exact: true })).toBeVisible();
    else await expect(detail(page)).not.toContainText('valeur seule');
  });

test('a note is counted in characters, as the daemon counts it', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  await detail(page).getByRole('radio', { name: /Refuser/ }).click();
  const confirm = detail(page).getByRole('button', { name: 'Refuser…' });
  await detail(page).getByRole('combobox', { name: 'Raison' }).selectOption('other');
  await detail(page).getByRole('textbox').fill('🙂'.repeat(1001));
  await expect(detail(page).getByText(/^1 caractère de trop, 1\s000 au plus$/)).toBeVisible();
  await expect(confirm).toBeDisabled();
  await detail(page).getByRole('textbox').fill('🙂'.repeat(1000));
  await confirm.click();
  await ask(page).getByRole('button', { name: 'Refuser' }).click();
  await expect(view(page).getByText('Proposition refusée.')).toBeVisible();
  expect(queue.verdicts.at(-1)).toMatchObject({ note: '🙂'.repeat(1000) });
});

for (const [name, reached, said, left] of [
  ['that arrived', true, 'Proposition approuvée. Son action attend que Fleet l’exécute.', 2],
  ['that never arrived', false, /^Fleet n’a pas répondu, et la proposition attend encore/, 3],
] as const)
  test(`a lost reply to an approval ${name} is read again, never sent again`, { tag: '@flow' }, async ({ page }) => {
    const { queue } = await start(page);
    await read(page);
    const { decide } = queue;
    queue.decide = (q) => {
      if (q.act === 'read') return decide(q);
      if (reached) decide(q);
      else queue.verdicts.push(q);
      return 'offline';
    };
    await approve(page);
    await expect(view(page).getByText(said)).toBeVisible();
    expect(queue.verdicts.map(({ act }) => act)).toEqual(['read', 'approve', 'read']);
    await expect(detail(page)).toHaveCount(0);
    if (!reached) await view(page).getByRole('button', { name: 'Recharger la liste' }).click();
    await expect(rows(page)).toHaveCount(left);
  });

test('a verdict that nobody can confirm claims nothing', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  queue.decide = () => 'offline';
  await approve(page);
  await expect(view(page).getByText(/Recharge la liste pour savoir si ta décision est passée/)).toBeVisible();
  await expect(detail(page)).toHaveCount(0);
  await expect(view(page)).not.toContainText('approuvée');
});

test('a refusal by the daemon leaves the proposal and the private view', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  const { decide } = queue;
  queue.decide = (q) => (q.act === 'read' ? decide(q) : 'rejected');
  await approve(page);
  await expect(ask(page).getByText(/l’agent doit la proposer à nouveau/)).toBeVisible();
  await ask(page).getByRole('button', { name: 'Annuler' }).click();
  await expect(view(page).getByText(/l’agent doit la proposer à nouveau/)).toBeVisible();
  await expect(detail(page).getByRole('button', { name: 'Approuver…' })).toBeEnabled();
  expect(queue.proposals!.p1.status).toBe('pending');
});

test('what somebody else decided is said as such', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page);
  await read(page);
  queue.proposals!.p1.status = 'rejected';
  await approve(page);
  await expect(view(page).getByText('Cette proposition avait déjà été refusée. Rien n’a été approuvé.')).toBeVisible();

  queue.proposals!.p0.status = 'expired';
  await rows(page).first().click();
  await expect(view(page).getByText(/Cette demande a changé/)).toBeVisible();
  await expect(detail(page)).toHaveCount(0);
});

test('a configuration says that Fleet restarts', { tag: '@flow' }, async ({ page }) => {
  await start(page, { tool: 'fleet.config', args: { file: 'fleet.toml', content: '[slack]\nenabled = true\n' } });
  await read(page);
  await detail(page).getByRole('radio', { name: /Approuver/ }).check();
  await detail(page).getByRole('button', { name: 'Approuver…' }).click();
  await expect(ask(page)).toContainText('puis la recharge ou redémarre');
  await ask(page).getByRole('button', { name: 'Approuver' }).click();
  await expect(view(page).getByText('Proposition approuvée. Fleet redémarre pour l’appliquer.')).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
});

for (const [applied, said] of [
  ['reloaded', 'Proposition approuvée et appliquée.'],
  ['unchanged', 'Proposition approuvée et appliquée.'],
  ['project portail has live threads; resolve them first', /ne l’utilise pas encore. Sa réponse : project portail has live threads/],
] as const)
  test(`a configuration that answers ${applied} claims no restart`, { tag: '@flow' }, async ({ page }) => {
    const { queue } = await start(page, { tool: 'fleet.project', args: { slug: 'portail' } });
    queue.applied = applied;
    await read(page);
    await approve(page);
    await expect(view(page).getByText(said)).toBeVisible();
    await expect(view(page)).not.toContainText('Fleet redémarre');
    await expect(rows(page)).toHaveCount(2);
  });

test('a configuration whose reply is lost is not said to be in use', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page, { tool: 'fleet.config', args: { file: 'fleet.toml', content: '' } });
  await read(page);
  const { decide } = queue;
  queue.decide = (q) => {
    if (q.act === 'read') return decide(q);
    decide(q);
    return 'offline';
  };
  await approve(page);
  await expect(view(page).getByText('Rien ne confirme encore que Fleet l’utilise.')).toBeVisible();
});

test('a daemon that does not offer it keeps the exact reading alone', { tag: '@flow' }, async ({ page }) => {
  const { queue } = await start(page, {}, { decides: false });
  await expect(rows(page).nth(1)).toContainText('lecture seule');
  await rows(page).nth(1).click();
  await expect(view(page).getByText('fleet context --proposal p1', { exact: true })).toBeVisible();
  await expect(view(page).getByRole('button', { name: /Approuver|Refuser/ })).toHaveCount(0);
  expect(queue.verdicts).toEqual([]);
});

test('a proposal reads and answers at the width of a phone', { tag: '@flow' }, async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await start(page, { args: { url: 'https://example.com/' + 'a'.repeat(300), body: 'Texte\n'.repeat(40) } });
  await read(page);
  await page.screenshot({ path: info.outputPath('phone.png') });
  const button = detail(page).getByRole('radio', { name: /Approuver/ });
  await expect(button).not.toBeInViewport();
  await button.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath('phone-end.png') });
  const over = await view(page).evaluate((el) =>
    [el, ...el.querySelectorAll('*')].filter((one) => one.scrollWidth > one.clientWidth + 1 && getComputedStyle(one).display !== 'inline' && one.clientWidth > 1).length,
  );
  expect(over).toBe(0);
  await approve(page);
  await expect(view(page).getByText('Proposition approuvée. Son action attend que Fleet l’exécute.')).toBeVisible();
});
