import { LayoutGrid, Search } from 'lucide-react';
import { cn } from '#lib/utils';
import { keyOf, spaces, type Space } from '../desktop';
import { ToolLine, ToolMenu } from './tool-menu';
import { Button } from './ui/button';

export const mac = () => /Mac|iP/.test(navigator.userAgent);
/** ⌘ on a Mac, Ctrl elsewhere. */
export const command = (key: string) => (mac() ? `⌘${key}` : `Ctrl ${key}`);
/** ⌥ on a Mac, Alt elsewhere. */
export const option = (key: string | number) => (mac() ? `⌥${key}` : `Alt ${key}`);

/** A tool of the bar: its sign, then its words where there is room for them. */
export const toolLook = 'h-8 shrink-0 gap-2 rounded-sm px-2.5 py-0 font-normal whitespace-nowrap data-popup-open:bg-accent data-popup-open:text-foreground phone:size-11 phone:p-0';
/** The sign of a tool: lighter than the one of an act. */
export const toolSign = 'size-3.75 shrink-0 stroke-[1.8]';
/** A narrow window keeps the signs. */
export const toolWords = 'max-[77.5rem]:hidden phone:hidden';

/** The views of before, until the page of a work does all that each one does. What waits there is said in words. */
export function Views({
  ids,
  shown,
  news,
  letters,
  go,
}: {
  /** The ones that this daemon has, and the day, which has its own place along the top. */
  ids: Space[];
  /** The one that shows, when no work in hand does. */
  shown?: Space;
  /** What each one says of itself. */
  news: Partial<Record<Space, string | false>>;
  letters: boolean;
  go: (space: Space) => void;
}) {
  const other = ids.filter((id) => id !== 'day');
  if (!other.length) return null;
  return (
    <ToolMenu
      side="bottom"
      align="end"
      trigger={
        <Button variant="ghost" data-part="views" aria-label="Autres vues" title="Autres vues" className={cn(toolLook, 'ml-auto max-w-[calc(2.1875rem+var(--views))] justify-start overflow-hidden phone:m-0 phone:justify-center')}>
          <LayoutGrid aria-hidden className={toolSign} />
          <span className={toolWords}>Autres vues</span>
        </Button>
      }
    >
      {other.map((id) => (
        <ToolLine
          key={id}
          tool={{ label: spaces[id], detail: news[id] || undefined, open: () => go(id), now: true, current: id === shown, key: letters ? keyOf(id, ids) : undefined }}
        />
      ))}
    </ToolMenu>
  );
}

/** The one search. */
export const Find = ({ search }: { search: () => void }) => (
  <Button id="find" variant="ghost" data-part="find" aria-label="Chercher" aria-keyshortcuts="Control+K Meta+K" title={`Chercher, ${command('K')}`} className={toolLook} onClick={search}>
    <Search aria-hidden className={toolSign} />
    <span className={toolWords}>Chercher</span>
    <span aria-hidden className={cn('opacity-72', toolWords)}>
      {command('K')}
    </span>
  </Button>
);
