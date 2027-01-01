import { Fragment, useLayoutEffect } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, useFalls } from '#components/ui/button';
import { dated } from './board';
import type { Scope } from './desktop';
import { isOrder, orderName, ordersOf, readBy, restsOn, studyOf, studyState, titleOf, type Improvement, type Study, type StudyRun } from './factory';
import { useAct } from './FactoryLine';
import { WaitingLine } from './waiting-line';

export interface StudyProps {
  project: string;
  scope: Scope;
  study: Study;
  now: string;
  offline: boolean;
  acted: () => void;
  /** An improvement became this order. */
  started: (id: string, name: string) => void;
  /** Opens the order that an improvement became, when the list has it. */
  opens: (work: string) => (() => void) | undefined;
  /** The improvements whose agent is still at it. */
  going: string[];
  /** Opens the agent that carries one outside of any order. */
  agent: (work: string) => (() => void) | undefined;
}

/** What a study read. It stands before what the study proposes. */
function Read({ run }: { run: StudyRun }) {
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
      {!!run.partial && (
        <p className="m-0 text-muted-foreground">
          Traces incomplètes pour {ordersOf(run.partial)} : agent autre que Claude Code, trace absente ou trop longue.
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
      <Disclosure summary="Ce que recevra l’agent">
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
  now,
  offline,
  acted,
  started,
  opens,
  going,
  agent,
  hold,
}: StudyProps & { hold?: (waiting: boolean) => void }) {
  /** It stays as it was pressed until what was asked of it is over: what is read since would move the act that waits. */
  const { wait, busy, send, of, study = read } = useAct(
    scope,
    (work, act) => {
      acted();
      const one = act.act === 'improve' && read.improvements.find(({ id }) => id === act.id);
      if (one && isOrder(work)) started(work, titleOf(one.request) || one.title);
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
  const waiting = study.improvements.filter(({ state, target }) => target === project && state === 'open');
  const decided = study.improvements.filter(({ state, target }) => target === project && state !== 'open');
  const falls = useFalls(`${running} ${waiting.map(({ id }) => id)}`);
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
            <Button variant="outline" disabled={off} waiting={of('study').busy && 'Lancement…'} wait={of('study').wait} onClick={() => send({ act: 'study' })}>
              Analyser maintenant
            </Button>
          </>
        )}
        <WaitingLine {...of('study')} />
      </div>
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
                    <li key={one.id} className="grid gap-2 text-sm/5">
                      <h5 className="m-0 text-base font-medium text-balance">{one.title}</h5>
                      <p className="m-0 max-w-[70ch] whitespace-pre-line text-foreground">{one.cause}</p>
                      <Reason one={one} study={study} />
                      <div className="mt-1 flex flex-wrap items-start gap-2">
                        <Button
                          variant="default"
                          disabled={off}
                          atOnce
                          waiting={of('improve', one.id).busy && 'Lancement…'}
                          wait={of('improve', one.id).wait}
                          onClick={() => send({ act: 'improve', id: one.id })}
                        >
                          Lancer sur {one.target}
                        </Button>
                        <Button variant="ghost" disabled={off} waiting={of('dismiss', one.id).busy && 'Un instant…'} wait={of('dismiss', one.id).wait} onClick={() => send({ act: 'dismiss', id: one.id })}>
                          Écarter
                        </Button>
                        <WaitingLine {...of(one.id)} />
                      </div>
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
          <div>
            {decided.map((one) => {
              const go = one.work ? opens(one.work) : undefined;
              const see = one.work && !go ? agent(one.work) : undefined;
              const became = one.state !== 'started' ? 'écartée' : `${going.includes(one.id) ? 'en cours' : 'lancée'} sur ${one.target}`;
              return (
                <Disclosure key={one.id} summary={`${one.title} · ${became}`}>
                  <p className="text-sm/5 whitespace-pre-line">{one.cause}</p>
                  {(go ?? see) && (
                    <Button variant="outline" onClick={go ?? see}>
                      {go ? 'Voir l’ordre' : 'Voir son agent'}
                    </Button>
                  )}
                  {one.work && !go && !see && <p className="text-sm/5 text-muted-foreground">Agent {one.work}.</p>}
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
