import { Search } from 'lucide-react';
import { useCallback, useRef } from 'react';
import { keyOf, spaces, type Space } from '../desktop';
import { moving } from '../motion';
import { Button } from './ui/button';
import { Kbd } from './ui/kbd';

const command = /Mac|iP/.test(navigator.userAgent) ? '⌘K' : 'Ctrl K';

/** The left of the bar: where the owner is, by its line, how many works wait for them, and what is new elsewhere, by a dot. Then the one search. */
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
  /** What the dot of a space says, in words. The one of the day is what its reading leaves out: that waits too. */
  news: Partial<Record<Space, string | false>>;
  /** How many works wait for the owner there. */
  waiting: Partial<Record<Space, number>>;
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
        // On a phone the search and the source go on the line of its last spaces.
        className="mr-auto -ml-3 flex min-w-0 flex-wrap max-[50rem]:-ml-2 phone:contents"
      >
        {ids.map((id) => (
          <button
            key={id}
            type="button"
            className="group relative min-h-11 cursor-pointer px-3 text-sm/5 -outline-offset-2 font-medium text-muted-foreground hover:text-foreground not-aria-[current]:hover:bg-accent aria-[current]:text-foreground max-[50rem]:px-2 phone:px-2"
            aria-current={space === id ? 'page' : undefined}
            aria-keyshortcuts={letters ? keyOf(id, ids) : undefined}
            aria-describedby={news[id] ? 'news-' + id : undefined}
            onClick={(e) => {
              if (e.detail > 0 && id !== space) left.current = e.currentTarget.parentElement?.querySelector('[data-part=here]')?.getBoundingClientRect();
              go(id, e.detail > 0);
            }}
          >
            <span>{spaces[id]}</span>
            {(!!waiting[id] || (id === 'day' && news[id])) && (
              <span className="ml-2 inline-flex items-baseline gap-1.5 text-foreground tabular-nums">
                <span aria-hidden data-part="dot" className="size-1.5 self-center rounded-full bg-attention" />
                {!!waiting[id] && (
                  <span>
                    {waiting[id]}
                    <span className="sr-only"> pour toi</span>
                  </span>
                )}
              </span>
            )}
            {space === id && <span ref={line} aria-hidden data-part="here" className="absolute inset-x-0 bottom-0 h-0.5 bg-current" />}
            {news[id] && id !== 'day' && (
              <span aria-hidden data-part="dot" className="absolute top-3.5 right-0.75 size-1.5 rounded-full bg-input max-[50rem]:right-0 phone:right-0" />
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
        // Its right margin is the room of the source, which takes it back: they go to the next line together.
        className="my-1 mr-22 h-8 max-w-60 min-w-0 grow basis-40 justify-start self-center px-1.5 pl-2.5 font-normal text-muted-foreground hover:text-foreground max-[50rem]:grow-0 max-[50rem]:basis-auto phone:my-0 phone:ml-auto phone:size-11 phone:flex-none phone:justify-center phone:border-transparent phone:bg-transparent phone:p-0 phone:shadow-none"
        aria-label="Rechercher"
        aria-keyshortcuts="Control+K Meta+K"
        onClick={search}
      >
        <Search aria-hidden className="size-4 shrink-0" />
        <span className="min-w-0 truncate max-[50rem]:hidden phone:hidden">Rechercher</span>
        <Kbd aria-hidden className="ml-auto shrink-0 phone:hidden">
          {command}
        </Kbd>
      </Button>
    </>
  );
}
