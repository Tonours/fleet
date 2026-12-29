import { Check, Circle, CircleDot, Lock, Minus } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '#lib/utils';

const marks = {
  done: { Icon: Check, says: 'Fait', className: 'border-success text-success' },
  now: { Icon: CircleDot, says: 'Étape en cours', className: 'border-foreground bg-foreground text-background' },
  next: { Icon: Circle, says: 'À venir', className: 'border-edge text-transparent' },
  stopped: { Icon: Minus, says: 'Arrêté ici', className: 'border-input text-muted-foreground' },
  /** A step of a line that no order is on. */
  open: { Icon: Circle, says: undefined, className: 'border-input text-transparent' },
  locked: { Icon: Lock, says: 'Verrouillé', className: 'border-input text-muted-foreground' },
};

/** One step of the factory line, joined to the next one. */
export function Rail({
  mark,
  name,
  aside,
  last,
  children,
}: {
  mark: keyof typeof marks;
  name: string;
  aside?: ReactNode;
  last: boolean;
  children?: ReactNode;
}) {
  const { Icon, says, className } = marks[mark];
  return (
    <li className="grid grid-cols-[1.5rem_minmax(0,1fr)] gap-x-4" aria-current={mark === 'now' ? 'step' : undefined}>
      <span className="flex flex-col items-center">
        <span className={cn('grid size-6 shrink-0 place-items-center rounded-full border', className)}>
          <Icon aria-hidden className="size-3.5" />
        </span>
        {!last && <span aria-hidden className={cn('w-px flex-1', mark === 'done' ? 'bg-input' : 'bg-edge')} />}
      </span>
      <div className={cn('grid gap-2', last ? 'pb-1' : 'pb-6')}>
        <p className="m-0 flex items-baseline justify-between gap-3 text-sm/6 text-foreground">
          <span className={mark === 'next' ? 'text-muted-foreground' : 'font-medium'}>
            {name}
            {says && <span className="sr-only"> · {says}</span>}
          </span>
          {aside}
        </p>
        {children}
      </div>
    </li>
  );
}
