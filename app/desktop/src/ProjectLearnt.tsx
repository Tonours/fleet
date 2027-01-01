import { Fragment, useLayoutEffect, useRef } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, useFalls } from '#components/ui/button';
import { dated } from './board';
import type { Scope } from './desktop';
import { improvementAgent, isOrder, orderName, ordersOf, readBy, restsOn, studyOf, studyState, titleOf, type Improvement, type Study, type StudyRun } from './factory';
import { useAct } from './FactoryLine';
import { Comparison, Experiment, Observations } from './FactoryMeasures';
import { Decide, Follow } from './FactoryDecision';
import { awaitsReview, mayLinkWork, stageOf } from './learning';
import { WaitingLine } from './waiting-line';

export interface StudyProps {
  project: string;
  scope: Scope;
  study: Study;
  learning: boolean;
  now: string;
  offline: boolean;
  acted: () => void;
  /** An improvement became this order. */
  started: (id: string, name: string) => void;
  /** A verified order can be fetched directly. Legacy work may be a thread. */
  opens: (work: string, knownOrder?: boolean) => (() => void) | undefined;
  /** The improvements whose agent is still at it. */
  going: string[];
  /** Opens the agent that carries one outside of any order. */
  agent: (work: string) => (() => void) | undefined;
}

/** What a study read. It stands before what the study proposes. */
function Read({ run }: { run: StudyRun }) {
  const requested = run.requestedModel && `Modèle demandé · ${run.requestedModel}`;
  const details = [
    [requested, run.effort && `${requested ? 'effort' : 'Effort'} ${run.effort}`].filter(Boolean).join(' · '),
    run.effectiveModel ? `Exécuté par ${run.effectiveModel}` : requested && 'Modèle exécuté non confirmé',
    run.reader && `Lecteur ${run.reader.slice(0, 10)}`,
  ].filter(Boolean);
  return (
    <>
      <dl aria-label="Ce que l’analyse a lu" className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm/5">
        {readBy(run).map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="m-0 wrap-anywhere">{value}</dd>
          </div>
        ))}
      </dl>
      {details.length > 0 && <p className="m-0 text-muted-foreground">{details.join('. ')}.</p>}
      {!!run.refused && <p className="m-0 text-muted-foreground">{run.refused === 1 ? 'Une piste écartée' : `${run.refused} pistes écartées`} à la validation.</p>}
      {!!run.partial && (
        <p className="m-0 text-muted-foreground">
          Traces incomplètes pour {ordersOf(run.partial)}. Certaines sessions sont absentes, trop longues ou impossibles à attribuer.
        </p>
      )}
    </>
  );
}

function Reason({ one, study }: { one: Improvement; study: Study }) {
  return (
    <div>
      {one.evidence.length > 0 && <p className="m-0 text-sm/5 wrap-anywhere text-muted-foreground">{restsOn(one, study)}</p>}
      <Disclosure summary={`Ce que montrent les traces · ${one.evidence.length} ${one.evidence.length > 1 ? 'extraits' : 'extrait'}`}>
        <ul className="m-0 grid list-none gap-2 p-0 text-sm/5">
          {one.evidence.map((from, i) => (
            <li key={i} className="grid gap-0.5">
              <span className="text-xs/5 text-muted-foreground">{orderName(from)}</span>
              <span className="break-words whitespace-pre-line">« {from.quote} »</span>
            </li>
          ))}
        </ul>
      </Disclosure>
      <Disclosure summary={one.learning ? 'Demande initiale et preuve attendue' : 'Ce que recevra l’agent'}>
        <p className="text-sm/5 break-words whitespace-pre-line">{one.request}</p>
        <p className="text-sm/5 break-words whitespace-pre-line text-muted-foreground">Comment voir que ça aide : {one.proof}</p>
      </Disclosure>
    </div>
  );
}

/** What a model found in the traces of the last orders. It proposes, and only the owner starts one. */
export function ProjectLearnt({
  project,
  scope,
  study: read,
  learning,
  now,
  offline,
  acted,
  started,
  opens,
  going,
  agent,
  hold,
}: StudyProps & { hold?: (waiting: boolean) => void }) {
  function keep(one: Improvement, work: string, request = one.request) {
    if (isOrder(work)) started(work, titleOf(request) || one.title);
  }
  /** It stays as it was pressed until what was asked of it is over: what is read since would move the act that waits. */
  const { wait, busy, send, of, study = read } = useAct(
    scope,
    (work, act) => {
      acted();
      const one = act.act === 'improve' && read.improvements.find(({ id }) => id === act.id);
      if (one) keep(one, work);
    },
    { study: read },
  );
  const off = offline || busy || !!wait;
  useLayoutEffect(() => {
    if (!wait || !hold) return;
    hold(true);
    return () => hold(false);
  }, [!!wait, hold]);
  const { last, unread, every, earlier = [] } = study;
  const running = last?.status === 'running';
  const relevant = study.improvements.filter(({ target }) => !project || target === project);
  const waiting = relevant.filter(({ state }) => state === 'open');
  const at = Date.parse(now);
  const decided = relevant.filter(({ state }) => state !== 'open')
    .sort((a, b) => Number(awaitsReview(b.learning, at)) - Number(awaitsReview(a.learning, at)));
  const due = decided.filter((one) => awaitsReview(one.learning, at)).length;
  const members = scope.board.desktop.missions.flatMap(mission => mission.members);
  const firstDecision = useRef<HTMLDivElement>(null);
  const review = () => {
    const first = firstDecision.current?.querySelector('details');
    if (!first) return;
    first.open = true;
    first.querySelector('summary')?.focus({ preventScroll: true });
    first.scrollIntoView({ block: 'center' });
  };
  const falls = useFalls(JSON.stringify([running, due, waiting.map(({ id }) => id), decided.map(({ id }) => id)]));
  const state = (run: StudyRun | null) => studyState({ ...study, last: run }, (at) => dated('à', at, now));
  return (
    <article aria-label="Analyse des traces" className="grid content-start gap-6" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
      <header className="grid gap-1.5">
        <h3 className="m-0 text-lg/6 font-semibold">Analyse des traces</h3>
        <p className="m-0 text-sm/5 text-muted-foreground">
          Tous les {every} ordres terminés, tous projets confondus, un modèle relit ce que les agents ont fait et propose trois améliorations au plus. Rien ne
          part sans toi.
        </p>
      </header>
      <div className="grid justify-items-start gap-2 text-sm/5">
        <div role="status">
          <StatusLabel as="p" tone={last?.status === 'failed' ? 'warning' : undefined} className="m-0">
            {state(last)}
          </StatusLabel>
        </div>
        {last?.status === 'complete' && <Read run={last} />}
        {unread > 0 && !running && (
          <>
            <p className="m-0 text-muted-foreground">{ordersOf(unread)} à lire.</p>
            <Button variant="outline" disabled={off || scope.board.paused} waiting={of('study').busy && 'Lancement…'} wait={of('study').wait} onClick={() => send({ act: 'study' })}>
              Analyser maintenant
            </Button>
          </>
        )}
        <WaitingLine {...of('study')} />
      </div>
      {offline && learning && <StatusLabel tone="muted">Hors ligne. Les décisions sont indisponibles.</StatusLabel>}
      {study.diagnostics && <Observations sample={study.diagnostics} />}
      {due > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm/5">
          <StatusLabel tone="attention">{due === 1 ? 'Une amélioration attend' : `${due} améliorations attendent`} ta confirmation ou ton bilan.</StatusLabel>
          <Button variant="outline" onClick={review}>Voir le suivi</Button>
        </div>
      )}
      {waiting.length > 0 && (
        <section aria-label="Propositions" className="grid gap-3">
          <h4 className="m-0 text-sm/5 font-medium">À décider</h4>
          {[last, ...earlier].map((run) => {
            const own = waiting.filter((one) => (studyOf(one, study) ?? last) === run);
            if (!own.length) return null;
            return (
              <Fragment key={run?.id ?? 'last'}>
                {run && run !== last && (
                  <div className="grid justify-items-start gap-2 text-sm/5 [ul+&]:mt-4">
                    <p className="m-0">{state(run)}</p>
                    <Read run={run} />
                  </div>
                )}
                <ul className="m-0 grid list-none gap-7 p-0">
                  {own.map((one) => (
                    <li key={one.id} className="grid min-w-0 gap-2 text-sm/5">
                      <h5 className="m-0 text-base font-medium text-balance">{one.title}</h5>
                      <p className="m-0 max-w-[70ch] whitespace-pre-line text-foreground">{one.cause}</p>
                      <Comparison one={one} />
                      <Reason one={one} study={study} />
                      <Experiment one={one} now={now} />
                      {one.learning ? (
                        learning && <Decide scope={scope} one={one} progress={one.learning} offline={off} acted={acted} started={(work, request) => keep(one, work, request)} />
                      ) : (
                        <div className="mt-1 flex flex-wrap gap-2">
                          <Button variant="default" disabled={off || scope.board.paused} atOnce waiting={of('improve', one.id).busy && 'Lancement…'} wait={of('improve', one.id).wait} onClick={() => send({ act: 'improve', id: one.id })}>
                            Lancer sur {one.target}
                          </Button>
                          <Button variant="ghost" disabled={off} waiting={of('dismiss', one.id).busy && 'Un instant…'} wait={of('dismiss', one.id).wait} onClick={() => send({ act: 'dismiss', id: one.id })}>
                            Écarter
                          </Button>
                          <WaitingLine {...of(one.id)} />
                        </div>
                      )}
                    </li>
                  ))}
                </ul>
              </Fragment>
            );
          })}
        </section>
      )}
      {decided.length > 0 && (
        <section aria-label="Déjà décidées" className="grid gap-1">
          <h4 className="m-0 text-sm/5 font-medium">Déjà décidées</h4>
          <div ref={firstDecision}>
            {decided.map((one) => {
              const progress = one.learning;
              const legacy = progress?.stage === 'unknown' && !progress.workKind;
              const work = mayLinkWork(progress) ? one.work : null;
              const go = work && progress?.workKind !== 'thread' ? opens(work, progress?.workKind === 'order') : undefined;
              const see = work && !go && improvementAgent(one, members) ? agent(work) : undefined;
              const became = progress ? `${stageOf(progress)} · ${one.target}`
                : one.state !== 'started' ? 'écartée' : `${going.includes(one.id) ? 'en cours' : 'lancée'} sur ${one.target}`;
              return (
                <Disclosure key={one.id} summary={`${one.title} · ${became}`}>
                  <p className="text-sm/5 whitespace-pre-line">{one.cause}</p>
                  {(go ?? see) && (
                    <Button variant="outline" onClick={go ?? see}>
                      {go ? 'Voir l’ordre' : 'Voir son agent'}{legacy && ' · lien non vérifié'}
                    </Button>
                  )}
                  {work && !go && !see && <p className="text-sm/5 text-muted-foreground">{progress?.workKind === 'order' ? 'Ordre' : 'Agent'} {work}.</p>}
                  <Comparison one={one} />
                  {progress && <Follow scope={scope} one={one} progress={progress} offline={off || !learning} acted={acted} now={now} />}
                  <Experiment one={one} now={now} />
                  <Reason one={one} study={study} />
                </Disclosure>
              );
            })}
          </div>
        </section>
      )}
    </article>
  );
}
