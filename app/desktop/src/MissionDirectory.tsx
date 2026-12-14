import { useEffect, useState } from 'react';
import { ChevronDown, Search } from 'lucide-react';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { missionDisplay, missionTitle } from './Titles';
import type { Discuss, Mission, Reading } from './desktop';

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

const isResolvedOnly = (m: Mission) =>
  m.members.length > 0 && m.members.every((a) => a.state === 'resolved');

export function MissionDirectory({
  board,
  missions,
  discuss,
  openGeneral,
  currentId,
  title,
  query,
  setQuery,
}: {
  board: Reading;
  missions: Mission[];
  discuss: Discuss;
  openGeneral?: () => void;
  currentId?: string;
  title: string;
  query: string;
  setQuery: (value: string) => void;
}) {
  const [desktop, setDesktop] = useState(() =>
    typeof matchMedia === 'function' ? matchMedia('(min-width: 64rem)').matches : false,
  );
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const mq = matchMedia('(min-width: 64rem)');
    const sync = () => setDesktop(mq.matches);
    sync();
    mq.addEventListener('change', sync);
    return () => mq.removeEventListener('change', sync);
  }, []);
  const [expanded, setExpanded] = useState(false);
  const [showResolved, setShowResolved] = useState(false);
  const large = missions.length > 6;
  const words = plain(query).split(/\s+/).filter(Boolean);
  const matches = missions.filter((m) => {
    if (!words.length) return true;
    const info = missionDisplay(m, board);
    const text = plain(
      [
        m.name,
        missionTitle(m.name),
        info.title,
        info.subtitle ?? '',
        info.project ?? '',
        ...m.members.map((a) => a.project),
      ].join(' '),
    );
    return words.every((w) => text.includes(w));
  });
  const liveRows = matches.filter((m) => !isResolvedOnly(m));
  const resolvedRows = matches.filter(isResolvedOnly);
  const foldResolved = large && !words.length && liveRows.length > 0 && resolvedRows.length > 0;
  const visibleRows = foldResolved && !showResolved ? liveRows : matches;

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {desktop && (
        <>
          <div className="flex h-14 shrink-0 items-center justify-between px-3">
            <strong className="text-[1.0625rem] font-semibold tracking-[-0.02em] text-foreground">
              Avec Fleet
            </strong>
            <span aria-hidden className="text-xs text-muted-foreground tabular-nums">
              {query.trim() ? `${matches.length}/${missions.length}` : missions.length}
            </span>
          </div>
          {openGeneral && (
            <Button
              variant="ghost"
              aria-current={!currentId ? 'true' : undefined}
              className="mb-2 flex w-full justify-start rounded-lg px-3 py-2.5 text-sm font-medium text-foreground aria-[current=true]:bg-surface-strong aria-[current=true]:font-semibold"
              onClick={openGeneral}
            >
              Conversation générale
            </Button>
          )}
        </>
      )}
      <section data-part="missions" className="flex min-h-0 flex-1 flex-col">
        {!desktop && large && (
          <Button
            variant="outline"
            aria-expanded={expanded}
            className="self-start"
            onClick={() => setExpanded(!expanded)}
          >
            {title} · {missions.length}
            {query.trim() ? ` (${matches.length})` : ''}{' '}
            <ChevronDown className={expanded ? 'size-4 rotate-180' : 'size-4'} />
          </Button>
        )}
        <div
          className={
            desktop || !large || expanded
              ? 'flex min-h-0 flex-1 flex-col gap-2.5 max-[64rem]:mt-2'
              : 'hidden min-h-0 flex-1 flex-col gap-2.5'
          }
        >
          <h2 className="m-0 mt-2 flex items-center justify-between px-0 text-xs font-medium text-muted-foreground">
            <span>{title}</span>
            <span aria-hidden className="font-normal tabular-nums">
              {foldResolved && !showResolved ? liveRows.length : matches.length}
            </span>
          </h2>
          {(large || query.length > 0) && (
            <div className="relative shrink-0">
              <Search
                aria-hidden
                className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
              />
              <Input
                type="search"
                aria-label="Filtrer les missions"
                placeholder="Filtrer les missions…"
                className="bg-background pl-8"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>
          )}
          <div
            className={
              large
                ? 'max-h-[30dvh] min-h-0 flex-1 overflow-y-auto overscroll-contain min-[64rem]:max-h-none'
                : 'min-h-0 flex-1 min-[64rem]:overflow-y-auto min-[64rem]:overscroll-contain'
            }
          >
            {!matches.length && (
              <p role="status" className="px-2 py-2 text-xs">
                Aucune mission trouvée.
              </p>
            )}
            {visibleRows.map((m) => {
              const info = missionDisplay(m, board);
              const showProject = !!info.project && plain(info.project) !== plain(info.title);
              const active = currentId === m.id;
              return (
                <Button
                  data-item
                  key={m.id}
                  title={m.name}
                  variant="ghost"
                  size="row"
                  aria-current={active ? 'true' : undefined}
                  className="mb-1 block rounded-lg bg-secondary px-3 py-2.5 hover:bg-surface-strong hover:shadow-none aria-[current=true]:bg-surface-strong"
                  onClick={() => discuss(m.id, m.name)}
                >
                  {(showProject || info.pr) && (
                    <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                      <span className="truncate">{showProject ? info.project : ''}</span>
                      {info.pr && <span className="shrink-0 tabular-nums">#{info.pr.number}</span>}
                    </span>
                  )}
                  <span className="mt-0.5 block text-sm/5 font-semibold tracking-[-0.01em] text-foreground">
                    {info.title}
                  </span>
                  {info.subtitle && info.pr && (
                    <span className="mt-0.5 block truncate text-xs text-muted-foreground">
                      {missionTitle(m.name)}
                    </span>
                  )}
                </Button>
              );
            })}
            {foldResolved && (
              <Button
                variant="ghost"
                className="mt-2 w-full justify-between px-3 text-xs text-muted-foreground"
                aria-expanded={showResolved}
                onClick={() => setShowResolved(!showResolved)}
              >
                <span>{showResolved ? 'Masquer les terminées' : `Missions terminées (${resolvedRows.length})`}</span>
                <ChevronDown className={showResolved ? 'size-3.5 rotate-180' : 'size-3.5'} />
              </Button>
            )}
          </div>
        </div>
      </section>
    </div>
  );
}
