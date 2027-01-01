import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, type Wait } from '#components/ui/button';
import { dated } from './board';
import { ordersOf } from './factory';
import { adds, seenIn, troubleOf, type RuleHealth } from './line';
import { WaitingLine } from './waiting-line';

const names: Record<string, string> = {
  guidance: 'Consignes', steps: 'Étapes', keep: 'Noms réservés', reviewers: 'Relecteurs', wakes: 'Réveils',
  dismissed: 'Décisions', threatAlways: 'Relecture de sécurité',
};
const advice = {
  promote: 'Le problème revient. Envisage un test ou un contrôle automatique.',
  consolidate: 'La limite est atteinte. Vérifie si des règles peuvent être regroupées.',
  retire: 'Le problème n’est plus réapparu dans la fenêtre. Vérifie si cette consigne reste utile.',
};

interface Props {
  health: RuleHealth;
  now: string;
  guidance: string[];
  remove: (label: string) => void;
  refuse: (one: { id: string }) => void;
  disabled: boolean;
  dismissal?: { id: string; wait?: Wait; problem?: string };
}

export function RuleHistory({ health, now, guidance, remove, refuse, disabled, dismissal }: Props) {
  const { rules, capacity, blocked, sample } = health;
  if (!rules.length && !blocked.length) return null;
  return (
    <div className="grid min-w-0 gap-3 text-sm/5">
      {blocked.length > 0 && (
        <section aria-label="Propositions en attente de place">
          <StatusLabel tone="warning">{blocked.length === 1 ? 'Cette proposition dépasse une limite ou entre en conflit avec la ligne.' : 'Ces propositions dépassent une limite ou entrent en conflit avec la ligne.'}</StatusLabel>
          <ul className="m-0 mt-1 grid list-none gap-1 p-0">
            {blocked.map((one) => (
              <li key={one.id} className="grid min-w-0 justify-items-start gap-1 wrap-anywhere">
                <span>{troubleOf(one)} · {seenIn(one)}</span>
                {one.add && <span className="text-muted-foreground">{adds({ ...one, add: one.add })}</span>}
                <Button variant="ghost" disabled={disabled} wait={dismissal?.id === one.id ? dismissal.wait : undefined} onClick={() => refuse(one)}>Écarter</Button>
                {dismissal?.id === one.id && <WaitingLine wait={dismissal.wait} problem={dismissal.problem} />}
              </li>
            ))}
          </ul>
        </section>
      )}
      <Disclosure summary={`Suivi des règles · ${ordersOf(sample)}`}>
        <p className="text-muted-foreground">
          Les dates indiquent quels ordres ont reçu la règle. Elles ne disent pas si l’agent l’a suivie.
          {sample >= health.limit && ' Historique limité.'}
        </p>
        <p className="tabular-nums">
          {Object.entries(capacity).map(([field, room]) => `${names[field] ?? field} ${room.used}/${room.max}`).join(' · ')}
        </p>
        <ul className="m-0 grid list-none gap-4 p-0">
          {rules.map(({ field, label, exposures, since, lastUsed, lastHit, recurrences, eligible, suggestion }) => (
            <li key={field + label} className="grid min-w-0 justify-items-start gap-1">
              <strong className="wrap-anywhere">{names[field] ?? field} · {label}</strong>
              <span className="text-muted-foreground">
                Transmise à {ordersOf(exposures)}{since != null && ` ${dated('depuis', since, now)}`}
                {lastUsed != null && ` · dernière fois ${dated('à', lastUsed, now)}`}.
              </span>
              <span>
                {eligible ? `Récurrences · ${recurrences} sur ${eligible}`
                  : recurrences ? `Récurrences observées · ${recurrences}, couverture inconnue` : 'Récurrence non mesurée'}
                {lastHit != null && ` · dernière fois ${dated('à', lastHit, now)}`}
              </span>
              {suggestion && <span>{advice[suggestion]}</span>}
              {suggestion === 'retire' && field === 'guidance' && guidance.includes(label) && (
                <Button variant="outline" disabled={disabled} onClick={() => remove(label)}>Retirer du brouillon</Button>
              )}
            </li>
          ))}
        </ul>
      </Disclosure>
    </div>
  );
}
