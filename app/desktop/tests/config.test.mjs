import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';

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
