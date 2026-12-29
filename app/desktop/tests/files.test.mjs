import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { test } from 'node:test';

test('no two modules have the same name on a disk that ignores the case', () => {
  const files = readdirSync(new URL('../src/', import.meta.url), { recursive: true }).filter((file) => /\.tsx?$/.test(file));
  const names = files.map((file) => file.replace(/(\.d)?\.tsx?$/, '').toLowerCase());
  assert.deepEqual(files.filter((_, i) => names.indexOf(names[i]) !== i), []);
});
