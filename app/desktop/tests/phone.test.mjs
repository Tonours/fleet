import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { pairWith, vibrate } from '../src/phone.ts';

function withWindow(value, run) {
  const had = 'window' in globalThis;
  const previous = globalThis.window;
  if (value === undefined) delete globalThis.window;
  else globalThis.window = value;
  return Promise.resolve()
    .then(run)
    .finally(() => {
      pairWith(undefined);
      if (had) globalThis.window = previous;
      else delete globalThis.window;
    });
}

test('vibrate stays quiet on a computer and in a browser without Tauri', async () => {
  const calls = [];
  await withWindow({ __TAURI_INTERNALS__: { invoke: async (...call) => void calls.push(call) } }, () => {
    pairWith(undefined);
    vibrate('long_press');
    vibrate('confirm');
  });
  assert.deepEqual(calls, []);

  await withWindow({}, () => {
    pairWith('atelier');
    vibrate('long_press');
    vibrate('confirm');
  });
  assert.deepEqual(calls, []);
});

test('vibrate invokes phone_vibrate on a paired phone and swallows an older app refusal', async () => {
  const calls = [];
  const unhandled = [];
  const onUnhandled = (reason) => unhandled.push(reason);
  process.on('unhandledRejection', onUnhandled);
  try {
    await withWindow(
      {
        __TAURI_INTERNALS__: {
          invoke: async (name, args) => {
            calls.push([name, args]);
          },
        },
      },
      async () => {
        pairWith('atelier');
        vibrate('long_press');
        vibrate('confirm');
        await new Promise((done) => setTimeout(done, 0));
      },
    );
    assert.deepEqual(calls, [
      ['phone_vibrate', { kind: 'long_press' }],
      ['phone_vibrate', { kind: 'confirm' }],
    ]);

    await withWindow(
      {
        __TAURI_INTERNALS__: {
          invoke: () => Promise.reject(new Error('Command phone_vibrate not found')),
        },
      },
      async () => {
        pairWith('atelier');
        vibrate('confirm');
        await new Promise((done) => setTimeout(done, 0));
      },
    );
    assert.deepEqual(unhandled, []);
  } finally {
    process.off('unhandledRejection', onUnhandled);
  }
});

test('ShellPlugin uses only LONG_PRESS and CONFIRM without flags or Android vibrate permission', () => {
  const root = new URL('../src-tauri/', import.meta.url);
  const plugin = readFileSync(new URL('gen/android/app/src/main/java/com/tonours/fleet/desktop/ShellPlugin.kt', root), 'utf8');
  assert.match(plugin, /fun vibrate\(/);
  assert.match(plugin, /HapticFeedbackConstants\.LONG_PRESS/);
  assert.match(plugin, /HapticFeedbackConstants\.CONFIRM/);
  assert.match(plugin, /performHapticFeedback\(\s*\w+\s*\)/);
  assert.doesNotMatch(plugin, /FLAG_IGNORE_/);
  const manifest = readFileSync(new URL('gen/android/app/src/main/AndroidManifest.xml', root), 'utf8');
  assert.doesNotMatch(manifest, /android\.permission\.VIBRATE/);
});

test('android.yml also runs when keyboard.ts or place.ts changes', () => {
  const workflow = readFileSync(new URL('../../../.github/workflows/android.yml', import.meta.url), 'utf8');
  assert.match(workflow, /^\s+- app\/desktop\/src\/keyboard\.ts$/m);
  assert.match(workflow, /^\s+- app\/desktop\/src\/place\.ts$/m);
});
