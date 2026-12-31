import { useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { dated } from './board';
import type { Scope } from './desktop';
import type { OrderRow } from './factory';
import { staleDraft } from './FactoryDecision';
import { useAct } from './FactoryLine';
import { WaitingLine } from './waiting-line';
import { causes, outcomes, type Cause, type Outcome, type OutcomeRecord } from './learning';

interface Props {
  scope: Scope;
  order: OrderRow;
  record: OutcomeRecord;
  offline: boolean;
  acted: () => void;
}

function OutcomeForm({ scope, order, record, offline, acted, close }: Props & { close: () => void }) {
  const abandoned = order.phase === 'abandoned';
  const [revision] = useState(record.revision);
  const [result, setResult] = useState<Outcome>(record.outcome === 'abandoned' ? 'unknown' : record.outcome);
  const [cause, setCause] = useState<Cause>(record.cause);
  const [pr, setPr] = useState(record.pr?.toString() ?? '');
  const [restart, setRestart] = useState(record.restartSource === 'owner' ? record.restart ?? '' : '');
  const { busy, wait, problem, send } = useAct(scope, () => { close(); acted(); });
  const incident = !abandoned && result !== 'clear' && result !== 'unknown';
  const stale = record.revision !== revision;
  const number = Number(pr);
  const invalid = incident && !!pr && (!/^[1-9]\d*$/.test(pr) || number > 2147483647 || number === order.pr?.number);
  const wrong = abandoned && !!restart.trim() && (!/^[a-zA-Z0-9-]{1,128}$/.test(restart.trim()) || restart.trim() === order.id);
  const save = () => send({
    act: 'learn', id: order.id, revision,
    change: {
      kind: 'outcome', outcome: result, cause: incident || abandoned ? cause : 'unknown',
      ...(incident && pr ? { pr: number } : {}),
      ...(abandoned && restart.trim() ? { restart: restart.trim() } : {}),
    },
  });
  return (
    <div className="grid max-w-xl gap-3">
      {!abandoned && (
        <label className="grid gap-1">
          Résultat observé
          <NativeSelect value={result} disabled={busy} onChange={(e) => setResult(e.target.value as Outcome)}>
            {Object.entries(outcomes).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </NativeSelect>
        </label>
      )}
      {(abandoned || incident) && (
        <label className="grid gap-1">
          Cause principale
          <NativeSelect value={cause} disabled={busy} onChange={(e) => setCause(e.target.value as Cause)}>
            {Object.entries(causes).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </NativeSelect>
        </label>
      )}
      {abandoned && (
        <label className="grid gap-1">
          Ordre de reprise (facultatif)
          <Input value={restart} disabled={busy} onChange={(e) => setRestart(e.target.value)} />
          <span className="text-muted-foreground">Identifiant d’un ordre lancé après l’abandon dans ce dépôt.</span>
        </label>
      )}
      {incident && (
        <div className="grid gap-1">
          <label className="grid gap-1">
            PR de suivi (facultatif)
            <Input value={pr} inputMode="numeric" disabled={busy} onChange={(e) => setPr(e.target.value)} />
          </label>
          {record.suggestions.length > 0 && (
            <div className="flex flex-wrap items-center gap-2 text-muted-foreground">
              PR ultérieures du dépôt, à vérifier
              {record.suggestions.map((n) => <Button key={n} variant="outline" disabled={busy} onClick={() => setPr(String(n))}>#{n}</Button>)}
            </div>
          )}
        </div>
      )}
      <WaitingLine wait={wait} problem={stale ? staleDraft : invalid ? 'Indique un numéro positif différent de la PR initiale.' : wrong ? 'Vérifie l’identifiant de la reprise.' : problem} />
      <div className="flex flex-wrap gap-2">
        <Button variant="default" disabled={offline || stale || busy || invalid || wrong} wait={wait} during="Enregistrement…" onClick={save}>Enregistrer le résultat</Button>
        <Button variant="ghost" disabled={busy} onClick={close}>Annuler</Button>
      </div>
    </div>
  );
}

export function OrderOutcome(props: Props) {
  const { scope, order, record, offline } = props;
  const { at, pr, cause, outcome, restart, restartSource, traces } = record;
  const [editing, setEditing] = useState(false);
  const title = order.phase === 'abandoned' ? 'Après l’abandon' : 'Après la livraison';
  return (
    <section aria-label={title} className="mt-4 grid min-w-0 gap-2 border-t border-border pt-3 text-sm/5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="m-0 text-base font-medium">{title}</h3>
        {!editing && (
          <Button variant="outline" disabled={offline} onClick={() => setEditing(true)}>
            {at == null ? 'Noter le résultat' : 'Corriger le résultat'}
          </Button>
        )}
      </div>
      <p className="m-0">
        {outcome === 'abandoned' ? 'Abandon' : outcomes[outcome]}
        {(outcome === 'abandoned' || (outcome !== 'unknown' && outcome !== 'clear')) && ` · ${causes[cause]}`}
        {pr && ` · PR de suivi #${pr}`}
        {at != null && <span className="text-muted-foreground"> · noté {dated('à', at, scope.board.at)} par le propriétaire</span>}
      </p>
      {restart && <p className="m-0">{restartSource === 'owner' ? 'Reprise confirmée' : 'Reprise possible, même demande'} · {restart}</p>}
      {editing && <OutcomeForm {...props} close={() => setEditing(false)} />}
      {traces && (
        <Disclosure summary={`Traces ${traces.complete ? 'complètes' : 'incomplètes'}${traces.harnesses?.length ? ' · ' + traces.harnesses.join(', ') : ''}`}>
          {!traces.complete && traces.countersComplete && <p>Le résumé a été raccourci. Les compteurs couvrent toutes les traces.</p>}
          <p>Modèles demandés · {traces.requestedModels?.join(', ') || 'inconnus'}</p>
          <p>Modèles observés · {traces.effectiveModels?.join(', ') || 'inconnus'}</p>
          <p>Lectures répétées · {traces.repeatedReads ?? 'inconnues'} · appels répétés · {traces.repeatedCalls ?? 'inconnus'} · appels en échec · {traces.failedCalls ?? 'inconnus'}</p>
        </Disclosure>
      )}
    </section>
  );
}
