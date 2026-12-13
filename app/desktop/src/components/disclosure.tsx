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
    <details
      className={cn('border-b border-border open:pb-3 [&[open]>summary>span>svg]:rotate-90', className)}
      {...props}
    >
      <summary
        data-item={item ? '' : undefined}
        className="cursor-pointer list-none rounded-sm py-2 text-foreground hover:bg-accent hover:shadow-[0.75rem_0_var(--accent),-0.75rem_0_var(--accent)] [&::-webkit-details-marker]:hidden"
      >
        <span className="flex items-start gap-1.5">
          <ChevronRight className="my-0.75 size-3.5 shrink-0 text-muted-foreground" />
          <span className="min-w-0 flex-1 text-sm/5">{summary}</span>
        </span>
      </summary>
      <div className="mb-1 ml-5 *:my-2 [&>details]:border-0">{children}</div>
    </details>
  );
}
