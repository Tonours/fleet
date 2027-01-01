import { useLayoutEffect, useRef } from 'react';
import type { Tone } from '#components/status-label';
import { cn } from '#lib/utils';
import { line } from './factory';
import { moving } from './motion';

const round = 2 * Math.PI * 7;
/** What the bead keeps free on each side of its middle, in turns: the end of a line is round too. */
const gap = 5.4 / round;
/** Where the bead stands: in the middle of the fifth of its step, from the top. */
const spot = (at: number) => (at + 0.5) / 5;

/** The same in words, for a tooltip. A merge can come before the steps that it did not wait for: it says nothing of them. */
export function ringSays(at: number) {
  const now = Math.min(at, line.length - 1);
  return `Étape ${now + 1} sur ${line.length}${at > now ? ', faite' : ''}\u00a0: ${line[now].name.toLowerCase()}`;
}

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

/** Where the bead stands right now, in turns, when a previous move is still under way. */
function angleOf(el: Element) {
  const { a, b } = new DOMMatrixReadOnly(getComputedStyle(el).transform);
  const turns = Math.atan2(b, a) / (2 * Math.PI);
  return turns < 0 ? turns + 1 : turns;
}

/** The bead walks along its ring from the old step to the new one, and the arcs behind and ahead follow it. */
function walk(ring: SVGSVGElement, from: number, to: number) {
  const timed = moving();
  if (!timed) return;
  const pass = timed('pass', 'out');
  const bead = ring.querySelector<SVGCircleElement>(':scope > circle');
  const past = ring.querySelector<SVGCircleElement>('.stroke-past');
  const rest = ring.querySelector<SVGCircleElement>('.stroke-rest');
  const current = bead?.getAnimations().length ? angleOf(bead) : spot(from);
  const target = spot(to);
  bead?.getAnimations().forEach((anim) => anim.cancel());
  bead?.animate([{ transform: `rotate(${current}turn)` }, { transform: `rotate(${target}turn)` }], pass);
  if (past) {
    past.getAnimations().forEach((anim) => anim.cancel());
    past.animate(
      [
        { strokeDasharray: `${Math.max(0, current - gap) * round} ${round}` },
        { strokeDasharray: `${Math.max(0, target - gap) * round} ${round}` },
      ],
      pass,
    );
  }
  const restFrom = Math.min(1, current + gap);
  const restTo = Math.min(1, target + gap);
  if (rest) {
    rest.getAnimations().forEach((anim) => anim.cancel());
    rest.animate(
      [
        { strokeDasharray: `${(1 - restFrom) * round} ${round}`, strokeDashoffset: `${-restFrom * round}` },
        { strokeDasharray: `${(1 - restTo) * round} ${round}`, strokeDashoffset: `${-restTo * round}` },
      ],
      pass,
    );
  } else if (restFrom < 0.99) {
    const tail = ring.querySelector('g')?.appendChild(document.createElementNS('http://www.w3.org/2000/svg', 'circle'));
    if (tail) {
      tail.setAttribute('cx', '9');
      tail.setAttribute('cy', '9');
      tail.setAttribute('r', '7');
      tail.setAttribute('class', 'stroke-rest');
      const fade = tail.animate(
        [
          { strokeDasharray: `${(1 - restFrom) * round} ${round}`, strokeDashoffset: `${-restFrom * round}` },
          { strokeDasharray: `0 ${round}`, strokeDashoffset: `${-round}` },
        ],
        pass,
      );
      fade.onfinish = fade.oncancel = () => tail.remove();
    }
  }
}

/** The bead walks to the top, the ring closes behind it, then the check is drawn. The ring is closed all the same: this is laid over it. */
function close(ring: SVGSVGElement, from: number) {
  const timed = moving();
  if (!timed) return;
  const [arc, bead, check] = ring.querySelectorAll('circle, path');
  const pass = timed('pass', 'out');
  const start = spot(Math.min(from, line.length - 1));
  arc.animate([{ strokeDasharray: `${Math.max(0, start - gap) * round} ${round}` }, { strokeDasharray: `${round} ${round}` }], pass);
  bead.animate([{ opacity: 1, transform: `rotate(${start}turn)` }, { opacity: 1, offset: 0.7 }, { opacity: 0, transform: 'rotate(1turn)' }], pass);
  check.animate([{ strokeDasharray: 12, strokeDashoffset: -12 }, { strokeDasharray: 12, strokeDashoffset: 0 }], { ...timed('settle', 'out'), delay: pass.duration * 0.8, fill: 'backwards' });
}

/**
 * How far a work is: a fifth for the plan, the code, the checks, the review and the merge. What it has behind it is in
 * a strong line, what is to come in a light one. Once it is merged the ring closes on a check: it is `seen` to where its
 * owner looks at that work. Its words are beside it, unless it `says` them itself.
 */
export function Ring({ at, tone, says, seen, className }: { at: number; tone: Tone; says?: boolean; seen?: boolean; className?: string }) {
  const own = useRef<SVGSVGElement>(null);
  const was = useRef(at);
  /** What closed while its owner was elsewhere is found closed. */
  useLayoutEffect(() => () => void (was.current = line.length), []);
  useLayoutEffect(() => {
    const from = was.current;
    was.current = at;
    if (from === at || from >= line.length || !own.current!.getClientRects().length) return;
    if (at === line.length) {
      if (seen) close(own.current!, from);
    } else walk(own.current!, from, at);
  }, [at]);
  return (
    <svg
      ref={own}
      {...(says ? { role: 'img', 'aria-label': ringSays(at) } : { 'aria-hidden': true })}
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
        <>
          <circle cx="9" cy="2" r="3" style={{ transformOrigin: '9px 9px' }} className="fill-success opacity-0" />
          <path d="M6 9.25l2.1 2.1 3.9-4.4" className="stroke-success" />
        </>
      )}
    </svg>
  );
}
