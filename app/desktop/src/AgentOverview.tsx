import { ChevronDown, Users } from 'lucide-react';
import { useState } from 'react';
import { missionTitle } from './activity';
import type { Reading } from './desktop';
import { PullLink, References } from './WebLink';

const phases = { code: 'Code', tests: 'Tests', review: 'Review', waiting: 'En attente' };

function activeAgents(board: Reading) {
  const members = board.desktop.missions.flatMap(mission =>
    mission.members.filter(m => m.pane?.agent && !['blocked', 'sleeping', 'closed'].includes(m.pane.state) && m.stage !== 'done' && m.state === 'working')
      .map(member => ({ member, mission })),
  );
  // Interactive workers may have no entry in the one-shot catalogue.
  const roster = board.desktop.agents.map(({ name, project, state }) => ({ name, project, state }));
  for (const { member } of members) {
    const name = member.pane?.agent;
    if (name && !roster.some(a => a.name === name && (!a.project || a.project === member.project))) {
      roster.push({ name, project: member.project, state: member.state });
    }
  }
  return roster.flatMap(agent => {
    const current = members.find(({ member }) =>
      member.pane?.agent === agent.name && (!agent.project || member.project === agent.project));
    if (!current && agent.state !== 'running' && agent.state !== 'working') return [];
    const member = current?.member;
    const project = member?.project ?? agent.project;
    const phase = member?.work?.phase;
    const work = member?.work?.nextStep || member?.activity?.tool ||
      (current && missionTitle(current.mission.name)) || project || 'En cours';
    const pr = member?.pr;
    const repo = pr?.url?.match(/^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/pull\/(\d+)\/?$/);
    return [{
      name: agent.name, project, work,
      status: member?.activity?.stalled ? 'Sans activité récente' : phase ? phases[phase] : 'En cours',
      pull: pr && repo && Number(repo[2]) === pr.number ? { repo: repo[1], number: pr.number } : null,
    }];
  });
}

export function AgentOverview({ board, offline }: { board: Reading; offline: boolean }) {
  const [expanded, setExpanded] = useState(true);
  const [all, setAll] = useState(false);
  const agents = activeAgents(board);
  const partial = board.desktop.moreLive > 0 || board.desktop.moreWork > 0;
  const stale = offline || board.paused;
  const rows = all ? agents : agents.slice(0, 5);
  return (
    <div className="sticky top-5 z-10 hidden h-0 min-[94rem]:block">
      <aside
        data-part="agent-overview"
        aria-label="Agents"
        className="absolute right-[calc(50%-50vw+1.5rem)] w-[min(19rem,calc(50vw-29rem))] overflow-hidden rounded-2xl bg-surface-subtle text-sm shadow-(--lift)"
      >
        <button type="button" className="flex w-full cursor-pointer items-center gap-2 px-4 py-3 hover:bg-secondary focus-visible:-outline-offset-2"
          aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
          <Users aria-hidden className="size-4 text-muted-foreground" />
          <span className="font-semibold">{stale ? 'Agents · dernier relevé' : 'Agents en cours'}</span>
          <span className="text-xs text-muted-foreground tabular-nums">{agents.length}</span>
          <ChevronDown aria-hidden className={'ml-auto size-4 text-muted-foreground motion-safe:transition-transform motion-safe:duration-150' + (expanded ? '' : ' -rotate-90')} />
        </button>
        {expanded && (
          <div className="max-h-[min(60dvh,34rem,calc(100dvh-13rem))] overflow-y-auto overscroll-contain border-t px-4">
            {partial && <p className="mt-2 text-xs">Relevé partiel</p>}
            {!rows.length && <p className="my-3">{stale || partial ? 'Aucune activité dans ce relevé' : 'Aucun agent en cours'}</p>}
            <ul className="divide-y divide-border">
              {rows.map(({name, project, status, work, pull}) => (
                <li key={JSON.stringify([name, project])} className="grid gap-1 py-3">
                  <div className="flex items-center gap-2">
                    <span aria-hidden className={'size-1.5 shrink-0 rounded-full ' +
                      (!stale && status !== 'Sans activité récente' && status !== 'En attente' ? 'bg-success' : 'bg-muted-foreground')} />
                    <span className="min-w-0 flex-1 font-medium">{name}</span>
                    <span className="text-xs text-muted-foreground">{status}</span>
                  </div>
                  <div className="pl-3.5 text-[0.8125rem]/5 text-muted-foreground">
                    {project && work !== project && project + ' · '}<References text={work} repo={pull?.repo} />
                    {pull && <> · <PullLink {...pull} /></>}
                  </div>
                </li>
              ))}
            </ul>
            {agents.length > 5 && (
              <button type="button" aria-expanded={all} onClick={() => setAll(!all)}
                className="w-full cursor-pointer border-t py-2.5 text-left text-xs font-medium text-muted-foreground hover:text-foreground focus-visible:-outline-offset-2">
                {all ? 'Réduire la liste' : `Voir les ${agents.length - 5} autres`}
              </button>
            )}
          </div>
        )}
      </aside>
    </div>
  );
}
