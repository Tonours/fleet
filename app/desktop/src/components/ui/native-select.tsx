import { ChevronDown } from 'lucide-react';
import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';
import { field } from './input';

/** The system draws the list, Fleet draws the control. `className` sizes the wrapper. */
export function NativeSelect({ className, ...props }: ComponentProps<'select'>) {
  return (
    <span className={cn('relative block w-full', className)}>
      <select
        className={cn(
          field,
          'cursor-pointer appearance-none truncate pr-8 hover:bg-accent disabled:cursor-default',
          // Linux draws the list from the page, not from the system.
          '[&_option]:bg-background [&_option]:text-foreground',
        )}
        {...props}
      />
      <ChevronDown className="pointer-events-none absolute top-1/2 right-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
    </span>
  );
}
