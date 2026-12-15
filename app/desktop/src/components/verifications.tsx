import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Fragment } from 'react';
import { verificationRecourse, type OmittedSummary, type Target, type VerificationItem } from '../board';

function plural(n: number, singular: string, pluralForm: string) {
  return `${n} ${n > 1 ? pluralForm : singular}`;
}

function moreSummary(others: number, omitted: number) {
  if (others > 0 && omitted > 0) {
    return `${plural(others, 'autre point', 'autres points')} à vérifier · ${omitted} hors du relevé`;
  }
  if (others > 0) return `${plural(others, 'autre point', 'autres points')} à vérifier`;
  return `${plural(omitted, 'autre besoin', 'autres besoins')} hors du relevé`;
}

function RemainingList({
  items,
  omitted,
  recourse,
}: {
  items: VerificationItem[];
  omitted: OmittedSummary;
  recourse?: React.ReactNode;
}) {
  return (
    <div className="space-y-2 pt-1">
      {items.length > 0 && (
        <ul className="m-0 list-none space-y-1.5 p-0">
          {items.map((item) => (
            <li
              key={item.key}
              className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5 border-t border-border/60 pt-1.5 text-sm/5 first:border-t-0 first:pt-0"
            >
              <span className="min-w-0 flex-1 text-foreground">
                <span className="font-medium">{item.title}</span>
                {item.detail && <span className="text-xs text-muted-foreground"> · {item.detail}</span>}
              </span>
              <span className="text-xs text-muted-foreground">{item.kindLabel}</span>
            </li>
          ))}
        </ul>
      )}
      {omitted.total > 0 && (
        <p className="m-0 border-t border-border/60 pt-1.5 text-xs/5 text-muted-foreground first:border-t-0 first:pt-0">
          Hors de ce relevé · {omitted.breakdown.join(' · ')}.
        </p>
      )}
      {recourse && <p className="m-0 text-xs/5 text-muted-foreground">{recourse}</p>}
    </div>
  );
}

/**
 * Pure summary view of non-question owner verifications (unknown outcomes, proposals,
 * blocked panes, trust checks) and omitted counts. Never invents IDs, links or actions.
 */
export function VerificationsSection({
  verifications,
  omitted,
  target,
  compact,
  openQueue,
  openAccess,
  openBlockages,
}: {
  verifications: VerificationItem[];
  omitted: OmittedSummary;
  target: Target;
  compact: boolean;
  openQueue?: () => void;
  /** Checks the repositories themselves. This summary only counts some of them. */
  openAccess?: () => void;
  /** Observes the agents themselves, at one time. This summary only names some of them. */
  openBlockages?: () => void;
}) {
  if (verifications.length === 0 && omitted.total === 0) return null;
  const { questions, unknown, proposals, blocked, trust } = omitted.counts;
  const inQueue = questions + unknown + proposals > 0 ||
    verifications.some(item => item.kind === 'unknown' || item.kind === 'proposal');
  const some = (kind: VerificationItem['kind']) => verifications.some(item => item.kind === kind);
  const waiting = blocked > 0 || some('blocked');
  const distrusted = trust > 0 || some('trust');
  const consult = inQueue && openQueue;
  const agents = waiting && openBlockages;
  const access = distrusted && openAccess;
  const routes = [
    consult && { label: 'Consulter les demandes', open: consult },
    agents && { label: 'Voir les agents bloqués', open: agents },
    access && { label: 'Voir les accès par dépôt', open: access },
  ].filter((route) => !!route);
  // What no button reaches keeps its terminal guidance, named as such.
  const left = [
    inQueue && !consult && 'Autres points',
    agents
      ? distrusted && !access && 'Accès à vérifier'
      : access
        ? waiting && 'Agents bloqués'
        : (waiting || distrusted) && 'Agents bloqués et accès',
  ].filter(Boolean);
  const recourse = routes.length > 0 ? (
    <>
      {routes.map(({ label, open }, i) => (
        <Fragment key={label}>
          {i > 0 && ' · '}
          <Button variant="link" className="h-auto p-0 text-sm text-foreground" onClick={open}>
            {label}
          </Button>
        </Fragment>
      ))}
      {left.length > 0 && <span className="block">{left.join(' · ')} · {verificationRecourse(target)}</span>}
    </>
  ) : verificationRecourse(target);
  const singleClass = routes.length > 0 && omitted.breakdown.length === 1;
  const missing = singleClass ? omitted.breakdown[0] : plural(omitted.total, 'besoin', 'besoins');
  const guidance = (
    <>
      {!singleClass && <p className="m-0 text-sm/5 text-foreground">{omitted.breakdown.join(' · ')}.</p>}
      <p className="m-0 text-xs/5 text-muted-foreground">{routes.length === 0 && 'Résumé seul · '}{recourse}</p>
    </>
  );
  const [primary, ...others] = verifications;
  const hasMore = others.length > 0 || (verifications.length > 0 && omitted.total > 0);

  if (compact) {
    return (
      <section
        data-anchor
        data-part="verifications"
        data-target="verifications"
        aria-label="Points à vérifier"
        className="mb-3 grid gap-1.5 short:mb-2"
      >
        <div data-part="verification-lead" className="grid gap-1 rounded-xl bg-surface-subtle px-3.5 py-2.5">
          {primary ? (
            <>
              <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
                <StatusLabel as="span" tone="warning" className="text-xs font-semibold">
                  {primary.kindLabel}
                </StatusLabel>
                <h2 className="m-0 min-w-0 flex-1 text-sm/5 font-medium text-foreground">
                  {primary.title}
                  {primary.detail ? (
                    <span className="font-normal text-muted-foreground"> · {primary.detail}</span>
                  ) : null}
                </h2>
              </div>
              {hasMore ? (
                <Disclosure
                  item
                  data-target="verifications:more"
                  className="border-0 py-0 open:pb-0.5"
                  summary={moreSummary(others.length, omitted.total)}
                >
                  <RemainingList items={others} omitted={omitted} recourse={recourse} />
                </Disclosure>
              ) : (
                <p className="m-0 text-xs/5 text-muted-foreground">
                  {primary.note} {recourse}
                </p>
              )}
            </>
          ) : (
            <>
              <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
                <StatusLabel as="span" tone="warning" className="text-xs font-semibold">
                  Relevé incomplet
                </StatusLabel>
                <h2 className="m-0 min-w-0 flex-1 text-sm/5 font-medium text-foreground">
                  {missing} hors de ce relevé
                </h2>
              </div>
              {guidance}
            </>
          )}
        </div>
      </section>
    );
  }

  return (
    <section
      data-anchor
      data-part="verifications"
      data-target="verifications"
      aria-label="À vérifier"
      className="mb-3 grid gap-2 short:mb-2"
    >
      <article data-part="verification-lead" className="decision-surface grid gap-1.5">
        {primary ? (
          <>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <StatusLabel as="p" tone="warning" className="m-0 font-semibold">
                {primary.kindLabel}
              </StatusLabel>
              {hasMore && (
                <span className="text-xs text-muted-foreground tabular-nums">
                  {omitted.total > 0
                    ? `${plural(verifications.length, 'affiché', 'affichés')} · +${omitted.total} hors relevé`
                    : `1 sur ${verifications.length}`}
                </span>
              )}
            </div>
            <h2 className="m-0 text-base/6 font-semibold tracking-tight text-foreground">{primary.title}</h2>
            {primary.detail && <p className="m-0 text-xs text-muted-foreground">{primary.detail}</p>}
            <p className="m-0 text-xs/5 text-muted-foreground">{primary.note}</p>
            <p className="m-0 text-xs/5 text-muted-foreground">{recourse}</p>
          </>
        ) : (
          <>
            <StatusLabel as="p" tone="warning" className="m-0 font-semibold">
              Relevé incomplet
            </StatusLabel>
            <h2 className="m-0 text-base/6 font-semibold tracking-tight text-foreground">
              {missing} hors de ce relevé
            </h2>
            {guidance}
          </>
        )}
      </article>

      {hasMore && (
        <Disclosure
          item
          data-target="verifications:more"
          className="rounded-xl border-0 bg-surface-subtle px-3.5 py-0.5 open:pb-2.5"
          summary={moreSummary(others.length, omitted.total)}
        >
          <RemainingList items={others} omitted={omitted} />
        </Disclosure>
      )}
    </section>
  );
}
