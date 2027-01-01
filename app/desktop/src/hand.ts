/** Two steps of one scroll are closer than this, and so are a key and the first one it makes. */
const pause = 150;
/** A key makes its first step before so many frames, however long a busy window is to draw them. */
const frames = 5;
/** No scroll goes on by itself for longer. */
const longest = 3000;
/** A busy window gets the steps of a scroll this late: a key pressed meanwhile can come first. */
const late = 1000;
/** A wheel turned slowly makes a notch at least this often. */
const slow = 500;
/** Two slow notches of a mouse, 4 px each on a Mac. By one alone, a wheel can turn back as it stops. */
const climb = 8;
/** The keys that lead up. */
const rises = ['ArrowUp', 'Home', 'PageUp'];

/** In a field, a key moves what is written. These can scroll the page from there too. */
const scrolls = ['Home', 'End', 'PageUp', 'PageDown', 'Tab'];

/**
 * What the owner does to scroll a page. A trackpad goes on for a second or two after the fingers have left it: what
 * is sent meanwhile leads down, and the end of that scroll is not them going back up to read. What they do next is:
 * a wheel that starts again, a key, or a press, which the scroll bar tells too.
 */
export function hand() {
  /** When the last step of the wheel was made, and when the window got it. */
  let made = -Infinity;
  let told = -Infinity;
  /** The longest step of late: it gets shorter with the scroll. Several of them can come as one. */
  let peak = 0;
  let way = 0;
  /** When they last led the page up. */
  let rose = -Infinity;
  /** The first wheel up since the page last went up: its step is still to be told. */
  let awaits = -Infinity;
  /** How far up it has gone without a rest, and when it last did. */
  let risen = 0;
  let moved = -Infinity;
  /** How far it last went with nothing told since. Safari can move it a moment before it tells of the wheel. */
  let ahead = 0;
  /** When they last pressed a key that leads up, and the frames in which its first step can still come. */
  let pressed = -Infinity;
  let due = 0;
  let next = 0;
  let sent = -Infinity;
  /** The page was scrolling when they sent something, and they did nothing since. */
  let still = false;
  let left = false;

  const acts = () => {
    still = false;
  };
  const recent = (at: number) => performance.now() - at < slow;
  const wheel = ({ deltaY, timeStamp }: WheelEvent) => {
    /** Sideways, it says nothing of this scroll. */
    if (!deltaY) return;
    const step = Math.abs(deltaY);
    const anew = timeStamp - made > pause || way * deltaY < 0;
    /** What goes on by itself only slows down: a much longer step, one back, or one after a pause, is a new scroll. */
    if (anew || step > 3 * peak) {
      acts();
      /** It is their next act: a key pressed before it can have gone to another box. */
      if (timeStamp > pressed) due = 0;
      /** Whatever they sent before it. */
      risen = Math.max(timeStamp - moved < pause ? ahead : 0, risen);
    }
    ahead = 0;
    made = timeStamp;
    told = performance.now();
    way = deltaY;
    peak = anew ? step : Math.max(0.9 * peak, step);
    rose = deltaY < 0 ? told : -Infinity;
    if (deltaY > 0) awaits = -Infinity;
    else if (told - awaits >= late) awaits = told;
    if (deltaY > 0) risen = Math.min(0, risen);
  };
  const draws = () => {
    if (--due > 0) next = requestAnimationFrame(draws);
  };
  const press = (act: Event) => {
    const { key, repeat } = act instanceof KeyboardEvent ? act : { key: '', repeat: false };
    const writes = act.target instanceof Element && !!act.target.closest('input, textarea, select');
    if (writes && !scrolls.includes(key)) return;
    const up = rises.includes(key);
    /** Held down, it leads another box up if the page has not moved by then. */
    if (up && repeat && risen < 1) return;
    acts();
    pressed = up ? performance.now() : -Infinity;
    /** An older wheel says nothing of this act, even by a step told after it. */
    rose = pressed;
    awaits = -Infinity;
    cancelAnimationFrame(next);
    due = up ? frames : 0;
    if (up) {
      next = requestAnimationFrame(draws);
    }
    risen = up ? 0 : Math.min(0, risen);
    ahead = 0;
  };
  const rests = () => still && performance.now() - sent < longest;
  /** One press says it: the first step that the page makes then is enough. */
  const keyed = () => due > 0 || performance.now() - pressed < pause;

  return {
    acts,
    /** They send something: from here, the scroll that goes on counts no more. Without one, all that comes is theirs. */
    sends() {
      sent = performance.now();
      still = sent - told < late;
      left = false;
      risen = -Infinity;
      ahead = 0;
      awaits = -Infinity;
    },
    /** It left: the view follows it. What is refused leaves the page to its scroll. */
    leaves() {
      left = true;
    },
    /** What moves the page is the end of a scroll older than what they sent. */
    get rests() {
      return rests();
    },
    /** The same, once that message has left. */
    get holds() {
      return left && rests();
    },
    /** The page went `up` by as much. It says so itself: what they scroll can be a box in it. */
    went(up: number) {
      if (up <= 0) return;
      const now = performance.now();
      /** A busy window tells of a step long after its wheel: it goes with the steps made around that wheel. */
      const waited = now - awaits < late;
      risen = ((waited ? awaits : now) - moved < slow ? risen : Math.min(0, risen)) + up;
      if (waited) rose = now;
      awaits = -Infinity;
      ahead = up;
      moved = now;
    },
    /** A key is about to take them up. Safari gives that up if something says where the page is before it goes. */
    get starts() {
      return keyed() && risen < 1;
    },
    /** They are on their way up. */
    get climbs() {
      const key = keyed();
      return !rests() && (key || recent(rose)) && recent(moved) && risen >= (key ? 1 : climb);
    },
    /** An act anywhere can lead `box` somewhere: a link in another column, a shortcut. */
    attach(box: HTMLElement) {
      box.addEventListener('wheel', wheel, { passive: true });
      for (const act of ['keydown', 'pointerdown']) addEventListener(act, press, { capture: true, passive: true });
      return () => {
        box.removeEventListener('wheel', wheel);
        for (const act of ['keydown', 'pointerdown']) removeEventListener(act, press, { capture: true });
      };
    },
  };
}
