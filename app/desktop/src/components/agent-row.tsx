import type { ObservedAgent } from '../agents';
import { PullLink, References } from '../WebLink';
import { Dot } from './dot';

const colors = {
  attention: 'text-foreground',
  success: 'text-success',
  destructive: 'text-destructive',
  warning: 'text-warning',
  muted: 'text-muted-foreground',
};

/** A section-only row opens a filtered list from the rail. In that list it has no detail action. */
export function AgentRow({
  item, compact = false, onInspect,
}: {
  item: ObservedAgent;
  compact?: boolean;
  onInspect: (item: ObservedAgent) => void;
}) {
  const context = [item.project, item.source !== 'member' && item.sourceLabel, item.discriminator]
    .filter(Boolean).join(' · ');
  const details = [context, ...item.beside].filter(Boolean).join(' · ');
  const whole = item.fullName ?? undefined;
  const waiting = !item.workObservedInvalid && item.waitingSummary;
  const step = !item.workObservedInvalid && !waiting && item.nextStep;
  const mission = item.missionName !== item.name && item.missionName;
  const summary = step || item.tool || (!waiting && mission);
  const pull = item.pull;
  const showPull = pull && !(summary && new RegExp(`#${pull.number}(?!\\d)`).test(summary));
  const result = item.verifiedResult;
  return (
    <li className="relative grid min-w-0 gap-1 py-3 wrap-anywhere has-[:hover:enabled]:bg-accent/50 motion-safe:transition-colors">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <Dot tone={item.presentTone} />
        {compact || item.route === 'detail' ? (
          <button
            type="button"
            aria-label={[item.name, context, item.route === 'section' && 'Filtrer les activités'].filter(Boolean).join(' · ')}
            title={whole}
            onClick={() => onInspect(item)}
            className="min-w-0 max-w-[90%] cursor-pointer rounded-sm text-left text-sm/5 font-medium text-foreground after:absolute after:inset-0 hover:underline focus-visible:-outline-offset-2"
          >
            {item.name}
          </button>
        ) : (
          <span className="min-w-0 text-sm/5 font-medium" title={whole}>{item.name}</span>
        )}
        <span className={`ml-auto text-sm ${colors[item.presentTone]}`}>{item.present}</span>
      </div>
      {(details || summary || showPull) && (
        <div className="pl-4 text-sm text-muted-foreground [&_button]:relative">
          {details}
          {summary && summary !== item.project && (
            <>{details && ' · '}<References text={summary} repo={pull?.repo} /></>
          )}
          {showPull && (
            <>{(details || summary) && ' · '}<PullLink repo={pull.repo} number={pull.number} /></>
          )}
        </div>
      )}
      {waiting && <p className="m-0 pl-4 text-sm/5 text-warning">{waiting}</p>}
      {item.workObservedInvalid && (
        <p className="m-0 pl-4 text-sm/5 text-warning">Horodatage de l’annonce non vérifié.</p>
      )}
      {!compact && result && (
        <p className="m-0 pl-4 text-sm/5 text-muted-foreground tabular-nums">
          Dernière réussite vérifiée · {[result.label, result.sourceLabel, result.shortRevision].filter(Boolean).join(' · ')}
        </p>
      )}
    </li>
  );
}
