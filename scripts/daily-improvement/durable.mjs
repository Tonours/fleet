import { BACKGROUND_CONTEXT } from '@earendil-works/chord/context';
import { createModels } from '@earendil-works/pi-ai/models';
import { Harness, createRegistry, defineDoc, defineExtension, defineTask } from '@earendil-works/pi-durable';
import { openNodeSqliteStorage } from '@earendil-works/pi-durable/storage/sqlite/node';
import { lstatSync } from 'node:fs';
import { join } from 'node:path';
import { coded, fail, ownedFile, privateDir, writeJson } from './state.mjs';

const context = BACKGROUND_CONTEXT;
const Days = defineDoc({ kind: 'fleet.improvement.days', version: 1, scope: 'conversation', history: 'latest', fork: 'initial', initial: () => ({ days: {} }), checkpointWhen: () => true });
const phases = ['audit', 'collect', 'judge', 'prepare', 'publish'];

function retainFailure(state, day, phase, text) {
  const dir = privateDir(join(privateDir(state), 'durable'));
  const path = join(dir, day + '.failure.json');
  let st;
  try { st = lstatSync(path); } catch (error) { if (error.code !== 'ENOENT') throw error; }
  if (st && (!st.isFile() || st.uid !== process.getuid() || (st.mode & 0o077))) fail('unsafe-state-file');
  // Bound UTF-16 units as well as code points without cutting a surrogate pair.
  const message = text.slice(0, 2000).replace(/[\uD800-\uDBFF]$/, '');
  writeJson(path, { day, phase, message });
}

export async function runDurable(state, day, inputHash, handlers) {
  privateDir(state);
  if (typeof day !== 'string' || day.length !== 10 || !/^\d{4}-\d\d-\d\d$/.test(day)) fail('invalid-day');
  const task = defineTask({
    name: 'fleet.improvement.day', version: 1, initial: () => ({ phase: 'audit' }),
    phases: Object.fromEntries(phases.map((phase, index) => [phase, async (current, runtime, ctx) => {
      try {
        await handlers[phase]();
        await runtime.commit(() => index === phases.length - 1
          ? { status: 'terminal', outcome: { status: 'completed', result: { day } } }
          : { status: 'running', checkpoint: { phase: phases[index + 1] } }, ctx);
      } catch (error) {
        let cause;
        try { cause = error?.message; } catch { /* A thrown value may have an unsafe message getter. */ }
        const message = coded(cause, 'daily-phase-failed');
        let text = message;
        if (typeof cause === 'string' && cause) text = cause;
        else if (typeof error === 'string' && error) text = error;
        try { retainFailure(state, day, phase, text); } catch { /* Diagnostics must not prevent the original failure checkpoint. */ }
        await runtime.commit(() => ({ status: 'terminal', outcome: { status: 'failed', error: { message } } }), ctx);
      }
    }])),
    abort: async (_task, runtime, ctx) => runtime.commit(() => ({ status: 'terminal', outcome: { status: 'aborted' } }), ctx),
  });
  const registry = createRegistry();
  registry.install(defineExtension({ name: 'fleet.improvement', tasks: [task] }));
  const harness = await Harness.open(await openNodeSqliteStorage(ownedFile(join(privateDir(join(state, 'durable')), day + '.sqlite'))), { models: createModels(), registry }, context);
  try {
    const root = await harness.root(context);
    const id = await root.commit(async tx => {
      const doc = await tx.doc(Days, root.id);
      if (doc.days[day]) {
        if (doc.days[day].inputHash !== inputHash) fail('day-input-changed');
        const previous = await tx.task(doc.days[day].task);
        if (previous?.state.status !== 'terminal' || previous.state.outcome.status === 'completed' || (doc.days[day].recoveries ?? 0) >= 3) return doc.days[day].task;
      }
      if (Object.keys(doc.days).length >= 1000) fail('daily-register-full');
      const id = await tx.createTask(task, { day }, { ownership: { kind: 'conversation' } });
      doc.days[day] = { task: id, inputHash, recoveries: doc.days[day] ? (doc.days[day].recoveries ?? 0) + 1 : 0 };
      return id;
    }, context);
    return (await harness.waitForTask(id, context)).state.outcome;
  } finally { await harness.close(context); }
}
