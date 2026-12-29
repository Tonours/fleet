import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { dated } from './board';
import type { Scope } from './desktop';
import { ordersOf, studyState, type Improvement, type Study } from './factory';
import { Problem, useAct } from './FactoryLine';

interface Props {
  scope: Scope;
  study: Study;
  now: string;
  offline: boolean;
  acted: () => void;
  /** Opens the order that an improvement became, when the list has it. */
  opens: (work: string) => (() => void) | undefined;
  /** The improvements whose agent is still at it. */
  going: string[];
  /** Opens the agent that carries one outside of any order. */
  agent: (work: string) => (() => void) | undefined;
}

function Reason({ one }: { one: Improvement }) {
  return (
    <div>
      <Disclosure summary={`Ce que montrent les traces · ${one.evidence.length} ${one.evidence.length > 1 ? 'extraits' : 'extrait'}`}>
        <ul className="m-0 grid list-none gap-2 p-0 text-sm/5">
          {one.evidence.map(({ order, quote }, i) => (
            <li key={i} className="grid gap-0.5">
              <span className="text-xs/5 text-muted-foreground">{order}</span>
              <span className="break-words whitespace-pre-line">« {quote} »</span>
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
export function Studied({ scope, study, now, offline, acted, opens, going, agent }: Props) {
  const { busy, problem, send } = useAct(scope, acted);
  const { last, unread, every } = study;
  const running = last?.status === 'running';
  const waiting = study.improvements.filter(({ state }) => state === 'open');
  const decided = study.improvements.filter(({ state }) => state !== 'open');
  const state = studyState(study, (at) => dated('à', at, now));
  return (
    <article aria-label="Analyse des traces" className="grid content-start gap-6">
      <header className="grid gap-1.5">
        <h3 className="m-0 text-lg/6 font-semibold">Analyse des traces</h3>
        <p className="m-0 text-sm/5 text-muted-foreground">
          Tous les {every} ordres terminés, un modèle relit ce que les agents ont fait et propose trois améliorations au plus. Rien ne part sans toi.
        </p>
      </header>
      <div className="grid justify-items-start gap-2 text-sm/5">
        <div role="status">
          <StatusLabel as="p" tone={last?.status === 'failed' ? 'warning' : undefined} className="m-0">
            {state}
          </StatusLabel>
        </div>
        {!!last?.partial && !running && (
          <p className="m-0 text-muted-foreground">
            Traces incomplètes pour {ordersOf(last.partial)} : agent autre que Claude Code, trace absente ou trop longue.
          </p>
        )}
        {unread > 0 && !running && (
          <>
            <p className="m-0 text-muted-foreground">{ordersOf(unread)} à lire.</p>
            <Button variant="outline" disabled={offline || busy} onClick={() => void send({ act: 'study' })}>
              Analyser maintenant
            </Button>
          </>
        )}
      </div>
      <Problem>{problem}</Problem>
      {waiting.length > 0 && (
        <section aria-label="Propositions" className="grid gap-3">
          <h4 className="m-0 text-sm/5 font-medium">À décider</h4>
          <ul className="m-0 grid list-none gap-7 p-0">
            {waiting.map((one) => (
              <li key={one.id} className="grid gap-2 text-sm/5">
                <h5 className="m-0 text-base font-medium text-balance">{one.title}</h5>
                <p className="m-0 max-w-[70ch] whitespace-pre-line text-foreground">{one.cause}</p>
                <Reason one={one} />
                <div className="mt-1 flex flex-wrap gap-2">
                  <Button variant="default" disabled={offline || busy} onClick={() => void send({ act: 'improve', id: one.id })}>
                    Lancer sur {one.target}
                  </Button>
                  <Button variant="ghost" disabled={offline || busy} onClick={() => void send({ act: 'dismiss', id: one.id })}>
                    Écarter
                  </Button>
                </div>
              </li>
            ))}
          </ul>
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
                  <Reason one={one} />
                </Disclosure>
              );
            })}
          </div>
        </section>
      )}
    </article>
  );
}
