import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';

/** Shared by every text field and select. */
export const field =
  'block w-full rounded-lg border border-input bg-background px-2.5 py-1.25 text-[0.8125rem]/5 text-foreground placeholder:text-muted-foreground disabled:opacity-50';

export function Input({ className, ...props }: ComponentProps<'input'>) {
  return (
    <input spellCheck={false} autoCorrect="off" className={cn(field, 'file:mr-3 file:cursor-pointer file:underline', className)} {...props} />
  );
}
