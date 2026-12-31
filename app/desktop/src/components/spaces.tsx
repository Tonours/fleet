import { Search } from 'lucide-react';
import { useCallback, useRef } from 'react';
import { cn } from '#lib/utils';
import { keyOf, spaces, type Space } from '../desktop';
import { moving } from '../motion';
import { Button } from './ui/button';
import { Kbd } from './ui/kbd';

const command = /Mac|iP/.test(navigator.userAgent) ? '⌘K' : 'Ctrl K';

/** The left of the bar: where the owner is, by its line, and what waits elsewhere, by a dot. Then the one search. */
export function Spaces({
  ids,
  space,
  news,
  waiting,
  letters,
  go,
  search,
}: {
  /** The ones that this daemon has. */
  ids: Space[];
  space: Space;
  /** What the dot of a space says, in words. */
  news: Partial<Record<Space, string | false>>;
  /** How many orders wait for the owner. */
  waiting: number;
  letters: boolean;
  go: (space: Space, pointer: boolean) => void;
  search: () => void;
}) {
  const left = useRef<DOMRect>(undefined);
  /** The line goes from the space that is left to the one that was clicked. The keyboard is there at once. */
  const line = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const here = el.getBoundingClientRect();
    const before = left.current;
    left.current = undefined;
    const timed = moving();
    if (timed && before?.width && here.width && before.top === here.top)
      el.animate(
        [{ transformOrigin: '0 0', transform: `translateX(${before.left - here.left}px) scaleX(${before.width / here.width})` }, { transformOrigin: '0 0', transform: 'none' }],
        timed('settle', 'out'),
      );
  }, []);
  return (
    <>
      <nav
        aria-label="Espaces"
        className="mr-auto -ml-3 flex min-w-0 flex-wrap phone:-ml-2"
      >
        {ids.map((id) => (
          <button
            key={id}
            type="button"
            className="group relative min-h-11 cursor-pointer px-3 text-sm/5 -outline-offset-2 font-medium text-muted-foreground hover:text-foreground not-aria-[current]:hover:bg-accent aria-[current]:text-foreground phone:px-2"
            aria-current={space === id ? 'page' : undefined}
            aria-keyshortcuts={letters ? keyOf(id, ids) : undefined}
            aria-describedby={news[id] ? 'news-' + id : undefined}
            onClick={(e) => {
              if (e.detail > 0 && id !== space) left.current = e.currentTarget.parentElement?.querySelector('[data-part=here]')?.getBoundingClientRect();
              go(id, e.detail > 0);
            }}
          >
            <span>{spaces[id]}</span>
            {id === 'factory' && waiting > 0 && (
              <span className="ml-2 text-foreground tabular-nums">
                <span aria-hidden data-part="dot" className="mr-1.5 inline-block size-1.5 rounded-full bg-attention align-middle" />
                {waiting}
                <span className="sr-only"> pour toi</span>
              </span>
            )}
            {space === id && <span ref={line} aria-hidden data-part="here" className="absolute inset-x-0 bottom-0 h-0.5 bg-current" />}
            {news[id] && (
              <span
                aria-hidden
                data-part="dot"
                className={cn('absolute top-3.5 right-0.75 size-1.5 rounded-full', id === 'chief' ? 'bg-attention' : 'bg-input')}
              />
            )}
            {letters && (
              <span
                aria-hidden
                data-part="shortcut-hint"
                className="pointer-events-none absolute top-full left-1/2 z-30 mt-1 hidden -translate-x-1/2 items-center gap-1 rounded-sm bg-popover px-1.5 py-0.5 font-normal whitespace-nowrap text-muted-foreground shadow-overlay min-[50rem]:group-not-aria-[current]:group-hover:inline-flex min-[50rem]:group-focus-visible:inline-flex"
              >
                <span>Touche</span>
                <Kbd>{keyOf(id, ids)}</Kbd>
              </span>
            )}
          </button>
        ))}
        {ids.map(
          (id) =>
            news[id] && (
              <span key={id} id={'news-' + id} className="sr-only">
                {news[id]}
              </span>
            ),
        )}
      </nav>
      <Button
        variant="outline"
        className="my-1 h-8 max-w-60 min-w-0 grow basis-40 justify-start self-center px-1.5 pl-2.5 font-normal text-muted-foreground hover:text-foreground phone:my-0 phone:size-11 phone:flex-none phone:justify-center phone:border-transparent phone:bg-transparent phone:p-0 phone:shadow-none"
        aria-label="Rechercher"
        aria-keyshortcuts="Control+K Meta+K"
        onClick={search}
      >
        <Search aria-hidden className="size-4 shrink-0" />
        <span className="min-w-0 truncate phone:hidden">Rechercher</span>
        <Kbd aria-hidden className="ml-auto shrink-0 phone:hidden">
          {command}
        </Kbd>
      </Button>
    </>
  );
}
