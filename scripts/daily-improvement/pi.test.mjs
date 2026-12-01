import test from 'node:test';
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { readFileSync } from 'node:fs';
import { watch } from 'node:fs';
import { fork, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { assistantResult, invokePi, validateAnswer } from './pi.mjs';
import { action, executable, fixture, pack } from './test-helpers.mjs';
import { file } from './test-helpers.mjs';
import { evidenceEligible, hash, registerActions } from './state.mjs';

const message = () => ({ role: 'assistant', provider: 'zai', model: 'glm-5.3', stopReason: 'stop', content: [{ type: 'text', text: JSON.stringify({ version: 1, status: 'actions', actions: [action()] }) }], usage: { input: 10, output: 3 } });
test('closed judge schema rejects invented evidence, targets, extra fields and duplicate actions', () => {
  assert.equal(validateAnswer({ version: 1, status: 'actions', actions: [action()] }, pack).actions.length, 1);
  for (const bad of [action({ evidence: ['invented'] }), action({ target: 'docs/operations.md' }), action({ command: 'rm' }), action({ summary: ['', 'Users', 'private', 'file'].join('/') })]) assert.throws(() => validateAnswer({ version: 1, status: 'actions', actions: [bad] }, pack));
  assert.throws(() => validateAnswer({ version: 1, status: 'actions', actions: [action(), action()] }, pack));
  for (const value of [null, { version: 2, status: 'no_action', actions: [] }, { version: 1, status: 'invented', actions: [] }, { version: 1, status: 'no_action', actions: {} }, { version: 1, status: 'no_action', actions: [], extra: true }]) assert.throws(() => validateAnswer(value, pack));
  const categories = ['context_growth', 'repeated_reads', 'tool_failures', 'review_quality'];
  const evidence = categories.map((kind, i) => ({ id: 'e' + i, kind }));
  const actions = categories.map((category, i) => action({ category, evidence: ['e' + i] }));
  assert.equal(validateAnswer({ version: 1, status: 'actions', actions: actions.slice(0, 3) }, { evidence }).actions.length, 3);
  assert.throws(() => validateAnswer({ version: 1, status: 'actions', actions }, { evidence }));
});
test('identity, completion, tools and final output bounds are enforced', () => {
  assert.equal(assistantResult(message(), pack).usage.cacheRead, null);
  for (const change of [{ provider: 'other' }, { model: undefined }, { stopReason: 'length' }, { content: [{ type: 'toolCall' }] }, { content: [{ type: 'text', text: 'x'.repeat(17000) }] }]) assert.throws(() => assistantResult({ ...message(), ...change }, pack));
});
test('worker uses constant login trampoline, stdin prompt and strips Node injection before Pi', async t => {
  const root = fixture(t), capture = join(root, 'capture.json');
  const pi = executable(join(root, 'pi'), `const fs=require('fs');fs.writeFileSync(${JSON.stringify(capture)},JSON.stringify({argv:process.argv.slice(2),stdin:fs.readFileSync(0,'utf8'),injected:process.env.NODE_OPTIONS,node:process.execPath,settings:JSON.parse(fs.readFileSync(process.env.PI_CODING_AGENT_DIR+'/settings.json'))}));console.log(JSON.stringify({type:'message_end',message:${JSON.stringify(message())}}));`);
  const shell = executable(join(root, 'shell'), `const cp=require('child_process');const a=process.argv.slice(2);if(a[0]!=='-lic'||a[1]!=='exec "$@"')process.exit(2);const x=cp.spawnSync(a[3],a.slice(4),{input:require('fs').readFileSync(0),env:{...process.env,NODE_OPTIONS:'--require=/does/not/exist'}});process.stdout.write(x.stdout);process.exitCode=x.status;`);
  const result = await invokePi({ node: process.execPath, pi, shell, work: root }, pack);
  assert.equal(result.model.id, 'glm-5.3');
  const seen = JSON.parse(readFileSync(capture)); assert.deepEqual(JSON.parse(seen.stdin), pack);
  assert.equal(seen.injected, undefined);
  assert.equal(seen.node, process.execPath); assert.equal(seen.settings.retry.enabled, false);
  assert.equal(seen.settings.retry.provider.maxRetries, 0); assert.equal(seen.settings.compaction.enabled, false); assert.equal(seen.settings.cacheWarming, 'off');
  for (const flag of ['--no-tools', '--no-extensions', '--no-mcp', '--no-skills', '--no-context-files', '--no-session', '--no-approve']) assert.ok(seen.argv.includes(flag));
  assert.equal(seen.argv[seen.argv.indexOf('--model') + 1], 'glm-5.3');
  assert.ok(!seen.argv.includes(JSON.stringify(pack)));
});
test('malformed or oversized stream is refused', async t => {
  const root = fixture(t), pi = executable(join(root, 'pi'), "process.stdout.write('x'.repeat(530000)+'\\n')");
  const shell = executable(join(root, 'shell'), `const a=process.argv.slice(2);const cp=require('child_process');const x=cp.spawnSync(a[3],a.slice(4),{input:require('fs').readFileSync(0)});process.stdout.write(x.stdout);process.exit(x.status);`);
  await assert.rejects(invokePi({ node: process.execPath, pi, shell, work: root }, pack));
});
test('watchdog kills the detached child group on timeout', async t => {
  const root = fixture(t), pi = executable(join(root, 'pi'), 'setInterval(()=>{},1000)');
  const shell = executable(join(root, 'shell'), `const a=process.argv.slice(2);const c=require('child_process').spawn(a[3],a.slice(4),{stdio:'inherit'});c.on('exit',code=>process.exit(code??1));`);
  const started = Date.now();
  await assert.rejects(invokePi({ node: process.execPath, pi, shell, work: root }, pack, 150));
  assert.ok(Date.now() - started < 5000);
  assert.throws(() => invokePi({}, pack, 180001));
});
test('native retry and compaction events stop before another request', async t => {
  for (const type of ['auto_retry_start', 'compaction_start', 'summarization_retry_scheduled']) {
    const root = fixture(t), marker = join(root, 'second-request');
    const pi = executable(join(root, 'pi'), `console.log(JSON.stringify({type:${JSON.stringify(type)}}));setTimeout(()=>require('fs').writeFileSync(${JSON.stringify(marker)},'wrong'),1000);setInterval(()=>{},1000);`);
    const shell = executable(join(root, 'shell'), `const a=process.argv.slice(2);const c=require('child_process').spawn(a[3],a.slice(4),{stdio:'inherit'});c.on('exit',code=>process.exit(code??1));`);
    await assert.rejects(invokePi({ node: process.execPath, pi, shell, work: root }, pack));
    assert.equal((await import('node:fs')).existsSync(marker), false);
  }
});
test('supervisor IPC disconnect kills the live model process group after parent SIGKILL', { timeout: 15000 }, async t => {
  const root = fixture(t), marker = join(root, 'model.pid');
  const pi = executable(join(root, 'pi'), `const fs=require('fs');fs.writeFileSync(${JSON.stringify(marker + '.tmp')},JSON.stringify({pid:process.pid,group:process.ppid}));fs.renameSync(${JSON.stringify(marker + '.tmp')},${JSON.stringify(marker)});setInterval(()=>{},1000);`);
  const shell = executable(join(root, 'shell'), `const a=process.argv.slice(2);const c=require('child_process').spawn(a[3],a.slice(4),{stdio:'inherit'});c.on('exit',code=>process.exit(code??1));`);
  let watcher;
  const ready = new Promise(resolve => { watcher = watch(root, (_event, name) => { if (name === 'model.pid') { watcher.close(); resolve(JSON.parse(readFileSync(marker))); } }); });
  const helper = file(join(root, 'parent.mjs'), `import{invokePi}from${JSON.stringify(new URL('./pi.mjs', import.meta.url).href)};await invokePi(${JSON.stringify({ node: process.execPath, pi, shell, work: root })},${JSON.stringify(pack)});`);
  const child = fork(helper, [], { execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
  t.after(() => { watcher.close(); child.kill('SIGKILL'); });
  const model = await Promise.race([ready, once(child, 'exit').then(() => { throw Error('helper exited early'); })]);
  const exit = once(child, 'exit'); child.kill('SIGKILL'); await exit;
  let live = true;
  for (let n = 0; n < 50 && live; n++) {
    await new Promise(resolve => setTimeout(resolve, 20));
    const stat = spawnSync('/bin/ps', ['-o', 'stat=', '-p', String(model.pid)], { encoding: 'utf8' });
    live = stat.status === 0 && !stat.stdout.trim().startsWith('Z');
  }
  if (live) try { process.kill(-model.group, 'SIGKILL'); } catch { /* Test cleanup only. */ }
  assert.equal(live, false);
});

test('worker preserves fixed schema diagnostics; profile and timeout preflight errors already remain specific', async t => {
  for (const [actions, code] of [[[action(), action()], 'duplicate-judge-action'], [[action({ category: 'tool_failures' })], 'judge-evidence-kind']]) {
    const root = fixture(t), value = { ...message(), content: [{ type: 'text', text: JSON.stringify({ version: 1, status: 'actions', actions }) }] };
    const pi = executable(join(root, 'pi'), `console.log(JSON.stringify({type:'message_end',message:${JSON.stringify(value)}}));`);
    const shell = executable(join(root, 'shell'), `const a=process.argv.slice(2);const r=require('child_process').spawnSync(a[3],a.slice(4),{input:require('fs').readFileSync(0)});process.stdout.write(r.stdout);process.exit(r.status??1);`);
    const config = { node: process.execPath, pi, shell, work: root };
    await assert.rejects(invokePi(config, pack), error => error.message === code);
    file(join(root, 'pi-profile/settings.json'), '{}');
    assert.throws(() => invokePi(config, pack), /pi-profile-changed/);
    assert.throws(() => invokePi(config, pack, 180001), /pi-timeout-limit/);
  }
});

test('link citations select the unique proof at the action target in validation and registration', t => {
  const root = fixture(t), first = { id: 'link-1', kind: 'broken_link', target: 'docs/operations.md', replacements: [{ id: 'r0', file: 'docs/one.md' }] };
  const second = { id: 'link-2', kind: 'broken_link', target: 'docs/threads.md', replacements: [{ id: 'r1', file: 'docs/two.md' }] };
  const recommendation = action({ category: 'broken_link', target: second.target, evidence: [first.id, second.id], replacementId: 'r1' });
  const value = { version: 1, status: 'actions', actions: [recommendation] };
  assert.equal(validateAnswer(value, { evidence: [first, second] }), value);
  const record = Object.values(registerActions(root, '2026-11-08', [recommendation], 'fixture', [first, second]))[0];
  assert.equal(record.evidenceId, second.id); assert.equal(record.evidenceHash, hash(second)); assert.equal(evidenceEligible(second, record), false);
  assert.throws(() => validateAnswer({ ...value, actions: [{ ...recommendation, evidence: [first.id] }] }, { evidence: [first, second] }), /judge-link/);
  assert.throws(() => validateAnswer(value, { evidence: [{ ...first, target: second.target }, second] }), /judge-link/);
});
