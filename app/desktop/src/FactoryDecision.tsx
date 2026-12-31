import { useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { verbatim } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { dated } from './board';
import type { Scope } from './desktop';
import type { Improvement } from './factory';
import { useAct } from './FactoryLine';
import { WaitingLine } from './waiting-line';
import { awaitsReview, dismissals, verdicts, witnessName, type Dismissal, type Progress, type Verdict } from './learning';
import { limited } from './writing';

interface Props {
  scope: Scope;
  one: Improvement;
  progress: Progress;
  offline: boolean;
  acted: () => void;
}

type Draft = { revision: number; request: string; attach: boolean; reason: Dismissal | ''; mode: 'launch' | 'dismiss' };

export const staleDraft = 'Ce suivi a changé. Annule ton brouillon pour repartir de la dernière version.';

/** Keep the revision from the first edit until acceptance or explicit cancellation. */
export function Decide({ scope, one, progress, offline, acted, started }: Props & { started: (work: string, request?: string) => void }) {
  const [draft, setDraft] = useState<Draft>();
  const { busy, wait, problem, send } = useAct(scope, (work, act) => {
    acted();
    if (progress.route === 'order' && act.act === 'learn' && act.change.kind === 'launch') started(work, act.change.request);
  });
  const closed = busy || offline;
  const stale = draft && draft.revision !== progress.revision;
  const edit = (mode: Draft['mode']) => setDraft({ mode, revision: progress.revision, request: one.request, attach: false, reason: '' });
  const revision = draft?.revision ?? progress.revision;
  const limit = limited(draft?.request.trim() ?? '', { characters: 4000 });
  const launch = () => {
    const request = draft?.request.trim();
    return send({ act: 'learn', id: one.id, revision, change: {
      kind: 'launch',
      ...(request && request !== one.request.trim() ? { request } : {}),
      ...(draft?.attach ? { includeReport: true } : {}),
    } });
  };
  return (
    <div className="grid min-w-0 gap-2 text-sm/5">
      {!progress.bound && (
        <StatusLabel tone="warning">
          {progress.needsConfirmation
            ? 'Cette ancienne proposition ne précise pas le dépôt. Vérifie la cible avec fleet order study dans le terminal avant de lancer le travail.'
            : 'Dépôt absent ou modifié. Une nouvelle analyse est nécessaire pour lancer le travail.'}
        </StatusLabel>
      )}
      {draft?.mode === 'dismiss' ? (
        <label className="grid gap-1">
          Motif de la décision
          <NativeSelect value={draft.reason} disabled={busy} onChange={(e) => setDraft({ ...draft, reason: e.target.value as Dismissal })}>
            <option value="">Choisir un motif</option>
            {Object.entries(dismissals).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </NativeSelect>
          {draft.reason === 'later' && <span className="text-muted-foreground">Une prochaine analyse pourra proposer une nouvelle piste si le problème revient.</span>}
        </label>
      ) : draft && (
        <>
          <label className="grid gap-1">
            Demande à l’agent
            <Textarea className="min-h-28" rows={5} limit={limit} value={draft.request} disabled={busy} onChange={(e) => setDraft({ ...draft, request: e.target.value })} />
          </label>
          <div className="text-muted-foreground">La preuve demandée reste jointe.</div>
          {progress.report && (
            <label className="flex items-start gap-2">
              <input type="checkbox" className="mt-1" checked={draft.attach} disabled={busy}
                onChange={(e) => setDraft({ ...draft, attach: e.target.checked })} />
              Joindre aussi les résultats de l’essai synthétique
            </label>
          )}
        </>
      )}
      <WaitingLine wait={wait} problem={stale ? staleDraft : problem} />
      <div className="flex flex-wrap gap-2">
        {draft?.mode === 'dismiss' ? (
          <Button variant="default" disabled={closed || stale || !draft.reason}
            wait={wait} during="Classement…" onClick={() => draft.reason && send({ act: 'learn', id: one.id, revision, change: { kind: 'dismiss', reason: draft.reason } })}>
            Confirmer le classement
          </Button>
        ) : (
          <Button variant="default" disabled={closed || scope.board.paused || stale || !progress.bound || !!draft && (!draft.request.trim() || !!limit.past)} wait={wait} during="Lancement…" onClick={launch}>
            Lancer sur {one.target}
          </Button>
        )}
        {draft ? (
          <Button variant="ghost" disabled={busy} onClick={() => setDraft(undefined)}>Annuler</Button>
        ) : (
          <>
            {progress.bound && <Button variant="outline" disabled={closed} onClick={() => edit('launch')}>Modifier la demande</Button>}
            <Button variant="ghost" disabled={closed} onClick={() => edit('dismiss')}>Écarter…</Button>
          </>
        )}
      </div>
    </div>
  );
}

function Review({ scope, one, progress, offline, acted, close }: Props & { close: () => void }) {
  const [revision] = useState(progress.revision);
  const [value, setValue] = useState<Verdict | ''>(progress.verdict?.value ?? '');
  const [finding, setFinding] = useState(progress.verdict?.finding ?? '');
  const [evidence, setEvidence] = useState(progress.verdict?.orders.join(', ') ?? '');
  const { busy, wait, problem, send } = useAct(scope, () => { close(); acted(); });
  const sample = progress.comparison?.after;
  const available = [...new Set([...(sample?.ids ?? []), ...(sample?.available ?? [])])].slice(0, 10);
  const ids = evidence.split(/[\s,]+/).filter(Boolean);
  const valid = ids.length <= 10 && new Set(ids).size === ids.length && ids.every((id) => /^[a-z0-9-]{1,128}$/.test(id));
  const limit = limited(finding.trim(), { characters: 2000 });
  const enough = value && finding.trim() && !limit.past && (ids.length > 0 || value === 'inconclusive');
  const stale = progress.revision !== revision;
  return (
    <div className="grid min-w-0 gap-3">
      <label className="grid gap-1">
        Effet constaté
        <NativeSelect value={value} disabled={busy} onChange={(e) => setValue(e.target.value as Verdict)}>
          <option value="">Choisir un bilan</option>
          {Object.entries(verdicts).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
        </NativeSelect>
      </label>
      <label className="grid gap-1">
        Ton constat
        <Textarea className="min-h-20" rows={3} limit={limit} value={finding} disabled={busy} onChange={(e) => setFinding(e.target.value)} />
      </label>
      <label className="grid gap-1">
        Identifiants des ordres témoins
        <Textarea {...verbatim} rows={2} className="min-h-14" value={evidence} disabled={busy} onChange={(e) => setEvidence(e.target.value)} />
        <span className="text-muted-foreground">Jusqu’à dix ordres terminés commencés après l’activation, séparés par des virgules. Avec « Résultat incertain », tu peux laisser ce champ vide.</span>
      </label>
      {available.length > 0 && (
        <div className="flex flex-wrap gap-1" role="group" aria-label="Ordres témoins disponibles">
          {available.map((id) => (
            <Button key={id} title={id} className="h-auto max-w-full whitespace-normal text-left aria-pressed:bg-secondary aria-pressed:font-semibold" variant="outline" disabled={busy} aria-pressed={ids.includes(id)}
              onClick={() => setEvidence((ids.includes(id) ? ids.filter((entry) => entry !== id) : [...ids, id]).join(', '))}>
              <span className="min-w-0 wrap-anywhere">{witnessName(progress, id)}</span>
            </Button>
          ))}
        </div>
      )}
      <WaitingLine wait={wait} problem={stale ? staleDraft : !valid ? 'Vérifie les identifiants. Utilise des minuscules, des chiffres et des tirets. Indique au plus dix ordres distincts.' : problem} />
      <div className="flex flex-wrap gap-2">
        <Button variant="default" disabled={offline || stale || busy || !enough || !valid}
          wait={wait} during="Enregistrement…" onClick={() => value && send({ act: 'learn', id: one.id, revision, change: { kind: 'verdict', verdict: value, finding: finding.trim(), orders: ids } })}>
          Enregistrer le bilan
        </Button>
        <Button variant="ghost" disabled={busy} onClick={close}>Annuler</Button>
      </div>
    </div>
  );
}

export function Follow(props: Props & { now: string }) {
  const { scope, one, progress, offline, acted, now } = props;
  const { stage, pr, verdict, rollback, activatedAt, judgedAt } = progress;
  const [editing, setEditing] = useState(false);
  const { busy, wait, problem, send } = useAct(scope, acted);
  const active = stage === 'observing' || stage === 'evaluated';
  const missing = progress.comparison?.after?.unknown;
  return (
    <div className="grid min-w-0 gap-2 text-sm/5">
      {progress.reason && <p className="m-0">{dismissals[progress.reason]}</p>}
      <p className="m-0 text-muted-foreground empty:hidden">
        {pr && `PR #${pr}. `}{progress.edited && 'Demande modifiée au lancement. '}{progress.reportIncluded && 'Essai joint au lancement. '}
        {progress.pruned && 'Agent archivé. '}{activatedAt != null && `En service ${dated('depuis', activatedAt, now)}.`}
      </p>
      {(stage === 'merged' || (stage === 'unknown' && progress.canVerify)) && (
        <div className="grid justify-items-start gap-2">
          {progress.bound && progress.workKind && !progress.route && (
            <StatusLabel tone="warning">
              Fleet a identifié le dépôt lors de la mise à jour. Vérifie que le travail a bien été fait dans ce dépôt avant de confirmer.
            </StatusLabel>
          )}
          <p className="m-0">
            {!progress.bound ? 'Le dépôt initial est indisponible. Impossible de confirmer la mise en service.'
              : stage === 'unknown' ? 'La dernière lecture de la PR est ancienne. Fleet vérifiera la fusion. Confirme seulement si le changement est déjà utilisé.'
              : 'La PR est fusionnée. Confirme seulement quand le changement est utilisé. Les ordres démarrés ensuite compteront dans le bilan.'}
          </p>
          <Button variant="default" className="h-auto max-w-full whitespace-normal" disabled={offline || busy || !progress.bound}
            wait={wait} during="Confirmation…" onClick={() => send({ act: 'learn', id: one.id, revision: progress.revision, change: { kind: 'activate' } })}>
            {stage === 'unknown' ? 'Vérifier la fusion et confirmer la mise en service' : 'Confirmer la mise en service'}
          </Button>
          <WaitingLine wait={wait} problem={problem} />
        </div>
      )}
      {verdict && (
        <>
          <p className="m-0 font-medium">{verdicts[verdict.value]}{judgedAt != null && ` · noté ${dated('à', judgedAt, now)}`}</p>
          <p className="m-0 whitespace-pre-line">{verdict.finding}</p>
          {verdict.orders.length > 0 && <p className="m-0 text-muted-foreground">Ordres témoins · {verdict.orders.map((id) => witnessName(progress, id)).join(', ')}</p>}
        </>
      )}
      {rollback && <StatusLabel tone="warning">Examine un retour en arrière avec un test de régression. Aucun changement automatique.</StatusLabel>}
      {stage === 'observing' && awaitsReview(progress, Date.parse(now)) && (progress.comparison?.after?.orders ?? 0) < progress.horizon && (
        <p className="m-0 text-muted-foreground">
          Trop peu de données pour conclure.
          {missing != null && missing > 0 && ` ${missing} ${missing > 1 ? 'ordres' : 'ordre'} sans mesure.`}
          {' '}Tu peux choisir « Résultat incertain » et revoir ce bilan plus tard.
        </p>
      )}
      {active && (editing ? <Review {...props} close={() => setEditing(false)} /> : (
        <div>
          <Button variant="outline" disabled={offline} onClick={() => setEditing(true)}>{verdict ? 'Revoir le bilan' : 'Dresser le bilan'}</Button>
        </div>
      ))}
    </div>
  );
}
