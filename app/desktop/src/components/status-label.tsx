import { CircleCheck, CircleDashed, CircleDot, CircleX, TriangleAlert } from 'lucide-react';
import type { HTMLAttributes } from 'react';
import { cn } from '#lib/utils';

const tones = {
  // Reserved for a choice that waits for the person.
  attention: ['text-attention', CircleDot],
  warning: ['text-warning', TriangleAlert],
  destructive: ['text-destructive', CircleX],
  success: ['text-success', CircleCheck],
  muted: ['text-muted-foreground', CircleDashed],
} as const;

export type Tone = keyof typeof tones;

/** A state told by its icon and its words. Colour only repeats it. Without a tone it stays plain text. */
export function StatusLabel({
  tone,
  as: Tag = 'span',
  className,
  children,
  ...props
}: HTMLAttributes<HTMLElement> & { tone?: Tone; as?: 'span' | 'p' }) {
  const [color, Icon] = tone ? tones[tone] : [];
  return (
    <Tag data-tone={tone} className={cn(color, className)} {...props}>
      {Icon && <Icon className="mr-1.5 inline size-[1.1em] align-[-0.15em]" />}
      {children}
    </Tag>
  );
}
