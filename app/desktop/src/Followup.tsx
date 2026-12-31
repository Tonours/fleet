import { useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { CopyButton } from '#components/copy-button';
import { Button, type Wait } from '#components/ui/button';
import { dateLabel } from './board';
import type { Pull, ReviewResult } from './proofs';
import { until, WaitingLine } from './waiting-line';

export type ReviewWatch = Pull & {
  issue: string;
  identifier?: string;
  request: string;
  head: string;
  phase: string;
  detail?: string;
  attempted?: number;
  observed?: number;
  due: number;
  stopped?: string;
};
export type Activity = {
  id: number;
  kind: string;
  head: string;
  at: number;
  outcome: string;
  reference?: string;
};

const phases: Record<string, string> = {
  repeated: 'Plusieurs reprises sur cette révision. Vérifie le travail avant de poursuivre.',
  scheduled: 'Lecture de la PR prévue.',
  waiting: 'En attente de la première livraison.',
  active: 'En veille sur les nouveaux retours GitHub.',
  disabled: 'Suivi automatique désactivé sur le daemon.',
  stalled: 'Suivi à vérifier. La lecture prévue est en retard.',
  unavailable: 'Suivi à vérifier. La dernière lecture de GitHub a échoué.',
  inspect: 'Un retour nécessite ta vérification sur GitHub.',
  worker: 'En attente d’un intervenant autorisé pour cette PR.',
  starting: 'Préparation de la reprise du travail.',
  working: 'Traitement des retours et reprise des vérifications.',
  paused: 'Actions suspendues. Vérifie la mission et le périmètre autorisé.',
  decision: 'Une décision produit reste ouverte. Consulte Fleet ou la demande de review.',
  changed: 'Nouvelle lecture nécessaire avant de poursuivre.',
  mergeability: 'GitHub n’a pas encore confirmé l’absence de conflit.',
  conflicting: 'Un conflit de fusion reste à résoudre sur la PR.',
  ci: 'En attente de la réussite des contrôles GitHub.',
  checks: 'Vérifications à refaire dans le résultat de la PR.',
  publication: 'Mise à jour des vérifications dans la PR.',
  reply: 'Réponse publiée sur GitHub. Vérification des retours suivants.',
  destination: 'Destination Slack à vérifier. Aucun autre destinataire ne sera choisi.',
  unknown: 'Livraison à vérifier. Aucun renvoi automatique.',
  conflict: 'La section publiée a changé. Vérifie son contenu sur GitHub.',
  approved: 'PR approuvée. Aucune relance prévue sur cette révision.',
  updated: 'Nouvelle lecture demandée dans la conversation d’origine.',
  withdrawn: 'Suivi retiré.',
  closed: 'PR fermée. Suivi arrêté.',
  merged: 'PR fusionnée. Suivi arrêté.',
};
/** A follow-up needs inspection, or this window does not know its phase. */
export const doubtful = ({ phase }: ReviewWatch) =>
  ['stalled', 'unavailable', 'unknown', 'inspect', 'destination', 'decision', 'conflict'].includes(phase) ||
  !Object.hasOwn(phases, phase);

const actions: Record<string, string> = {
  retired: 'Question retirée par le propriétaire',
  inspected: 'Retour traité manuellement',
  approved: 'Approbation GitHub observée',
  assignment: 'Retours attribués',
  report: 'Compte rendu',
  publication: 'Publication des vérifications',
  reminder: 'Relance Slack',
  reply: 'Réponse GitHub',
  completed: 'Retour traité',
  revalidate: 'Contrôles redemandés',
  recheck: 'Révision remplacée',
  cancel: 'Travail arrêté',
};
const outcomes: Record<string, string> = {
  verified: 'confirmé',
  recorded: 'enregistré',
  unknown: 'à vérifier',
  refused: 'refusé',
  released: 'blocage levé',
};

export function Followup({
  watch: w,
  at,
  inspect,
  consult,
  inside,
  inspected,
}: {
  watch: ReviewWatch;
  /** The snapshot the dates are read against. */
  at: string;
  inspect?: ReviewResult;
  consult?: ReviewResult;
  /** Shown in the dialog of this PR, which already names it. */
  inside?: boolean;
  /** The link to the feedback stands next to this block. */
  inspected?: boolean;
}) {
  // Without proofs the request itself stays reachable.
  const show = inspect ?? consult;
  const running = !w.stopped && !['disabled', 'waiting'].includes(w.phase);
  const link = w.detail?.startsWith('https://') ? w.detail : undefined;
  return (
    <article data-part="followup" className="my-3">
      {!inside && (
        <b>
          {w.repo} #{w.number}
        </b>
      )}
      {w.identifier && <p>Mission {w.identifier}</p>}
      <StatusLabel
        as="p"
        tone={doubtful(w) ? 'warning' : undefined}
        className="text-sm/5"
      >
        {Object.hasOwn(phases, w.phase) ? phases[w.phase] : 'État du suivi à vérifier.'}
      </StatusLabel>
      {w.detail && !link && <p>{w.detail}</p>}
      {link && !inspected && <CopyButton value={link} label="Copier le lien du retour" />}
      <small>
        {w.observed ? 'Dernière lecture réussie · ' + dateLabel(w.observed, at) : 'Aucune lecture confirmée.'}
        {w.attempted ? ' · Tentative · ' + dateLabel(w.attempted, at) : ''}
        {running &&
          (w.due ? ' · Prochaine lecture prévue · ' + dateLabel(w.due, at) : ' · Première lecture prévue')}
      </small>
      <Disclosure summary="Détails techniques" className="border-0 text-sm">
        {!w.identifier && <p>Mission {w.issue}</p>}
        <p>Révision {w.head}</p>
        {w.phase === 'decision' && (
          <p>
            Si Fleet ne permet pas de répondre, vérifie la question avec{' '}
            <code>fleet context --question</code>.
          </p>
        )}
      </Disclosure>
      {show && (
        <Button
          variant="outline"
          className="mt-2 flex"
          onClick={() => show({ repo: w.repo, number: w.number })}
        >
          {inspect ? 'Voir le résultat et le suivi' : 'Consulter la demande existante'}
        </Button>
      )}
    </article>
  );
}

export function ActivityLog({
  at,
  items,
  audience,
  older,
}: {
  at: string;
  items: Activity[];
  audience: string;
  older: (before: number) => Promise<Activity[]>;
}) {
  const [extra, setExtra] = useState<Activity[]>([]);
  const [hasMore, setMore] = useState(items.length > 10);
  const [sent, say] = useState<Wait>();
  const [failed, fail] = useState(false);
  const lines = [...items.slice(0, 10), ...extra];
  async function load() {
    try {
      const after = await until(older(lines.at(-1)!.id), { says: 'Fleet lit l’activité.', told: say });
      setExtra([...extra, ...after.slice(0, 10)]);
      setMore(after.length > 10);
      fail(false);
    } catch {
      fail(true);
    }
  }
  return (
    <Disclosure summary="Activité du suivi">
      {lines.map((a) => (
        <p key={a.id}>
          {actions[a.kind] ?? a.kind} · {outcomes[a.outcome] ?? a.outcome}
          {a.kind === 'reminder' && ' · ' + audience}
          <br />
          <small>
            {dateLabel(a.at, at)} · {a.head.slice(0, 8)}{' '}
            {a.reference && a.reference !== a.head ? ' · ' + a.reference : ''}
          </small>
        </p>
      ))}
      {failed && <p>Lecture impossible. Réessaie plus tard.</p>}
      {hasMore && (
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" disabled={!!sent} during="Lecture…" onClick={load}>
            Activité plus ancienne
          </Button>
          <WaitingLine wait={sent} />
        </div>
      )}
    </Disclosure>
  );
}
