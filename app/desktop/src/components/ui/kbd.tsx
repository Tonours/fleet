import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';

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
