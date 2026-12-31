import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = new URL('../src-tauri/', import.meta.url);
const { app, bundle } = JSON.parse(readFileSync(new URL('tauri.conf.json', root), 'utf8'));

test('the window zooms from the keyboard and holds no other permission', () => {
  assert.deepEqual(
    app.windows.map((w) => w.zoomHotkeysEnabled),
    [true],
  );
  assert.deepEqual(app.security.capabilities, [
    { identifier: 'main', windows: ['main'], permissions: ['core:webview:allow-set-webview-zoom'] },
  ]);
  // A capability file would widen access here and stay out of the staged package.
  assert.equal(readdirSync(root).includes('capabilities'), false);
});

test('the macOS bundle declares the oldest supported system', () => {
  assert.equal(bundle.macOS?.minimumSystemVersion, '13.3');
});

test('the Dock uses a native icon set with standard and Retina representations', () => {
  assert.deepEqual(bundle.icon, ['icons/icon.icns', 'icons/icon.png']);
  const icon = readFileSync(new URL(bundle.icon[0], root));
  assert.equal(icon.toString('ascii', 0, 4), 'icns');
  assert.equal(icon.readUInt32BE(4), icon.length);
  const types = new Set();
  for (let offset = 8; offset < icon.length; ) {
    const size = icon.readUInt32BE(offset + 4);
    assert.ok(size > 8 && offset + size <= icon.length);
    types.add(icon.toString('ascii', offset, offset + 4));
    offset += size;
  }
  for (const id of ['ic04', 'ic05', 'ic07', 'ic08', 'ic09', 'ic10', 'ic11', 'ic12', 'ic13', 'ic14']) {
    assert.ok(types.has(id), id);
  }
});

const sources = new URL('../src/', import.meta.url);
const files = readdirSync(sources, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile())
  .map((entry) => join(entry.parentPath, entry.name));
const holding = (text) =>
  files
    .filter((file) => readFileSync(file, 'utf8').includes(text))
    .map((file) => relative(fileURLToPath(sources), file))
    .sort();

// macOS 13.3 ships Safari 16.4, which lacks this function.
test('G2 · no colour asks the browser to choose between light and dark', () => {
  assert.ok(files.length > 20);
  assert.deepEqual(holding('light-dark('), []);
});

// The measures of the flows read what is drawn at rest. This one holds under the pointer and the keyboard too.
test('G2 · texts and signs read on every ground they can meet', () => {
  // A block that only sets a width is no theme.
  const themes = [...readFileSync(new URL('style.css', sources), 'utf8').matchAll(/:root \{([^}]*)\}/g)]
    .map(([, block]) => Object.fromEntries([...block.matchAll(/--([\w-]+): (#[0-9a-f]{6})/g)].map(([, name, hex]) => [name, hex])))
    .filter((theme) => theme.background);
  assert.deepEqual(themes.map((theme) => theme.background), ['#ffffff', '#151518']);
  const [light, dark] = themes;
  const luminance = (hex) =>
    [1, 3, 5]
      .map((at) => parseInt(hex.slice(at, at + 2), 16) / 255)
      .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
      .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const ratio = (a, b) => {
    const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
    return (high + 0.05) / (low + 0.05);
  };
  const calm = ['background', 'surface-subtle', 'secondary', 'control', 'control-hover'];
  for (const theme of [light, { ...light, ...dark }])
    for (const [names, grounds, least] of [
      [['foreground', 'warning', 'destructive', 'success'], [...calm, 'surface-strong'], 4.5],
      // On the line that Enter would choose, the muted words turn to ink.
      [['muted-foreground'], [...calm, 'chip'], 4.5],
      [['attention'], [...calm, 'surface-strong'], 3],
      [['input'], ['background', 'surface-subtle', 'secondary'], 3],
      [['ring'], [...calm, 'surface-strong', 'added', 'removed'], 3],
      // The rows of the files of a change, then its lines.
      [['foreground', 'muted-foreground', 'success', 'destructive'], ['band', 'added', 'removed'], 4.5],
      [['code-number', 'code-word', 'code-text', 'code-type'], ['background', 'added', 'removed'], 4.5],
    ])
      for (const name of names)
        for (const ground of grounds) {
          const value = ratio(theme[name], theme[ground]);
          assert.ok(value >= least, `${name} on ${ground}, ${theme.background}: ${value.toFixed(2)}`);
        }
});

test('G2 · the ring of the keyboard is there at once', () => {
  // These lists of Tailwind hold the colour of an outline.
  for (const list of ['transition-colors', 'transition-all']) assert.deepEqual(holding(list), []);
});

// A rule of its own would hold under a finger and where the page has put it. `background` would take the shade of a press away.
test('G2 · what is under the pointer goes through one variant, and leaves its shade to a press', () => {
  const styles = readFileSync(new URL('style.css', sources), 'utf8');
  assert.equal(styles.match(/:hover\b/g).length, 1);
  assert.ok(styles.match(/@variant hover \{/g).length > 5);
  assert.deepEqual(styles.match(/@variant hover \{[^}]*\bbackground:/g), null);
});

test('G2 · no ground has a colour of its own', () => {
  const dots = ['Workspace.tsx', 'components/dot.tsx', 'components/source-menu.tsx', 'components/spaces.tsx'];
  for (const tone of ['attention', 'warning', 'destructive', 'success']) {
    assert.deepEqual(holding(`${tone}-soft`), [], tone);
    // A dot may be painted, never something that holds a text.
    assert.deepEqual(
      holding(`bg-${tone}`).filter((file) => !dots.includes(file)),
      [],
      tone,
    );
  }
});

test('in CI a browser test that failed is played again alone, keeps its trace and stays red', async () => {
  const read = async (ci) => {
    const { CI } = process.env;
    if (ci) process.env.CI = 'true';
    else delete process.env.CI;
    const { default: config } = await import(`../playwright.config.ts?ci=${ci}`);
    if (CI === undefined) delete process.env.CI;
    else process.env.CI = CI;
    const { forbidOnly, retries, retryStrategy, failOnFlakyTests, maxFailures, reporter, use } = config;
    return { forbidOnly, retries, retryStrategy, failOnFlakyTests, maxFailures, reporter, trace: use.trace };
  };
  assert.deepEqual(await read(true), {
    forbidOnly: true,
    retries: 1,
    retryStrategy: 'isolated',
    failOnFlakyTests: true,
    maxFailures: 30,
    reporter: [['dot'], ['github']],
    trace: { mode: 'retain-on-failure-and-retries', screenshots: false },
  });
  const { retries, trace } = await read(false);
  assert.deepEqual({ retries, trace }, { retries: 0, trace: 'off' });
});
