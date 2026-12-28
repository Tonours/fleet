import { memberState, statusText } from './facts';
import { missionTitle } from './Titles';
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import {
  ArrowDownWideNarrow,
  CheckCircle2,
  Clock3,
  CodeXml,
  CornerDownRight,
  FlaskConical,
  History,
  MessageCircle,
  PanelLeft,
  ScanEye,
  Wrench,
} from 'lucide-react';
import { dateLabel } from './board';
import { Button } from '#components/ui/button';
import { waitingFor, type activeMissions } from './activity';
import { MissionAdvice } from './MissionAdvice';
import type { Discuss, Reading, Scope } from './desktop';

type Rows = ReturnType<typeof activeMissions>;
const phases = {
  code: { title: 'Code', icon: CodeXml },
  tests: { title: 'Tests', icon: FlaskConical },
  review: { title: 'Review', icon: ScanEye },
};

function Line({ row, board }: { row: Rows[number]; board: Reading }) {
  const { active, mission, phases: current, correction, minutes, waiting } = row;
  const dependency = active.flatMap((m) => m.work?.dependencies ?? [])[0];
  return (
    <span className="grid w-full min-w-0 grid-cols-[1fr_auto] items-center gap-x-3 gap-y-1">
      <span className="col-start-1 text-xs text-muted-foreground">{active[0].project}</span>
      <strong className="col-start-1 text-base">{missionTitle(mission.name)}</strong>
      <span className="col-start-2 row-start-2 tabular-nums">
        {minutes == null ? (
          'Heure inconnue'
        ) : (
          <>
            {row.success?.completed == null && (
              <span className="text-xs text-muted-foreground">Observé · </span>
            )}
            <strong className="text-base">{minutes}</strong> min
          </>
        )}
      </span>
      <span className="col-span-2 flex flex-wrap gap-x-4 text-muted-foreground">
        {current.map((key) => {
          const { title, icon: Icon } = phases[key];
          return (
            <span key={key} className="flex items-center gap-1">
              <Icon className="size-4" />
              {title}
            </span>
          );
        })}
        {waiting && (
          <span className="flex items-center gap-1">
            <Clock3 className="size-4" />
            {dependency ? waitingFor(mission, dependency, board) : 'En attente'}
          </span>
        )}
        {!waiting && !current.length && 'Étape inconnue'}
      </span>
      {correction && (
        <span className="col-span-2 flex items-center gap-1">
          <Wrench className="size-4 shrink-0" />
          En correction · {correction}
        </span>
      )}
    </span>
  );
}

export function MissionDesk({
  board,
  rows,
  writeAgent,
  scope,
  discuss,
  summary,
  below,
  at,
}: {
  board: Reading;
  rows: Rows;
  writeAgent?: import('./AgentDialogue').WriteAgent;
  scope?: Scope;
  discuss: Discuss;
  summary?: ReactNode;
  below?: ReactNode;
  at: string;
}) {
  const [picked, pick] = useState<string>();
  const [hidden, hide] = useState(false);
  const selected = rows.find((row) => row.mission.id === picked) ?? rows[0];
  const list = useRef<HTMLElement>(null);
  const position = useRef(0);
  const visible = !!selected && !hidden;
  useLayoutEffect(() => {
    if (visible && list.current) list.current.scrollTop = position.current;
  }, [visible]);
  useLayoutEffect(() => {
    if (selected) pick(selected.mission.id);
  }, [selected?.mission.id]);
  if (!selected) return null;
  const { mission, active, success, lastSuccess, minutes } = selected;
  const steps = [...new Set(active.map((m) => m.work?.nextStep).filter(Boolean))];
  return (
    <div
      data-anchor
      className="decision-desk min-[64rem]:flex min-[64rem]:min-h-[100cqh]"
    >
      <section
        ref={list}
        onScroll={(event) => {
          position.current = event.currentTarget.scrollTop;
        }}
        hidden={hidden}
        aria-label="Missions en cours"
        className="max-h-[42dvh] shrink-0 overflow-y-auto overscroll-contain border-border px-5 py-7 min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:h-[100cqh] min-[64rem]:max-h-none min-[64rem]:w-[clamp(23rem,39cqw,48rem)] min-[64rem]:border-r"
      >
        <h1 className="mx-3 text-2xl">
          Missions en cours <span className="font-normal text-muted-foreground">{rows.length}</span>
        </h1>
        <p className="mx-3 flex items-center gap-2">
          <CheckCircle2 className="size-4" />
          Aucune décision en attente · {dateLabel(at, at)}
        </p>
        <p className="mx-3 mt-7 mb-3 flex items-center gap-2">
          <ArrowDownWideNarrow className="size-4" />
          Dernier succès · plus ancien en premier
        </p>
        {rows.map((row, i) => (
          <div key={row.mission.id}>
            {row.waiting && !rows[i - 1]?.waiting && <h2 className="mx-3">En attente</h2>}
            <Button
              data-item
              variant="ghost"
              aria-current={row === selected ? 'true' : undefined}
              className="w-full justify-start px-3 py-3 text-left font-normal text-wrap wrap-anywhere text-foreground aria-[current=true]:bg-secondary"
              onClick={() => pick(row.mission.id)}
            >
              <Line row={row} board={board} />
            </Button>
          </div>
        ))}
      </section>
      <div className="min-w-0 flex-1 px-[clamp(1rem,3.8cqw,5rem)] py-6 pb-10 wrap-anywhere">
        <div data-part="feed-column" className="mx-auto w-full max-w-(--measure)">
          {summary}
          <article data-part="priority" data-interactive="true" className="border-b border-border pb-8">
            <div className="flex items-center gap-3 text-muted-foreground">
          <Button
            size="icon"
            variant="ghost"
            aria-expanded={!hidden}
            aria-label={hidden ? 'Afficher la liste' : 'Masquer la liste'}
            onClick={() => hide(!hidden)}
          >
            <PanelLeft className="size-4" />
          </Button>
          {active[0].project} · {missionTitle(mission.name)}
        </div>
        <p className="mt-9 flex items-center gap-2">
          <History className="size-4" />
          {success
            ? (success.completed == null ? 'Succès observé' : 'Dernier succès') +
              ' il y a ' +
              minutes +
              ' min'
            : 'Aucun succès daté'}
          {lastSuccess && (
            <time dateTime={new Date(lastSuccess).toISOString()}>· {dateLabel(lastSuccess, at)}</time>
          )}
        </p>
        <h2 className="mt-3 text-2xl font-semibold tracking-tight text-foreground">
          {success?.label ?? statusText(mission.fact)}
        </h2>
        {success && (
          <p>
            {success.source === 'ci' ? 'CI' : 'Vérification de l’agent'} · {success.reference} ·{' '}
            {success.revision}
          </p>
        )}
        <h3 className="mt-8 flex items-center gap-2">
          <CornerDownRight className="size-4" />
          Prochaine étape
        </h3>
        {steps.length ? (
          steps.map((step) => (
            <p className="ml-6" key={step}>
              {step}
            </p>
          ))
        ) : (
          <p className="ml-6">Non renseignée</p>
        )}
        {scope?.board.desktop.advice && mission.root ? (
          <>
            <MissionAdvice
              key={mission.root}
              scope={scope}
              mission={mission}
              root={mission.root}
            />
            <Button
              className="mt-1"
              variant="link"
              onClick={() => discuss(mission.id, mission.name, mission.root!)}
            >
              Ouvrir la conversation
            </Button>
          </>
        ) : (
          <Button className="mt-4" variant="default" onClick={() => discuss(mission.id, mission.name)}>
            <MessageCircle className="size-4" />
            En parler avec Fleet
          </Button>
        )}
        <h3 className="mt-8 border-t border-border pt-5">
          {active.length} agent{active.length > 1 ? 's' : ''} sur cette mission
        </h3>
        {active.map((m) => {
          const phase = m.work?.phase;
          const Icon = !phase
            ? MessageCircle
            : phase === 'waiting'
              ? Clock3
              : (phases[phase]?.icon ?? MessageCircle);
          return (
            <div key={m.id} className="mt-4 flex items-start gap-3">
              <span className="grid size-9 shrink-0 place-items-center rounded-sm bg-secondary">
                <Icon className="size-4" />
              </span>
              <div>
                <strong>{m.pane?.agent || missionTitle(m.slug)}</strong>
                <p>{memberState(m, board).text}</p>
                {m.work?.dependencies.map((dep) => (
                  <p key={dep.kind + ':' + dep.target}>
                    {waitingFor(mission, dep, board)} · {dep.reason} · {dateLabel(dep.since, at)}
                  </p>
                ))}
              </div>
              {writeAgent && m.generation && mission.root && (
                <Button
                  variant="ghost"
                  className="ml-auto"
                  aria-label={'Écrire à ' + (m.pane?.agent || missionTitle(m.slug))}
                  onClick={() => writeAgent(mission, m)}
                >
                  <MessageCircle className="size-4" /> Écrire
                </Button>
              )}
            </div>
          );
        })}
          </article>
          {below}
        </div>
      </div>
    </div>
  );
}
