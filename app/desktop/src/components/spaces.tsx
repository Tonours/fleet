import { Search } from 'lucide-react';
import { cn } from '#lib/utils';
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
