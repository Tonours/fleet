import { Loader2 } from 'lucide-react';
import { cn } from '#lib/utils';

/** Turns while something is on its way. Words beside it say what, so a screen reader hears nothing of it. */
export const Turning = ({ className }: { className?: string }) => (
  <Loader2 aria-hidden data-part="turning" className={cn('size-3.5 shrink-0 motion-safe:animate-spin', className)} />
);

/** The same for work that goes on for minutes, not for the time of an answer: it turns slower. */
export const Running = ({ className }: { className?: string }) => (
  <Turning className={cn('motion-safe:animate-[spin_1.8s_linear_infinite]', className)} />
);
