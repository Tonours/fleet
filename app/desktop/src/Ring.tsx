import type { Tone } from '#components/status-label';
import { cn } from '#lib/utils';
import { line } from './factory';

const round = 2 * Math.PI * 7;
/** What the bead keeps free on each side of its middle, in turns: the end of a line is round too. */
const gap = 5.4 / round;
/** Where the bead stands: in the middle of the fifth of its step, from the top. */
const spot = (at: number) => (at + 0.5) / 5;

/** The same in words, for a tooltip. */
export const ringSays = (at: number) => (at < line.length ? `Étape ${at + 1} sur ${line.length}\u00a0: ${line[at].name.toLowerCase()}` : 'Les cinq étapes sont faites');

/** The bead says what happens there, in the colour of the words beside it. At rest it still holds 3:1 on both grounds of a tab. */
const beads: Record<Tone, string> = {
  attention: 'fill-attention',
  warning: 'fill-attention',
  destructive: 'fill-destructive',
  running: 'fill-running',
  success: 'fill-success',
  muted: 'fill-input',
  resting: 'fill-input',
};

/** A line of no length would still show its two round ends. */
const Arc = ({ from, to, className }: { from: number; to: number; className: string }) =>
  to - from > 0.01 && <circle cx="9" cy="9" r="7" strokeDasharray={`${(to - from) * round} ${round}`} strokeDashoffset={-from * round} className={className} />;

/**
 * How far a work is: a fifth for the plan, the code, the checks, the review and the merge. What it has behind it is in
 * a strong line, what is to come in a light one. Once it is merged the ring closes on a check. Its words are beside it.
 */
export function Ring({ at, tone, className }: { at: number; tone: Tone; className?: string }) {
  return (
    <svg
      aria-hidden
      data-part="ring"
      data-tone={tone}
      viewBox="0 0 18 18"
      fill="none"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={cn('size-4.5 shrink-0 overflow-visible', className)}
    >
      <g transform="rotate(-90 9 9)">
        {at < 5 ? (
          <>
            <Arc from={spot(at) + gap} to={1} className="stroke-rest" />
            <Arc from={0} to={spot(at) - gap} className="stroke-past" />
          </>
        ) : (
          <Arc from={0} to={1} className="stroke-success" />
        )}
      </g>
      {at < 5 ? (
        <circle cx="9" cy="2" r="3" style={{ transform: `rotate(${spot(at)}turn)`, transformOrigin: '9px 9px' }} className={beads[tone]} />
      ) : (
        <path d="M6 9.25l2.1 2.1 3.9-4.4" className="stroke-success" />
      )}
    </svg>
  );
}
