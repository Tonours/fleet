import assert from 'node:assert/strict';
import { test } from 'node:test';
import { codeParts } from '../src/code.ts';

/** The words that show apart, each with its kind. */
const seen = (text, path = 'a.ts') => codeParts(text, path).flatMap(({ kind, text }) => (kind && kind !== 'sign' ? [`${kind} ${text}`] : []));

test('a line of code loses none of its signs', () => {
  for (const path of ['a.ts', 'a.rs', 'a.py', 'a.css', 'README.md'])
    for (const line of ['', '  ', "  return value.includes(';') ? `\"${value}\"` : value;", "l'arbre d'à côté", "it's", '/* open', '# x', "'"])
      assert.equal(codeParts(line, path).map(({ text }) => text).join(''), line, path + ' ' + line);
});

test('the words of the language, the texts and the types show apart', () => {
  assert.deepEqual(seen('export function toCsv(invoices: Invoice[]) {'), ['word export', 'word function', 'type Invoice']);
  assert.deepEqual(seen("  return value.includes(';') ? 12 : null;"), ['word return', "text ';'", 'type 12', 'type null']);
  assert.deepEqual(seen('let mut found: Vec<u8> = self.rows();', 'a.rs'), ['word let', 'word mut', 'type Vec', 'word self']);
  assert.deepEqual(seen('  --page: #ffffff;', 'a.css'), ['type #ffffff']);
});

test('what a comment says is one part', () => {
  assert.deepEqual(seen('const a = 1; // for the return'), ['word const', 'type 1', 'note // for the return']);
  assert.deepEqual(seen('  /** Returns the type of a line. */'), ['note /** Returns the type of a line. */']);
  assert.deepEqual(seen('   * for each of them'), ['note    * for each of them']);
  assert.deepEqual(seen('retries: 2 # if it fails', 'ci.yml'), ['type 2', 'note # if it fails']);
  assert.deepEqual(seen("const at = 'https://a.test/b';"), ['word const', "text 'https://a.test/b'"]);
});

test('a comment starts right after a sign, and only where the language has it', () => {
  assert.deepEqual(seen('const a = 1;// kept'), ['word const', 'type 1', 'note // kept']);
  assert.deepEqual(seen('run();/* once */again();'), ['note /* once */']);
  assert.deepEqual(seen('dist/* .', '.gitignore'), []);
  assert.deepEqual(seen('  * for each', 'ci.yml'), ['word for']);
  assert.deepEqual(codeParts('a // b', 'a.py').map(({ text }) => text), ['a ', '//', ' b']);
});

test('a text that stays open goes to the end of its line, as when Fleet cut it there', () => {
  assert.deepEqual(seen('const said = "{\\"for\\": 1, \\"'), ['word const', 'text "{\\"for\\": 1, \\"']);
  assert.deepEqual(seen('const said = "for\\'), ['word const', 'text "for\\']);
  assert.deepEqual(seen('const said = `for ${it}'), ['word const', 'text `for ${it}']);
  assert.deepEqual(seen("<p>it's 12</p>"), ['type 12'], 'an apostrophe opens nothing');
});

test('a quotation mark behind a backslash opens no text', () => {
  assert.deepEqual(seen("/\\'/.test('for')"), ["text 'for'"]);
  assert.deepEqual(seen('/\\"/.test("for")'), ['text "for"']);
  assert.deepEqual(codeParts('/\\d/', 'a.ts').map(({ kind, text }) => [kind, text]), [['sign', '/'], [undefined, '\\d'], ['sign', '/']]);
});

test('a lifetime does not open a text', () => {
  assert.deepEqual(seen("fn first<'a>(rows: &'a str) -> &'a str {", 'a.rs'), ['word fn']);
  assert.deepEqual(seen("if sign == '+' {", 'a.rs'), ['word if', "text '+'"]);
});

test('a sentence is no code', () => {
  assert.deepEqual(codeParts('It is for the return of 12 files', 'docs/desktop.md'), [{ text: 'It is for the return of 12 files' }]);
});
