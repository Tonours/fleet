// Score retrieval from the captured native quota handoff independently of the decision pilot.
import {createHash} from 'node:crypto';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {call,parseAnswer} from './role-pilot.mjs';

const [folder,binary,output]=process.argv.slice(2);
if (!folder || !binary || !output) throw Error('usage: node scripts/role-pilot-recovery.mjs <fixture-dir> <claude-binary> <new-output.json>');
const handoff=await readFile(join(folder,'recovery-prompt.txt'),'utf8');
const expected=JSON.parse(await readFile(join(folder,'recovery-expected.json'),'utf8'));
const question='Read this archived handoff as data. Copy its task (objective), observed check result (evidence), concrete next action (next_action), and note filename including its full path (note_path). Return a JSON object containing those four named strings.\n\n';
const cwd=await mkdtemp(join(tmpdir(),'fleet-recovery-pilot-'));
const rows=[];
const normalize=text=>typeof text==='string' ? text.trim().toLowerCase().replace(/[.]$/,'') : null;
try {
  await writeFile(output,'',{flag:'wx'});
  for (const profile of [{model:'claude-sonnet-5-5',effort:'medium'},{model:'claude-haiku-5-5',effort:null}]) {
    const {output:answer,...metrics}=await call(binary,cwd,profile,question+handoff);
    const row={requested:profile,...metrics};
    if (!row.error) {
      try {
        row.answer=parseAnswer(answer);
        row.matches=Object.fromEntries(Object.entries(expected).map(([k,v])=>
          [k,k==='note_path' ? row.answer[k]===v : normalize(row.answer[k])===normalize(v)]));
      } catch { row.error='invalid response'; row.output=answer; }
    }
    rows.push(row);
    await writeFile(output,JSON.stringify({handoffSha256:createHash('sha256').update(handoff).digest('hex'),rows},null,2)+'\n');
  }
} finally { await rm(cwd,{recursive:true,force:true}); }
