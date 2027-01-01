import type { ReactNode, Ref } from 'react';
import { StatusLabel } from '#components/status-label';
import { Turning } from '#components/turning';
import { Button, useLate } from '#components/ui/button';
import { figure } from './pull';
import type { SinceReadStatus } from './useSinceRead';

export type ChangeView = 'all' | 'since';

/** Segmented choice between « Depuis ta lecture » and « Tout », reusing the window's segmented control. */
export function SinceSwitch({
  view,
  allCount,
  sinceCount,
  onSwitch,
  allRef,
  sinceRef,
  ref,
}: {
  view: ChangeView;
  allCount?: number;
  sinceCount?: number;
  onSwitch: (next: ChangeView) => void;
  allRef?: Ref<HTMLButtonElement>;
  sinceRef?: Ref<HTMLButtonElement>;
  ref?: Ref<HTMLDivElement>;
}) {
  return (
    <div ref={ref} data-part="since-switch" className="px-(--inset) pb-3">
      <div className="result-seg" role="group" aria-label="Affichage du changement">
        <button
          ref={sinceRef}
          type="button"
          aria-pressed={view === 'since'}
          onClick={() => onSwitch('since')}
        >
          Depuis ta lecture{sinceCount !== undefined ? ` (${figure(sinceCount)})` : ''}
        </button>
        <button
          ref={allRef}
          type="button"
          aria-pressed={view === 'all'}
          onClick={() => onSwitch('all')}
        >
          Tout{allCount !== undefined ? ` (${figure(allCount)})` : ''}
        </button>
      </div>
    </div>
  );
}

/** One-line notices for rewritten branches and incomplete comparisons. */
export function SinceNotices({ rewritten, truncated }: { rewritten: boolean; truncated: boolean }) {
  if (!rewritten && !truncated) return null;
  return (
    <div className="grid gap-1.5 px-(--inset) pb-3">
      {rewritten && (
        <p data-part="since-rewritten" className="m-0 text-sm text-muted-foreground">
          Branche réécrite : les fichiers listés sont ceux dont le changement propre diffère, avec leur patch entier contre la base.
        </p>
      )}
      {truncated && (
        <StatusLabel as="p" tone="warning" data-part="since-truncated" className="m-0 text-sm">
          Réponse incomplète : la limite de comparaison a été atteinte, certains fichiers peuvent manquer.
        </StatusLabel>
      )}
    </div>
  );
}

/** Notice shown above the whole change when the previously read commit is no longer in the pull request. */
export function SinceGone() {
  return (
    <div className="px-(--inset) pb-3">
      <StatusLabel as="p" role="status" tone="warning" data-part="since-gone" className="m-0 text-sm">
        La version que tu avais lue n’est plus dans cette PR.
      </StatusLabel>
    </div>
  );
}

/** Delayed loader for reading « Depuis ta lecture », silent for the first 300 ms. */
export function SinceLoading({ busy }: { busy: boolean }) {
  const late = useLate(busy);
  return (
    <p role="status" data-part="since-loading" className="m-0 min-h-6 px-(--inset) pb-3 text-sm text-muted-foreground">
      {late && (
        <>
          <Turning className="mr-2 inline align-[-0.15em]" />
          Lecture des changements…
        </>
      )}
    </p>
  );
}

/** Shown when nothing changed since the last read, with « Tout » one press away. */
export function SinceEmpty({
  truncated,
  allCount,
  onShowAll,
}: {
  truncated: boolean;
  allCount?: number;
  onShowAll: () => void;
}) {
  return (
    <div data-part="since-empty" className="flex flex-wrap items-center gap-3 px-(--inset) pb-3 text-sm text-muted-foreground">
      <p role="status" className="m-0">
        {truncated ? 'Aucun changement trouvé dans la partie lue.' : 'Rien n’a changé depuis ta lecture.'}
      </p>
      <Button variant="outline" className="phone:min-h-11" onClick={onShowAll}>
        Voir tout{allCount !== undefined ? ` (${figure(allCount)})` : ''}
      </Button>
    </div>
  );
}

/** Error, moved head, refused, or offline state for « Depuis ta lecture », with « Réessayer » when retryable. */
export function SinceProblem({
  status,
  stale,
  busy,
  onRetry,
  toFiles,
  inline = false,
}: {
  status: SinceReadStatus;
  stale: boolean;
  busy: boolean;
  onRetry: () => Promise<void> | void;
  toFiles?: ReactNode;
  inline?: boolean;
}) {
  const disabled = busy || stale;
  if (status === 'changed') {
    return (
      <p role="status" data-part="since-changed" className="m-0 px-(--inset) pb-3 text-sm text-muted-foreground">
        Un nouveau commit vient d’arriver. Il sera lu au prochain relevé.
      </p>
    );
  }
  if (status === 'refused') {
    return (
      <div data-part="since-refused" className="grid gap-2 px-(--inset) pb-3 text-sm text-muted-foreground">
        <p role="status" className="m-0">
          Cette PR n’est plus accessible ici.
        </p>
        {toFiles}
      </div>
    );
  }
  return (
    <p
      role="status"
      data-part="since-problem"
      className={inline ? 'm-0 text-sm text-muted-foreground' : 'm-0 px-(--inset) pb-3 text-sm text-muted-foreground'}
    >
      {stale ? 'Lecture indisponible pour le moment.' : 'Impossible de lire les changements depuis ta lecture.'}{' '}
      <Button
        variant="link"
        className="border-0 p-0 text-sm text-foreground phone:min-h-11"
        aria-disabled={disabled}
        during="Lecture…"
        onClick={() => (disabled ? undefined : onRetry())}
      >
        Réessayer
      </Button>
    </p>
  );
}
