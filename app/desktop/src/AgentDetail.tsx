import { useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { ToolLine, ToolMenu } from '#components/tool-menu';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import type { ObservedAgent, ObservedRoster } from './agents';
import { dated, dateLabel } from './board';
import { References, WebLink } from './WebLink';

type When = (ms: number | string, word?: Parameters<typeof dated>[0]) => string;

/** The thread's terminal, its declaration, its verified result and its links. */
function Facts({ item, roster, when }: {
  item: ObservedAgent;
  roster: ObservedRoster;
  when: When;
}) {
  const declared = !!item.phaseLabel || !!item.nextStep || !!item.correction || item.dependencies.length > 0;
  const labels = [item.missionTitle, item.slugTitle !== item.missionTitle && item.slugTitle].filter(Boolean).join(' · ');
  const empty = [
    !declared && 'Aucune phase déclarée dans ce relevé',
    !item.verifiedResult && 'Aucune réussite vérifiée pour ce fil dans ce relevé',
  ].filter(Boolean).join(' · ');
  const states = [...new Set([item.silence, item.terminalStateLabel, item.threadStateLabel])]
    .filter((label) => label && label !== item.statusLabel)
    .join(' · ');
  const source = [
    item.discriminator,
    item.sourceLabel,
    `${roster.stale ? 'Dernier relevé' : 'Relevé'} ${roster.ofTime}`,
  ].filter(Boolean).join(' · ');
  return (
    <div className="grid gap-2.5">
      {roster.staleNotice && (
        <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
          {roster.staleNotice}
        </StatusLabel>
      )}
      {roster.partialNotice && <p className="m-0 text-sm/5 text-muted-foreground">{roster.partialNotice}</p>}
      <section className="grid gap-1 rounded-xl border px-3 py-2.5">
        <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">État du terminal</h3>
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <StatusLabel
            tone={item.tone}
            className="text-sm/5 font-medium"
          >
            {item.statusLabel}
          </StatusLabel>
          {item.harness && <span className="text-xs/5 text-muted-foreground">{item.harness}</span>}
        </div>
        <p className="m-0 text-xs/5 text-muted-foreground tabular-nums">{source}</p>
        {states && <p className="m-0 text-sm/5 text-foreground">{states}</p>}
        {item.tool && (
          <p className="m-0 text-xs/5 text-muted-foreground">
            Dernier outil observé · {item.tool}
            {item.toolAt != null ? ` (${when(item.toolAt)})` : ''}
          </p>
        )}
      </section>

      {declared && (
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
          <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
            Déclaration de l’agent
          </h3>
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <span className="text-sm/5 font-medium text-foreground">
              {item.phaseLabel ?? 'Annonce de l’agent'}
            </span>
            {item.workObservedAt != null && (
              <span className="text-xs/5 text-muted-foreground tabular-nums">
                Annoncé {when(item.workObservedAt, 'à')}
              </span>
            )}
          </div>
          {item.workObservedInvalid && (
            <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
              Horodatage de l’annonce non vérifié.
            </StatusLabel>
          )}
          {item.nextStep && (
            <p className="m-0 text-sm/5 text-foreground">
              Prochaine étape · <References text={item.nextStep} repo={item.pull?.repo} />
            </p>
          )}
          {item.correction && (
            <p className="m-0 text-sm/5 text-foreground">
              Correction déclarée · <References text={item.correction} repo={item.pull?.repo} />
            </p>
          )}
          {item.dependencies.length > 0 && (
            <ul className="m-0 list-none space-y-1.5 border-t border-border pt-2 p-0">
              {item.dependencies.map((dep, i) => (
                <li key={`${dep.kind}:${dep.label}:${i}`} className="grid gap-0.5 text-sm/5">
                  <div className="flex flex-wrap items-baseline justify-between gap-2">
                    <StatusLabel
                      tone={dep.failed ? 'destructive' : 'warning'}
                      className="text-sm/5 font-medium"
                    >
                      {dep.label}
                    </StatusLabel>
                    {dep.since != null ? (
                      <span className="text-xs/5 text-muted-foreground tabular-nums">
                        {when(dep.since, 'Depuis')}
                      </span>
                    ) : dep.sinceInvalid ? (
                      <span className="text-xs/5 text-warning">Date non vérifiée</span>
                    ) : null}
                  </div>
                  {dep.reason && <p className="m-0 text-sm/5 text-muted-foreground">{dep.reason}</p>}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}

      {item.verifiedResult && (
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
          <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
            Dernière réussite vérifiée (ce fil)
          </h3>
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <StatusLabel tone="success" className="text-sm/5 font-medium">
              {item.verifiedResult.label}
            </StatusLabel>
            <span className="text-xs/5 text-muted-foreground">
              Source · {item.verifiedResult.sourceLabel}
            </span>
          </div>
          <p className="m-0 text-sm/5 text-foreground tabular-nums">
            {item.verifiedResult.completedAt != null
              ? `Réussi ${when(item.verifiedResult.completedAt, 'à')}`
              : `Succès observé ${when(item.verifiedResult.observedAt, 'à')} · heure de fin inconnue`}
          </p>
          {item.verifiedResult.revision && (
            <p className="m-0 text-xs/5 text-muted-foreground">
              Révision ·{' '}
              <code className="rounded-xs bg-secondary px-1 py-0.5 text-foreground">
                {item.verifiedResult.shortRevision}
              </code>
              {item.verifiedResult.revision.length > 7 && (
                <span className="ml-1.5 break-all">{item.verifiedResult.revision}</span>
              )}
            </p>
          )}
          {item.verifiedResult.reference && (
            <p className="m-0 text-xs/5 text-muted-foreground">
              Référence · {item.verifiedResult.reference}
            </p>
          )}
        </section>
      )}

      {(labels || item.pull || item.ticket) && (
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
          <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">Mission et liens</h3>
          {labels && <p className="m-0 text-sm/5 text-foreground">{labels}</p>}
          {(item.pull || item.ticket) && (
            <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm/5">
              {item.pull && (
                <span>
                  PR · <WebLink href={item.pull.url} text={'#' + item.pull.number} />{' '}
                  <span className="text-xs/5 text-muted-foreground">({item.pull.repo})</span>
                </span>
              )}
              {item.ticket && (
                <span>
                  Ticket · <WebLink href={item.ticket.url} text={item.ticket.identifier} />
                  {item.ticket.title && (
                    <span className="text-xs/5 text-muted-foreground"> · {item.ticket.title}</span>
                  )}
                </span>
              )}
            </div>
          )}
        </section>
      )}
      {empty && <p className="m-0 px-3 text-xs/5 text-muted-foreground">{empty}.</p>}
    </div>
  );
}

/** « Détails »: its terminal, and « État et liens », which opens at once when there is no terminal to show. */
export function Details({ item, roster, at, about, jump }: {
  item: ObservedAgent;
  roster: ObservedRoster;
  at: string;
  /** Its whole name and its project. */
  about: string;
  /** Shows its terminal in herdr, when it can be. */
  jump?: () => void;
}) {
  const [open, show] = useState(false);
  const facts = () => show(true);
  const label = 'État et liens';
  return (
    <>
      {jump ? (
        <ToolMenu side="bottom" align="end" trigger={<Button variant="ghost">Détails</Button>}>
          <ToolLine tool={{ label: 'Ouvrir son terminal', open: jump }} />
          <ToolLine tool={{ label, open: facts }} />
        </ToolMenu>
      ) : (
        <Button variant="ghost" aria-haspopup="dialog" className="phone:min-h-11" onClick={facts}>
          Détails
        </Button>
      )}
      {open && (
        <Dialog
          label={label}
          header={
            <>
              <h2 className="m-0 text-sm/5 font-semibold text-foreground">{label}</h2>
              <p className="m-0">{about}</p>
            </>
          }
          close={() => show(false)}
          dismissible
        >
          <Facts item={item} roster={roster} when={(ms, word) => (word ? dated(word, ms, at) : dateLabel(ms, at))} />
        </Dialog>
      )}
    </>
  );
}
