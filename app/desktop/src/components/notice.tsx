import { CircleAlert, CircleX } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '#lib/utils';

const tones = { warning: [CircleAlert, 'text-warning'], destructive: [CircleX, 'text-destructive'] } as const;

/** One line under the bar, above every column: what to know before reading them. */
export function Notice({ tone = 'warning', children }: { tone?: keyof typeof tones; children: ReactNode }) {
  const [Icon, color] = tones[tone];
  return (
    <div className="notice flex items-baseline gap-2 border-b border-border px-(--inset) py-2.5 text-sm/5 text-pretty wrap-anywhere text-foreground">
      <Icon aria-hidden className={cn('-mt-1 size-4 shrink-0 translate-y-0.75', color)} />
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">{children}</div>
    </div>
  );
}
