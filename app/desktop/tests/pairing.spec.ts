import { expect, test, type Page } from '@playwright/test';
import { confirm, menu, open, places } from './rig';
import { goBack, heard, pocket, small } from './phone';

test.use(small);

const code = 'fleet-phone:1:eyJ2IjoxfQ';
const heading = (page: Page, name: string) => page.getByRole('heading', { name });
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

/** What the terminal of a computer answers to a phone that scans its code. */
const pairs = {
  phone_scan: () => code,
  phone_pair_start: () => ({ host: 'atelier', check: '048213' }),
  phone_pair_wait: () => ({ name: 'atelier' }),
};

/** A phone that no computer knows yet. `answer` ends the wait for the owner, on the computer. */
async function unpaired(page: Page) {
  let answer!: { yes: (name: string) => void; no: (failure: string) => void };
  const phone = await pocket(page, {
    phone_status: () => ({ paired: false }),
    phone_scan: () => code,
    phone_pair_start: () => ({ host: 'atelier', check: '048213' }),
    phone_pair_wait: () => new Promise((yes, no) => (answer = { yes: (name) => yes({ name }), no })),
    phone_pair_cancel: () => null,
  });
  await open(page, undefined, true, true, { drawn: false, today: true });
  await expect(heading(page, 'Appairer ce téléphone')).toBeVisible();
  return { ...phone, answer: () => answer };
}

test('a phone shows the pairing alone, then Fleet with the name of its computer', { tag: '@flow' }, async ({ page }) => {
  const { calls, answer } = await unpaired(page);
  await expect(page.getByRole('main')).toContainText('fleet phone pair');
  await expect(places(page)).toHaveCount(0);
  await button(page, 'Scanner le code').click();
  await expect(heading(page, 'Compare les deux nombres')).toBeFocused();
  await expect(page.locator('[data-part=check]')).toContainText('048 213');
  await expect(page.getByRole('main')).toContainText('Sur atelier, le terminal doit montrer le même nombre.');
  answer().yes('atelier');
  await expect(places(page)).toBeVisible();
  await expect(page.locator('[data-part=source]')).toHaveText('atelier');
  expect(calls).toEqual(['phone_status', 'phone_scan', 'phone_pair_start', 'phone_pair_wait']);
});

test('the text of the code is pasted when there is no camera', { tag: '@flow' }, async ({ page }) => {
  const { answers } = await unpaired(page);
  answers.phone_scan = () => {
    throw 'unavailable';
  };
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('status')).toContainText('L’appareil photo ne s’est pas ouvert.');
  await button(page, 'Coller le texte du code').click();
  const field = page.getByRole('textbox', { name: /^Le texte que/ });
  await expect(button(page, 'Continuer')).toBeDisabled();
  let sent: string | undefined;
  answers.phone_pair_start = (query) => {
    sent = query.code;
    throw 'offline';
  };
  await field.fill(`  ${code}\n`);
  await button(page, 'Continuer').click();
  await expect(page.getByRole('status')).toContainText('Vérifie qu’il est allumé et que Tailscale est actif');
  expect(sent).toBe(code);
  await expect(field).toHaveValue(`  ${code}\n`);
  answers.phone_pair_start = () => {
    throw 'timeout';
  };
  await button(page, 'Continuer').click();
  await expect(page.getByRole('status')).toContainText('Ce code a expiré.');
  await expect(field).toHaveValue('');
  await goBack(page);
  await expect(heading(page, 'Appairer ce téléphone')).toBeVisible();
});

test('a phone that is paired already opens Fleet', { tag: '@flow' }, async ({ page }) => {
  const { answers } = await unpaired(page);
  answers.phone_status = () => ({ paired: true, name: 'atelier' });
  answers.phone_pair_start = () => {
    throw 'invalid';
  };
  await button(page, 'Scanner le code').click();
  await expect(places(page)).toBeVisible();
  await expect(page.locator('[data-part=source]')).toHaveText('atelier');
});

test('a scan that the owner leaves is no failure', { tag: '@flow' }, async ({ page }) => {
  const { answers, calls } = await unpaired(page);
  answers.phone_scan = () => null;
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('status')).toHaveText('Scan annulé.');
  await expect(page.locator('[data-tone=warning]')).toHaveCount(0);
  expect(calls).not.toContain('phone_pair_start');
});

for (const [failure, text] of [
  ['refused', 'Appairage refusé, ou code déjà utilisé ou trop ancien. Lance à nouveau fleet phone pair pour en avoir un autre.'],
  ['timeout', 'Ce code a expiré. Lance à nouveau fleet phone pair pour en avoir un autre.'],
  ['rejected', 'Ce code n’est pas valable. Vérifie qu’il vient de fleet phone pair.'],
  ['offline', 'Ordinateur injoignable. Vérifie qu’il est allumé et que Tailscale est actif sur ce téléphone.'],
  ['unavailable', 'Il faut une empreinte digitale enregistrée sur ce téléphone.'],
  ['locked', 'Téléphone verrouillé.'],
  ['invalid', 'L’appairage a échoué. Pour recommencer, lance à nouveau fleet phone pair.'],
] as const)
  test(`a code that fails with ${failure} says what to do`, { tag: '@component' }, async ({ page }) => {
    const { answers } = await unpaired(page);
    answers.phone_pair_start = () => {
      throw failure;
    };
    await button(page, 'Scanner le code').click();
    await expect(page.getByRole('status')).toContainText(text);
    await expect(button(page, 'Scanner le code')).toBeEnabled();
  });

test('a refusal in the terminal ends the pairing', { tag: '@flow' }, async ({ page }) => {
  const { answer } = await unpaired(page);
  await button(page, 'Scanner le code').click();
  await expect(page.locator('[data-part=check]')).toBeVisible();
  answer().no('refused');
  await expect(page.getByRole('status')).toContainText('Appairage refusé');
  await expect(button(page, 'Scanner le code')).toBeVisible();
});

test('leaving the pairing cancels it, by its button and by the back button', { tag: '@flow' }, async ({ page }) => {
  const { calls, answer } = await unpaired(page);
  for (const [before, leave] of [() => button(page, 'Annuler').click(), () => goBack(page)].entries()) {
    calls.length = 0;
    await button(page, 'Scanner le code').click();
    await expect(page.locator('[data-part=check]')).toBeVisible();
    await leave();
    await expect(page.getByRole('status')).toHaveText('Appairage annulé. Il faudra un nouveau code.');
    await expect(button(page, 'Scanner le code')).toBeVisible();
    await expect.poll(() => calls).toEqual(['phone_scan', 'phone_pair_start', 'phone_pair_wait', 'phone_pair_cancel']);
    /** What comes of the pairing that was left says nothing any more. */
    answer().no('canceled');
    await heard(page, 'phone_pair_wait', before + 1);
    await expect(page.locator('[data-tone=warning]')).toHaveCount(0);
  }
});

test('a phone that cannot tell what it is says so, and is never taken for a computer', { tag: '@flow' }, async ({ page }) => {
  let fails = true;
  const { calls } = await pocket(page, {
    phone_status: () => {
      if (fails) throw 'unavailable';
      return { paired: true, name: 'atelier' };
    },
  });
  await open(page, undefined, true, true, { drawn: false, today: true });
  await expect(heading(page, 'Fleet n’a pas démarré')).toBeVisible();
  await expect(places(page)).toHaveCount(0);
  await button(page, 'Réessayer').click();
  await expect.poll(() => calls.length).toBe(2);
  await expect(heading(page, 'Fleet n’a pas démarré')).toBeVisible();
  fails = false;
  await button(page, 'Réessayer').click();
  await expect(places(page)).toBeVisible();
  await expect(page.locator('[data-part=source]')).toHaveText('atelier');
});

for (const [name, reply] of [
  ['nothing it knows', { state: 'ok' }],
  ['a computer without a name', { paired: true }],
] as const)
  test(`a status that says ${name} is a failure`, { tag: '@component' }, async ({ page }) => {
    await pocket(page, { phone_status: () => reply });
    await open(page, undefined, true, true, { drawn: false });
    await expect(heading(page, 'Fleet n’a pas démarré')).toBeVisible();
  });

test('the owner forgets the computer, is told what is left to do there, and finds their words once it is paired again', { tag: '@flow' }, async ({ page }) => {
  const { answers, calls } = await pocket(page);
  await open(page, undefined, true, true);
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('Relance la CI');
  const forget = async () => (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).click();
  await forget();
  const question = page.getByRole('alertdialog', { name: 'Oublier atelier ?' });
  await expect(question).toContainText('fleet phone list');
  await expect(question).toContainText('fleet phone revoke');
  await question.getByRole('button', { name: 'Annuler' }).click();
  await expect(question).toHaveCount(0);
  expect(calls).toEqual(['phone_status']);

  answers.phone_forget = () => {
    throw 'unavailable';
  };
  await forget();
  await confirm(page, 'Oublier');
  await expect(page.locator('[data-part=late]')).toHaveText('Ce téléphone n’a pas pu oublier atelier. Réessaie.');
  await expect(places(page)).toBeVisible();

  answers.phone_forget = () => null;
  await forget();
  await confirm(page, 'Oublier');
  await expect(heading(page, 'Appairer ce téléphone')).toBeVisible();
  await expect(places(page)).toHaveCount(0);

  Object.assign(answers, pairs);
  await button(page, 'Scanner le code').click();
  await expect(field).toHaveValue('Relance la CI');
});

test('the works in hand leave with the computer that the owner forgets', { tag: '@flow' }, async ({ page }) => {
  const { answers } = await pocket(page, { phone_forget: () => null });
  await page.addInitScript(() => localStorage.setItem('fleet:in-hand:local', JSON.stringify([{ id: 'order:dark', order: 'dark', name: 'Thème sombre', page: { to: 'order' } }])));
  await open(page, undefined, true, true, { today: true });
  await expect(places(page)).toContainText('Thème sombre');
  await (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).click();
  await confirm(page, 'Oublier');
  await expect(heading(page, 'Appairer ce téléphone')).toBeVisible();
  Object.assign(answers, pairs);
  await button(page, 'Scanner le code').click();
  await expect(places(page)).toContainText('Aujourd’hui');
  await expect(places(page)).not.toContainText('Thème sombre');
});
