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

test('G2 · the warm surface is named by the tokens and the feed alone', () => {
  const named = holding('attention-soft');
  assert.ok(named.includes('style.css'));
  assert.deepEqual(
    named.filter((file) => !['Feed.tsx', 'style.css'].includes(file)),
    [],
  );
});
