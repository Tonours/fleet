import type { ObservedAgent } from '../agents';
import { PullLink, References } from '../WebLink';

const colors = {
  success: ['bg-success', 'text-success'],
  destructive: ['bg-destructive', 'text-destructive'],
  warning: ['bg-warning', 'text-warning'],
  muted: ['bg-muted-foreground', 'text-muted-foreground'],
};

/** A section-only row opens a filtered list from the rail. In that list it has no detail action. */
export function AgentRow({
  item, compact = false, onInspect,
}: {
  item: ObservedAgent;
  compact?: boolean;
  onInspect: (item: ObservedAgent) => void;
}) {
  const [dot, text] = colors[item.tone];
  const context = [item.project, item.source !== 'member' && item.sourceLabel, item.discriminator]
    .filter(Boolean).join(' · ');
  const waiting = !item.workObservedInvalid && item.waitingSummary;
  const step = !item.workObservedInvalid && !waiting && item.nextStep;
  const summary = step || item.tool || (!waiting && item.missionTitle);
  const pull = item.pull;
  const showPull = pull && !(summary && new RegExp(`#${pull.number}(?!\\d)`).test(summary));
  const result = item.verifiedResult;
  return (
    <li className="relative grid min-w-0 gap-1 py-2.5 wrap-anywhere has-[:hover:enabled]:bg-accent/50 motion-safe:transition-colors">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
        <span aria-hidden className={`size-1.5 shrink-0 rounded-full ${dot}`} />
        {compact || item.route === 'detail' ? (
          <button
            type="button"
            aria-label={[item.name, context, item.route === 'section' && 'Filtrer les activités'].filter(Boolean).join(' · ')}
            onClick={() => onInspect(item)}
            className="min-w-0 max-w-[90%] cursor-pointer rounded-sm text-left text-sm/5 font-medium text-foreground after:absolute after:inset-0 hover:underline focus-visible:-outline-offset-2"
          >
            {item.name}
          </button>
        ) : (
          <span className="min-w-0 text-sm/5 font-medium">{item.name}</span>
        )}
        <span className={`ml-auto text-[0.8125rem]/5 ${text}`}>{item.statusLabel}</span>
      </div>
      {(context || summary || showPull) && (
        <div className="pl-3.5 text-[0.8125rem]/5 text-muted-foreground [&_button]:relative">
          {context}
          {summary && summary !== item.project && (
            <>{context && ' · '}<References text={summary} repo={pull?.repo} /></>
          )}
          {showPull && (
            <>{(context || summary) && ' · '}<PullLink repo={pull.repo} number={pull.number} /></>
          )}
        </div>
      )}
      {waiting && <p className="m-0 pl-3.5 text-sm/5 text-warning">{waiting}</p>}
      {item.workObservedInvalid && (
        <p className="m-0 pl-3.5 text-sm/5 text-warning">Horodatage de l’annonce non vérifié.</p>
      )}
      {!compact && result && (
        <p className="m-0 pl-3.5 text-sm/5 text-muted-foreground tabular-nums">
          Dernière réussite vérifiée · {[result.label, result.sourceLabel, result.shortRevision].filter(Boolean).join(' · ')}
        </p>
      )}
    </li>
  );
}
