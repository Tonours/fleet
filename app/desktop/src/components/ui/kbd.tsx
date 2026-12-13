import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';

/** One key, as printed on the keyboard. */
export function Kbd({ className, ...props }: ComponentProps<'kbd'>) {
  return (
    <kbd
      className={cn(
        'inline-block min-w-4.5 rounded-sm border border-border px-1 text-center font-sans text-[0.6875rem]/4 whitespace-nowrap text-muted-foreground',
        className,
      )}
      {...props}
    />
  );
}
