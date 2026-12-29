/** Two events of one scroll are closer than this. */
const pause = 150;
/** An engine that smooths the wheel still moves the page this long after its last event. */
const tail = 1000;
/** No scroll goes on by itself for longer. */
const longest = 3000;

/**
 * A trackpad goes on scrolling for a second or two once the fingers have left it. What the owner sends meanwhile
 * leads down, and the end of that scroll is not them going back up to read.
 */
export function momentum() {
  let last = -Infinity;
  /** When the last event was made: a busy window gets it later. */
  let made = -Infinity;
  let sent = -Infinity;
  /** The longest step of the scroll. Several of them can come as one. */
  let peak = 0;
  let carried = false;
  return {
    /** What goes on by itself only slows down: a much longer step, or one after a pause, is a new scroll. */
    wheel({ deltaY, timeStamp }: WheelEvent) {
      const step = Math.abs(deltaY);
      const paused = timeStamp - made > pause;
      if (paused || step > 3 * peak) carried = false;
      peak = paused ? step : Math.max(peak, step);
      made = timeStamp;
      last = performance.now();
    },
    /** The owner does something else to the page. */
    ends() {
      carried = false;
    },
    /** The owner sends something: from here, the scroll that goes on counts no more. */
    sends() {
      sent = performance.now();
      carried = sent - last < pause;
    },
    get carried() {
      const now = performance.now();
      return carried && now - last < tail && now - sent < longest;
    },
  };
}
