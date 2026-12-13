import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

// Runs after the build: it reads what ships.
const read = (path) => readFileSync(new URL('../' + path, import.meta.url), 'utf8').trim();

for (const [name, source] of [
  ['shadcn/ui', 'src/components/ui/LICENSE'],
  ['tailwindcss', 'node_modules/tailwindcss/LICENSE'],
])
  test(`the bundle carries the whole ${name} notice`, () => {
    const notice = read(source);
    assert.match(notice, /Copyright \(c\)/);
    assert.match(notice, /Permission is hereby granted/);
    const section = read('dist/licenses.md')
      .split(/^## /m)
      .find((part) => part.startsWith(name));
    assert.ok(section?.includes(notice));
  });
