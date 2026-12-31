import { Circle, CircleAlert, CircleCheck, CircleDashed, CircleDot, CircleX, createLucideIcon } from 'lucide-react';
import type { HTMLAttributes } from 'react';
import { Running } from '#components/turning';
import { cn } from '#lib/utils';

/** Lit, without a rim: the one mark that calls. */
const Lamp = createLucideIcon('lamp', [['circle', { cx: 12, cy: 12, r: 6, fill: 'currentColor', stroke: 'none', key: 'lamp' }]]);

const tones = {
  // Reserved for a choice that waits for the person. Only the sign is orange: on the tint of a line,
  // it is too light for a word.
  attention: ['text-foreground', Lamp, 'text-attention'],
  warning: ['text-warning', CircleAlert],
  destructive: ['text-destructive', CircleX],
  success: ['text-success', CircleCheck],
  muted: ['text-muted-foreground', CircleDashed],
  running: ['text-foreground', Running],
  resting: ['text-muted-foreground', Circle],
} as const;

export type Tone = keyof typeof tones;
export type BadgeTone = Exclude<Tone, 'attention'>;

/** The icon of a state alone, on a line that says its words further. */
export function StatusMark({ tone, className }: { tone: Tone; className?: string }) {
  const [color, Icon, sign] = tones[tone];
  return <Icon aria-hidden data-tone={tone} className={cn('size-4 shrink-0', sign ?? color, className)} />;
}

type Props = HTMLAttributes<HTMLElement> & { as?: 'span' | 'p' } & (
    | { tone?: Tone; badge?: false }
    // Orange belongs to the choice that waits, so a badge never takes it.
    | { tone?: BadgeTone; badge?: boolean }
  );

/**
 * A state told by its icon and its words. Colour only repeats it. Without a tone it
 * stays plain text. `badge` gives it the weight of an exception in a list, never a ground.
 */
export function StatusLabel({ tone, as: Tag = 'span', badge, className, children, ...props }: Props) {
  const [color, Icon, sign] = tone ? tones[tone] : [];
  return (
    <Tag
      data-tone={tone}
      className={cn(
        badge && 'inline-block max-w-full text-xs/5 font-medium text-foreground',
        color,
        className,
      )}
      {...props}
    >
      {Icon && <Icon className={cn('mr-2 inline size-[1.1em] align-[-0.15em]', sign)} />}
      {children}
    </Tag>
  );
}
