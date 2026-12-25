import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./install-nextest.sh', import.meta.url));

// Neither the network nor a real release is used: `curl` writes an archive and `shasum` gives a verdict.
function install(t, { system = 'Linux', machine = 'x86_64', pinned = true } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'install-nextest-'));
  t.after(() => rmSync(home, { recursive: true }));
  const bin = join(home, 'fakes');
  mkdirSync(bin);
  writeFileSync(join(home, 'cargo-nextest'), 'the pinned program');
  const fakes = {
    uname: `[ "$1" = -s ] && echo ${system} || echo ${machine}`,
    curl: `while [ "$1" != -o ]; do shift; done\necho "$3" > "${home}/address"\ntar -czf "$2" -C "${home}" cargo-nextest`,
    shasum: `cat > "${home}/digest"\n${pinned ? 'exit 0' : 'exit 1'}`,
  };
  for (const [name, body] of Object.entries(fakes)) {
    writeFileSync(join(bin, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  }
  const result = spawnSync('/bin/sh', [script], { env: { PATH: `${bin}:/usr/bin:/bin`, HOME: home }, encoding: 'utf8' });
  const read = name => (existsSync(join(home, name)) ? readFileSync(join(home, name), 'utf8') : null);
  return { ...result, installed: read('.cargo/bin/cargo-nextest'), address: read('address'), digest: read('digest') };
}

for (const [system, machine, build] of [
  ['Linux', 'x86_64', 'x86_64-unknown-linux-gnu'],
  ['Linux', 'aarch64', 'aarch64-unknown-linux-gnu'],
  ['Darwin', 'arm64', 'universal-apple-darwin'],
]) {
  test(`on ${system} ${machine} it installs the pinned build next to cargo`, t => {
    const { status, installed, address, digest } = install(t, { system, machine });
    assert.equal(status, 0);
    assert.equal(installed, 'the pinned program');
    assert.match(address, new RegExp(`^https://github\\.com/nextest-rs/nextest/releases/download/cargo-nextest-[\\d.]+/cargo-nextest-[\\d.]+-${build}\\.tar\\.gz\n$`));
    assert.match(digest, /^[0-9a-f]{64} {2}\S+\/nextest\.tar\.gz\n$/);
  });
}

test('another download than the pinned one is refused and not installed', t => {
  const { status, stderr, installed } = install(t, { pinned: false });
  assert.equal(status, 1);
  assert.equal(installed, null);
  assert.match(stderr, /not the pinned cargo-nextest .* Nothing was installed/);
});

test('a system without a pinned build is refused before any download', t => {
  const { status, stderr, address, installed } = install(t, { machine: 'riscv64' });
  assert.deepEqual([status, address, installed], [1, null, null]);
  assert.match(stderr, /no pinned build for Linux riscv64.*https:\/\/nexte\.st/);
});
