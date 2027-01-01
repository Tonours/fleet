import { expect, test, type Page } from '@playwright/test';
import { appWindow, choose, confirm, faint, menu, open, places, raw, shapes, source, tinted, today, unmarked } from './rig';
import { bars, enlarge, goBack, heard, pocket, small, unfit } from './phone';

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

const field = (page: Page) => page.getByRole('textbox', { name: /^Le texte que/ });
const number = (page: Page) => page.locator('[data-part=check]');
/** The words around a command that goes on over a second line. */
const cut = (page: Page) =>
  page.locator('code').evaluateAll((all) =>
    all.flatMap((one) => {
      const command = document.createRange();
      command.selectNodeContents(one);
      return command.getClientRects().length > 1 ? [one.parentElement!.textContent] : [];
    }),
  );
/** What to press on a page of the pairing. */
const acts = (page: Page) => page.getByRole('main').getByRole('button');
/** Where it stands: from the left, from the right, whether a thumb has its 48 px, and where it ends. */
const foot = (page: Page) =>
  acts(page).evaluateAll((all) => all.map((one) => one.getBoundingClientRect()).map(({ x, right, height, bottom }) => [x, innerWidth - right, height >= 48, bottom] as const));
/**
 * What went wrong and the number are in sight at once. Then every line comes whole in sight, with nothing over it, and
 * what to press has not moved.
 */
async function read(page: Page, where: string) {
  const before = await foot(page);
  for (const news of await page.locator('[role=status] p, [data-part=check]').all()) await expect.soft(news, where).toBeInViewport({ ratio: 1 });
  for (const words of await page.getByRole('main').locator('p, label').all()) {
    await words.scrollIntoViewIfNeeded();
    await expect.soft(words, where).toBeInViewport({ ratio: 1 });
    await words.click({ trial: true });
  }
  expect.soft(await foot(page), where).toEqual(before);
}
/** Every page of the pairing, one after the other, with the text of the system this many times as large. */
async function walk(page: Page, visit: (where: string) => Promise<void>, by = 1) {
  const { answers } = await unpaired(page);
  if (by > 1) await enlarge(page, by);
  await visit('the first page');
  answers.phone_scan = () => {
    throw 'unavailable';
  };
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('status')).toContainText('L’appareil photo ne s’est pas ouvert.');
  await visit('no camera');
  answers.phone_scan = () => code;
  answers.phone_pair_start = () => {
    throw 'timeout';
  };
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('status')).toContainText('Ce code a expiré.');
  await visit('a code that is too old');
  await button(page, 'Coller le texte du code').click();
  await expect(heading(page, 'Coller le texte du code')).toBeFocused();
  await visit('the text of a code');
  await field(page).fill(code);
  await visit('a text to send');
  let joined!: (both: unknown) => void;
  answers.phone_pair_start = () => new Promise((done) => (joined = done));
  await button(page, 'Continuer').click();
  await expect(page.getByRole('status')).toHaveText('Connexion à l’ordinateur…');
  await visit('on its way');
  joined({ host: 'atelier', check: '048213' });
  await expect(number(page)).toBeVisible();
  await visit('two numbers');
}

test('a phone shows the pairing alone, then Fleet with the name of its computer', { tag: '@flow' }, async ({ page }) => {
  const { calls, answer } = await unpaired(page);
  await expect(page.getByRole('main')).toContainText('fleet phone pair');
  await expect(places(page)).toHaveCount(0);
  const first = (await heading(page, 'Appairer ce téléphone').elementHandle())!;
  await button(page, 'Scanner le code').click();
  await expect(heading(page, 'Compare les deux nombres')).toBeFocused();
  expect(await first.evaluate((one) => one.isConnected), 'another title is another element, so it is said').toBe(false);
  await expect(number(page)).toContainText('048 213');
  await expect(number(page)).toMatchAriaSnapshot('- paragraph: 0 4 8 2 1 3');
  await expect(page.getByRole('main')).toContainText('Sur atelier, le terminal doit montrer le même nombre.');
  await expect(page.getByRole('status').locator('[data-part=turning]'), 'it waits for the terminal').not.toHaveAttribute('data-rests');
  answer().yes('atelier');
  await expect(places(page)).toBeVisible();
  await expect(page.locator('[data-part=machines]')).toHaveText('atelier');
  expect(calls).toEqual(['phone_status', 'phone_scan', 'phone_pair_start', 'phone_pair_wait']);
});

test('the text of the code is pasted when there is no camera', { tag: '@flow' }, async ({ page }) => {
  const { answers, calls } = await unpaired(page);
  answers.phone_scan = () => {
    throw 'unavailable';
  };
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('status')).toContainText('L’appareil photo ne s’est pas ouvert.');
  await button(page, 'Coller le texte du code').click();
  await field(page).fill(' \n');
  await expect(button(page, 'Continuer')).toBeDisabled();
  await page.locator('form').evaluate((form: HTMLFormElement) => form.requestSubmit());
  let sent: string | undefined;
  answers.phone_pair_start = (query) => {
    sent = query.code;
    throw 'offline';
  };
  await field(page).fill(`  ${code}\n`);
  await button(page, 'Continuer').click();
  await expect(page.getByRole('status')).toContainText('Vérifie qu’il est allumé et que Tailscale est actif');
  expect(sent).toBe(code);
  await expect(field(page)).toHaveValue(`  ${code}\n`);
  answers.phone_pair_start = () => {
    throw 'timeout';
  };
  await button(page, 'Continuer').click();
  await expect(page.getByRole('status')).toContainText('Ce code a expiré.');
  await expect(field(page)).toHaveValue('');
  expect(calls.filter((name) => name === 'phone_pair_start'), 'a blank text is not sent').toHaveLength(2);
  await field(page).fill(code);
  await expect(page.getByRole('status'), 'what was said is about the text before').toHaveCount(0);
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
  await expect(page.locator('[data-part=machines]')).toHaveText('atelier');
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
    await expect(page.getByRole('status').locator('[data-tone=warning]')).toBeVisible();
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

for (const [width, height, by] of [[360, 640, 1], [390, 844, 1], [430, 932, 1], [360, 640, 2], [430, 932, 2]])
  test(`at ${width} x ${height}, with a text ${by} times as large, what to press stands under the thumb`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await walk(page, async (where) => {
      const all = await foot(page);
      expect.soft(all, where).toEqual(all.map(([, , , bottom]) => [24, 24, true, bottom]));
      expect.soft(all.at(-1)?.[3], where).toBe(height - 20);
      if (by === 1) expect.soft(await cut(page), where).toEqual([]);
      if (by === 1) await expect.soft(page.getByRole('heading'), where).toBeInViewport({ ratio: 1 });
      expect.soft(await unfit(page), where).toEqual([]);
      await read(page, where);
    }, by);
  });

for (const [width, height, by] of [[844, 390, 1], [780, 360, 1], [780, 360, 2]])
  test(`with the phone on its side, at ${width} x ${height}, with a text ${by} times as large, what to press stands beside the words`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await walk(page, async (where) => {
      for (const act of await acts(page).all()) await expect.soft(act, where).toBeInViewport({ ratio: 1 });
      const all = await foot(page);
      expect.soft(all, where).toEqual(all.map(([, , , bottom]) => [width - 275, 24, true, bottom]));
      if (by === 1) expect.soft(all.at(-1)?.[3], where).toBe(height / 2 + 48);
      if (by === 1) await expect.soft(page.getByRole('heading'), where).toBeInViewport({ ratio: 1 });
      expect.soft(await unfit(page), where).toEqual([]);
      await read(page, where);
    }, by);
  });

for (const [width, height, barred] of [[390, 456], [360, 330], [360, 320, 1], [844, 178], [780, 160]])
  test(`over a keyboard that leaves ${width} x ${height}${barred ? ' with the bars' : ''}, the text of the code stays in sight with what sends it`, { tag: '@flow' }, async ({ page }) => {
    if (barred) await bars(page);
    await unpaired(page);
    await button(page, 'Coller le texte du code').tap();
    await field(page).fill(code.padEnd(400, 'Q'));
    await page.setViewportSize({ width, height });
    for (const what of [page.getByText('Le texte que'), field(page), button(page, 'Continuer'), button(page, 'Retour')])
      await expect(what).toBeInViewport({ ratio: 1 });
  });

for (const [width, height] of [[844, 178], [780, 160]])
  test(`on its side, over a keyboard that leaves ${width} x ${height}, what went wrong shows under the field`, { tag: '@flow' }, async ({ page }) => {
    const { answers } = await unpaired(page);
    answers.phone_pair_start = () => {
      throw 'timeout';
    };
    await button(page, 'Coller le texte du code').tap();
    await field(page).fill(code);
    await button(page, 'Continuer').tap();
    await expect(page.getByRole('status')).toContainText('Ce code a expiré.');
    await field(page).tap();
    await page.setViewportSize({ width, height });
    await expect(page.getByRole('status').getByText('Ce code a expiré.')).toBeInViewport({ ratio: 1 });
  });

for (const [width, height] of [[390, 844], [844, 390], [780, 360], [844, 178]])
  test(`at ${width} x ${height}, a code sent by two presses leaves once and is not given up`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { answers, calls } = await unpaired(page);
    answers.phone_pair_start = () => new Promise(() => {});
    await button(page, 'Coller le texte du code').tap();
    await field(page).fill(code);
    await button(page, 'Continuer').tap({ trial: true });
    const act = (await button(page, 'Continuer').boundingBox())!;
    const press = () => page.touchscreen.tap(act.x + act.width / 2, act.y + act.height - 4);
    await press();
    await expect(page.getByRole('status')).toHaveText('Connexion à l’ordinateur…');
    /** However late the second one comes. */
    await button(page, 'Annuler').tap({ trial: true });
    await press();
    await button(page, 'Annuler').tap();
    await expect.poll(() => calls).toEqual(['phone_status', 'phone_pair_start', 'phone_pair_cancel']);
  });

for (const [width, height] of [[390, 844], [844, 390]])
  test(`at ${width} x ${height}, a page lets a press fall in its first moment: it was meant for the page before`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    let answer!: { yes: (both: unknown) => void; no: (failure: string) => void };
    const { calls } = await pocket(page, {
      phone_status: () => {
        if (calls.length < 2) throw 'unavailable';
        return { paired: false };
      },
      phone_pair_start: () => new Promise((yes, no) => (answer = { yes, no })),
      phone_pair_wait: () => new Promise(() => {}),
      phone_pair_cancel: () => null,
    });
    await open(page, undefined, true, true, { drawn: false, today: true });
    const place = (await acts(page).boundingBox())!;
    /** Always there, until the page has had it. */
    const press = async () => {
      const click = await page.evaluateHandle(() => {
        const click = { heard: false };
        addEventListener('click', () => void (click.heard = true), { once: true, capture: true });
        return click;
      });
      await page.touchscreen.tap(place.x + place.width / 2, place.y + place.height / 2);
      await expect.poll(() => click.evaluate(({ heard }) => heard)).toBe(true);
    };
    /** Once the page before is past its own. */
    const act = async () => {
      await acts(page).last().tap({ trial: true });
      await press();
    };
    /** The page has just come, and another act stands there. Its first moment lasts as long as the test needs. */
    const falls = async (title: string) => {
      await expect(heading(page, title)).toBeVisible();
      const longer = await page.addStyleTag({ content: '[data-part=phone-page] * { animation-duration: 3600s !important }' });
      await expect(acts(page).last()).toHaveCSS('pointer-events', 'none');
      await press();
      await expect(heading(page, title)).toBeVisible();
      await longer.evaluate((style: Element) => style.remove());
    };
    for (const title of ['Appairer ce téléphone', 'Coller le texte du code', 'Appairer ce téléphone', 'Coller le texte du code']) {
      await act();
      await falls(title);
    }
    const sent = (times: number) => expect.poll(() => calls.filter((name) => name === 'phone_pair_start').length).toBe(times);
    await field(page).fill(code);
    await button(page, 'Continuer').tap();
    await sent(1);
    answer.no('offline');
    await falls('Coller le texte du code');
    await expect(page.getByRole('status'), 'what went wrong is still said').toContainText('Ordinateur injoignable.');
    await button(page, 'Continuer').tap();
    await sent(2);
    const cancel = (await button(page, 'Annuler').elementHandle())!;
    answer.yes({ host: 'atelier', check: '048213' });
    await expect(number(page)).toBeVisible();
    expect(await cancel.evaluate((one) => one.isConnected), 'what gives the pairing up is one act, before the number and with it').toBe(true);
    await act();
    await falls('Appairer ce téléphone');
    expect(calls).toEqual(['phone_status', 'phone_status', 'phone_pair_start', 'phone_pair_start', 'phone_pair_wait', 'phone_pair_cancel']);
  });

for (const [width, height] of [[360, 640], [780, 360]])
  test(`at ${width} x ${height}, a computer with a long name leaves the two numbers whole`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { answers } = await unpaired(page);
    answers.phone_pair_start = () => ({ host: 'm'.repeat(60), check: '048213' });
    await button(page, 'Scanner le code').tap();
    for (const what of [page.getByText('le terminal doit montrer'), number(page), page.getByRole('status')])
      await expect(what).toBeInViewport({ ratio: 1 });
    expect(await unfit(page)).toEqual([]);
  });

test('the pairing stands between the bars of the phone, and its ground goes on under them', { tag: '@flow' }, async ({ page }) => {
  await bars(page);
  await walk(page, async (where) => {
    const { y, height } = (await page.getByRole('main').boundingBox())!;
    expect.soft([y, y + height], where).toEqual([32, 756]);
    await expect.soft(page.locator('#app'), where).toHaveCSS('background-image', 'none');
  });
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`the pairing keeps the shapes, the contrasts and the words of the app in ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await walk(page, async (where) => {
      expect.soft(await faint(page, 'texts'), where).toEqual([]);
      expect.soft(await faint(page), where).toEqual([]);
      /** The digits alone are that large: they are compared from one screen to the other. */
      expect.soft((await shapes(page)).filter((one) => !/^span · [\d ]+ · texte 40px$/.test(one)), where).toEqual([]);
      expect.soft(await tinted(page), where).toEqual([]);
      expect.soft(await unmarked(page), where).toEqual([]);
      expect.soft(await raw(page), where).toEqual([]);
    });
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
  expect(await foot(page)).toEqual([[24, 24, true, 760]]);
  await page.setViewportSize({ width: 640, height: 300 });
  await expect(heading(page, 'Fleet n’a pas démarré'), 'nothing is written there: its title stays').toBeInViewport({ ratio: 1 });
  await button(page, 'Réessayer').click();
  await expect.poll(() => calls.length).toBe(2);
  await expect(heading(page, 'Fleet n’a pas démarré')).toBeVisible();
  fails = false;
  await button(page, 'Réessayer').click();
  await expect(places(page)).toBeVisible();
  await expect(page.locator('[data-part=machines]')).toHaveText('atelier');
});

test.describe('on a computer', () => {
  test.use({ viewport: appWindow, isMobile: false, hasTouch: false });
  test('a window that did not start says so in the middle, with its act under its words', { tag: '@flow' }, async ({ page }) => {
    await pocket(page, {
      phone_status: () => {
        throw 'unavailable';
      },
    });
    await open(page, undefined, true, true, { drawn: false });
    const [words, act] = await Promise.all([page.getByRole('main').getByRole('paragraph').boundingBox(), button(page, 'Réessayer').boundingBox()]);
    expect([act!.x, act!.width]).toEqual([words!.x, 412]);
    expect(act!.x).toBe(appWindow.width - act!.x - act!.width);
    expect(act!.y - words!.y - words!.height).toBeLessThan(48);
  });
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
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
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

/** The owner forgets the computer, and is asked for another one. */
async function forget(page: Page) {
  await (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).click();
  await confirm(page, 'Oublier');
  await expect(heading(page, 'Appairer ce téléphone')).toBeVisible();
}

test('a computer that is forgotten while its keys resist gives its place to the next one, and the phone says what is left', { tag: '@flow' }, async ({ page }) => {
  const { answers } = await pocket(page);
  await open(page, undefined, true, true);
  const late = page.locator('[data-part=late]');
  const left = page.getByRole('main').getByRole('alert');
  answers.phone_forget = () => {
    answers.phone_status = () => {
      throw 'unavailable';
    };
    throw 'unavailable';
  };
  await (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).click();
  await confirm(page, 'Oublier');
  await expect(late, 'a phone that cannot tell stays where it is').toHaveText('Ce téléphone n’a pas pu oublier atelier. Réessaie.');

  answers.phone_forget = () => {
    answers.phone_status = () => ({ paired: false });
    throw 'unavailable';
  };
  await forget(page);
  await expect(left).toHaveText(/^atelier est oublié, mais ce téléphone n’a pas pu effacer ses clés\..*fleet phone list.*fleet phone revoke/);
  await expect(places(page)).toHaveCount(0);
  answers.phone_scan = () => null;
  await button(page, 'Scanner le code').click();
  await expect(page.getByRole('main').getByRole('status')).toHaveText('Scan annulé.');
  await expect(left, 'they are still there').toBeInViewport({ ratio: 1 });

  Object.assign(answers, pairs, { phone_forget: () => null });
  await button(page, 'Scanner le code').click();
  await expect(places(page)).toBeVisible();
  await forget(page);
  await expect(left, 'all is erased').toHaveCount(0);
});

/** What this phone still has of the works in hand, whatever their source. */
const kept = (page: Page) => page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith('fleet:in-hand:')));

for (const [seen, name] of [[true, 'every source that it showed'], [false, 'a source that it has not shown']] as const)
  test(`the works in hand of ${name} leave with the computer that the owner forgets`, { tag: '@flow' }, async ({ page }) => {
    const { answers } = await pocket(page, { phone_forget: () => null });
    await page.addInitScript(() => {
      for (const [on, name] of [['local', 'Thème sombre'], ['macbook-work', 'Exporter en CSV']])
        localStorage.setItem(`fleet:in-hand:atelier/${on}`, JSON.stringify([{ id: 'order:dark', order: 'dark', name, page: { to: 'order' } }]));
    });
    await open(page, undefined, true, true, { today: true });
    await expect(places(page)).toContainText('Thème sombre');
    const other = async () => {
      await choose(page, 'macbook-work');
      await expect(page.getByRole('region', { name: 'macbook-work', exact: true })).toBeVisible();
      await today(page).click();
      await expect(source(page)).toHaveAccessibleName(/^Machine : macbook-work/);
    };
    if (seen) {
      await other();
      await expect(places(page)).toContainText('Exporter en CSV');
    }
    await forget(page);
    expect(await kept(page)).toEqual([]);
    Object.assign(answers, pairs);
    await button(page, 'Scanner le code').click();
    await expect(places(page)).toContainText('Aujourd’hui');
    await expect(places(page)).not.toContainText('Thème sombre');
    await other();
    await expect(places(page)).not.toContainText('Exporter en CSV');
  });

for (const [when, name, late] of [['before one of the same name is paired', 'atelier', false], ['only once the next one is there', 'bureau', true]] as const)
  test(`the works in hand do not come back with the next computer when this phone gives its storage back ${when}`, { tag: '@flow' }, async ({ page }) => {
    const { answers } = await pocket(page, { phone_forget: () => null });
    await page.addInitScript(() => {
      const kept = window.localStorage;
      if (!sessionStorage.getItem('opened'))
        kept.setItem('fleet:in-hand:atelier/local', JSON.stringify([{ id: 'order:dark', order: 'dark', name: 'Thème sombre', page: { to: 'order' } }]));
      sessionStorage.setItem('opened', 'once');
      Object.defineProperty(window, 'localStorage', {
        get() {
          if (document.documentElement.hasAttribute('data-refuses')) throw new DOMException('denied', 'SecurityError');
          return kept;
        },
      });
    });
    const refuses = (on: boolean) => page.evaluate((on) => void document.documentElement.toggleAttribute('data-refuses', on), on);
    await open(page, undefined, true, true, { today: true });
    await expect(places(page)).toContainText('Thème sombre');
    await refuses(true);
    await forget(page);
    if (!late) await refuses(false);
    Object.assign(answers, {
      ...pairs,
      phone_pair_start: () => ({ host: name, check: '048213' }),
      phone_pair_wait: () => ({ name }),
      phone_status: () => ({ paired: true, name }),
    });
    await button(page, 'Scanner le code').click();
    await expect(places(page)).toContainText('Aujourd’hui');
    await expect(places(page)).not.toContainText('Thème sombre');
    await refuses(false);
    // The page goes back in its history by itself once a dialog has closed: a load that starts meanwhile is dropped.
    await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBe(0);
    await page.reload();
    await expect(places(page)).toContainText('Aujourd’hui');
    await expect(places(page)).not.toContainText('Thème sombre');
  });

for (const [when, paired] of [['is forgotten', false], ['gave its place to the next one', true]] as const)
  test(`a launch that is confirmed once its computer ${when} puts nothing back`, { tag: '@flow' }, async ({ page }) => {
    const { answers } = await pocket(page, { phone_forget: () => null });
    const { holdRequest } = await open(page, undefined, true, true, {
      today: true,
      prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, projects: ['portail'] }),
    });
    await places(page).getByRole('button', { name: 'Nouveau travail' }).click();
    await page.getByRole('textbox', { name: 'Demande' }).fill('Relire le guide');
    const act = holdRequest('order');
    await button(page, 'Lancer sur portail').click();
    await expect.poll(act.waiting).toBe(true);
    await forget(page);
    const next = async () => {
      Object.assign(answers, pairs);
      await button(page, 'Scanner le code').click();
      await expect(places(page)).toContainText('Aujourd’hui');
    };
    if (paired) await next();
    act.pass();
    // What was written leaves as soon as the answer is read.
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((key) => key.endsWith(':order:draft')))).toEqual([]);
    expect(await kept(page)).toEqual([]);
    if (!paired) await next();
    await expect(places(page)).not.toContainText('Relire le guide');
  });
