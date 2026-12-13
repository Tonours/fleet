import { ChevronRight } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';
import { cn } from '#lib/utils';

/** A native `details`, so find-in-page opens it. `item` puts it on the J and K path. */
export function Disclosure({
  summary,
  item,
  className,
  children,
  ...props
}: ComponentProps<'details'> & { summary: ReactNode; item?: boolean }) {
  return (
    <details className={cn('[&[open]>summary>span>svg]:rotate-90', className)} {...props}>
      <summary data-item={item ? '' : undefined}>
        <span className="flex items-baseline gap-1.5">
          <ChevronRight className="size-3.5 shrink-0 translate-y-0.5 text-muted-foreground" />
          <span className="min-w-0 flex-1">{summary}</span>
        </span>
      </summary>
      <div className="mb-1.75 ml-5 *:my-1.75 [&>details]:border-0">{children}</div>
    </details>
  );
}
