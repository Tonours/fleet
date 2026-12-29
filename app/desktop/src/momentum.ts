/** Two events, or two steps of the page, of one scroll are closer than this. */
const pause = 150;
/** No scroll goes on by itself for longer. */
const longest = 3000;

/**
 * A trackpad goes on scrolling for a second or two once the fingers have left it. What the owner sends meanwhile
 * leads down, and the end of that scroll is not them going back up to read.
 */
export function momentum() {
  let last = -Infinity;
  /** When the page last went up. An engine that smooths the wheel moves it on, without a gap, once the events end. */
  let went = -Infinity;
  /** When the last event was made: a busy window gets it later. */
  let made = -Infinity;
  let sent = -Infinity;
  /** The longest step of late: it gets shorter with the scroll. Several of them can come as one. */
  let peak = 0;
  /** A step longer than this is not one of the same scroll. */
  const most = () => 3 * peak;
  /**
   * How far up the wheel sends the page, that it has not gone yet: a frame of it, or a few where the engine smooths
   * the wheel. Up to there the page does what the wheel asked. A limit: the browser does not tell who moved the page,
   * so a move of the scroll bar that is no longer than what is owed passes for that step. The step of the wheel comes
   * on top: together they go further than what it asked, and the owner reads there.
   */
  let owed = 0;
  let way = 0;
  let carried = false;
  let left = false;
  return {
    /** What goes on by itself only slows down: a much longer step, one back, or one after a pause, is a new scroll. */
    wheel({ deltaY, timeStamp }: WheelEvent) {
      /** Sideways, it says nothing of this scroll. */
      if (!deltaY) return;
      const step = Math.abs(deltaY);
      const anew = timeStamp - made > pause || way * deltaY < 0;
      if (anew || step > most()) carried = false;
      way = deltaY;
      peak = anew ? step : Math.max(0.9 * peak, step);
      owed = (anew ? 0 : owed) + Math.max(0, -deltaY);
      made = timeStamp;
      last = performance.now();
    },
    /** The page went `up` by as much. Its scroll can come one step before the event of the wheel. */
    scrolled(up: number) {
      if (up > 0) went = performance.now();
      owed -= Math.max(0, up);
      if (owed < -most()) carried = false;
    },
    /** The owner does something else to the page. */
    ends() {
      carried = false;
    },
    /** The owner sends something: from here, the scroll that goes on counts no more. */
    sends() {
      sent = performance.now();
      carried = sent - last < pause;
      left = false;
    },
    /** It left: the view follows it. What is refused leaves the page to its scroll. */
    leaves() {
      left = true;
    },
    /** The page went `up` by itself, since they sent something. Once the wheel is quiet, only what it still owes does. */
    carries(up: number) {
      const now = performance.now();
      return carried && now - Math.max(last, went) < pause && now - sent < longest && up <= owed + (now - last < pause ? most() : 1);
    },
    /** What `carries` takes for a step whose event is still to come. If none does, the owner went there by the scroll bar. */
    early(up: number) {
      return up > Math.max(0, owed) + 1;
    },
    get left() {
      return left;
    },
  };
}
