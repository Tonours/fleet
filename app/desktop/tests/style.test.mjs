import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';
import { transform } from 'lightningcss';

const watches = (part) => part.kind === 'has' || !!part.selectors?.some((one) => one.some(watches));
const subject = (selector) => selector.slice(selector.findLastIndex(({ type }) => type === 'combinator') + 1);
/** A browser finds an attribute by its name, whatever its value: these are on most of the page. */
const shared = ['div', 'data-part'];
const names = (part) =>
  (['type', 'id', 'class', 'attribute'].includes(part.type) && !shared.includes(part.name)) ||
  (['is', 'where'].includes(part.kind) && part.selectors.every((one) => subject(one).some(names)));

const vague = (selector) => {
  const last = subject(selector);
  if (last.some(names)) return false;
  return selector.slice(0, -last.length).some(watches) || last.some(({ kind, selectors }) => ['is', 'where'].includes(kind) && selectors.some(vague));
};

/** The rules where a `:has()` changes another element, and which could mean any. */
const unnamed = (css) =>
  transform({
    filename: 'style.css',
    code: Buffer.from(css),
    minify: true,
    visitor: { Rule: { style: ({ value }) => (value.selectors.some(vague) ? undefined : []) } },
  })
    .code.toString()
    .match(/[^{}]*:has\([^{]*\{[^}]*\}/g) ?? [];

// Runs after the build: it reads what ships, with the classes of the components.
// A browser that cannot tell which element such a rule changes computes the style of the whole page again on each key.
test('what a :has() changes has a name of its own', () => {
  const bad = [
    '.a:has(b)>:first-child{top:0}',
    '.a:not(:has(b)) *{left:0}',
    '.a:has(b)>:is(.c,:last-child){right:0}',
    '.a:has(b) [data-part=c]{margin:0}',
    '.a:has(b)>div{padding:0}',
    ':is(.a:has(b)>*){width:0}',
    ':where(.a:has(b)>:not(:last-child)){height:0}',
  ];
  const good = '.a:has(b)>.c,.a:has(b)>:is(.c,p),.a>:has(b),.a>:first-child{bottom:0}';
  assert.deepEqual(unnamed(bad.join('') + good), bad);
  const assets = new URL('../dist/assets/', import.meta.url);
  const sheets = readdirSync(assets).filter((name) => name.endsWith('.css'));
  assert.ok(sheets.length);
  for (const name of sheets) assert.deepEqual(unnamed(readFileSync(new URL(name, assets))), []);
});
