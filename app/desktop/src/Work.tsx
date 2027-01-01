import { useLayoutEffect, useRef, useState } from 'react';
import { Button } from '#components/ui/button';
import { dateLabel } from './board';
import type { DiscussionAction } from './Conversation';
import { pullKey, type Discuss, type Personal as PersonalPull, type Reading, type Scope } from './desktop';
import type { Tabs } from './inHand';
import { reconcileSheets } from './lonePull';
import type { ReviewResult } from './proofs';
import { identity } from './requests';
import { PersonalDetail } from './PersonalDetail';
import { PullLink } from './WebLink';

/** When GitHub last answered. Fleet reads it again by itself, so there is nothing to retry here. */
export function githubDate(board: Reading) {
  const at = board.prs?.readAt ?? board.sources.find((s) => s.name.toLowerCase() === 'github')?.readAt;
  return at ? 'Dernière lecture · ' + dateLabel(at, board.at) : 'Dernière lecture · date inconnue';
}

function parseIdentity(value: string): { repo: string; number: number } | null {
  const match = /^([^#]+)#(\d+)$/.exec(value);
  return match ? { repo: match[1], number: Number(match[2]) } : null;
}

type PersonalProps = Scope & {
  visible: boolean;
  active: boolean;
  /** Synchronously select a PR before layout focus runs (e.g. from the palette, Aujourd'hui, or a tab). */
  jump?: { pull: string; seq: number };
  /** What the owner has in hand: the page of each pull request stays as it was left. */
  held: Tabs;
  /** The one that this view shows. */
  tab?: string;
  onReading: (pull?: string) => void;
  toDay: () => void;
  drop?: () => void;
  inspect?: ReviewResult;
  /** Open the request of a pull request, whatever GitHub says. */
  consult?: ReviewResult;
  discuss?: Discuss;
  talkAbout?: DiscussionAction;
  onSent?: () => void;
};

/**
 * Sheet host for lone pull requests opened as works in hand (from Aujourd’hui, search, Chief links, or stored tabs).
 * Works with both full GitHub details (`personalDetail: true`) and older daemons in snapshot-only mode.
 */
export function Personal({
  active,
  visible,
  jump,
  held,
  tab,
  onReading,
  toDay,
  drop,
  inspect,
  consult,
  discuss,
  talkAbout,
  onSent,
  ...scope
}: PersonalProps) {
  const { board } = scope;
  const { prs } = board;
  const [picked, pick] = useState(jump?.pull ?? '');
  const [lastJump, setLastJump] = useState(jump?.seq ?? 0);
  if (jump && jump.seq !== lastJump) {
    setLastJump(jump.seq);
    if (picked !== jump.pull) pick(jump.pull);
  }
  const [last, remember] = useState<PersonalPull>();
  /** The pages that are drawn: the one that shows, and those of the works in hand. Two works of one pull request have each their own. */
  const [drawn, draw] = useState<readonly { key: number; tab?: string; item: PersonalPull }[]>([]);
  const chosen = prs?.groups?.flatMap((group) => group.items).find((row) => identity(row) === picked);
  const known = [...drawn.map(({ item }) => item), ...(last ? [last] : [])].find((pr) => identity(pr) === picked);
  /** One that a tab leads to can have left before this reading ever had it. */
  const led = !!picked && jump?.pull === picked;
  /** The pull requests that a complete reading no longer had: an incomplete one cannot bring them back. */
  const [gone, lose] = useState<readonly string[]>([]);
  const rows = new Set(prs?.groups?.flatMap((group) => group.items).map(identity));
  const followed = [...gone, ...(prs && prs.read >= prs.total ? [...drawn.map(({ item }) => identity(item)), ...(known || led ? [picked] : [])] : [])];
  const absent = [...new Set(followed)].filter((id) => !rows.has(id));
  if (absent.join() !== gone.join()) lose(absent);
  // An incomplete poll cannot establish that the selected PR has left the list.
  const missing = !absent.includes(picked) && (!prs || (prs.read < prs.total && !chosen && (known || led)));
  const removed = !missing && !chosen && (known || led);
  const selected = !tab
    ? undefined
    : missing
      ? (known ?? (led ? undefined : last))
      : removed
        ? undefined
        : chosen;
  const selection = selected && identity(selected);
  const sheetOpen = !!tab;
  const showing = selected ? pullKey('personal', selected) : undefined;
  useLayoutEffect(() => {
    if (active) onReading(showing);
  }, [active, onReading, showing]);
  const { kept, page, changed } = reconcileSheets(drawn, {
    held,
    tab,
    visible,
    selected,
    keyOf: identity,
    pullOf: (pr) => pullKey('personal', pr),
    fresh: (pr) => prs?.groups?.flatMap((group) => group.items).find((row) => identity(row) === identity(pr)),
  });
  if (changed) draw(kept);
  useLayoutEffect(() => {
    if (active && prs && tab) {
      if (!removed) remember(selected);
      if (selection) pick(selection);
    }
  }, [active, prs, tab, selected, selection, removed]);

  const missingRef = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    if (!active || !sheetOpen || !removed) return;
    const focused = document.activeElement;
    if (focused === document.body || !focused?.getClientRects().length) {
      missingRef.current?.focus({ preventScroll: true });
    }
  }, [active, sheetOpen, removed]);

  const parsed = known ? { repo: known.repo, number: known.number } : parseIdentity(picked);
  const label = parsed ? `${parsed.repo} #${parsed.number}` : picked.replace('#', ' #');

  return (
    <>
      {sheetOpen && removed && (
        <section
          aria-label="PR introuvable"
          data-part="sheet"
          data-pull={picked}
          className="scroller h-full min-w-0 wrap-anywhere"
        >
          <div className="mx-auto max-w-(--measure) px-(--inset) py-6">
            <p ref={missingRef} data-part="missing-pull" role="status" tabIndex={-1} className="mt-0 mb-6 text-sm wrap-anywhere outline-none">
              {label} est absente du dernier relevé.
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {parsed && <PullLink repo={parsed.repo} number={parsed.number} className="phone:inline-flex phone:min-h-11 phone:items-center" />}
              <Button variant="outline" className="phone:min-h-11" onClick={toDay}>
                Retour à Aujourd’hui
              </Button>
              {drop && (
                <Button variant="ghost" className="phone:min-h-11" onClick={drop}>
                  Fermer l’onglet
                </Button>
              )}
            </div>
          </div>
        </section>
      )}
      {sheetOpen && !selected && !removed && (missing && led ? (
        <section aria-label="PR introuvable" data-part="sheet" data-pull={picked} className="scroller h-full min-w-0 wrap-anywhere">
          <div className="mx-auto max-w-(--measure) px-(--inset) py-6">
            <p data-part="missing-pull" role="status" tabIndex={-1} className="mt-0 mb-6 text-sm wrap-anywhere outline-none">
              {label} sera lue au prochain relevé de GitHub.
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {parsed && <PullLink repo={parsed.repo} number={parsed.number} className="phone:inline-flex phone:min-h-11 phone:items-center" />}
              <Button variant="outline" className="phone:min-h-11" onClick={toDay}>
                Retour à Aujourd’hui
              </Button>
            </div>
          </div>
        </section>
      ) : prs && (
        <section aria-label="PR introuvable" data-part="sheet" className="scroller h-full min-w-0 wrap-anywhere">
          <div className="mx-auto max-w-(--measure) px-(--inset) py-6">
            <p className="mt-0 mb-6 text-sm">Aucune PR dans cette sélection.</p>
            <Button variant="outline" className="phone:min-h-11" onClick={toDay}>
              Retour à Aujourd’hui
            </Button>
          </div>
        </section>
      ))}
      {kept.map(({ key, item: pr }) => (
        <PersonalDetail
          key={`${key}:${board.desktop.personalDetail ? 1 : 0}`}
          scope={scope}
          omitted={!!missing}
          pr={pr}
          hidden={!sheetOpen || key !== page?.key}
          active={active && sheetOpen && key === page?.key}
          inspect={missing ? undefined : inspect}
          consult={consult}
          discuss={discuss}
          talkAbout={talkAbout}
          onSent={onSent}
        />
      ))}
    </>
  );
}
