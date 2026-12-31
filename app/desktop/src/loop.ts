/** Left without a hand for this long, the marks rest. */
const patience = 60_000;

/** The marks that can turn, and whether each one is in sight. */
const marks = new Map<SVGElement, boolean>();
let last = performance.now();
let alone = false;

/**
 * One turns for what goes on by itself: the last one in sight, since a page goes from its list to the thing that is
 * open, then to what its agent does now. The others show the same mark, still. Each press has its own beside it.
 */
function settle() {
  let one: SVGElement | undefined;
  for (const [mark, seen] of marks)
    if (seen && !('asked' in mark.dataset) && !(one && one.compareDocumentPosition(mark) & Node.DOCUMENT_POSITION_PRECEDING)) one = mark;
  for (const [mark, seen] of marks) {
    const turns = seen && !document.hidden && ('asked' in mark.dataset || (mark === one && !alone));
    mark.toggleAttribute('data-rests', !turns);
    // All in step. Only one that runs: a start given to one that its style holds would make it turn for good.
    if (turns) for (const turn of mark.getAnimations()) if (turn.playState === 'running') turn.startTime = 0;
  }
}

/** What must show of a mark for it to be in sight: the edge of one turns for nobody. */
const half = 0.5;
const sight = new IntersectionObserver(
  (all) => {
    for (const { target, intersectionRatio } of all) if (marks.has(target as SVGElement)) marks.set(target as SVGElement, intersectionRatio >= half);
    settle();
  },
  { threshold: half },
);

function wait() {
  const left = last + patience - performance.now();
  if (left > 0) return void setTimeout(wait, left);
  alone = true;
  settle();
}
wait();
document.addEventListener('visibilitychange', settle);

/** Somebody is there: a press, a key, a wheel, a pointer that moves. */
export function hand() {
  last = performance.now();
  if (!alone) return;
  alone = false;
  wait();
  settle();
}

/** The ref of a mark. It rests until it is seen, so that news that draw it again wake nothing. */
export function turns(mark: SVGSVGElement | null) {
  if (!mark) return;
  mark.toggleAttribute('data-rests', true);
  marks.set(mark, false);
  sight.observe(mark);
  return () => {
    marks.delete(mark);
    sight.unobserve(mark);
    settle();
  };
}
