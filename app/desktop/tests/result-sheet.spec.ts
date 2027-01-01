import { createHash } from 'node:crypto';
import { deflateSync } from 'node:zlib';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Proof } from '../src/proofs';
import { day, morning, now, renders, place as placeAsk } from './beside';
import { changed, codeIn, lineIn } from './pull';
import { poll } from './rig';
import { agent, links, part, pr, read, ready, second, sheet, step, stepsAre } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

/** Deterministic CRC32 for test-generated PNG chunks. */
const crcTable = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf: Buffer) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Buffer) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const tag = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([tag, data])), 0);
  return Buffer.concat([len, tag, data, crc]);
}

type Rect = { x: number; y: number; w: number; h: number; color: [number, number, number] };

/** Generates a valid self-made PNG buffer with solid background and crisp rectangles (no third-party media). */
function makePng(width: number, height: number, bg: [number, number, number], rects: Rect[] = []) {
  const stride = 1 + width * 3;
  const raw = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const row = y * stride;
    raw[row] = 0;
    for (let x = 0; x < width; x++) {
      const p = row + 1 + x * 3;
      raw[p] = bg[0];
      raw[p + 1] = bg[1];
      raw[p + 2] = bg[2];
    }
  }
  for (const r of rects) {
    const y0 = Math.max(0, r.y);
    const y1 = Math.min(height, r.y + r.h);
    const x0 = Math.max(0, r.x);
    const x1 = Math.min(width, r.x + r.w);
    for (let y = y0; y < y1; y++) {
      const row = y * stride;
      for (let x = x0; x < x1; x++) {
        const p = row + 1 + x * 3;
        raw[p] = r.color[0];
        raw[p + 1] = r.color[1];
        raw[p + 2] = r.color[2];
      }
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const bytes = Buffer.concat([
    sig,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw)),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
  const digest = createHash('sha256').update(bytes).digest('hex');
  return { bytes, digest, width, height };
}

type Generated = ReturnType<typeof makePng>;

const deskBaseRects: Rect[] = [
  { x: 0, y: 0, w: 960, h: 48, color: [240, 240, 243] },
  { x: 40, y: 210, w: 880, h: 44, color: [244, 244, 247] },
  { x: 40, y: 274, w: 880, h: 44, color: [244, 244, 247] },
  { x: 40, y: 338, w: 880, h: 44, color: [244, 244, 247] },
];
const deskBefore = makePng(960, 540, [255, 255, 255], deskBaseRects);
const deskAfter = makePng(960, 540, [255, 255, 255], [
  ...deskBaseRects,
  { x: 40, y: 92, w: 680, h: 42, color: [232, 232, 238] },
  { x: 740, y: 92, w: 180, h: 42, color: [40, 44, 58] },
  { x: 40, y: 146, w: 140, h: 30, color: [236, 236, 241] },
  { x: 196, y: 146, w: 160, h: 30, color: [236, 236, 241] },
]);
const deskV2After = makePng(960, 540, [255, 255, 255], [
  ...deskBaseRects,
  { x: 40, y: 92, w: 680, h: 42, color: [224, 232, 242] },
  { x: 740, y: 92, w: 180, h: 42, color: [28, 32, 44] },
  { x: 40, y: 146, w: 160, h: 30, color: [228, 238, 232] },
]);
const phoneBefore = makePng(360, 640, [255, 255, 255], [
  { x: 0, y: 0, w: 360, h: 52, color: [240, 240, 243] },
  { x: 20, y: 160, w: 320, h: 56, color: [244, 244, 247] },
  { x: 20, y: 232, w: 320, h: 56, color: [244, 244, 247] },
]);
const phoneAfter = makePng(360, 640, [255, 255, 255], [
  { x: 0, y: 0, w: 360, h: 52, color: [240, 240, 243] },
  { x: 20, y: 76, w: 320, h: 40, color: [232, 232, 238] },
  { x: 20, y: 126, w: 150, h: 24, color: [40, 44, 58] },
  { x: 20, y: 160, w: 320, h: 56, color: [244, 244, 247] },
  { x: 20, y: 232, w: 320, h: 56, color: [244, 244, 247] },
]);

interface MockResult {
  head: string;
  current: Proof[];
  files: Map<string, Generated>;
  corrupt?: Set<string>;
  demo?: string | null;
  repeat?: { scenario: string; title: string; steps: string }[];
  state?: string;
}

function uiProof(id: number, head: string, scenario: string, title: string, before: Generated, after: Generated): Proof {
  return {
    id,
    head,
    role: 'verification',
    at: new Date(now).toISOString(),
    images: [
      { digest: before.digest, bytes: before.bytes.length },
      { digest: after.digest, bytes: after.bytes.length },
    ],
    check: {
      scenario,
      title,
      kind: 'ui',
      result: 'passed',
      steps: 'Ouvrir Recherche.',
      base: '0'.repeat(40),
      data: 'jeu de test',
      before: 'Sans filtre.',
      after: 'Avec trois filtres.',
    },
  };
}

function defaultMock(): MockResult {
  const files = new Map<string, Generated>([
    [`1:before`, deskBefore],
    [`1:after`, deskAfter],
    [`2:before`, phoneBefore],
    [`2:after`, phoneAfter],
  ]);
  return {
    head: pr.head,
    current: [
      uiProof(1, pr.head, 'search-desk', 'Filtres de recherche', deskBefore, deskAfter),
      uiProof(2, pr.head, 'search-phone', 'Filtres sur téléphone', phoneBefore, phoneAfter),
    ],
    files,
    demo: 'https://demo.example.org/search',
  };
}

async function openWithResult(
  page: Page,
  mock: MockResult = defaultMock(),
  order = ready(),
  viewport = { width: 1440, height: 900 },
) {
  await page.setViewportSize(viewport);
  const rig = await read(page, order, {
    adjust(board) {
      board.desktop.proofs = true;
    },
    prepare(chat) {
      const original = chat.handle;
      chat.handle = (q) => {
        if (q.personal && q.personal.demo && q.personal.number === pr.number) {
          return {
            version: 1,
            state: 'ok',
            head: mock.head,
            base: '0'.repeat(40),
            at: new Date(now).toISOString(),
            demo: mock.demo ?? null,
            availability: null,
          };
        }
        if (q['proof-file'] && q['proof-file'].number === pr.number) {
          const pf = q['proof-file'];
          const key = `${pf.proof}:${pf.side}`;
          const asset = mock.files.get(key);
          if (!asset) return { version: 1, state: 'unavailable' };
          const bytes = mock.corrupt?.has(key)
            ? Buffer.from(asset.bytes.map((v, i) => (i === pf.offset ? v ^ 1 : v)))
            : asset.bytes;
          return {
            version: 1,
            state: 'ok',
            visibility: 'PRIVATE',
            head: mock.head,
            seen: mock.head + '-seen',
            ...pf,
            bytes: asset.bytes.length,
            chunk: bytes.subarray(pf.offset, pf.offset + 48 * 1024).toString('base64'),
          };
        }
        if (q.proof && q.proof.number === pr.number && q.proof.action === 'detail') {
          if (mock.state && mock.state !== 'ok') return { version: 1, state: mock.state };
          return {
            version: 1,
            state: 'ok',
            visibility: 'PRIVATE',
            head: mock.head,
            seen: mock.head + '-seen',
            base: '0'.repeat(40),
            current: mock.current,
            history: [],
            more: false,
            repeat: mock.repeat ?? [],
            canCorrect: true,
          };
        }
        return original(q);
      };
    },
  });
  return { ...rig, mock };
}

/** Waits until the visible result image has decoded before reading any rect. */
async function decodedImg(section: Locator) {
  const img = section.locator('.result-shot img');
  await expect(img).toBeVisible();
  await expect.poll(() => img.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth > 0)).toBe(true);
  await img.evaluate((el: HTMLImageElement) => el.decode());
  return img;
}

test('Before and after on computer and phone, framed on what changed, B shortcut, demo link, and enlarge move', { tag: '@flow' }, async ({ page }) => {
  const { mock } = await openWithResult(page);
  const browser = await links(page);
  const result = part(page, 'Résultat');
  const img = await decodedImg(result);

  await expect(result.getByRole('button', { name: 'Après' })).toHaveAttribute('aria-pressed', 'true');
  await expect(result.getByRole('button', { name: 'Ordinateur' })).toHaveAttribute('aria-pressed', 'true');

  // Framed on what changed: visible shot is substantially shorter than the full 540/960 aspect ratio.
  const framedBox = (await result.locator('.result-shot').boundingBox())!;
  const fullExpectedHeight = framedBox.width * (540 / 960);
  expect(framedBox.height).toBeLessThan(fullExpectedHeight * 0.65);

  const fold = result.getByRole('button', { name: 'Cadré sur ce qui a changé. Voir toute la page' });
  await expect(fold).toBeVisible();
  await fold.click();
  await expect(result.getByRole('button', { name: 'Recadrer sur ce qui a changé' })).toBeVisible();
  await expect.poll(async () => (await result.locator('.result-shot').boundingBox())!.height).toBeGreaterThan(fullExpectedHeight * 0.9);

  // `B` toggles Avant / Après.
  await page.keyboard.press('b');
  await expect(result.getByRole('button', { name: 'Avant' })).toHaveAttribute('aria-pressed', 'true');
  await expect(img).toHaveAttribute('alt', /Avant/);
  await page.keyboard.press('b');
  await expect(result.getByRole('button', { name: 'Après' })).toHaveAttribute('aria-pressed', 'true');
  await expect(img).toHaveAttribute('alt', /Après/);

  // Switch to phone width.
  await result.getByRole('button', { name: 'Téléphone' }).click();
  await expect(result.getByRole('button', { name: 'Téléphone' })).toHaveAttribute('aria-pressed', 'true');
  await decodedImg(result);
  await expect(result.locator('.result-shot')).toHaveAttribute('data-width', 'phone');
  await expect(result.locator('.result-fold')).toHaveCount(0);

  // Demo link opens the preview URL.
  await result.getByRole('link', { name: 'Essayer la démo' }).click();
  expect(browser.opened).toEqual([mock.demo]);

  // Enlarge a picture opens a dismissible modal with the dialog move (`open`, `settle`, `out`) and its reduced form (100 ms fade).
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await result.getByRole('button', { name: 'Agrandir l’image' }).click();
  const modal = page.getByRole('dialog', { name: /Après/ });
  await expect(modal.locator('[data-part=image-preview]')).toBeVisible();
  await expect(modal).toHaveCSS('animation-name', 'open');
  await page.keyboard.press('Escape');
  await expect(modal).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await result.getByRole('button', { name: 'Agrandir l’image' }).click();
  await expect(modal.locator('[data-part=image-preview]')).toBeVisible();
  await expect(modal).toHaveCSS('animation-name', 'appear');
  await expect(modal).toHaveCSS('animation-duration', '0.1s');
  await page.keyboard.press('Escape');
  await expect(modal).toHaveCount(0);
});

test('Point corrections share numbers, margin, width restoration, undo, and one message with line corrections', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Click a point on the desktop picture -> pin 1 and remark 1 in the right margin.
  const shot = result.locator('.result-shot');
  const shotBox = (await shot.boundingBox())!;
  await page.mouse.click(shotBox.x + shotBox.width * 0.35, shotBox.y + shotBox.height * 0.5);

  const pin1 = result.locator('[data-part=pin]');
  await expect(pin1).toHaveCount(1);
  await expect(pin1).toHaveText('1');

  const field1 = sheet(page).getByRole('textbox', { name: /^Correction 1, image ordinateur/ });
  await expect(field1).toBeFocused();
  await page.keyboard.type('« Toutes », pas « Tous ».');

  // Click a code line in Changement -> numbered 2 alongside point 1.
  const changeSection = part(page, 'Changement');
  const codeLine = lineIn(codeIn(changeSection, 'src/auth/afterLogin.ts'), 2);
  await codeLine.click();
  const field2 = sheet(page).getByRole('textbox', { name: /^Correction 2, src\/auth\/afterLogin\.ts/ });
  await expect(field2).toBeFocused();
  await page.keyboard.type('Garde le paramètre next.');

  // Switch to Téléphone and place point 3.
  await result.getByRole('button', { name: 'Téléphone' }).click();
  await decodedImg(result);
  const phoneBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(phoneBox.x + phoneBox.width * 0.5, phoneBox.y + phoneBox.height * 0.3);
  const field3 = sheet(page).getByRole('textbox', { name: /^Correction 3, image téléphone/ });
  await expect(field3).toBeFocused();
  await page.keyboard.type('Plus d’air autour du bouton.');

  // What was made at one width opens at that width when jumping from the foot badges.
  const foot = agent(page).locator('.foot');
  await foot.getByRole('button', { name: /^Voir la correction 1 :/ }).click();
  await expect(result.getByRole('button', { name: 'Ordinateur', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(field1).toBeFocused();

  await foot.getByRole('button', { name: /^Voir la correction 3 :/ }).click();
  await expect(result.getByRole('button', { name: 'Téléphone', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(field3).toBeFocused();

  // Withdraw correction 3 and undo it -> restores at Téléphone with number 3 and words.
  const card3 = sheet(page).locator('[data-part=remark]').filter({ has: page.getByRole('textbox', { name: /^Correction 3, image téléphone/ }) });
  await card3.getByRole('button', { name: 'Retirer la correction 3' }).click();
  await expect(field3).toHaveCount(0);
  await sheet(page).getByRole('button', { name: 'Annuler' }).click();
  await expect(result.getByRole('button', { name: 'Téléphone', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(field3).toHaveValue('Plus d’air autour du bouton.');

  // Send all 3 together in one message.
  await foot.getByRole('button', { name: 'Renvoyer 3 corrections' }).click();
  await expect.poll(() => chat.direct.length).toBe(1);
  const sentBody = chat.direct[0].message;
  expect(sentBody).toContain('Corrections sur la PR 241, au commit 1111111 :');
  expect(sentBody).toContain('1. image ordinateur, Filtres de recherche');
  expect(sentBody).toContain('« Toutes », pas « Tous ».');
  expect(sentBody).toContain('2. src/auth/afterLogin.ts:2');
  expect(sentBody).toContain('Garde le paramètre next.');
  expect(sentBody).toContain('3. image téléphone, Filtres sur téléphone');
  expect(sentBody).toContain('Plus d’air autour du bouton.');
});

test('A point keeps its commit, says when a later version moved it, and never leaves for an unseen or changed version', { tag: '@flow' }, async ({ page }) => {
  const mock = defaultMock();
  const { chat, pull } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  const shotBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(shotBox.x + shotBox.width * 0.4, shotBox.y + shotBox.height * 0.5);
  const field1 = sheet(page).getByRole('textbox', { name: /^Correction 1, image ordinateur/ });
  await expect(field1).toBeFocused();
  await page.keyboard.type('Aligne le bouton Rechercher.');
  await page.keyboard.press('Escape');

  // Version 2 arrives while reading version 1 -> SendBack refuses to send for the unseen version.
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.files.set('1:after', deskV2After);
  mock.current = [
    uiProof(1, head2, 'search-desk', 'Filtres de recherche', deskBefore, deskV2After),
    uiProof(2, head2, 'search-phone', 'Filtres sur téléphone', phoneBefore, phoneAfter),
  ];
  pull.head = head2;
  pull.files = [changed('src/auth/afterLogin.ts', {}, 'login v2')];
  chat.factory.orders = [v2];
  await poll(page);

  const foot = agent(page).locator('.foot');
  await expect(foot.getByRole('button', { name: 'Lire la nouvelle version' })).toBeVisible();
  await page.keyboard.press('Control+Enter');
  expect(chat.direct).toHaveLength(0);

  // Switch to Version 2: point 1 stays visible with its commit notice, and SendBack blocks sending until confirmed.
  await foot.getByRole('button', { name: 'Lire la nouvelle version' }).click();
  await decodedImg(result);
  await expect(result.locator('[data-part=pin][data-moved]')).toHaveCount(1);
  await expect(sheet(page).locator('[data-part=moved]')).toContainText('Posée sur 1111111, l’image a changé');
  await expect(foot.getByRole('button', { name: 'Correction 1 : image changée' })).toBeVisible();
  expect(chat.direct).toHaveLength(0);

  // Confirming the point on the seen version allows sending bound to commit 2222222.
  await sheet(page).locator('[data-part=moved]').getByRole('button', { name: 'Garder ici' }).click();
  await expect(result.locator('[data-part=pin][data-moved]')).toHaveCount(0);
  await foot.getByRole('button', { name: 'Renvoyer 1 correction' }).click();
  await expect.poll(() => chat.direct.length).toBe(1);
  expect(chat.direct[0].message).toContain('Correction sur la PR 241, au commit 2222222 :');
  expect(chat.direct[0].message).toContain('Aligne le bouton Rechercher.');
});

test('On a phone, the phone picture fits and the computer picture slides under the finger', { tag: '@flow' }, async ({ page }) => {
  await openWithResult(page, defaultMock(), ready(), { width: 390, height: 844 });
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Opens on Téléphone by default on a phone viewport, and fits without overflowing the page.
  await expect(result.getByRole('button', { name: 'Téléphone' })).toHaveAttribute('aria-pressed', 'true');
  const phoneFit = await result.locator('.result-pan').evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
  expect(phoneFit).toBe(true);
  const pageOverflow = await sheet(page).evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
  expect(pageOverflow).toBe(true);

  // Switching to Ordinateur lets the desktop capture slide sideways inside `.result-pan` while the page stays put.
  await result.getByRole('button', { name: 'Ordinateur' }).click();
  await decodedImg(result);
  await expect.poll(() => result.locator('.result-pan').evaluate((el) => el.scrollWidth > el.clientWidth + 40)).toBe(true);
  const pageStillFits = await sheet(page).evaluate((el) => el.scrollWidth <= el.clientWidth + 1);
  expect(pageStillFits).toBe(true);

  // Tapping the picture puts an inline remark box under `.result-well` on a phone.
  const shotBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(shotBox.x + 80, shotBox.y + shotBox.height * 0.5);
  const field1 = result.getByRole('textbox', { name: /^Correction 1, image ordinateur/ });
  await expect(field1).toBeFocused();
  await expect(result.locator('.result-remarks [data-part=remark]')).toHaveCount(1);
});

test('An unreadable picture never hides the other side, expectations, or the rest of the sheet', { tag: '@flow' }, async ({ page }) => {
  const mock = defaultMock();
  mock.corrupt = new Set(['1:before']);
  await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  // Après still decodes and displays cleanly.
  await decodedImg(result);
  await expect(result.getByRole('list', { name: 'Tes attentes' }).getByRole('listitem')).toHaveCount(2);

  // Switching to Avant shows the calm unreadable notice without hiding controls or expectations.
  await result.getByRole('button', { name: 'Avant' }).click();
  await expect(result.locator('[data-part=broken-image]')).toContainText('Image illisible');
  await expect(result.getByRole('button', { name: 'Après' })).toBeVisible();
  await expect(result.getByRole('list', { name: 'Tes attentes' }).getByRole('listitem')).toHaveCount(2);
  await expect(part(page, 'Changement')).toBeVisible();
});

test('Without a picture, the sheet says plainly what there is instead', { tag: '@flow' }, async ({ page }) => {
  const mock: MockResult = {
    head: pr.head,
    files: new Map(),
    current: [
      {
        id: 10,
        head: pr.head,
        role: 'implementation',
        at: new Date(now).toISOString(),
        check: {
          scenario: 'api',
          title: 'Filtres renvoyés par l’API',
          kind: 'api',
          result: 'passed',
          input: '{"team":"atelier"}',
          output: '{"count":12}',
          steps: 'Appeler GET /search?team=atelier.',
        },
      },
      {
        id: 11,
        head: pr.head,
        role: 'verification',
        at: new Date(now).toISOString(),
        check: {
          scenario: 'touch',
          title: 'Navigation tactile',
          kind: 'manual',
          result: 'blocked',
          reason: 'Aucun appareil tactile disponible.',
          steps: 'Ouvrir Recherche sur téléphone.',
        },
      },
    ],
  };
  await openWithResult(page, mock, ready({ expectations: undefined }));
  await stepsAre(page).toEqual(['Résultat, bloqué', 'Changement, 3 à lire, fait', 'Contrôles, fait', 'Relecture, 2 remarques, fait', 'Fusion, à toi']);
  const result = part(page, 'Résultat');
  await expect(result.locator('[data-part=no-picture]')).toContainText('Pas d’image pour cette version');
  await expect(result).toContainText('Filtres renvoyés par l’API');
  await expect(result).toContainText('{"count":12}');
  await expect(result).toContainText('Aucun appareil tactile disponible.');
});

test('A question with one unreadable image still shows the other image and keeps both choices usable', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 844 });
  const imgs = await renders(page);
  const broken = imgs.map((one, i) => (i === 1 ? { ...one, digest: '0'.repeat(64) } : one));
  await day(page, {
    ...morning(),
    asks: [{ ...placeAsk, text: 'On met les filtres au-dessus de la liste, ou à gauche ?', renders: broken }],
  });
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.locator('img')).toHaveCount(1);
  await expect(card.locator('[data-part=broken-image]')).toHaveText('Image illisible. Sa réponse reste possible.');
  // The option whose image is unreadable stays selectable.
  const secondChoice = card.getByRole('radio').nth(1);
  await secondChoice.check();
  await expect(secondChoice).toBeChecked();
  await expect(card.locator('[data-part=request-acts] button').first()).toBeEnabled();
});

test('Rare acts under Résultat open the verification dialog', { tag: '@flow' }, async ({ page }) => {
  await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);
  await result.getByRole('button', { name: 'Autres actions du résultat' }).click();
  await page.getByRole('menuitem', { name: 'Vérifications et partage…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Filtres de recherche');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(step(page, 'Résultat')).toBeVisible();
});
