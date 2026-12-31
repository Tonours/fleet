import { cn } from '#lib/utils';

const tones = {
  attention: 'bg-attention',
  destructive: 'bg-destructive',
  success: 'bg-success',
  warning: 'bg-warning',
  muted: 'border border-input',
};

/** The colour of a state, beside its words. */
export function Dot({ tone = 'muted', className }: { tone?: keyof typeof tones; className?: string }) {
  return <span aria-hidden data-part="dot" className={cn('size-2 shrink-0 rounded-full', tones[tone], className)} />;
}
