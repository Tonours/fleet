import type { ComponentProps, KeyboardEvent } from 'react';
import { cn } from '#lib/utils';
import { composing, launches } from '../../dialogue';
import { actOf } from '../../phone';

/** Shared by every text field and select. */
export const field =
  'block w-full rounded-md border border-input bg-popover px-3 py-1.25 text-sm text-foreground placeholder:text-muted-foreground disabled:opacity-50';

/** A name, a path, a command, a code or what is searched for is written as it is typed: no keyboard changes it. */
export const verbatim = { spellCheck: false, autoCorrect: 'off', autoCapitalize: 'none', autoComplete: 'off' } as const;

/**
 * Ctrl or Cmd with Enter presses the act of a field, as a click would, and once when the key is held. Enter alone
 * never launches a form: in the field above it has just started a line. While they compose, it takes a candidate.
 */
export function actKey(e: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) {
  if (e.defaultPrevented || composing(e.nativeEvent)) return;
  if (launches(e.nativeEvent)) {
    e.preventDefault();
    if (!e.repeat) actOf(e.currentTarget)?.click();
  } else if (e.key === 'Enter' && e.currentTarget.matches('form input')) e.preventDefault();
}

export function Input({ className, onKeyDown, ...props }: ComponentProps<'input'>) {
  return (
    <input
      {...verbatim}
      className={cn(field, 'file:mr-3 file:cursor-pointer file:underline', className)}
      onKeyDown={(e) => {
        onKeyDown?.(e);
        actKey(e);
      }}
      {...props}
    />
  );
}
