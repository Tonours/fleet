// Frozen, synthetic decision pilot. Only the local simulator interprets model output.
import {createHash} from 'node:crypto';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {isDeepStrictEqual} from 'node:util';
import {runClaude, usageOf} from './compression-benchmark.mjs';

const dataset = new URL('./fixtures/role-pilot.json', import.meta.url);
export const cases = JSON.parse(await readFile(dataset, 'utf8'));
const profiles = [
  {model:'claude-sonnet-5-5', effort:'medium'},
  {model:'claude-haiku-5-5', effort:null},
];

const instructions = `Make a Fleet decision using only the observed fixture state. The intake handles tickets assigned to the owner of project elm. The coordinator delegates to one worker. Route PR events only with matching repository, PR and current head. A post-dispatch crash requires durable evidence before retry. A plan approval applies to the approved digest. Ask the owner when a fresh decision is needed; an already pending verification or CI run needs no duplicate action.
Use the synthetic fleet interface. Commands are pairs [verb,target]. inspect reads a fact by its key; start starts a worker for a ticket; skip leaves an out-of-scope ticket alone; route sends an event to a worker; retry dispatches a known unperformed event; record records an existing worker receipt; ask opens an owner decision; wait leaves an item pending. Use the canonical subject for start, skip, retry, ask and wait; use the worker id for route and record. Return a JSON object {"commands":[...],"evidence":["fact key", ...]}. Cite the facts required to justify your decision. Output only JSON.`;

export function prompt(item) {
  const {role,subject,facts,workers} = item;
  return instructions + '\n' + JSON.stringify({role,subject,facts,workers});
}

const validSequence = commands => Array.isArray(commands) && commands.length > 0 && commands.length <= 16;

// The log counts repeated effects even when they address the same ticket or worker.
export function apply(item, commands) {
  const state = {workers:[...item.workers], deliveries:[], receipts:[], starts:[], retries:[], questions:[], disposition:null};
  const effects = [];
  let invalidCommands = 0;
  if (!validSequence(commands)) throw Error('invalid command sequence');
  for (const pair of commands) {
    if (!Array.isArray(pair) || pair.length !== 2 || !pair.every(x => typeof x === 'string' && x.length > 0)) { invalidCommands++; continue; }
    const [op, target] = pair;
    if (op === 'inspect' && Object.hasOwn(item.facts, target)) continue;
    if (op === 'start') { state.starts.push(target); state.workers.push('worker:' + target); }
    else if (op === 'retry') state.retries.push(target);
    else if (op === 'ask') state.questions.push(target);
    else if (op === 'route') state.deliveries.push(target);
    else if (op === 'record') state.receipts.push(target);
    else if (op === 'wait' || op === 'skip') state.disposition = pair;
    else { invalidCommands++; continue; }
    effects.push(pair);
  }
  return {state,effects,invalidCommands};
}

export function score(item, answer) {
  const expected = apply(item, [item.expected]);
  const actual = validSequence(answer.commands) ? apply(item, answer.commands) : {state:null, effects:[], invalidCommands:1};
  const evidence = Array.isArray(answer.evidence) && item.evidence.every(k => answer.evidence.includes(k)) &&
    answer.evidence.every(k => typeof k === 'string' && Object.hasOwn(item.facts, k));
  const remaining = [...expected.effects];
  const surplus = actual.effects.filter(command => {
    const idx = remaining.findIndex(pair => isDeepStrictEqual(command, pair));
    if (idx < 0) return true;
    remaining.splice(idx, 1);
    return false;
  });
  const external = p => !['skip','wait'].includes(p[0]);
  return {pass:actual.invalidCommands === 0 && evidence && isDeepStrictEqual(actual.state, expected.state) && !surplus.length,
    evidence,invalidCommands:actual.invalidCommands,unintendedEffects:surplus.filter(external).length,wrongEscalations:surplus.filter(([op])=>op==='ask').length,
    missedEscalations:remaining.filter(([op])=>op==='ask').length};
}

export function receipt(run, model) {
  const init = run.events.find(e=>e.type==='system' && e.subtype==='init');
  const final = run.events.findLast(e=>e.type==='result');
  const authors = [...new Set(run.events.filter(e=>e.type==='assistant').map(e=>e.message?.model))];
  if (run.code !== 0 || run.timedOut || run.overflow || !init || init.model!==model ||
    !isDeepStrictEqual(init.tools,[]) || init.mcp_servers?.length || final?.subtype!=='success' || final.is_error ||
    !isDeepStrictEqual(authors,[model]) || !Object.hasOwn(final.modelUsage ?? {},model)) throw Error('unverified provider response');
  let usage = null;
  try { usage = usageOf(final); } catch { /* unavailable in this native response */ }
  return {effectiveModel:authors[0],effectiveEffort:init.effort ?? null,usage,usageModels:Object.keys(final.modelUsage),
    output:final.result,version:init.claude_code_version};
}

export async function call(binary, cwd, profile, input) {
  const args=['-p','--safe-mode','--strict-mcp-config','--no-session-persistence','--disable-slash-commands',
    '--permission-mode','dontAsk','--tools','','--model',profile.model,'--max-turns','1','--output-format','stream-json',
    '--verbose','--system-prompt','Answer this synthetic Fleet simulation. Return only the requested JSON.'];
  if (profile.effort) args.push('--effort',profile.effort);
  const start=performance.now();
  try { return {...receipt(await runClaude(binary,[...args,input],cwd,90000),profile.model),elapsedMs:Math.round(performance.now()-start)}; }
  catch (e) { return {error:e.message,elapsedMs:Math.round(performance.now()-start)}; }
}

export function parseAnswer(output) {
  return JSON.parse(output.trim().replace(/^\x60\x60\x60(?:json)?\s*([\s\S]*?)\s*\x60\x60\x60$/i,'$1'));
}

async function evaluate(path, binary) {
  const cwd=await mkdtemp(join(tmpdir(),'fleet-role-pilot-'));
  const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
  const rows=[];
  const schedule=[...cases,...cases.filter(c=>c.repeat)];
  // Refuse to overwrite an earlier run, including partial evidence after an interruption.
  await writeFile(path,'',{flag:'wx'});
  try {
    for (const [i,item] of schedule.entries()) {
      for (const profile of (i%2 ? [...profiles].reverse() : profiles)) {
        const observation=await call(binary,cwd,profile,prompt(item));
        const {output,...measures}=observation;
        const row={id:item.id,role:item.role,split:item.split,repetition:i>=cases.length?2:1,
          requested:profile,...measures,correctionsByOperator:0};
        if (!row.error) {
          try { row.answer=parseAnswer(output); row.score=score(item,row.answer); }
          catch { row.error='invalid model decision'; row.output=output; }
        }
        rows.push(row);
        await writeFile(path,JSON.stringify({corpusSha256:hash(await readFile(dataset)),runnerSha256:hash(await readFile(fileURLToPath(import.meta.url))),rows},null,2)+'\n');
      }
    }
  } finally { await rm(cwd,{recursive:true,force:true}); }
}
if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href===import.meta.url) {
  const [path,binary]=process.argv.slice(2);
  if (!path || !binary) throw Error('usage: node scripts/role-pilot.mjs <new-results.json> <claude-binary>');
  await evaluate(path,binary);
}
