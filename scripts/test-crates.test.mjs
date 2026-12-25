import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { groups, owners, rooted, sharedHelpers, testFiles, writeGroups } from './test-crates.mjs';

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
const modules = folder => readdirSync(join(folder, 'crates/fleet/tests')).filter(file => /^suite_\d+\.rs$/.test(file))
  .flatMap(file => [...readFileSync(join(folder, 'crates/fleet/tests', file), 'utf8').matchAll(/^#\[path = "\.\.\/suite\/(.+)\.rs"\]\nmod r#(.+);$/gm)])
  .map(([, file, name]) => (assert.equal(file, name), name)).toSorted();

test('the groups hold every test file of the repository exactly once', () => {
  const sizes = testFiles(root).map((name, index) => ({ name, bytes: index }));
  for (const count of [1, 3, 4]) assert.deepEqual(groups(sizes, count).flat().toSorted(), sizes.map(({ name }) => name));
});

test('a new test file joins a group without being declared, and a second run starts again', t => {
  const folder = project(t, { 'tests/common/mod.rs': 'pub fn help() {}\n', 'tests/old.rs': 'mod common;\n// git describe --exact-match\n', 'tests/brand_new.rs': 'mod common;\n' });
  assert.deepEqual(writeGroups(folder, 1), ['suite_1']);
  assert.deepEqual(modules(folder), ['brand_new', 'old']);
  assert.deepEqual(writeGroups(folder, 2), ['suite_1', 'suite_2']);
  assert.deepEqual(modules(folder), ['brand_new', 'old']);
});

test('the grouped tests compile, share one copy of the helpers and keep the meaning of crate::', t => {
  const helper = '#[path = "common/extra.rs"]\nmod extra;\n#[path = "common/seven.rs"]\nmod seven;\n';
  const folder = project(t, {
    'tests/common/mod.rs': 'pub mod again;\nuse std::sync::atomic::{AtomicUsize, Ordering};\nstatic CALLS: AtomicUsize = AtomicUsize::new(0);\npub fn calls() -> usize { CALLS.fetch_add(1, Ordering::SeqCst) + 1 }\n',
    'tests/common/again.rs': readFileSync(join(root, 'crates/fleet/tests/common/again.rs'), 'utf8'),
    'tests/common/extra.rs': 'pub fn extra() -> usize { crate::common::calls(); crate::seven::seven() }\n',
    'tests/common/seven.rs': 'pub fn seven() -> usize { 7 }\n',
    'tests/common/rare.rs': 'pub fn rare() -> usize { crate::local() }\n',
    'tests/one.rs': `mod common;\n${helper}#[path = "common/rare.rs"]\nmod rare;\npub fn local() -> usize { 7 }\nmacro_rules! seven { () => { $crate::local() }; }\n#[test]\nfn works() { assert_eq!(extra::extra(), rare::rare()); assert_eq!(seven!(), 7); }\n`,
    'tests/two.rs': `mod common;\n${helper}#[path = "two/inner.rs"]\npub(crate) mod inner;\npub fn local() -> usize { 7 }\n#[test]\nfn works() { assert_eq!(inner::seven(), extra::extra()); }\n`,
    'tests/two/inner.rs': 'pub fn seven() -> usize { crate::local() }\n',
    'tests/three.rs': 'mod common;\n#[test]\nfn both_other_tests_count_here() { while common::calls() < 3 { std::thread::yield_now(); } }\n',
    'tests/type.rs': 'mod common;\npub fn local() -> usize { 7 }\n#[test]\nfn has_the_name_of_a_keyword() {\n  assert_eq!(crate::local(), 7);\n  assert_eq!(Some(common::again::only(module_path!(), "has_the_name_of_a_keyword")[1].as_str()), std::thread::current().name());\n}\n',
  });
  assert.deepEqual(writeGroups(folder, 1), ['suite_1']);
  const result = spawnSync('cargo', ['test', '--offline', '--test', 'suite_1', '--', '--test-threads=3'], { cwd: folder, encoding: 'utf8', timeout: 60_000 });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /test one::works \.\.\. ok/);
  assert.match(result.stdout, /test result: ok\. 4 passed/);
});

test('crate:: means the test file, in macros too, except in strings, in comments and before common', () => {
  const same = ['"crate::a"', 'r#"say "crate::a""#', 'cr#"say "crate::a""#', '// crate::a', '/* crate::a */', 'crate::common::a', '$crate::common::a', 'pub(crate) fn a()'];
  for (const text of same) assert.equal(rooted('one.rs', text, ['one']), text);
  assert.equal(rooted('one.rs', '$crate::a', ['one']), '$crate::r#one::a');
  assert.equal(rooted('one.rs', `'"'; use crate::{a}; "\\"crate::a"; crate::b()`, ['one']), `'"'; use crate::r#one::{a}; "\\"crate::a"; crate::r#one::b()`);
  assert.equal(rooted('common/a.rs', 'crate::b::c()', ['one', 'two'], ['b']), 'crate::b::c()');
  assert.throws(() => rooted('common/a.rs', 'crate::b()', ['one', 'two']), /common\/a\.rs is loaded by 2 test files, so its crate::b has no single meaning/);
});

test('a helper keeps the name that most tests give it, and one that a single test loads stays its own', () => {
  const load = (file, name) => `#[path = "common/${file}.rs"]\nmod ${name};\n`;
  assert.deepEqual(sharedHelpers([load('hc', 'hc'), load('hc', 'hc') + load('rare', 'rare'), load('hc', 'other')]), new Map([['hc', 'hc']]));
});

test('a module is followed through its #[path] and refused without one, since its crate:: would mean the group', () => {
  const path = '#[path = "inner/mod.rs"]\n';
  const files = { 'one.rs': `mod common;\n${path}pub(crate) mod inner;\n`, 'inner/mod.rs': '' };
  assert.deepEqual([...owners(['one'], file => files[file]).keys()], ['one.rs', 'inner/mod.rs']);
  for (const text of ['mod inner;', 'pub mod r#inner;', `${path}#[allow(dead_code)]\nmod inner;`, 'mod outer {\n    mod inner;\n}']) {
    assert.throws(() => owners(['one'], () => text), /one\.rs declares mod inner without its path/);
  }
  files['inner/mod.rs'] = 'mod common;';
  assert.throws(() => owners(['one'], file => files[file]), /inner\/mod\.rs declares mod common without its path/);
});

test('a test that starts its own binary with --exact is refused, since a group would pass without running it', t => {
  for (const [file, others] of [['fence.rs', {}], ['fence/mod.rs', { 'tests/other.rs': '#[path = "fence/mod.rs"]\nmod fence;\n' }]]) {
    const folder = project(t, { 'tests/common/mod.rs': '', ...others, [`tests/${file}`]: 'fn again() { let _ = (module_path!(), "exec $0 --exact child"); }\n' });
    assert.throws(() => writeGroups(folder, 1), new RegExp(`${file} says --exact`));
  }
});

test('a target that no group could hold is refused', t => {
  const elsewhere = project(t, { 'elsewhere/declared.rs': '' }, '[[test]]\nname = "declared"\npath = "elsewhere/declared.rs"\n');
  assert.throws(() => testFiles(elsewhere), /declared is not a file of tests\//);
  const gated = project(t, { 'tests/wanted.rs': '' }, '[features]\ndefault = ["on"]\non = []\n[[test]]\nname = "wanted"\nrequired-features = ["on"]\n');
  assert.throws(() => testFiles(gated), /wanted has required-features/);
  for (const name of ['two-words', '1st', 'self', 'Self', '_']) {
    const folder = project(t, { [`tests/${name}.rs`]: '' });
    assert.throws(() => testFiles(folder), new RegExp(`Error: ${name} cannot name the module`));
  }
});

test('two files that a group would give the same module, and a shared helper that needs the root of its test, are refused', t => {
  const load = (file, name) => `mod common;\n#[path = "common/${file}.rs"]\nmod ${name};\npub fn local() {}\n`;
  const pair = file => ({ [`tests/common/${file}.rs`]: '', [`tests/${file}1.rs`]: load(file, 'support'), [`tests/${file}2.rs`]: load(file, 'support') });
  for (const [others, message] of [
    [{ 'tests/support.rs': '' }, /common\/a\.rs and support\.rs would both be the module support/],
    [pair('b'), /common\/a\.rs and common\/b\.rs would both be the module support/],
    [{ 'tests/common/a.rs': 'pub fn a() { crate::local() }\n' }, /common\/a\.rs is loaded by 2 test files, so its crate::local has no single meaning/],
  ]) {
    const folder = project(t, { 'tests/common/mod.rs': '', ...pair('a'), ...others });
    assert.throws(() => writeGroups(folder, 1), message);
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
