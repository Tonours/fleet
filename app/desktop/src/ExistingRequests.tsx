import { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { exchange } from './dialogue';
import type { Scope } from './desktop';
import { focusTitle } from './modal';
import { presses } from './presses';
import type { Pull, ReviewResult } from './proofs';
import { identity, localRequests } from './requests';

/**
 * Review requests that no GitHub row leads to: GitHub is down, the row is gone,
 * or this daemon exposes requests without proofs.
 */
export function Requests({
  scope,
  active,
  listed,
  consult,
}: {
  scope: Scope;
  active: boolean;
  /** Pull requests whose row is shown and already opens their result. */
  listed: Pull[];
  consult: ReviewResult;
}) {
  const { desktop, prs } = scope.board;
  const [delivered, set] = useState<Pull[]>([]);
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  const [asked] = useState(presses);
  const section = useRef<HTMLElement>(null);
  const epoch = desktop.feed.cursor.epoch;
  useEffect(() => {
    if (!active || !desktop.dialogue || scope.disabled) return asked.end();
    let live = true;
    // Reading the general conversation neither opens it nor marks anything as read.
    exchange(scope, 'conversation', { epoch, conversation: 'global' })
      .then((page) => {
        if (!live) return;
        const held = section.current?.contains(document.activeElement);
        flushSync(() => {
          set((page.reviews ?? []).filter((w) => !w.stopped));
          fail(false);
        });
        // A request withdrawn in its dialog leaves the list with the focus.
        if (held && document.activeElement === document.body) focusTitle();
      })
      .catch((error) => {
        if (live && error !== 'refused') fail(true);
      })
      .finally(() => {
        if (live) asked.end();
      });
    return () => {
      live = false;
    };
  }, [active, desktop.dialogue, scope.disabled, prs?.readAt, attempt]);

  const rows = new Map<string, Pull>();
  for (const { repo, number } of [...localRequests(scope), ...(desktop.dialogue ? delivered : [])]) {
    const id = identity({ repo, number });
    if (!rows.has(id)) rows.set(id, { repo, number });
  }
  for (const pr of listed) rows.delete(identity(pr));
  const doubt = failed && desktop.dialogue;
  if (!rows.size && !doubt) return null;
  return (
    <section data-anchor data-part="requests" ref={section}>
      <h2>Demandes existantes</h2>
      <div className="min-w-0">
        {doubt && (
          <StatusLabel as="p" tone="warning" role="status">
            Demandes suivies non vérifiées{' '}
            <Button
              variant="outline"
              disabled={scope.disabled}
              during="Lecture…"
              onClick={() => {
                retry((n) => n + 1);
                return asked.wait();
              }}
            >
              Réessayer
            </Button>
          </StatusLabel>
        )}
        {[...rows.values()].map((pr) => (
          <div key={identity(pr)} data-pull={identity(pr)} className="flex flex-wrap items-center justify-between gap-2 py-2">
            <strong>
              {pr.repo} #{pr.number}
            </strong>
            <Button
              data-item
              variant="outline"
              aria-label={`Consulter la demande existante · ${pr.repo} #${pr.number}`}
              onClick={() => consult(pr)}
            >
              Consulter la demande existante
            </Button>
          </div>
        ))}
      </div>
    </section>
  );
}
