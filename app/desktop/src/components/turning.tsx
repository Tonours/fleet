import { cn } from '#lib/utils';
import { turns } from '../loop';

/** An arc on its track. The words beside it say what goes on, so a screen reader hears nothing of it. */
const Mark = ({ asked, className }: { asked?: boolean; className: string }) => (
  <svg
    ref={turns}
    aria-hidden
    data-part="turning"
    data-asked={asked ? '' : undefined}
    viewBox="0 0 16 16"
    fill="none"
    strokeWidth="1.5"
    strokeLinecap="round"
    className={cn('shrink-0', className)}
  >
    <circle cx="8" cy="8" r="6.25" className={asked ? 'stroke-current opacity-30' : 'stroke-(--rest)'} />
    <path d="M8 1.75A6.25 6.25 0 0 1 14.14 9.17" className={asked ? 'stroke-current' : 'stroke-(--running)'} />
  </svg>
);

/** What a press waits for: it turns fast, in the colour of its button. */
export const Turning = ({ className }: { className?: string }) => <Mark asked className={cn('size-3.5 phone:size-4', className)} />;

/** What goes on by itself: it turns slowly, and one at a time (`loop.ts`). */
export const Running = ({ className }: { className?: string }) => <Mark className={cn('size-4', className)} />;
