import { createHash } from 'node:crypto';
import { deflateSync } from 'node:zlib';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Proof } from '../src/proofs';
import { day, morning, now, renders, place as placeAsk } from './beside';
import { small } from './phone';
import { changed, codeIn, lineIn } from './pull';
import { poll, visit } from './rig';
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
  seen?: string;
  current: Proof[];
  files: Map<string, Generated>;
  corrupt?: Set<string>;
  demo?: string | null;
  repeat?: { scenario: string; title: string; steps: string }[];
  state?: string;
  fetched?: string[];
  detailGate?: () => Promise<void> | undefined;
  fileGate?: (key: string) => Promise<void> | undefined;
}

function uiProof(
  id: number,
  head: string,
  scenario: string,
  title: string,
  before: Generated,
  after: Generated,
  extra?: Partial<Proof['check']>,
): Proof {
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
      ...extra,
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
      chat.handle = async (q) => {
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
          if (pf.offset === 0) mock.fetched?.push(key);
          const waitFile = mock.fileGate?.(key);
          if (waitFile) await waitFile;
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
            seen: mock.seen ?? mock.head + '-seen',
            ...pf,
            bytes: asset.bytes.length,
            chunk: bytes.subarray(pf.offset, pf.offset + 48 * 1024).toString('base64'),
          };
        }
        if (q.proof && q.proof.number === pr.number && q.proof.action === 'detail') {
          const waitDetail = mock.detailGate?.();
          if (waitDetail) await waitDetail;
          if (mock.state && mock.state !== 'ok') return { version: 1, state: mock.state };
          return {
            version: 1,
            state: 'ok',
            visibility: 'PRIVATE',
            head: mock.head,
            seen: mock.seen ?? mock.head + '-seen',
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

  // Demo link writes the host and opens the preview URL.
  const demoLink = result.getByRole('link', { name: /Essayer la démo.*demo\.example\.org/ });
  await expect(demoLink).toBeVisible();
  await demoLink.click();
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

test('Grave 1: a point whose picture disappeared on v2 stays visible in an adrift box and can be withdrawn to unblock merge', { tag: '@flow' }, async ({ page }) => {
  const mock = defaultMock();
  const { chat, pull } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Place a point on Téléphone.
  await result.getByRole('button', { name: 'Téléphone' }).click();
  await decodedImg(result);
  const phoneBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(phoneBox.x + phoneBox.width * 0.5, phoneBox.y + phoneBox.height * 0.4);
  const field1 = sheet(page).getByRole('textbox', { name: /^Correction 1, image téléphone/ });
  await expect(field1).toBeFocused();
  await page.keyboard.type('Bouton trop serré sur téléphone.');
  await page.keyboard.press('Escape');

  // Version 2 drops the phone capture completely (only desktop remains).
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.files.set('1:after', deskV2After);
  mock.current = [uiProof(1, head2, 'search-desk', 'Filtres de recherche', deskBefore, deskV2After)];
  pull.head = head2;
  pull.files = [changed('src/auth/afterLogin.ts', {}, 'login v2')];
  chat.factory.orders = [v2];
  await poll(page);

  const foot = agent(page).locator('.foot');
  await foot.getByRole('button', { name: 'Lire la nouvelle version' }).click();
  await decodedImg(result);

  // The orphaned phone point must still have its remark box visible, readable, and removable (no Garder ici since phone image is gone).
  const adrift = result.locator('[data-part=adrift-points]');
  await expect(adrift).toBeVisible();
  const adriftField = adrift.getByRole('textbox', { name: /^Correction 1, image téléphone/ });
  await expect(adriftField).toHaveValue('Bouton trop serré sur téléphone.');
  await expect(adrift.getByRole('button', { name: 'Garder ici' })).toHaveCount(0);

  // Clicking SendBack trouble button leads straight to the visible adrift remark.
  await foot.getByRole('button', { name: 'Correction 1 : image changée' }).click();
  await expect(adriftField).toBeFocused();

  // Withdrawing it unblocks the merge button.
  await adrift.getByRole('button', { name: 'Retirer la correction 1' }).click();
  await expect(adrift).toHaveCount(0);
  await expect(foot.getByRole('link', { name: /Fusionner #241/ })).toBeVisible();
});

test('Grave 2: never displays, edits, or keeps an image for a different commit (fail, loading, Fleet ahead, scenario swap)', { tag: '@flow' }, async ({ page }) => {
  const mock = defaultMock();
  const { chat, pull } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Place point 1 on v1 desktop picture.
  const shotBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(shotBox.x + shotBox.width * 0.4, shotBox.y + shotBox.height * 0.5);
  await page.keyboard.type('Point sur v1.');
  await page.keyboard.press('Escape');

  // Case (1): v2 detail read fails -> v1 image must NOT be displayed on v2, cannot place or keep here.
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.state = 'unavailable';
  pull.head = head2;
  pull.files = [changed('src/auth/afterLogin.ts', {}, 'login v2')];
  chat.factory.orders = [v2];
  await poll(page);
  await agent(page).locator('.foot').getByRole('button', { name: 'Lire la nouvelle version' }).click();

  await expect(result.locator('.result-shot img')).toHaveCount(0);
  await expect(result).toContainText('Impossible de lire les vérifications');
  await expect(result.locator('[data-part=adrift-points]')).toBeVisible();
  await expect(result.getByRole('button', { name: 'Garder ici' })).toHaveCount(0);

  // Case (2): v2 detail is loading -> still no v1 image shown, no Garder ici.
  let releaseDetail: (() => void) | undefined;
  mock.state = 'ok';
  mock.files.set('1:after', deskV2After);
  mock.current = [uiProof(1, head2, 'search-desk', 'Filtres de recherche', deskBefore, deskV2After)];
  mock.detailGate = () => new Promise<void>((resolve) => { releaseDetail = resolve; });
  await result.getByRole('button', { name: 'Réessayer' }).click();
  await expect(result.locator('.result-shot img')).toHaveCount(0);
  await expect(result.getByRole('button', { name: 'Garder ici' })).toHaveCount(0);
  releaseDetail!();
  mock.detailGate = undefined;
  await decodedImg(result);

  // Medium 6: Garder ici only exists on Après, never on Avant.
  await expect(sheet(page).locator('[data-part=moved]').getByRole('button', { name: 'Garder ici' })).toBeVisible();
  await result.getByRole('button', { name: 'Avant' }).click();
  await expect(sheet(page).getByRole('button', { name: 'Garder ici' })).toHaveCount(0);
  await result.getByRole('button', { name: 'Après' }).click();
  await expect(sheet(page).locator('[data-part=moved]').getByRole('button', { name: 'Garder ici' })).toBeVisible();

  // Case (4): another scenario takes first place on the SAME commit (head2) -> point moved, reanchor updates scenario/title/digest together.
  await sheet(page).locator('[data-part=moved]').getByRole('button', { name: 'Garder ici' }).click();
  await expect(sheet(page).locator('[data-part=moved]')).toHaveCount(0);

  const otherAfter = makePng(960, 540, [255, 255, 255], [
    ...deskBaseRects,
    { x: 40, y: 92, w: 680, h: 42, color: [200, 210, 230] },
  ]);
  mock.seen = head2 + '-swapped';
  mock.files.set('9:before', deskBefore);
  mock.files.set('9:after', otherAfter);
  mock.current = [uiProof(9, head2, 'other-desk', 'Autre écran', deskBefore, otherAfter)];
  await poll(page);

  await expect(result.locator('[data-part=adrift-points]')).toBeVisible();
  await expect(agent(page).locator('.foot').getByRole('button', { name: 'Correction 1 : image changée' })).toBeVisible();
  await result.locator('[data-part=adrift-points]').getByRole('button', { name: 'Garder ici' }).click();
  await expect(result.locator('[data-part=adrift-points]')).toHaveCount(0);
  await expect(sheet(page).getByRole('textbox', { name: /^Correction 1, image ordinateur, Autre écran/ })).toBeVisible();

  // Case (3): Fleet proofs head is ahead of the sheet's displayed head -> page says which revision it is, shows no image, places nothing.
  const head3 = '3'.repeat(40);
  mock.head = head3;
  mock.seen = head3 + '-ahead';
  mock.current = [uiProof(10, head3, 'other-desk', 'Autre écran', deskBefore, otherAfter)];
  await poll(page);
  await expect(result.locator('.result-shot img')).toHaveCount(0);
  await expect(result).toContainText('3333333');
  await expect(result.getByRole('button', { name: 'Garder ici' })).toHaveCount(0);
});

test('Grave 3: a verification recorded after opening on the same commit appears on the next poll', { tag: '@flow' }, async ({ page }) => {
  const mock: MockResult = {
    head: pr.head,
    seen: pr.head + '-empty',
    current: [],
    files: new Map(),
  };
  await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await expect(result.locator('[data-part=no-picture]')).toBeVisible();

  // Verification finishes on the SAME commit and is recorded in the daemon.
  mock.seen = pr.head + '-recorded';
  mock.files.set('1:before', deskBefore);
  mock.files.set('1:after', deskAfter);
  mock.current = [uiProof(1, pr.head, 'search-desk', 'Filtres de recherche', deskBefore, deskAfter)];
  await poll(page);

  await decodedImg(result);
  await expect(result.locator('[data-part=no-picture]')).toHaveCount(0);
});

test('Medium 4: a failed result with images displays Échec, its reason, and marks Résultat failed on the steps bar', { tag: '@flow' }, async ({ page }) => {
  const mock: MockResult = {
    head: pr.head,
    files: new Map([['1:before', deskBefore], ['1:after', deskAfter]]),
    current: [
      uiProof(1, pr.head, 'search-desk', 'Filtres de recherche', deskBefore, deskAfter, {
        result: 'failed',
        reason: 'Le bouton Rechercher déborde sur la droite.',
      }),
    ],
  };
  await openWithResult(page, mock, ready());
  const result = part(page, 'Résultat');
  await decodedImg(result);
  await expect(result).toContainText('Échec');
  await expect(result).toContainText('Le bouton Rechercher déborde sur la droite.');
  await expect(step(page, 'Résultat')).toHaveAttribute('aria-label', /en échec/);
});

test('Medium 5: tall 1440x2600 is classified as a computer (height decides nothing)', { tag: '@flow' }, async ({ page }) => {
  const tall = makePng(1440, 2600, [255, 255, 255], [{ x: 40, y: 80, w: 600, h: 60, color: [40, 44, 58] }]);
  const mockTall: MockResult = {
    head: pr.head,
    files: new Map([['1:before', tall], ['1:after', tall]]),
    current: [uiProof(1, pr.head, 'home', 'Page longue', tall, tall)],
  };
  await openWithResult(page, mockTall);
  const result = part(page, 'Résultat');
  await decodedImg(result);
  await expect(result.locator('.result-shot')).toHaveAttribute('data-width', 'desk');
});

test('Medium 5: ambiguous 600x800 asserts neither computer nor phone', { tag: '@flow' }, async ({ page }) => {
  const mid = makePng(600, 800, [255, 255, 255], [{ x: 40, y: 80, w: 300, h: 60, color: [40, 44, 58] }]);
  const mockMid: MockResult = {
    head: pr.head,
    files: new Map([['1:before', mid], ['1:after', mid]]),
    current: [uiProof(1, pr.head, 'home', 'Vue neutre', mid, mid)],
  };
  await openWithResult(page, mockMid);
  const result = part(page, 'Résultat');
  await decodedImg(result);
  await expect(result.locator('.result-shot')).not.toHaveAttribute('data-width', 'desk');
  await expect(result.locator('.result-shot')).not.toHaveAttribute('data-width', 'phone');
  const box = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.5, box.y + box.height * 0.3);
  await expect(sheet(page).getByRole('textbox', { name: /^Correction 1, image, Vue neutre/ })).toBeFocused();
});

test('Medium 7: agent page (Subject) lets the owner read and withdraw point corrections', { tag: '@flow' }, async ({ page }) => {
  await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  const shotBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(shotBox.x + shotBox.width * 0.35, shotBox.y + shotBox.height * 0.5);
  await page.keyboard.type('Visible sur la page agent.');
  await page.keyboard.press('Escape');

  // Open the agent's page (Subject.tsx) via « Autres actions » -> « Voir son travail ».
  await sheet(page).getByRole('button', { name: 'Autres actions', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Voir son travail' }).click();

  const subject = page.locator('[data-part=subject]:visible');
  await expect(subject).toBeVisible();
  const field = subject.getByRole('textbox', { name: /^Correction 1, image ordinateur/ });
  await expect(field).toHaveValue('Visible sur la page agent.');
  await subject.getByRole('button', { name: 'Retirer la correction 1' }).click();
  await expect(field).toHaveCount(0);
});

test('Medium 8 & 9: keyboard reticle chooses the spot, no default center point, Ctrl+C/Ctrl+Enter/singleKeys respected', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  const shot = result.locator('.result-shot');
  await shot.focus();

  // Ctrl+C must not activate reticle or place a point.
  await page.keyboard.press('Control+c');
  await expect(result.locator('[data-part=aim]')).toHaveCount(0);
  await expect(result.locator('[data-part=pin]')).toHaveCount(0);

  // Enter alone does NOT blindly place a point at center: it shows the reticle.
  await page.keyboard.press('Enter');
  const aim = result.locator('[data-part=aim]');
  await expect(aim).toBeVisible();
  await expect(result.locator('[data-part=pin]')).toHaveCount(0);

  // Move reticle with arrows, then press Enter to place at the moved coordinates (not 50%).
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Enter');
  await expect(aim).toHaveCount(0);
  const pin = result.locator('[data-part=pin]');
  await expect(pin).toHaveCount(1);
  await expect(pin).toHaveAttribute('aria-label', /60 %/);
  const field = sheet(page).getByRole('textbox', { name: /^Correction 1/ });
  await expect(field).toBeFocused();
  await page.keyboard.type('Point choisi au clavier.');
  await page.keyboard.press('Escape');

  // Ctrl+Enter on the focused image must bubble to SendBack and send, never place a point.
  await shot.focus();
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => chat.direct.length).toBe(1);
  await expect(result.locator('[data-part=pin]')).toHaveCount(1);
});

test('Medium 8: single-key C and B do nothing when single-key shortcuts are turned off', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('fleet:single-keys', 'off'));
  await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  const shot = result.locator('.result-shot');
  await shot.focus();
  await page.keyboard.press('c');
  await expect(result.locator('[data-part=aim]')).toHaveCount(0);
  await page.keyboard.press('b');
  await expect(result.getByRole('button', { name: 'Après' })).toHaveAttribute('aria-pressed', 'true');
});

test('Medium 10 & 11: brief outage keeps images and enlarged modal, and Agrandir never displays smaller than the sheet', { tag: '@flow' }, async ({ page }) => {
  const { state } = await openWithResult(page);
  const result = part(page, 'Résultat');
  const img = await decodedImg(result);
  const sheetImgBox = (await img.boundingBox())!;

  // Enlarge the image: modal image must never be smaller than the sheet's image.
  await result.getByRole('button', { name: 'Agrandir l’image' }).click();
  const modal = page.getByRole('dialog', { name: /Après/ });
  const preview = modal.locator('[data-part=image-preview]');
  await expect(preview).toBeVisible();
  const modalImgBox = (await preview.boundingBox())!;
  expect(modalImgBox.width).toBeGreaterThanOrEqual(sheetImgBox.width - 1);

  // Brief outage: neither the sheet image nor the enlarged modal disappears or resets to loading.
  state.offline = true;
  await poll(page);
  await expect(modal).toBeVisible();
  await expect(preview).toBeVisible();
  state.offline = false;
  await poll(page);
  await expect(modal).toBeVisible();
  await expect(preview).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(result.locator('.result-shot img')).toBeVisible();
});

test('Medium 12 & 13: out-of-frame point stays out of Tab and margin, opens whole page, and Escape/Retirer keep focus', { tag: '@flow' }, async ({ page }) => {
  await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Unframe to place point 1 inside the band (y ~ 22%) and point 2 outside the band (y ~ 82%).
  await result.getByRole('button', { name: 'Cadré sur ce qui a changé. Voir toute la page' }).click();
  const fullBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(fullBox.x + fullBox.width * 0.3, fullBox.y + fullBox.height * 0.22);
  await page.keyboard.type('Dans le cadre.');
  await page.keyboard.press('Escape');

  await page.mouse.click(fullBox.x + fullBox.width * 0.6, fullBox.y + fullBox.height * 0.82);
  await page.keyboard.type('Hors du cadre.');
  await page.keyboard.press('Escape');

  // Re-frame: point 2 must NOT have a pin in .result-shot nor sit in the side margin.
  await result.getByRole('button', { name: 'Recadrer sur ce qui a changé' }).click();
  await expect(result.locator('[data-part=pin]')).toHaveCount(1);
  await expect(sheet(page).locator('[data-part=levels] [data-part=remark]')).toHaveCount(1);
  const outBox = result.locator('.result-remarks [data-part=remark]');
  await expect(outBox).toHaveCount(1);
  await expect(outBox).toContainText('Hors du cadre');

  // Clicking « Voir toute la page » on the out-of-frame box unframes and shows both pins.
  await outBox.getByRole('button', { name: 'Voir toute la page' }).click();
  await expect(result.locator('[data-part=pin]')).toHaveCount(2);

  // Medium 13: withdrawing point 2 moves focus to neighboring pin 1 (never body), then withdrawing point 1 moves focus to the image.
  const card2 = sheet(page).locator('[data-part=remark]').filter({ has: page.getByRole('textbox', { name: /^Correction 2/ }) });
  await card2.getByRole('button', { name: 'Retirer la correction 2' }).click();
  await expect(result.locator('[data-part=pin]').first()).toBeFocused();

  const card1 = sheet(page).locator('[data-part=remark]').filter({ has: page.getByRole('textbox', { name: /^Correction 1/ }) });
  await card1.getByRole('button', { name: 'Retirer la correction 1' }).click();
  await expect(result.locator('.result-shot')).toBeFocused();
});

test('Medium 14 & light: desktop reserves height before load, lazy-loads only displayed width, and reports refused demo URL', { tag: '@flow' }, async ({ page }) => {
  let releaseDesk!: () => void;
  const deskGate = new Promise<void>((resolve) => { releaseDesk = resolve; });
  const mock = defaultMock();
  mock.fetched = [];
  mock.demo = 'http://insecure.example.org/demo';
  mock.fileGate = () => deskGate;
  await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await expect(result).toContainText('Adresse de démo refusée');

  const deskPlaceholder = result.locator('.result-broken');
  await expect(deskPlaceholder).toBeVisible();
  const deskPlaceholderBox = (await deskPlaceholder.boundingBox())!;
  expect(deskPlaceholderBox.height).toBeGreaterThanOrEqual(220);

  // Only desktop images should have been requested (never phone images while viewing Ordinateur).
  expect(mock.fetched.every((key) => key.startsWith('1:'))).toBe(true);
  releaseDesk();
  mock.fileGate = undefined;
  await decodedImg(result);
  expect(mock.fetched.some((key) => key.startsWith('2:'))).toBe(false);
});

test('Medium 14 & light: phone reserves height before load, lazy-loads only phone Après, and uses 1040 px pan for desktop', { tag: '@flow' }, async ({ page }) => {
  let releasePhone!: () => void;
  const phoneGate = new Promise<void>((resolve) => { releasePhone = resolve; });
  const phoneMock = defaultMock();
  phoneMock.fetched = [];
  phoneMock.fileGate = () => phoneGate;
  await openWithResult(page, phoneMock, ready(), { width: 390, height: 844 });
  const phoneResult = part(page, 'Résultat');
  const phonePlaceholder = phoneResult.locator('.result-broken');
  await expect(phonePlaceholder).toBeVisible();
  const phonePlaceholderBox = (await phonePlaceholder.boundingBox())!;
  expect(phonePlaceholderBox.height).toBeGreaterThanOrEqual(300);
  expect(phoneMock.fetched).toEqual(['2:after']);
  releasePhone();
  phoneMock.fileGate = undefined;
  await decodedImg(phoneResult);

  // Desktop capture on phone opens at 1040 px width inside the horizontal pan.
  await phoneResult.getByRole('button', { name: 'Ordinateur' }).click();
  await decodedImg(phoneResult);
  const deskShotBox = (await phoneResult.locator('.result-shot').boundingBox())!;
  expect(Math.round(deskShotBox.width)).toBe(1040);
});

test('Light: Handled uses image heading for point corrections and never marks another scenario as changed', { tag: '@flow' }, async ({ page }) => {
  const mock = defaultMock();
  const { chat, pull } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Place and send point 1 on v1.
  const shotBox = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(shotBox.x + shotBox.width * 0.4, shotBox.y + shotBox.height * 0.5);
  await page.keyboard.type('Couleur du bouton.');
  await page.keyboard.press('Escape');
  await agent(page).locator('.foot').getByRole('button', { name: 'Renvoyer 1 correction' }).click();
  await expect.poll(() => chat.direct.length).toBe(1);

  // v2 replaces scenario 'search-desk' with a DIFFERENT scenario 'other-desk'.
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.files.set('9:before', deskBefore);
  mock.files.set('9:after', deskV2After);
  mock.current = [uiProof(9, head2, 'other-desk', 'Autre vue', deskBefore, deskV2After)];
  pull.head = head2;
  pull.files = [changed('src/auth/afterLogin.ts', {}, 'login v2')];
  chat.factory.orders = [v2];
  await poll(page);
  await sheet(page).getByRole('button', { name: /Version 2 est là/ }).click();
  await decodedImg(result);

  const handled = agent(page).locator('[data-part=handled]');
  await expect(handled).toBeVisible();
  await expect(handled).toContainText('d’après son image');
  await expect(handled).not.toContainText('d’après sa ligne');
  await expect(handled).not.toContainText('image, changée');
});

test('R2-1: 2x and 3x phone captures (780x1688, 1170x2532) stay phone by name on desk and phone, and tell the agent téléphone', { tag: '@flow' }, async ({ page }) => {
  const before2x = makePng(780, 1688, [255, 255, 255], [{ x: 0, y: 0, w: 780, h: 60, color: [200, 200, 220] }]);
  const after2x = makePng(780, 1688, [255, 255, 255], [{ x: 0, y: 0, w: 780, h: 190, color: [20, 200, 220] }]);
  const mock = defaultMock();
  mock.files.set('2:before', before2x);
  mock.files.set('2:after', after2x);
  mock.current = [mock.current[0], uiProof(2, pr.head, 'search-phone', 'Filtres sur téléphone', before2x, after2x)];
  const { chat } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  await result.getByRole('button', { name: 'Téléphone' }).click();
  await decodedImg(result);
  await expect(result.getByRole('button', { name: 'Ordinateur' })).toBeVisible();
  await expect(result.getByRole('button', { name: 'Téléphone' })).toHaveAttribute('aria-pressed', 'true');
  await expect(result.locator('.result-shot')).toHaveAttribute('data-width', 'phone');

  const box = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.4, box.y + box.height * 0.3);
  await page.keyboard.type('Trop serré en 2x.');
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => chat.direct.length).toBe(1);
  expect(chat.direct[0].message).toContain('image téléphone, Filtres sur téléphone');
  expect(chat.direct[0].message).not.toContain('image ordinateur');
});

test('R2-1: 3x phone capture (1170x2532) on a phone viewport stays on Téléphone after decoding', { tag: '@flow' }, async ({ page }) => {
  const before3x = makePng(1170, 2532, [255, 255, 255], [{ x: 0, y: 0, w: 1170, h: 60, color: [200, 200, 220] }]);
  const after3x = makePng(1170, 2532, [255, 255, 255], [{ x: 0, y: 0, w: 1170, h: 190, color: [20, 200, 220] }]);
  const mock = defaultMock();
  mock.files.set('2:before', before3x);
  mock.files.set('2:after', after3x);
  mock.current = [mock.current[0], uiProof(2, pr.head, 'search-phone', 'Filtres sur téléphone', before3x, after3x)];
  await openWithResult(page, mock, ready(), { width: 390, height: 844 });
  const result = part(page, 'Résultat');
  await decodedImg(result);
  await expect(result.getByRole('button', { name: 'Téléphone' })).toHaveAttribute('aria-pressed', 'true');
  await expect(result.getByRole('button', { name: 'Ordinateur' })).toBeVisible();
  await expect(result.locator('.result-shot img')).toHaveAttribute('alt', /Filtres sur téléphone/);
});

test('R2-2: neutral-named capture beside a desk one stays reachable, and two neutral captures each get their own choice', { tag: '@flow' }, async ({ page }) => {
  const thin = makePng(390, 844, [255, 255, 255], [{ x: 0, y: 0, w: 390, h: 60, color: [200, 200, 220] }]);
  const thin2 = makePng(390, 844, [255, 255, 255], [{ x: 0, y: 0, w: 390, h: 90, color: [20, 200, 220] }]);
  const mock: MockResult = {
    head: pr.head,
    files: new Map([['1:before', thin], ['1:after', thin2]]),
    current: [uiProof(1, pr.head, 'filters-390', 'Filtres à 390 px', thin, thin2)],
  };
  const { chat, pull } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  const b1 = (await result.locator('.result-shot').boundingBox())!;
  await page.mouse.click(b1.x + b1.width * 0.4, b1.y + b1.height * 0.4);
  await page.keyboard.type('Trop serré');
  await page.keyboard.press('Escape');

  // v2 adds a desktop capture alongside the neutral-named filters-390 capture.
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.files.set('5:before', deskBefore);
  mock.files.set('5:after', deskV2After);
  mock.files.set('6:before', thin);
  mock.files.set('6:after', thin2);
  mock.current = [
    uiProof(6, head2, 'filters-390', 'Filtres à 390 px', thin, thin2),
    uiProof(5, head2, 'filters-desk', 'Filtres sur ordinateur', deskBefore, deskV2After),
  ];
  pull.head = head2;
  chat.factory.orders = [v2];
  await poll(page);

  const foot = agent(page).locator('.foot');
  await foot.getByRole('button', { name: 'Lire la nouvelle version' }).click();
  await decodedImg(result);

  // Neutral-named capture is offered as its own choice AND point 1 already has a visible box with Retirer.
  await expect(result.getByRole('button', { name: 'Filtres à 390 px' })).toBeVisible();
  await expect(sheet(page).getByRole('textbox', { name: /^Correction 1/ })).toBeVisible();
  await expect(sheet(page).getByRole('button', { name: 'Retirer la correction 1' })).toBeVisible();

  // Clicking the trouble button switches to filters-390 and focuses point 1.
  await foot.getByRole('button', { name: 'Correction 1 : image changée' }).click();
  await expect(sheet(page).getByRole('textbox', { name: /^Correction 1/ })).toBeFocused();
  await decodedImg(result);
  await expect(result.locator('.result-shot img')).toHaveAttribute('alt', /Filtres à 390 px/);
});

test('R2-2 invariant: every unsent point always shows a box with Retirer across odd readings, and two neutral captures work on phone', { tag: '@flow' }, async ({ page }) => {
  const wide = makePng(1440, 800, [255, 255, 255], [{ x: 40, y: 80, w: 600, h: 60, color: [40, 44, 58] }]);
  const thin = makePng(390, 844, [255, 255, 255], [{ x: 20, y: 80, w: 200, h: 60, color: [40, 44, 58] }]);
  const mock: MockResult = {
    head: pr.head,
    seen: pr.head + '-s1',
    files: new Map([
      ['1:before', wide],
      ['1:after', wide],
      ['2:before', thin],
      ['2:after', thin],
    ]),
    current: [
      uiProof(1, pr.head, 'cap-1440', 'Filtres, 1440 px', wide, wide),
      uiProof(2, pr.head, 'cap-390', 'Filtres, 390 px', thin, thin),
    ],
  };
  await openWithResult(page, mock, ready(), { width: 390, height: 844 });
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // cap-1440 decoded as desktop (Ordinateur) while neutral cap-390 is offered by its own name on phone.
  await expect(result.getByRole('button', { name: 'Ordinateur' })).toBeVisible();
  await expect(result.getByRole('button', { name: 'Filtres, 390 px' })).toBeVisible();

  // Place point 1 on cap-1440, switch to cap-390 and place point 2.
  await result.locator('.result-shot').click({ position: { x: 80, y: 80 } });
  const field1 = result.getByRole('textbox', { name: /^Correction 1/ });
  await expect(field1).toBeVisible();
  await field1.fill('Point 1 sur 1440.');

  await result.getByRole('button', { name: 'Filtres, 390 px' }).click();
  await decodedImg(result);
  await result.locator('.result-shot').click({ position: { x: 80, y: 80 } });
  const field2 = result.getByRole('textbox', { name: /^Correction 2/ });
  await expect(field2).toBeVisible();
  await field2.fill('Point 2 sur 390.');

  const assertBothHaveRetirer = async (label: string) => {
    await expect(sheet(page).getByRole('button', { name: 'Retirer la correction 1' }), label).toBeVisible();
    await expect(sheet(page).getByRole('button', { name: 'Retirer la correction 2' }), label).toBeVisible();
  };

  // Invariant holds across: other slot active, Avant side, scenario swapped, picture dropped, Fleet ahead, read failed.
  await assertBothHaveRetirer('on second slot');
  await result.getByRole('button', { name: 'Avant' }).click();
  await assertBothHaveRetirer('on Avant');
  await result.getByRole('button', { name: 'Après' }).click();

  mock.seen = pr.head + '-s2';
  mock.current = [uiProof(3, pr.head, 'other-cap', 'Autre vue', wide, wide)];
  mock.files.set('3:before', wide);
  mock.files.set('3:after', wide);
  await poll(page);
  await assertBothHaveRetirer('after scenario swap');

  mock.seen = pr.head + '-s3';
  mock.current = [];
  await poll(page);
  await assertBothHaveRetirer('after all images dropped');

  mock.head = '9'.repeat(40);
  mock.seen = '9'.repeat(40) + '-ahead';
  mock.current = [uiProof(4, '9'.repeat(40), 'cap-1440', 'Filtres, 1440 px', wide, wide)];
  await poll(page);
  await assertBothHaveRetirer('when Fleet is ahead');
});

test('R2-3: a failed background poll keeps the image, caret, focus, and 0 px shift on desk and phone', { tag: '@flow' }, async ({ page }) => {
  const { mock } = await openWithResult(page);
  const result = part(page, 'Résultat');
  await decodedImg(result);

  // Place point 1, move caret to middle, fail a poll -> caret and box position stay untouched.
  const shot = result.locator('.result-shot');
  const box = (await shot.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.4, box.y + box.height * 0.4);
  await page.keyboard.type('Le bouton est bas');
  for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowLeft');
  const change = part(page, 'Changement');
  const y0 = (await change.boundingBox())!.y;

  mock.state = 'unavailable';
  await poll(page);
  await expect(result.locator('[data-part=refresh-error]')).toBeVisible();
  await expect(result.locator('.result-shot img')).toBeVisible();
  expect(Math.abs((await change.boundingBox())!.y - y0)).toBeLessThanOrEqual(1);

  await page.keyboard.type('trop ');
  await expect(sheet(page).getByRole('textbox', { name: /^Correction 1/ })).toHaveValue('Le bouton est trop bas');

  // Focus on the picture itself survives a failed poll without falling to body.
  mock.state = undefined;
  await poll(page);
  await expect(result.locator('[data-part=refresh-error]')).toHaveCount(0);
  await shot.focus();
  await expect(shot).toBeFocused();
  mock.state = 'unavailable';
  await poll(page);
  await expect(result.locator('[data-part=refresh-error]')).toBeVisible();
  await expect(shot).toBeFocused();
});

test('R2-3 phone: a failed poll keeps the phone image and moves Changement by 0 px', { tag: '@flow' }, async ({ page }) => {
  const { mock } = await openWithResult(page, defaultMock(), ready(), { width: 390, height: 844 });
  const result = part(page, 'Résultat');
  await decodedImg(result);
  const change = part(page, 'Changement');
  const y0 = (await change.boundingBox())!.y;

  mock.state = 'unavailable';
  await poll(page);
  await expect(result.locator('[data-part=refresh-error]')).toBeVisible();
  await expect(result.locator('.result-shot img')).toBeVisible();
  expect(Math.abs((await change.boundingBox())!.y - y0)).toBeLessThanOrEqual(1);

  mock.state = undefined;
  await poll(page);
  await expect(result.locator('[data-part=refresh-error]')).toHaveCount(0);
  expect(Math.abs((await change.boundingBox())!.y - y0)).toBeLessThanOrEqual(1);
});

test('R2 short: a poll never drops an in-flight detail read, and Essayer la démo never opens an earlier version while v2 loads', { tag: '@flow' }, async ({ page }) => {
  let releaseInitial!: () => void;
  const initialGate = new Promise<void>((resolve) => { releaseInitial = resolve; });
  let detailCalls = 0;
  const mock = defaultMock();
  mock.demo = 'https://old.example.org/v1';
  mock.detailGate = () => {
    detailCalls++;
    return detailCalls === 1 ? initialGate : undefined;
  };
  const { chat, pull, holdRequest } = await openWithResult(page, mock);
  const result = part(page, 'Résultat');

  // Fire two polls while the initial detail read is still in flight -> must NOT drop it or re-start it.
  await poll(page);
  await poll(page);
  expect(detailCalls).toBe(1);
  releaseInitial();
  mock.detailGate = undefined;
  await decodedImg(result);
  await expect(result.getByRole('link', { name: /old\.example\.org/ })).toBeVisible();

  // Switch to v2 while v2's personal demo read is held: old v1 demo must NOT show or open.
  const v2 = second(ready());
  const head2 = v2.pr!.head!;
  mock.head = head2;
  mock.demo = 'https://new.example.org/v2';
  mock.files.set('1:after', deskV2After);
  mock.current = [uiProof(1, head2, 'search-desk', 'Filtres de recherche', deskBefore, deskV2After)];
  pull.head = head2;
  chat.factory.orders = [v2];
  await poll(page);

  const held = holdRequest('personal');
  await sheet(page).getByRole('button', { name: /Version 2 est là/ }).click();
  await decodedImg(result);
  await expect(result.getByRole('link', { name: /Essayer la démo/ })).toHaveCount(0);

  held.pass();
  await expect(result.getByRole('link', { name: /new\.example\.org/ })).toBeVisible();
});

test.describe('R2 short: 44 px coarse touch targets in Résultat', () => {
  test.use({ ...small, timezoneId: 'Europe/Paris' });

  test('every control in Résultat meets 44 px on touch devices', { tag: '@flow' }, async ({ page }) => {
    await openWithResult(page, defaultMock(), ready(), small.viewport);
    const result = part(page, 'Résultat');
    await decodedImg(result);

    // Place a point on phone so pin + remark buttons are also measured.
    await result.locator('.result-shot').click({ position: { x: 80, y: 80 } });
    const field = result.getByRole('textbox', { name: /^Correction 1/ });
    await expect(field).toBeVisible();
    await field.fill('Cible tactile.');

    const checkControls = async (phase: string) => {
      const tiny = await result.evaluate((el) =>
        [...el.querySelectorAll<HTMLElement>('button, [role=link]')]
          .filter((btn) => btn.checkVisibility({ visibilityProperty: true }) && btn.getBoundingClientRect().width > 1)
          .map((btn) => {
            const { width, height } = btn.getBoundingClientRect();
            return { name: btn.getAttribute('aria-label') || btn.textContent?.trim(), width: Math.round(width), height: Math.round(height) };
          })
          .filter(({ width, height }) => Math.min(width, height) < 44),
      );
      expect(tiny, phase).toEqual([]);
    };

    await checkControls('phone view with pin and remark');
    await result.getByRole('button', { name: 'Ordinateur' }).click();
    await decodedImg(result);
    await checkControls('desktop view on phone with fold button');
  });
});

for (const interruption of ['phone-exchange', 'offline', 'tab-switch'] as const)
  test(`H1 · Essayer la démo is fetched again if dropped during ${interruption}`, { tag: '@flow' }, async ({ page }) => {
    const viewport = interruption === 'phone-exchange' ? { width: 390, height: 844 } : { width: 1440, height: 900 };
    await page.setViewportSize(viewport);
    let demoCalls = 0;
    let releaseFirst!: () => void;
    const rig = await read(page, ready(), {
      adjust(board) {
        board.desktop.proofs = true;
      },
      prepare(chat) {
        const base = chat.handle.bind(chat);
        chat.handle = (q) => {
          if (q.personal?.demo) {
            demoCalls++;
            const answer = {
              version: 1 as const,
              state: 'ok' as const,
              head: q.personal.head,
              base: '0'.repeat(40),
              at: new Date(now).toISOString(),
              demo: 'https://demo.example.org/pr-241',
              availability: null,
            };
            if (demoCalls === 1) return new Promise((resolve) => { releaseFirst = () => resolve(answer); });
            return answer;
          }
          return base(q);
        };
      },
    });
    await expect.poll(() => demoCalls).toBe(1);

    if (interruption === 'phone-exchange') {
      await sheet(page).getByRole('button', { name: 'Échange', exact: true }).click();
      await expect(sheet(page).getByRole('button', { name: /^Fermer/ }).first()).toBeVisible();
      releaseFirst();
      await sheet(page).getByRole('button', { name: /^Fermer/ }).first().click();
    } else if (interruption === 'offline') {
      rig.state.offline = true;
      await poll(page);
      await expect(sheet(page)).toHaveAttribute('data-offline', 'true');
      releaseFirst();
      rig.state.offline = false;
      await poll(page);
      await expect(sheet(page)).not.toHaveAttribute('data-offline', 'true');
    } else {
      await visit(page, 'Aujourd’hui');
      await expect(sheet(page)).toBeHidden();
      await page.clock.runFor(50);
      releaseFirst();
      await page.locator('[data-part=tabs] [data-tab]').last().click();
      await expect(sheet(page)).toBeVisible();
    }

    await expect(sheet(page).getByRole('link', { name: /Essayer la démo/ })).toBeVisible();
    expect(demoCalls).toBe(2);
  });
