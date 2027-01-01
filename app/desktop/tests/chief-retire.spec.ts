import { expect, test, type Page } from '@playwright/test';
import { afternoon, beside, cause, day, morning, name, now, place, portal, search } from './beside.ts';
import { order } from './factory.ts';
import { here, offered, open, otherViews, poll } from './rig.ts';

const chiefComposer = (page: Page) => page.locator('#main-pane [data-part=composer] textarea');
const agentField = (page: Page) => beside(page).getByRole('textbox');
const openExchange = (page: Page) => page.locator('[data-part=open-exchange]');
const closeExchange = (page: Page) => page.locator('[data-part=close-exchange]');

test('Fleet leaves Autres vues and Palette, F opens Ce qu’il fait pour toi, 1-3 shift, and Help matches', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2400, height: 1000 });
  await open(page, (b) => {
    b.desktop.orders = true;
    b.desktop.dialogue = true;
  }, true, true, { today: true });

  await offered(page, ['Usine']);
  await expect(page.locator('#list-pane')).toHaveCount(0);
  await expect(page.locator('[data-part=edge]')).toHaveCount(0);

  // `1` opens Usine; `F` opens Ce qu’il fait pour toi.
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^(Usine|Nouveau travail)/);
  await page.keyboard.press('f');
  await expect(page.locator('[data-part=chief-page]')).toBeVisible();
  await expect(page.locator('[data-part=chief-page] h1')).toHaveText('Ce qu’il fait pour toi');

  // Help reflects retired Fleet, shifted keys, F, and removed column arrows.
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help).toBeVisible();
  await expect(help).not.toContainText('Fleet, puis ce qui t’attend');
  await expect(help).not.toContainText('Colonne précédente, suivante');
  await expect(help).toContainText('Ce qu’il fait pour toi');
  await expect(help).toContainText('Le Chief');
  await page.keyboard.press('Escape');

  // Palette Vues omits Fleet.
  await page.keyboard.press('ControlOrMeta+k');
  const dialog = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(dialog.getByRole('option', { name: /^Fleet/ })).toHaveCount(0);
  await expect(dialog.getByRole('option', { name: /^Usine/ })).toBeVisible();
  await page.keyboard.press('Escape');
});

test('Without orders, Autres vues hides and numeric key 1 stays on Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(page, (b) => {
    b.desktop.orders = false;
  }, true, true, { today: true });

  await expect(otherViews(page)).toHaveCount(0);
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('Agent page takes the full window on desk with live field, Escape returns to Aujourd’hui, and no hide-column exists', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, { ...morning(), today: true, prepare: ({ factory }) => void Object.assign(factory, { enabled: true }) });

  await page.locator('[data-part=day]').getByRole('button', { name: /Filtres de recherche/ }).click();
  const pane = beside(page);
  await expect(pane).toBeVisible();
  await expect(name(page)).toHaveText('Nora');
  await expect(pane.getByRole('button', { name: 'Masquer la colonne' })).toHaveCount(0);
  await expect(page.locator('#main-pane')).toBeHidden();

  // Full window width (Option A).
  const box = await pane.boundingBox();
  expect(box?.width ?? 0).toBeGreaterThanOrEqual(1400);

  // Field is live right away (no AtRest toggle needed).
  await expect(agentField(page)).toBeVisible();

  // ArrowUp / ArrowDown still switch subjects when focus is on the title.
  await page.keyboard.press('ArrowUp');
  await expect(name(page)).not.toHaveText('Nora');
  await page.keyboard.press('ArrowDown');
  await expect(name(page)).toHaveText('Nora');

  // Escape returns to Aujourd’hui with the Chief beside it.
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(chiefComposer(page)).toBeVisible();
});

test('Stored legacy tabs and layout keys never open an empty window, and alert-settings routes to Ce qu’il fait pour toi', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() => {
    localStorage.setItem('fleet:second-column', 'off');
    localStorage.setItem('fleet:columns-2', '0.4500');
    localStorage.setItem('fleet:columns-3', '0.3300 0.7300');
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([
        { id: 'thread:t2', thread: 't2', name: 'Filtres de recherche', page: { to: 'agent' } },
        { id: 'legacy:chief', name: 'Fleet', page: { to: 'chief' } },
        { id: 'legacy:pull', pr: 'chief:atelier/portail#1', name: 'Old', page: { to: 'pull', space: 'chief' } },
      ]),
    );
  });
  await day(page, { ...morning(), today: true, prepare: ({ factory }) => void Object.assign(factory, { enabled: true }) });

  // Only the valid agent tab is kept; clicking it opens the full-window agent page (never empty).
  await expect(page.locator('[data-tab="legacy:chief"]')).toHaveCount(0);
  await expect(page.locator('[data-tab="legacy:pull"]')).toHaveCount(0);
  await page.locator('[data-tab="thread:t2"]').click();
  await expect(name(page)).toHaveText('Nora');
  await expect(agentField(page)).toBeVisible();

  // Palette « Réglage des alertes » opens Ce qu’il fait pour toi and focuses Te prévient.
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill('Réglage des alertes');
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=chief-page]')).toBeVisible();
  await expect(page.locator('[data-part=chief-page] [data-section=alerts]')).toBeVisible();
  await expect(page.locator('[data-part=chief-page] [data-section=alerts] h2')).toBeFocused();

  // Phone alert event `fleet:day` routes back to Aujourd’hui.
  await page.evaluate(() => window.dispatchEvent(new Event('fleet:day')));
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test('Daemon without dialogue shows no empty right pane on Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(page, (b) => {
    b.desktop.dialogue = false;
  }, true, false, { today: true });

  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(page.locator('#main-pane')).toBeHidden();
  const dayBox = await page.locator('#day-pane').boundingBox();
  expect(dayBox?.width ?? 0).toBeGreaterThanOrEqual(1400);
});

test('Phone foot send opens Échange instead of retired Fleet, and Depuis ton retour stays reachable on Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const rig = await open(page, undefined, true, false, { today: true });

  // Send from the phone foot under Aujourd’hui -> opens Échange and shows the sent message.
  await chiefComposer(page).fill('Point de situation');
  await chiefComposer(page).press('Enter');
  await expect(closeExchange(page)).toBeVisible();
  await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
  await expect(page.locator('[data-part=return]')).toContainText('Depuis ton retour');
  await page.locator('[data-part=return] [data-action=read]').click();
  await expect(page.locator('[data-part=return]')).toContainText('Marqué comme lu');

  await closeExchange(page).click();
  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(openExchange(page)).toBeVisible();
  expect(rig.chat.turns.some((t) => t.message === 'Point de situation')).toBe(true);
});

test('Drafts and attached files for Chief and an agent survive layout change and reload from older storage keys', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const rig = await day(page, { ...morning(), today: true });

  // Draft + file for Chief.
  await chiefComposer(page).fill('Brouillon pour le Chief');
  await page.locator('#main-pane [data-part=composer] input[type=file]').setInputFiles({
    name: 'chief-note.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('note chief'),
  });
  await expect(page.locator('#main-pane [data-part=composer]')).toContainText('chief-note.txt');

  // Open agent, write draft (agent field has no file uploader, only text/pastes).
  await page.locator('[data-part=day]').getByRole('button', { name: /Filtres de recherche/ }).click();
  await expect(agentField(page)).toBeVisible();
  await agentField(page).fill('Brouillon pour Nora');

  // Resize from desk to phone and back: draft and attached file survive layout change.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(agentField(page)).toHaveValue('Brouillon pour Nora');
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(agentField(page)).toHaveValue('Brouillon pour Nora');
  await page.keyboard.press('Escape');
  await expect(chiefComposer(page)).toHaveValue('Brouillon pour le Chief');
  await expect(page.locator('#main-pane [data-part=composer]')).toContainText('chief-note.txt');

  // Reload the window: Chief draft and agent tab draft both survive from persisted storage keys.
  await page.reload();
  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(chiefComposer(page)).toHaveValue('Brouillon pour le Chief');

  await page.locator('[data-tab="thread:t2"]').click();
  await expect(agentField(page)).toHaveValue('Brouillon pour Nora');
  expect(rig.calls.filter((c) => c.message || c['agent-message'])).toHaveLength(0);
});

test('J, K and ArrowDown walk Tous les sujets right when it opens and Enter opens the focused agent', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, { ...afternoon(), today: true });

  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill('Tous les sujets');
  await page.keyboard.press('Enter');
  const list = page.locator('#side-pane > aside[data-list]');
  await expect(list.locator('[data-part=head] h2')).toHaveText('Tous les sujets');
  await expect(list.locator('[data-part=head] h2')).toBeFocused();

  await page.keyboard.press('j');
  await expect(list.getByRole('button', { name: /^Oscar/ })).toBeFocused();
  await page.keyboard.press('j');
  await expect(list.getByRole('button', { name: /^Iris/ })).toBeFocused();
  await page.keyboard.press('k');
  await expect(list.getByRole('button', { name: /^Oscar/ })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(list.getByRole('button', { name: /^Iris/ })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(list.getByRole('button', { name: /^Nora/ })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Nora');
});

test('Chief beside Usine announces what waits with Voir lesquelles, and hides it beside Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const exporter = order('export', 'building', now, { title: 'Exporter', threadId: 't0' });
  await day(page, {
    ...afternoon(),
    today: true,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [exporter] });
    },
  });

  // Beside Aujourd’hui: « Le Chief », no « t’attendent » or « Voir lesquelles ».
  const opening = page.locator('#main-pane [data-part=opening]');
  await expect(opening.locator('h1')).toHaveText('Le Chief');
  await expect(opening.getByRole('button', { name: /^Voir la?es?quelles?$/ })).toHaveCount(0);

  // Beside Usine: main's waiting sentence + « Voir lesquelles » leading back to the waiting question on Aujourd’hui.
  await page.keyboard.press('u');
  await expect(here(page)).toHaveText(/^Usine/);
  await expect(opening.locator('h1')).toContainText(/t’attendent\.$/);
  const see = opening.getByRole('button', { name: 'Voir lesquelles' });
  await expect(see).toBeVisible();
  await see.click();
  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(page.locator('[data-part=day] [data-part=ask-decision]')).toBeVisible();
});

test('Offline agent page on computer shows Hors connexion depuis HH:MM. with Réessayer and no second notice', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const rig = await day(page, { ...morning(), today: true });
  await page.locator('[data-part=day]').getByRole('button', { name: /Filtres de recherche/ }).click();
  await expect(name(page)).toHaveText('Nora');

  rig.state.offline = true;
  await poll(page);

  await expect(page.locator('.notice')).toHaveCount(0);
  const foot = beside(page).locator('.foot');
  await expect(foot).toContainText(/Hors connexion depuis \d{2}:\d{2}\./);
  await expect(foot.getByRole('button', { name: 'Réessayer' })).toBeVisible();
  await expect(beside(page)).not.toContainText('Discussion suspendue');
});

test('Agent page centers its talk and message field at the same readable width across desktop sizes', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1080 });
  await day(page, { ...morning(), today: true, prepare: ({ factory }) => void Object.assign(factory, { enabled: true }) });
  await page.locator('[data-part=day]').getByRole('button', { name: /Filtres de recherche/ }).click();
  await expect(name(page)).toHaveText('Nora');

  for (const [width, height] of [
    [1200, 800],
    [1440, 900],
    [1920, 1080],
    [2560, 1440],
  ]) {
    await page.setViewportSize({ width, height });
    const metrics = await page.evaluate(() => {
      const talk = document.querySelector<HTMLElement>('[data-part=subject] [data-target=top]')!.getBoundingClientRect();
      const field = document.querySelector<HTMLElement>('[data-part=subject] .composer-box')!.getBoundingClientRect();
      return {
        talkLeft: Math.round(talk.left),
        talkWidth: Math.round(talk.width),
        fieldLeft: Math.round(field.left),
        fieldWidth: Math.round(field.width),
        innerWidth,
      };
    });
    expect(metrics.fieldWidth, `${width}px readable max width`).toBeLessThanOrEqual(720);
    expect(Math.abs(metrics.talkLeft - metrics.fieldLeft), `${width}px aligned left`).toBeLessThanOrEqual(2);
    expect(Math.abs(metrics.talkWidth - metrics.fieldWidth), `${width}px equal width`).toBeLessThanOrEqual(2);
    const center = metrics.fieldLeft + metrics.fieldWidth / 2;
    expect(Math.abs(center - metrics.innerWidth / 2), `${width}px centered`).toBeLessThanOrEqual(16);
  }
});

test('Chief section and composer accessible names say Le Chief and Message au Chief, not Fleet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, { ...morning(), today: true, prepare: ({ factory }) => void Object.assign(factory, { enabled: true }) });

  await expect(page.getByRole('region', { name: 'Le Chief' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Fleet', exact: true })).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveCount(0);
});

test('On an agent page asking a question with choices, a digit chooses that answer; without one, digits change pages', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, { ...morning(), today: true, prepare: ({ factory }) => void Object.assign(factory, { enabled: true }) });

  // Iris has a waiting question with choices -> pressing 1 selects option 1 and does not switch to Mes PR.
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill('Iris');
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Iris');
  await expect(name(page)).toBeFocused();

  await page.keyboard.press('1');
  await expect(page.locator('[data-part=day] [data-part=ask-decision]')).toBeVisible();
  const firstChoice = page.locator('[data-part=day] [data-part=ask-decision] input[data-option-input]').first();
  await expect(firstChoice).toBeChecked();
  await expect(firstChoice).toBeFocused();

  // An agent without a waiting question -> pressing 1 switches to Usine.
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill('Nora');
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Nora');
  await expect(name(page)).toBeFocused();

  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^(Usine|Nouveau travail)/);
});

const openAgent = async (page: Page, agent: string) => {
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill(agent);
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText(agent);
  await expect(name(page)).toBeFocused();
};

test('A digit from an agent page is forgotten once the owner does something else before the question is read', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const rig = await day(page, { ...afternoon(), today: true });
  await openAgent(page, 'Nora');
  const late = rig.holdRequest('decision');
  await page.keyboard.press('2');
  await expect.poll(late.waiting).toBe(true);
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
  await field.click();
  await page.keyboard.type('Bonjour');
  late.pass();
  await expect(page.locator('[data-part=day] [data-part=ask-decision] input[data-option-input]').first()).toBeVisible();
  await expect(field).toBeFocused();
  await page.keyboard.type(' à tous');
  await expect(field).toHaveValue('Bonjour à tous');
  await expect(page.locator('[data-part=day] input[data-option-input]:checked')).toHaveCount(0);
  expect(rig.calls.filter((one) => one.answer)).toHaveLength(0);
});

test('Two digits pressed in a row from an agent page leave the last one picked', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const rig = await day(page, { ...afternoon(), today: true });
  await openAgent(page, 'Nora');
  const late = rig.holdRequest('decision');
  await page.keyboard.press('1');
  await expect.poll(late.waiting).toBe(true);
  await page.keyboard.press('2');
  late.pass();
  const options = page.locator('[data-part=day] [data-part=ask-decision] input[data-option-input]');
  await expect(options.nth(1)).toBeChecked();
  await expect(options.first()).not.toBeChecked();
  expect(rig.calls.filter((one) => one.answer)).toHaveLength(0);
});

test('A digit that finds no open choice never changes an answer later', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, { ...morning(), asks: [{ ...cause, linked: [place] }], today: true });
  const options = page.locator('[data-part=day] [data-part=ask-decision] input[data-option-input]');
  await options.first().check();
  await page.getByRole('button', { name: /^Continuer/ }).click();
  await options.first().check();
  await page.getByRole('button', { name: /^Relire/ }).click();
  await expect(page.getByText('Relis tes réponses')).toBeVisible();
  await openAgent(page, 'Iris');
  await page.keyboard.press('2');
  await expect(page.getByText('Relis tes réponses')).toBeVisible();
  await page.getByRole('button', { name: 'Modifier' }).last().click();
  await expect(options.first()).toBeChecked();
  await expect(options.nth(1)).not.toBeChecked();
});

test('A digit on an agent page waits for the choices of its question when they are not read yet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, {
    ...morning(),
    today: true,
    prepare(chat) {
      const { handle } = chat.decisions;
      chat.decisions.handle = (q) => (q.decision && !q.answer ? 'timeout' : handle(q));
    },
  });
  await openAgent(page, 'Iris');
  await page.keyboard.press('2');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('On an agent page asking a free-text question without choices, a digit still switches pages', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await day(page, {
    subjects: [{ ...portal }, { ...search }],
    asks: [{ id: 'free', of: 't0', text: 'Quel nom préfères-tu pour ce fichier ?' }],
    today: true,
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true }),
  });

  await page.keyboard.press('ControlOrMeta+k');
  await page.getByRole('searchbox').fill('Iris');
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Iris');
  await expect(name(page)).toBeFocused();

  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^(Usine|Nouveau travail)/);
});
