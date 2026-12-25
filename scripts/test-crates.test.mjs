import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { groups, modules, rooted, sharedHelpers, testFiles, writeGroups } from './test-crates.mjs';

const script = fileURLToPath(new URL('./test-crates.mjs', import.meta.url));
const root = fileURLToPath(new URL('..', import.meta.url));

/** A workspace with one crate named fleet and the given files under it. */
function project(t, files, manifest = '') {
  const folder = mkdtempSync(join(tmpdir(), 'test-crates-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const all = {
    'Cargo.toml': '[workspace]\nmembers = ["crates/fleet"]\nresolver = "3"\n',
    'Cargo.lock': 'version = 4\n\n[[package]]\nname = "fleet"\nversion = "0.0.0"\n',
    'crates/fleet/Cargo.toml': `[package]\nname = "fleet"\nversion = "0.0.0"\nedition = "2024"\n${manifest}`,
    'crates/fleet/src/lib.rs': '',
    ...Object.fromEntries(Object.entries(files).map(([name, text]) => [`crates/fleet/${name}`, text])),
  };
  for (const [name, text] of Object.entries(all)) {
    mkdirSync(dirname(join(folder, name)), { recursive: true });
    writeFileSync(join(folder, name), text);
  }
  return folder;
}
const grouped = folder => readdirSync(join(folder, 'crates/fleet/tests')).filter(file => /^suite_\d+\.rs$/.test(file))
  .flatMap(file => [...readFileSync(join(folder, 'crates/fleet/tests', file), 'utf8').matchAll(/^#\[path = "\.\.\/suite\/(.+)\.rs"\]\nmod r#(.+);$/gm)])
  .map(([, file, name]) => (assert.equal(file, name), name)).toSorted();

test('the groups hold every test file of the repository exactly once', () => {
  const sizes = testFiles(root).map((name, index) => ({ name, bytes: index }));
  for (const count of [1, 3, 4]) assert.deepEqual(groups(sizes, count).flat().toSorted(), sizes.map(({ name }) => name));
});

test('a new test file joins a group without being declared, and a second run starts again', t => {
  const folder = project(t, { 'tests/common/mod.rs': 'pub fn help() {}\n', 'tests/old.rs': 'mod common;\n// git describe --exact-match\n', 'tests/brand_new.rs': 'mod common;\n' });
  assert.deepEqual(writeGroups(folder, 1), ['suite_1']);
  assert.deepEqual(grouped(folder), ['brand_new', 'old']);
  assert.deepEqual(writeGroups(folder, 2), ['suite_1', 'suite_2']);
  assert.deepEqual(grouped(folder), ['brand_new', 'old']);
});

test('nothing is deleted that the script did not write', t => {
  for (const [file, message] of [['tests/suite_1.rs', /suite_1\.rs has the name of a file that this script writes/], ['suite/notes.md', /suite is not a folder that this script wrote/]]) {
    const folder = project(t, { 'tests/common/mod.rs': '', 'tests/one.rs': 'mod common;\n', [file]: '// mine\n' });
    assert.throws(() => writeGroups(folder, 1), message);
    assert.equal(readFileSync(join(folder, 'crates/fleet', file), 'utf8'), '// mine\n');
  }
});

test('the grouped tests compile, share one copy of the helpers and keep what each of them means alone', t => {
  const load = (...files) => ['mod common;', '#[cfg(any())]', '#[path = "common/never.rs"]', 'mod never;', ...files.map(([file, name = file]) => `#[path = "common/${file}.rs"]\npub(crate) mod ${name};`), ''].join('\n');
  const own = (value, checks) => `pub fn local() -> usize { ${value} }\n#[test]\nfn works() { ${checks.map(([left, right]) => `assert_eq!(${left}, ${right});`).join(' ')} }\n`;
  const folder = project(t, {
    'tests/common/mod.rs': 'pub mod again;\nuse std::sync::atomic::{AtomicUsize, Ordering};\nstatic CALLS: AtomicUsize = AtomicUsize::new(0);\npub fn calls() -> usize { CALLS.fetch_add(1, Ordering::SeqCst) + 1 }\n',
    'tests/common/again.rs': readFileSync(join(root, 'crates/fleet/tests/common/again.rs'), 'utf8'),
    'tests/common/extra.rs': 'pub fn extra() -> usize { crate::common::calls(); crate::r#match::seven() }\n',
    'tests/common/seven.rs': 'pub fn seven() -> usize { 7 }\n',
    // These need the root of their test, or share a module name with another file.
    'tests/common/needs.rs': '#[path = "deep.rs"]\nmod deep;\nuse crate::{local as mine};\npub fn needs() -> usize { mine() + super::local() + deep::deep() }\n',
    'tests/common/deep.rs': 'pub fn deep() -> usize { super::super::local() }\n',
    'tests/common/other.rs': 'pub fn seven() -> usize { 70 }\n',
    // The tests load this one under a condition that never holds.
    'tests/common/never.rs': 'compile_error!("a group loads it always");\n',
    // `extra` is shared, and `inner` gives its own copy another `super`.
    'tests/common/above.rs': 'pub fn above() -> usize { super::common::calls(); 1 }\n',
    'tests/one.rs': `${load(['extra'], ['seven', 'r#match'], ['needs'], ['above'])}macro_rules! mine { () => { $crate::local() }; }\n${own(1, [['extra::extra()', 7], ['needs::needs()', 3], ['mine!()', 1], ['above::above()', 1]])}`,
    'tests/two.rs': `${load(['extra'], ['seven', 'r#match'], ['needs'], ['above'])}#[path = "two/inner.rs"]\nmod inner;\n${own(2, [['extra::extra()', 7], ['needs::needs()', 6], ['inner::two()', 2], ['above::above()', 1], ['inner::above::above()', 1]])}`,
    'tests/two/inner.rs': '#[path = "../common/above.rs"]\npub mod above;\nmod helpers { pub fn calls() {} }\nuse helpers as common;\npub fn two() -> usize { crate::local() }\n',
    'tests/four.rs': `${load(['other', 'seven'])}#[test]\nfn works() { assert_eq!(seven::seven(), 70); }\n`,
    'tests/five.rs': `${load(['other', 'seven'], ['needs', 'three'])}${own(5, [['seven::seven()', 70], ['three::needs()', 15]])}`,
    'tests/three.rs': 'mod common;\n#[test]\nfn both_other_tests_count_here() { while common::calls() < 3 { std::thread::yield_now(); } }\n',
    'tests/type.rs': `${load(['seven'])}pub fn local() -> usize { 7 }\n#[test]\nfn has_the_name_of_a_keyword() {\n  assert_eq!(crate::local(), seven::seven());\n  assert_eq!(Some(common::again::only(module_path!(), "has_the_name_of_a_keyword")[1].as_str()), std::thread::current().name());\n}\n`,
  });
  assert.deepEqual(writeGroups(folder, 1), ['suite_1']);
  const result = spawnSync('cargo', ['test', '--offline', '--test', 'suite_1', '--', '--test-threads=6'], { cwd: folder, encoding: 'utf8', timeout: 60_000 });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /test one::works \.\.\. ok/);
  assert.match(result.stdout, /test result: ok\. 6 passed/);
});

test('crate:: means the test, in macros too, except in strings and in comments', () => {
  const same = ['"crate::a"', 'r#"say "crate::a""#', 'cr#"say "crate::a""#', '// crate::a', '/* crate::a */', 'pub(crate) fn a()', 'super::a'];
  for (const text of same) assert.equal(rooted(text, 'one'), text);
  assert.equal(rooted('$crate::a', 'one'), '$crate::r#one::a');
  assert.equal(rooted('crate::r#type::a', 'one'), 'crate::r#one::r#type::a');
  assert.equal(rooted(`'"'; use crate::{a}; "\\"crate::a"; crate::b()`, 'one'), `'"'; use crate::r#one::{a}; "\\"crate::a"; crate::r#one::b()`);
  assert.equal(rooted('#[path = "a.rs"]\npub(crate) mod a;\n// #[path = "a.rs"] mod a;', 'one', path => `b/${path}`), '#[path = "b/a.rs"]\npub(crate) mod a;\n// #[path = "a.rs"] mod a;');
  assert.equal(rooted('#[doc = "a.rs"]\n#[path = "a.rs"]\nmod a;', 'one', path => `b/${path}`), '#[doc = "a.rs"]\n#[path = "b/a.rs"]\nmod a;');
});

test('a group shares a helper under the name that most tests give it, unless it may need the root of a test', () => {
  const load = (file, name = file) => `mod common;\n#[path = "common/${file}.rs"]\nmod ${name};\n`;
  const shared = (helpers, tests) => {
    const files = Object.fromEntries([...Object.entries(helpers).map(([name, text]) => [`common/${name}.rs`, text]), ...Object.entries(tests).map(([name, text]) => [`${name}.rs`, text])]);
    const { 'common/mod.rs': common, ...others } = Object.fromEntries(sharedHelpers(Object.keys(tests), file => files[file]));
    assert.equal(common, 'common');
    return others;
  };
  assert.deepEqual(shared({ hc: '', rare: '' }, { one: load('hc'), two: load('hc') + load('rare'), three: load('hc', 'other') }), { 'common/hc.rs': 'hc' });
  const pair = (...files) => ({ one: files.map(file => load(file)).join(''), two: files.map(file => load(file)).join('') });
  const all = { 'common/a.rs': 'a', 'common/b.rs': 'b', 'common/c.rs': 'c' };
  assert.deepEqual(shared({ a: 'use crate::common::x;', b: 'use crate::a::x; use super::common::y; // crate::local', c: '#[path = "d.rs"]\nmod d;', d: 'use super::own; use super::super::b::x;' }, pair('a', 'b', 'c')), all);
  for (const local of ['crate::local()', 'super::local()', 'use crate::{common, local};', 'use super::*;']) {
    assert.deepEqual(shared({ a: '', b: local, c: 'crate::b::x()' }, pair('a', 'b', 'c')), { 'common/a.rs': 'a' }, local);
  }
  assert.deepEqual(shared({ c: '#[path = "d.rs"]\nmod d;', d: 'super::super::local()' }, pair('c')), {});
  // Two files under one name: the one that more tests load is shared, but not with a helper whose tests mean the other. `d` is a test too.
  const twice = { one: load('b', 'x') + load('a'), two: load('b', 'x') + load('a'), d: load('c', 'x') + load('d'), e: load('c', 'x') + load('d'), f: load('c', 'x') };
  assert.deepEqual(shared({ a: 'crate::x::y()', b: '', c: '', d: '' }, twice), { 'common/c.rs': 'x' });
  for (const own of ['#[path = "common/a.rs"]\nmod common;\n', 'mod common { pub fn x() {} }\n']) {
    const ownCommon = own + load('b').replace('mod common;\n', '');
    assert.deepEqual(shared({ a: '', b: 'crate::common::x()' }, { one: ownCommon, two: ownCommon }), {});
  }
  // A helper that some system does without.
  const linux = '#[cfg(target_os = "linux")]\n';
  for (const attributes of [linux, `${linux}/// Its files.\n`, `${linux}#[allow(dead_code)]\n`]) {
    const test = load('b') + load('c') + attributes + load('a').replace('mod common;\n', '');
    assert.deepEqual(shared({ a: '', b: 'super::a::x()', c: '' }, { one: test, two: test }), { 'common/c.rs': 'c' }, attributes);
  }
  const alone = '//! Linux.\n#![cfg(target_os = "linux")]\n';
  assert.deepEqual(shared({ a: '', b: '' }, { one: alone + load('a'), two: alone + load('a') + load('b'), three: load('b') }), {});
  assert.deepEqual(shared({ a: alone }, pair('a')), {});
  // One test of Linux does not take a helper from those that load it everywhere.
  assert.deepEqual(shared({ a: '', b: 'super::a::x()', c: '' }, { ...pair('a', 'b', 'c'), three: alone + load('a') + load('b') + linux + load('c').replace('mod common;\n', '') }), all);
  // `x` is another file there on Linux.
  const system = `${linux}${load('c', 'x').replace('mod common;\n', '')}#[cfg(not(target_os = "linux"))]\n${load('b', 'x').replace('mod common;\n', '')}`;
  assert.deepEqual(shared({ a: 'super::x::y()', b: '', c: '' }, { one: load('a') + load('b', 'x'), two: load('a') + load('b', 'x'), three: load('a') + system }), { 'common/b.rs': 'x' });
});

test('the module of a file has to say its path, inside tests/, and nothing is written elsewhere', t => {
  const path = '#[path = "inner/mod.rs"]\n';
  assert.deepEqual(modules('one.rs', `mod common;\n${path}pub(crate) mod inner;\n// mod a;\nlet text = "\nmod b;";\n`), [{ loaded: 'common/mod.rs', module: 'common', always: true }, { loaded: 'inner/mod.rs', module: 'inner', always: true }]);
  assert.deepEqual(modules('two/inner.rs', '#[path = "../common/a.rs"] mod a;'), [{ loaded: 'common/a.rs', module: 'a', always: true }]);
  for (const text of ['mod inner;', 'pub mod r#inner;', `${path}#[allow(dead_code)]\nmod inner;`, 'mod outer {\n    mod inner;\n}', '#[path = "../src/inner.rs"]\nmod inner;']) {
    assert.throws(() => modules('one.rs', text), /one\.rs declares mod inner without the path of a file of tests\//);
  }
  assert.throws(() => modules('inner/mod.rs', 'mod common;'), /inner\/mod\.rs declares mod common without the path/);
  for (const text of ['mod deep;\n', '#[path = "../../src/lib.rs"]\nmod deep;\n']) {
    const folder = project(t, { 'src/lib.rs': '// crate::source\nuse crate as own;\n', 'tests/common/mod.rs': '', 'tests/one.rs': `${path}mod inner;\n`, 'tests/inner/mod.rs': text });
    assert.throws(() => writeGroups(folder, 1), /inner\/mod\.rs declares mod deep without the path of a file of tests\//);
    assert.equal(readFileSync(join(folder, 'crates/fleet/src/lib.rs'), 'utf8'), '// crate::source\nuse crate as own;\n');
  }
});

test('a test that starts its own binary with --exact is refused, since a group would pass without running it', t => {
  for (const [file, others] of [['fence.rs', {}], ['fence/mod.rs', { 'tests/other.rs': '#[path = "fence/mod.rs"]\nmod fence;\n' }]]) {
    const folder = project(t, { 'tests/common/mod.rs': '', ...others, [`tests/${file}`]: 'fn again() { let _ = (module_path!(), "exec $0 --exact child"); }\n' });
    assert.throws(() => writeGroups(folder, 1), new RegExp(`${file} says --exact`));
  }
});

test('a target that no group could hold is refused', t => {
  for (const path of ['elsewhere/declared.rs', '../other/tests/declared.rs']) {
    const elsewhere = project(t, { [path]: '' }, `[[test]]\nname = "declared"\npath = "${path}"\n`);
    assert.throws(() => testFiles(elsewhere), /declared is not a file of crates\/fleet\/tests/);
  }
  const gated = project(t, { 'tests/wanted.rs': '' }, '[features]\ndefault = ["on"]\non = []\n[[test]]\nname = "wanted"\nrequired-features = ["on"]\n');
  assert.throws(() => testFiles(gated), /wanted has required-features/);
  for (const name of ['two-words', '1st', 'self', 'Self', '_', 'common']) {
    const folder = project(t, { [`tests/${name}.rs`]: '' });
    assert.throws(() => testFiles(folder), new RegExp(`Error: ${name} cannot name the module`));
  }
});

for (const args of [[], ['0'], ['1.5'], ['four']]) {
  test(`refuses ${args.join(' ') || 'no argument'}`, () => {
    const result = spawnSync(process.execPath, [script, ...args], { encoding: 'utf8' });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, '');
    assert.match(result.stderr, /node scripts\/test-crates\.mjs 4/);
  });
}
