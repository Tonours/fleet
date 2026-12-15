import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';

/** One key, as printed on the keyboard. */
export function Kbd({ className, ...props }: ComponentProps<'kbd'>) {
  return (
    <kbd
      className={cn(
        'inline-flex min-w-5 items-center justify-center rounded-[5px] border border-border bg-background px-1 font-sans text-xs/5 font-medium whitespace-nowrap text-muted-foreground shadow-[0_1px_0_var(--border)]',
        className,
      )}
      {...props}
    />
  );
}
