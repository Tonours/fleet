import { createConnection } from 'node:net';
import { createInterface } from 'node:readline';
import { readFileSync } from 'node:fs';
import { DatabaseSync } from 'node:sqlite';
// macOS integration check: start only throwaway daemons with no configured projects.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { setTimeout as sleep } from 'node:timers/promises';

const daemon = '../../target/debug/fleet-daemon';
const probe = 'src-tauri/target/debug/probe';
assert.equal(process.platform, 'darwin', 'Run on the macOS daemon host');
assert.ok(existsSync(daemon) && existsSync(probe), 'Build fleet-daemon and probe first');
const home = mkdtempSync('/tmp/fleet-l0-');
const config = home + '/config';
const data = home + '/data';
const env = { HOME: home, PATH: '/usr/bin:/bin', FLEET_CONFIG_DIR: config, FLEET_DATA_DIR: data };
mkdirSync(config);
mkdirSync(config + '/agents');
writeFileSync(config + '/agents/chief-of-staff.md', '---\nharness: { kind: claude, model: test-model }\n---\nAnswer briefly.\n');
const former = { id: 'removed', provider: 'pi/demo', model: 'old', fingerprint: 'v1:' + 'a'.repeat(64) };
const github = home + '/test-gh';
const pull = {
  viewer: { login: 'owner' },
  repository: {
    nameWithOwner: 'demo/api',
    visibility: 'PRIVATE',
    pullRequest: {
      number: 7,
      headRefOid: 'a'.repeat(40),
      baseRefOid: 'b'.repeat(40),
      headRefName: 'topic',
      state: 'OPEN',
      body: 'Draft',
      headRepository: { nameWithOwner: 'demo/api' },
      author: { login: 'owner' },
    },
  },
};
writeFileSync(
  github,
  `#!/bin/sh
[ "$1 $2" = "api graphql" ] || exit 1
cat >/dev/null
printf '%s\n' '${JSON.stringify({ data: pull })}'
`,
  { mode: 0o700 },
);
const model = home + '/test-chief';
writeFileSync(
  model,
  `#!/bin/sh
cat >/dev/null
echo launch >>"${home}/calls"
echo '{"type":"system","subtype":"init","session_id":"fake","model":"fake"}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Réponse simulée"}'
`,
  { mode: 0o700 },
);
writeFileSync(
  config + '/fleet.toml',
  `timezone = "Europe/Paris"
[binaries]
gh = ${JSON.stringify(github)}
node = ${JSON.stringify(process.execPath)}
herdr = "/usr/bin/false"
claude = ${JSON.stringify(model)}
`,
);

function read() {
  const result = spawnSync(probe, ['local'], { env, encoding: 'utf8', timeout: 30000 });
  if (result.error) throw result.error;
  return result;
}

// Only the two input rows are fixtures. Exercise registration, projection,
// commit, replay and crash recovery over the installed socket protocol.
async function decisions(rpc, epoch, replay) {
  const operation = 'r07';
  if (replay) {
    const receipt = await rpc('desktop-decision', { epoch, operation });
    assert.equal(receipt.state, 'committed');
    assert.equal(receipt.recipients.length, 1);
    console.log('R08 committed receipt recovered after restart');
    return;
  }
  const members = [];
  for (const id of ['one', 'two']) {
    const row = await rpc('escalate', { id, text: id, recommend: 'a' });
    assert.match(row.grouping, /fleet question --group/);
    members.push({ id, seen: row.seen, mode: 'single' });
  }
  const { id } = await rpc('group-questions', { request: 'test', title: 'Export', members });
  const snapshot = await rpc('desktop-snapshot');
  const legacy = await rpc('board');
  assert.equal(legacy.needsYou.questions.more, 1);
  assert.equal(snapshot.needsYou.questions.items.filter((row) => row.id === id).length, 1);
  assert.equal(snapshot.needsYou.questions.items.length, 100);
  assert.equal(snapshot.needsYou.questions.more, 0);
  assert.equal(snapshot.desktop.hidden, 0);
  const detail = await rpc('desktop-decision', { epoch, id });
  assert.equal(detail.state, 'open');
  const answers = members.map(({ id }) => ({ id, keys: ['a'] }));
  const submit = { epoch, id, operation, revision: detail.revision, answers };
  const receipt = await rpc('desktop-answer', submit);
  assert.equal(receipt.state, 'committed');
  assert.equal(receipt.recipients.length, 1);
  assert.equal((await rpc('desktop-answer', submit)).committed, receipt.committed);
  console.log('R07 two questions, one decision and one recipient');
}

const fleet = '../../target/debug/fleet';

// Recovery uses only CLI calls while the window is closed.
function recoverIndividually() {
  const cli = (...args) => spawnSync(fleet, args, { env, encoding: 'utf8', timeout: 30000 });
  const run = (...args) => {
    const result = cli(...args);
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim();
  };
  assert.equal(JSON.parse(run('context', '--question', 'one')).question.status, 'answered');
  const members = ['legacy1', 'legacy2'].map((id) => {
    run('escalate', id, '--text', id, '--recommend', 'a');
    const { question } = JSON.parse(run('context', '--question', id));
    assert.ok(question.seen);
    return { id, seen: question.seen, mode: 'multiple', min: 1, max: 2 };
  });
  const group = JSON.stringify({ request: 'rollback', title: 'Export', members });
  const register = () => JSON.parse(run('question', '--group', group));
  assert.equal(register().state, 'open');
  const partial = cli('answer-question', 'legacy1', '--key', 'b');
  assert.notEqual(partial.status, 0);
  assert.match(partial.stderr, /fleet escalate/);
  run('escalate', 'legacy1', '--text', 'First individual choice', '--recommend', 'a');
  assert.equal(register().state, 'closed');
  for (const { id } of members) {
    run('answer-question', id, '--text', 'A and B');
    assert.equal(JSON.parse(run('context', '--question', id)).question.status, 'answered');
  }
  assert.equal(readFileSync(home + '/calls', 'utf8'), 'launch\n');
  console.log('R16 CLI recovery after closing Desktop, no repeated dispatch');
}

async function exchange(restarted) {
  const socket = createConnection(data + '/fleet.sock');
  socket.setTimeout(30000, () => socket.destroy(new Error('timeout')));
  const lines = createInterface({ input: socket })[Symbol.asyncIterator]();
  async function request(method, params = {}) {
    socket.write(JSON.stringify({ id: method, method, params }) + '\n');
    return JSON.parse((await lines.next()).value);
  }
  async function rpc(method, params) {
    const reply = await request(method, params);
    assert.equal(reply.ok, true, JSON.stringify(reply));
    return reply.result;
  }
  try {
    assert.equal((await rpc('hello')).methods['desktop-message'], 'owner-terminal');
    await rpc('status');
    const { desktop } = await rpc('desktop-snapshot');
    const { cursor } = desktop.feed;
    const { fingerprint } = desktop.messageCapability.profileIdentity;
    assert.match(fingerprint, /^v1:[a-f0-9]{64}$/);
    const profileIdentity = { id: '@default', provider: 'claude', model: 'test-model', fingerprint };
    const available = { version: 2, available: true, profileIdentity };
    assert.deepEqual(desktop.messageCapability, available);
    assert.equal(desktop.chiefActions, true);
    const { epoch } = cursor;
    for (const method of ['desktop-ticket', 'desktop-plan']) {
      assert.equal((await rpc('hello')).methods[method], 'owner-terminal');
      const res = await rpc(method, { action: 'list', epoch });
      assert.equal(res.state, 'unconfigured');
    }

    const manifest = (await rpc('hello')).methods;
    assert.equal(manifest['proof-report'], 'session');
    for (const name of ['desktop-proof', 'desktop-proof-file'])
      assert.equal(manifest[name], 'owner-terminal');
    const proof = { repo: 'demo/api', number: 7, epoch };
    assert.equal(manifest['desktop-review'], 'owner-terminal');
    const invitations = await rpc('desktop-review', { ...proof, action: 'detail' });
    assert.deepEqual(invitations.routes, []);
    assert.deepEqual(invitations.history, []);
    const detail = await rpc('desktop-proof', { ...proof, action: 'detail' });
    assert.equal(detail.state, 'ok');
    if (!restarted) {
      const images = ['before', 'after'].map((side) =>
        readFileSync(new URL('./results/' + side + '.png', import.meta.url)).toString('base64'),
      );
      const save = await rpc('desktop-proof', {
        ...proof,
        action: 'record',
        operation: 'r11',
        seen: detail.seen,
        head: detail.head,
        images,
        check: {
          scenario: 'export',
          kind: 'ui',
          title: 'Export',
          result: 'passed',
          base: detail.base,
          steps: 'Select',
          data: 'Fixture',
          before: 'Hidden',
          after: 'Disabled',
        },
      });
      assert.equal(save.state, 'recorded');
    } else {
      const receipt = await rpc('desktop-proof', { ...proof, action: 'operation', operation: 'r11' });
      assert.equal(receipt.state, 'recorded');
      const [item] = detail.current;
      const file = await rpc('desktop-proof-file', {
        ...proof,
        action: 'file',
        proof: item.id,
        side: 'before',
        offset: 0,
        digest: item.images[0].digest,
      });
      assert.equal(
        file.chunk,
        readFileSync(new URL('./results/before.png', import.meta.url)).toString('base64'),
      );
      console.log('R11 observation and capture recovered over socket');
    }

    if (restarted === 'replay') {
      await decisions(rpc, epoch, true);
      socket.destroy();
      recoverIndividually();
      return;
    }
    const page = await rpc('desktop-conversation', { epoch, open: { key: 'thread:t', thread: 't' } });
    assert.equal(page.available, true);
    assert.deepEqual(page.messageCapability, available);
    assert.deepEqual(page.profiles.find((p) => p.default).messageCapability, available);
    assert.equal(page.turns.length, 1);
    const fresh = { epoch, operation: 'unbound-turn', conversation: page.id, message: 'New', previous: page.turns[0].seq };
    for (const send of [fresh, { ...fresh, profile: profileIdentity.id, fingerprint: former.fingerprint }]) {
      const refusal = await request('desktop-message', send);
      assert.equal(refusal.ok, false);
      assert.equal(refusal.code, 'invalid');
    }
    assert.equal((await rpc('desktop-operation', { epoch, operation: fresh.operation })).turn, null);
    const operation = 'r05';
    const message = { epoch, operation, conversation: page.id, message: 'MCP ?', previous: 0 };
    if (!restarted) {
      const reading = await rpc('desktop-read', { cursor, space: 'feed', mark: false });
      assert.match(reading.summary, /1200/);
      await rpc('desktop-read', { cursor, space: 'feed', mark: true, from: reading.from });
      await rpc('desktop-watch', { epoch, change: { kind: 'start', conversation: page.id, thread: 't' } });
    } else {
      assert.equal(page.turns[0].reply, 'Réponse simulée');
      assert.equal(page.watches.length, 1);
      const reading = await rpc('desktop-read', { cursor, space: 'feed', mark: false });
      assert.equal(reading.summary, null);
      assert.equal(reading.archive.length, 1);
      await rpc('desktop-watch', { epoch, change: { kind: 'stop', conversation: page.id } });
      await decisions(rpc, epoch, false);
    }
    const original = (await rpc('desktop-operation', { epoch, operation })).turn;
    assert.equal(original.reply, 'Réponse simulée');
    assert.equal(original.state, 'answered');
    assert.equal(original.profileIdentity, null);
    for (const retry of [message, { ...message, profile: 'removed' }]) {
      assert.deepEqual((await rpc('desktop-message', retry)).turn, original);
    }
    const mismatch = await request('desktop-message', { ...message, message: 'Other' });
    assert.equal(mismatch.ok, false);
    assert.equal(mismatch.code, 'invalid');
    const bound = { epoch, operation: 'bound', conversation: 'global', message: 'Inspect', previous: 0, profile: former.id };
    const exact = { ...bound, fingerprint: former.fingerprint };
    const saved = (await rpc('desktop-message', exact)).turn;
    assert.deepEqual(saved.profileIdentity, former);
    assert.equal(saved.reply, 'Done');
    for (const changed of [bound, { ...bound, fingerprint }, { ...exact, profile: profileIdentity.id }]) {
      const rejected = await request('desktop-message', changed);
      assert.equal(rejected.ok, false);
      assert.equal(rejected.code, 'invalid');
    }
    assert.deepEqual((await rpc('desktop-operation', { epoch, operation: 'bound' })).turn, saved);
    const send = { ...fresh, operation: 'new-turn', conversation: 'global', previous: saved.seq, profile: profileIdentity.id, fingerprint };
    if (!restarted) {
      assert.equal(existsSync(home + '/calls'), false, 'invalid sends and old receipts must not launch');
      const started = (await rpc('desktop-message', send)).turn;
      assert.equal(started.state, 'pending');
      assert.deepEqual(started.profileIdentity, profileIdentity);
    }
    let turn = (await rpc('desktop-operation', { epoch, operation: send.operation })).turn;
    for (let attempt = 0; turn.state === 'pending' && attempt < 100; attempt++) {
      await sleep(100);
      turn = (await rpc('desktop-operation', { epoch, operation: send.operation })).turn;
    }
    assert.equal(turn.state, 'answered');
    assert.equal(turn.reply, 'Réponse simulée');
    assert.deepEqual((await rpc('desktop-message', send)).turn, turn);
    assert.equal(readFileSync(home + '/calls', 'utf8'), 'launch\n');
    console.log(
      restarted ? 'R05 history, read point and R06 watch survived restart' : 'R05 legacy receipt recovered, one new dispatch and no duplicate',
    );
  } finally {
    socket.destroy();
  }
}

async function cycle(populated = false, restarted = false) {
  const child = spawn(daemon, [], { env, stdio: ['ignore', 'ignore', 'inherit'] });
  const exit = once(child, 'exit');
  try {
    for (let attempt = 0; attempt < 100; attempt++) {
      assert.equal(child.exitCode, null, 'Test daemon stopped before responding');
      if (existsSync(data + '/fleet.sock')) {
        const response = read();
        if (response.status === 0) {
          console.log(response.stdout.trim());
          if (populated) assert.match(response.stdout, /desktop=1 events=50 missions=[1-9]\d* history=1/);
          if (populated) await exchange(restarted);
          return response.stdout.match(/at=(\S+)/)[1];
        }
        assert.match(response.stderr, /Offline/);
      }
      await sleep(100);
    }
    assert.fail('Timed out waiting for isolated daemon');
  } finally {
    child.kill('SIGTERM');
    const emergency = setTimeout(() => child.kill('SIGKILL'), 15000);
    const [code] = await exit;
    clearTimeout(emergency);
    assert.equal(code, 0);
  }
}

try {
  const before = await cycle();
  const stopped = read();
  assert.equal(stopped.status, 1);
  assert.match(stopped.stderr, /Offline/);
  console.log('Offline');
  const db = new DatabaseSync(data + '/fleet.sqlite');
  db.exec(`
    INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
      VALUES ('t','api','read','/tmp','read','sleeping','owner','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
    -- A v92 conversation whose original reply was committed before the client disconnected.
    INSERT INTO desktop_conversations (id,label,root,created) VALUES ('old-chat','read','t',1);
    INSERT INTO desktop_aliases (alias,conversation) VALUES ('thread:t','old-chat');
    INSERT INTO desktop_turns (operation,conversation,previous,message,recipient,sent,state,reply,finished)
      VALUES ('r05','old-chat',0,'MCP ?','chief-of-staff',1,'answered','Réponse simulée',2);
    INSERT INTO desktop_missions VALUES('proof','D-7','{"id":"proof","managed":true,"paused":false,"abandoned":false,"revision":0,"delivery":"observed"}','today');
    INSERT INTO mission_prs VALUES('proof','t','https://github.com/demo/api/pull/7',7,'OPEN');
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1200)
      INSERT INTO journal (at,kind,thread,subject,text) SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now'),'wake','t',i,'Ready' FROM n;
    INSERT INTO reviews (id,repo,number,head,url,title,state,seen_at,attempts,verdict)
      VALUES ('item','demo/api',7,'sha','url','title','reviewed','2026-01-01',3,'approve');
  `);
  db.prepare(`INSERT INTO desktop_turns (operation,conversation,previous,message,recipient,sent,state,reply,
    finished,profile_id,profile_provider,profile_model,profile_fingerprint,profile_epoch)
    SELECT 'bound','global',0,'Inspect','chief-of-staff',3,'answered','Done',4,?,?,?,?,epoch FROM journal_meta`)
    .run(former.id, former.provider, former.model, former.fingerprint);
  db.close();
  const after = await cycle(true);
  assert.ok(Date.parse(after) > Date.parse(before));
  const questions = new DatabaseSync(data + '/fleet.sqlite');
  // Already seen by the decider. Keep its automatic run out of the R05 dispatch count.
  const insert = questions.prepare(`INSERT INTO questions
    (id, from_thread, project, chain, digest, text, options, status, created_at, decider_at)
    VALUES (?, 't', 'api', 't', ?, ?, '[{"key":"a","label":"A"},{"key":"b","label":"B"}]', 'open', ?, CURRENT_TIMESTAMP)`);
  for (const id of ['one', 'two']) insert.run(id, id, id, new Date().toISOString());
  // Just over the raw board limit, exactly at the collapsed desktop limit.
  for (let i = 0; i < 99; i++) {
    const id = 'extra-' + i;
    insert.run(id, id, id, new Date().toISOString());
  }
  questions.exec("UPDATE questions SET escalated_at = created_at WHERE id LIKE 'extra-%'");
  await cycle(true, true);
  for (const id of ['legacy1', 'legacy2']) insert.run(id, id, id, new Date().toISOString());
  questions.close();
  await cycle(true, 'replay');
  const recovered = new DatabaseSync(data + '/fleet.sqlite', { readOnly: true });
  assert.equal(
    recovered.prepare("SELECT count(*) n FROM decision_receipts WHERE operation='r07'").get().n,
    1,
  );
  assert.equal(recovered.prepare("SELECT count(*) n FROM proof_operations WHERE operation='r11'").get().n, 1);
  recovered.close();
  console.log('Fresh snapshot after restart');
} finally {
  rmSync(home, { recursive: true, force: true });
}
