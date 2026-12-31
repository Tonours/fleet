import type { ComponentProps, ReactNode } from 'react';
import { CornerDownLeft } from 'lucide-react';
import { cn } from '#lib/utils';

const shift = /Mac|iP/.test(navigator.userAgent) ? '⇧' : 'Maj';

/** One key, as printed on the keyboard. */
export function Kbd({ className, ...props }: ComponentProps<'kbd'>) {
  return (
    <kbd
      className={cn(
        'inline-flex min-w-5 items-center justify-center rounded-xs bg-chip px-1 font-sans text-xs/5 font-normal whitespace-nowrap text-muted-foreground',
        className,
      )}
      {...props}
    />
  );
}

/** The act of a message under a thumb: it takes 4 px more on each side than what one sees of it. */
export const underThumb = 'border-transparent phone:size-11 phone:rounded-[0.75rem] phone:border-4 phone:bg-clip-padding phone:shadow-none';

/** Shows what it holds whole, or not at all where it has not the room: a second line is out of it. */
const whole = 'flex h-5 min-w-0 flex-wrap items-center justify-end overflow-hidden text-xs text-muted-foreground before:h-full';

/**
 * What the keys do in a message, before the act that sends it: Enter, unless it `stays` here as it is, and how to start
 * a line, for a message that is no longer short nor long yet. Neither moves anything under who types, nor takes its room
 * from what else the row says. A phone has its own key for a line, and the act alone sends.
 */
export function MessageKeys({ text, stays, children }: { text: string; stays: boolean; children?: ReactNode }) {
  return (
    <>
      <span aria-hidden className={cn(whole, '-ml-1 flex-1')}>
        {!stays && /^.{41,150}$/u.test(text) && (
          <span className="flex items-center gap-1 whitespace-nowrap phone:hidden">
            {shift}
            <CornerDownLeft className="size-3" />à la ligne
          </span>
        )}
      </span>
      {children}
      <span aria-hidden data-part="key" className={cn(whole, 'shrink-9999 group-has-[h2:focus-visible]/page:invisible phone:hidden', stays && 'invisible')}>
        <CornerDownLeft className="mx-0.5 size-3.5 shrink-0" />
      </span>
    </>
  );
}
