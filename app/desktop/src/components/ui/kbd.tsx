import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';

/** One key, as printed on the keyboard. */
export function Kbd({ className, ...props }: ComponentProps<'kbd'>) {
  return (
    <kbd
      className={cn(
        'inline-block min-w-5 rounded-[5px] bg-foreground/[0.055] px-1 text-center font-sans text-[0.6875rem]/5 whitespace-nowrap text-muted-foreground',
        className,
      )}
      {...props}
    />
  );
}
