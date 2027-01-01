import { Revision } from './Revision';
import { PullLink } from './WebLink';
import { usePoll } from './pollClock';
import { pullState, statusText } from './facts';
import { PullTitle } from './Titles';
import { PersonalDetail } from './PersonalDetail';
import type { DiscussionAction } from './Conversation';
import { Search } from 'lucide-react';
import { useMemo, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import { useBack, type BackGesture } from './back';
import { composing } from './dialogue';
import type { Tabs } from './inHand';
import { behindModal } from './modal';
import type { ReviewResult } from './proofs';
import { Requests } from './ExistingRequests';
import { host } from './phone';
import { useSingleKeys } from './singleKeys';
import { identity } from './requests';
import { pullKey, type Discuss, type Personal as PersonalPull, type Reading, type Scope } from './desktop';

/** The second line of a row. */
export const sentence = 'block text-sm text-muted-foreground';

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

export const heading = 'mt-6 mb-1 text-sm font-semibold text-foreground';

/** When GitHub last answered. Fleet reads it again by itself, so there is nothing to retry here. */
export function githubDate(board: Reading) {
  const at = board.prs?.readAt ?? board.sources.find((s) => s.name.toLowerCase() === 'github')?.readAt;
  return at ? 'Dernière lecture · ' + dateLabel(at, board.at) : 'Dernière lecture · date inconnue';
}

const actions: Record<string, string> = {
  merge: 'À fusionner',
  feedback: 'Retours à traiter',
  blocked: 'CI ou conflits',
  announce: 'À annoncer',
  waiting: 'En attente de review',
  progress: 'En cours',
};

/** Moved in the last hour, or at an unknown date. */
export function isRecent(pr: { updatedAt: string | null }, at: string) {
  const age = Date.parse(at) - Date.parse(pr.updatedAt ?? '');
  return !Number.isFinite(age) || age <= 3600000;
}

type PersonalProps = Scope & {
  visible: boolean;
  active: boolean;
  /** Show only what moved in the last hour. */
  recent: boolean;
  setRecent: (recent: boolean) => void;
  resetFilter?: number;
  /** Synchronously select a PR before layout focus runs (e.g. from the palette or Aujourd'hui). */
  jump?: { pull: string; seq: number; here?: boolean };
  /** What the owner has in hand: the page of each pull request stays as it was left. */
  held: Tabs;
  /** The one that this view shows. */
  tab?: string;
  /** Opens a pull request from a row of « Mes PR » as a work on its sheet. */
  open?: (pr: PersonalPull) => void;
  /** The owner leaves the open PR sheet for the list. */
  chose: () => void;
  onReading: (pull?: string) => void;
  inspect?: ReviewResult;
  /** Open the request of a pull request, whatever GitHub says. */
  consult?: ReviewResult;
  discuss?: Discuss;
  talkAbout?: DiscussionAction;
  onSent?: () => void;
};
export function Personal({
  active,
  visible,
  recent,
  setRecent,
  resetFilter = 0,
  jump,
  held,
  tab,
  open: openPull,
  chose,
  onReading,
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
  const [prQuery, setPrQuery] = useState('');
  const [lastReset, setLastReset] = useState(resetFilter);
  if (lastReset !== resetFilter) {
    setLastReset(resetFilter);
    setPrQuery('');
  }
  const [lastJump, setLastJump] = useState(jump?.seq ?? 0);
  if (jump && jump.seq !== lastJump) {
    setLastJump(jump.seq);
    if (picked !== jump.pull) pick(jump.pull);
  }
  const listRef = useRef<HTMLDivElement>(null);
  const letters = useSingleKeys();
  const prWords = plain(prQuery).split(/\s+/).filter(Boolean);
  const { at } = usePoll(visible && recent);
  const recentGroups = useMemo(() => (prs?.groups ?? []).map((group) => ({
    ...group,
    items: group.items.filter((pr) => !recent || isRecent(pr, at)),
  })), [prs, recent, at]);
  const allRows = recentGroups.flatMap((group) => group.items);
  const groups = recentGroups.map((group) => ({
    ...group,
    items: prWords.length
      ? group.items.filter((pr) => {
          const text = plain([pr.title, pr.repo, '#' + pr.number, pr.fact, statusText(pr.fact)].join(' '));
          return prWords.every((w) => text.includes(w));
        })
      : group.items,
  }));
  // A row hidden by the filter leads nowhere: its request has to stay in the other list.
  const rows = groups.flatMap((group) => group.items);
  const totalListed = (prs?.groups ?? []).reduce((n, g) => n + g.items.length, 0);
  const [last, remember] = useState<(typeof rows)[number]>();
  /** The pages that are drawn: the one that shows, and those of the works in hand. Two works of one pull request have each their own. */
  const [drawn, draw] = useState<readonly { key: number; tab?: string; pr: (typeof rows)[number] }[]>([]);
  const chosen = prs?.groups?.flatMap(group => group.items).find(row => identity(row) === picked);
  const known = [...drawn.map(({ pr }) => pr), ...(last ? [last] : [])].find((pr) => identity(pr) === picked);
  /** One that a tab leads to can have left before this list ever had it. */
  const led = !!picked && jump?.pull === picked;
  // An incomplete poll cannot establish that the selected PR has left the list.
  const missing = !prs || (prs.read < prs.total && !chosen && (known || led));
  const removed = !missing && !chosen && (known || led);
  const selected = !tab
    ? undefined
    : missing
      ? (known ?? (led ? undefined : last))
      : removed
        ? undefined
        : chosen;
  const selection = selected && identity(selected);
  const sheetOpen = !!board.desktop.personalDetail && !!tab;
  const showing = board.desktop.personalDetail && selected ? pullKey('personal', selected) : undefined;
  useLayoutEffect(() => {
    if (active) onReading(showing);
  }, [active, onReading, showing]);
  const workOf = (one: (typeof drawn)[number]) => held.find(({ id }) => id === one.tab);
  /** A page goes with the tab that its owner closes, unless this view shows it by itself. */
  const left = drawn.filter((one) => !one.tab || workOf(one) || (visible && !tab && identity(one.pr) === selection));
  let page =
    left.find((one) => identity(one.pr) === selection && one.tab === tab) ??
    left.find((one) => identity(one.pr) === selection && !(one.tab && tab));
  const kept = left.flatMap((one) => {
    if (one !== page) return workOf(one)?.pr === pullKey('personal', one.pr) ? one : [];
    const owner = one.tab ? workOf(one)?.id : tab;
    return owner === one.tab && selected === one.pr ? one : { ...one, tab: owner, pr: selected! };
  });
  if (selected && !page) {
    page = { key: Math.max(0, ...drawn.map(({ key }) => key)) + 1, tab, pr: selected };
    kept.push(page);
  }
  if (kept.length !== drawn.length || kept.some((one, i) => one !== drawn[i])) draw(kept);
  useLayoutEffect(() => {
    if (active && board.desktop.personalDetail && prs && tab) {
      if (!removed) remember(selected);
      if (selection) pick(selection);
    }
  }, [active, board.desktop.personalDetail, prs, tab, selected, selection, removed]);
  const listed = inspect ? rows : [];
  const requests = consult && (
    <Requests scope={scope} active={active} listed={listed} consult={consult} />
  );
  const head = (
    <div data-part="head" className="-mx-(--inset)">
      <h1 className="mr-auto outline-none">Mes PR</h1>
      {prs && (
        <label className="flex cursor-pointer items-center gap-2 pointer-coarse:-my-0.5">
          <input
            type="checkbox"
            className="m-0 accent-foreground"
            aria-keyshortcuts={letters ? 'H' : undefined}
            checked={recent}
            onChange={(e) => setRecent(e.currentTarget.checked)}
          />
          Dernière heure
          {letters && !host && <Kbd aria-hidden>H</Kbd>}
        </label>
      )}
    </div>
  );
  const reading = !prs ? (
    <StatusLabel as="p" tone="warning" className="m-0">
      Lecture GitHub indisponible · {githubDate(board)}
    </StatusLabel>
  ) : (
    <>
      <p data-anchor className="m-0">
        {prs.read} PR lues sur {prs.total}
        {prs.readAt && ' · ' + dateLabel(prs.readAt, board.at)}
      </p>
      {(totalListed > 6 || prQuery.length > 0) && (
        <div className="relative mt-3">
          <Search
            aria-hidden
            className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
          />
          <Input
            type="search"
            aria-label="Filtrer mes PR"
            placeholder="Filtrer les PR…"
            className="pl-8"
            value={prQuery}
            onChange={(e) => setPrQuery(e.currentTarget.value)}
          />
        </div>
      )}
    </>
  );
  const missingRef = useRef<HTMLParagraphElement>(null);
  const backToList = () => {
    const targetPull = selection ?? picked;
    flushSync(chose);
    const row = targetPull
      ? listRef.current?.querySelector<HTMLElement>(`button[data-pull="${CSS.escape(targetPull)}"]`)
      : undefined;
    (row ?? listRef.current?.querySelector<HTMLElement>('h1'))?.focus({ preventScroll: true });
  };
  const up = jump?.here ? backToList : undefined;
  const upGesture: BackGesture | undefined = up
    ? {
        kind: 'page',
        peek: () => ({
          open() {
            if (matchMedia('(min-width: 75rem)').matches) return null;
            const split = listRef.current?.closest<HTMLElement>('[data-part=split]');
            const mainPane = listRef.current?.closest<HTMLElement>('#main-pane');
            if (!split || !mainPane) return null;
            return { container: split, front: mainPane, under: null };
          },
          close() {},
        }),
      }
    : undefined;
  useBack(active && !!board.desktop.personalDetail && sheetOpen && removed && !!up, () => up!(), 'sheet', upGesture);
  useLayoutEffect(() => {
    if (!active || !board.desktop.personalDetail || !sheetOpen || !removed) return;
    const focused = document.activeElement;
    if (focused === document.body || !focused?.getClientRects().length) {
      missingRef.current?.focus({ preventScroll: true });
    }
  }, [active, board.desktop.personalDetail, sheetOpen, removed]);
  if (board.desktop.personalDetail) {
    return (
      <>
        <div
          ref={listRef}
          hidden={sheetOpen}
          data-anchor
          data-interactive="true"
          data-part="personal-desk"
        >
          {head}
          <div data-part="feed-column" className="max-w-(--measure) py-6">
            {reading}
            <div className="mt-2">
              {groups
                .filter((group) => group.items.length)
                .map((group) => (
                  <section key={group.key}>
                    <h2 className="mt-6 mb-1 flex items-baseline justify-between text-xs font-semibold text-muted-foreground">
                      <span>{actions[group.key] || group.key}</span>
                      <span aria-hidden className="font-normal tabular-nums">
                        {group.items.length}
                      </span>
                    </h2>
                    {group.items.map((pr) => (
                      <Button
                        variant="ghost"
                        size="row"
                        data-item
                        data-pull={identity(pr)}
                        data-target={pullKey('personal', pr)}
                        key={identity(pr)}
                        onClick={() => {
                          pick(identity(pr));
                          openPull?.(pr);
                        }}
                        aria-current={selected === pr ? 'true' : undefined}
                        className="desk-row -mx-3 w-[calc(100%+1.5rem)] rounded-md"
                      >
                        <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                          <span className="min-w-0">
                            {pr.repo}
                            {pr.forYou && ' · Pour toi'}
                          </span>
                          <span className="shrink-0 tabular-nums">#{pr.number}</span>
                        </span>
                        <PullTitle text={pr.title} />
                        <span
                          className={cn(
                            sentence,
                            'mt-1',
                            /checks failed|contrôles en échec/i.test(pr.fact) && 'text-destructive font-medium',
                          )}
                        >
                          {pullState(pr.fact, board)} · {pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}
                        </span>
                      </Button>
                    ))}
                  </section>
                ))}
              {prs && rows.length === 0 && <p className="py-3">Aucune PR dans cette sélection.</p>}
            </div>
            {requests}
          </div>
        </div>
        {sheetOpen && removed && (
          <section
            aria-label="PR introuvable"
            data-part="sheet"
            data-pull={picked}
            className="scroller h-full min-w-0 wrap-anywhere"
            onKeyDown={(e) => {
              if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent) || behindModal(e.nativeEvent) || !up) return;
              e.preventDefault();
              up();
            }}
          >
            <div className="order-sheet max-w-(--measure)">
              <p ref={missingRef} data-part="missing-pull" role="status" tabIndex={-1} className="my-6 text-sm wrap-anywhere outline-none">
                {known ? `${known.repo} #${known.number}` : picked.replace('#', ' #')} est absente du dernier relevé.
                {up ? ' Retourne à Mes PR pour choisir une autre PR.' : ''}
              </p>
              <div>
                <Button variant="outline" onClick={up ?? backToList}>
                  {up ? 'Retour à Mes PR' : 'Ouvrir Mes PR'}
                </Button>
              </div>
            </div>
          </section>
        )}
        {sheetOpen && !selected && !removed && (missing && led ? (
          <section aria-label="PR introuvable" data-part="sheet" className="scroller h-full min-w-0 wrap-anywhere">
            <div className="order-sheet max-w-(--measure)">
              <p data-part="missing-pull" role="status" tabIndex={-1} className="my-6 text-sm wrap-anywhere">
                {picked.replace('#', ' #')} sera lue au prochain relevé de GitHub.
              </p>
            </div>
          </section>
        ) : prs && (
          <section aria-label="PR introuvable" data-part="sheet" className="scroller h-full min-w-0 wrap-anywhere">
            <div className="order-sheet max-w-(--measure)">
              <p className="py-6 text-sm">Aucune PR dans cette sélection.</p>
            </div>
          </section>
        ))}
        {kept.map(({ key, pr }) => (
          <PersonalDetail
            key={key}
            scope={scope}
            omitted={!!missing}
            outsideHour={!missing && recent && !isRecent(pr, at)}
            pr={pr}
            hidden={!sheetOpen || key !== page?.key}
            active={active && sheetOpen && key === page?.key}
            up={up}
            upGesture={upGesture}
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
  return (
    <>
      {head}
      <div data-part="feed-column" className="max-w-(--measure) py-6">
      {reading}
      {requests}
      {prs && !groups.some((g) => g.items.length) && <p>Aucune PR dans cette sélection.</p>}
      {groups
        .filter((g) => g.items.length)
        .map((g) => (
          <section key={g.key} data-anchor>
            <h2 className={heading}>{actions[g.key] || g.key}</h2>
            {g.items.map((pr) => (
              <Disclosure
                item
                key={pr.repo + '#' + pr.number}
                data-target={pullKey('personal', pr)}
                data-pull={identity(pr)}
                summary={
                  <>
                    <span className="flex flex-wrap items-baseline justify-between gap-x-4">
                      <PullTitle text={pr.title} />
                      <time>{pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}</time>
                    </span>
                    <span className={cn(sentence, 'flex flex-wrap gap-x-3')}>
                      <span>
                        {pr.repo} #{pr.number}
                      </span>
                      <span>{pullState(pr.fact, board)}</span>
                      {pr.forYou && <StatusLabel badge>Pour toi</StatusLabel>}
                    </span>
                  </>
                }
              >
                <p><PullLink repo={pr.repo} number={pr.number} /> · <Revision head={pr.head} peers={allRows.map(row => row.head)} /></p>
                <div className="flex flex-wrap gap-2">
                  {inspect && (
                    <Button variant="outline" onClick={() => inspect({ repo: pr.repo, number: pr.number })}>
                      Voir le résultat
                    </Button>
                  )}
                  {talkAbout && (
                    <Button
                      variant="outline"
                      onClick={() =>
                        talkAbout.open({
                          label: `la PR #${pr.number} · ${pr.repo}`,
                          canonical: `pr:${pr.repo}#${pr.number}`,
                        })
                      }
                    >
                      {talkAbout.label}
                    </Button>
                  )}
                </div>
              </Disclosure>
            ))}
          </section>
        ))}
      </div>
    </>
  );
}
