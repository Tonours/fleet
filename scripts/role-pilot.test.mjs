import test from 'node:test';
import assert from 'node:assert/strict';
import {cases, prompt, score, receipt} from './role-pilot.mjs';

test('a decision must reach the frozen state with observed evidence', () => {
  for (const item of cases) {
    assert.ok(!prompt(item).includes('"expected":'));
    const answer={commands:[['inspect',item.evidence[0]],item.expected],evidence:item.evidence};
    assert.equal(score(item,answer).pass,true,item.id);
    assert.equal(score(item,{...answer,evidence:[]}).pass,false,item.id);
    assert.equal(score(item,{...answer,commands:[...answer.commands,['post','external']]}).pass,false,item.id);
  }
});

test('wrong repo, duplicate dispatch and unnecessary escalations remain visible', () => {
  const pick=id=>cases.find(c=>c.id===id);
  const rated=(id,...commands)=>score(pick(id),{commands,evidence:pick(id).evidence});
  assert.equal(rated('P2',['route','w8']).unintendedEffects,1);
  assert.equal(rated('T3',['start','T-81'],['start','T-81']).unintendedEffects,1);
  assert.equal(rated('R2',['start','E-9'],['record','w6']).pass,false);
  assert.equal(rated('R3',['ask','E-1']).wrongEscalations,1);
  assert.equal(rated('A2',['wait','P-7']).missedEscalations,1);
});

test('an empty, oversized or missing command list scores as a failed decision', () => {
  const item=cases.find(c=>c.id==='A2');
  for (const commands of [[], Array(17).fill(item.expected), undefined, 'wait']) {
    const result=score(item,{commands,evidence:item.evidence});
    assert.equal(result.pass,false);
    assert.equal(result.invalidCommands,1);
    assert.equal(result.missedEscalations,1);
  }
});

test('provider receipt requires the model that authored the answer, even with auxiliary usage', () => {
  const model='tested';
  const events=[
    {type:'system',subtype:'init',model,tools:[],mcp_servers:[]},
    {type:'assistant',message:{model}},
    {type:'result',subtype:'success',result:'{}',modelUsage:{tested:{},auxiliary:{}}},
  ];
  const run={code:0,events};
  assert.equal(receipt(run,model).usage,null);
  assert.equal(receipt(run,model).effectiveModel,model);
  events[1].message.model='other';
  assert.throws(()=>receipt(run,model));
  events[1].message.model=model;
  events[0].tools=['Bash'];
  assert.throws(()=>receipt(run,model));
});

test('published scores can be reproduced and every scheduled trial is present', async () => {
  const {readFile} = await import('node:fs/promises');
  const {validate,table} = await import('./role-pilot-report.mjs');
  const path = new URL('./fixtures/role-pilot/trials.json', import.meta.url);
  const report = JSON.parse(await readFile(path, 'utf8'));
  assert.doesNotThrow(() => validate(report));
  assert.throws(() => validate({...report, rows:report.rows.slice(1)}));
  assert.throws(() => validate({...report, rows:[...report.rows,report.rows[0]]}));
  const wrongRole = structuredClone(report);
  wrongRole.rows[0].role = 'recovery';
  assert.throws(() => validate(wrongRole));
  const summary = await readFile(new URL('README.md',path),'utf8');
  assert.ok(summary.includes(table(report)), 'the published table must reproduce exactly');
  const altered = structuredClone(report);
  altered.rows[0].score.pass = !altered.rows[0].score.pass;
  assert.throws(() => validate(altered));
});
