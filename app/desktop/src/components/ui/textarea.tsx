import type { ComponentProps } from 'react';
import { cn } from '#lib/utils';
import { field } from './input';

export function Textarea({ className, ...props }: ComponentProps<'textarea'>) {
  return <textarea spellCheck={false} autoCorrect="off" className={cn(field, 'resize-y', className)} {...props} />;
}
