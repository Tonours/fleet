import { hand } from './loop';

/** What changes under the pointer. The name of an order gives its press to its line. */
const shown = 'button:not(.order-pick), a, summary, select, .tab, .choice-row, .order-row, [role=option], [role^=menuitem], [role=separator]';
const pressable = 'button, a, summary, select, .choice-row:not(:has(textarea)), [role=option], [role^=menuitem]';
const off = ':disabled, [aria-disabled=true], :has(> [aria-disabled=true])';
/** A scroll starts on one of these too: a finger holds it this long before it is a press. */
const lines = 'summary, .bleed, .desk-row, .order-pick, [data-item], [role=option], [role^=menuitem]';
const hold = 70;
/** A wheel leads the page under the pointer: what comes there meanwhile is pointed at. */
const roll = 200;
/** Longer than `--quick`. */
const rest = 150;

/**
 * Marks what the hand is on, for the styles: `data-press` on what it presses, `data-still` on what the page has put
 * under a pointer that does not move, `data-back` for a moment on what it has just left, the only thing that fades:
 * the shade of what it lets go of (`press`), the whole look of what the pointer goes away from (`hover`). A style alone
 * cannot tell them. `:active` comes late under a finger, `:hover` holds for all that lies under the pointer, and a
 * transition slows down the answer that is chosen as much as the one that goes back to rest.
 *
 * `data-held` is on the answers of a question while one of them is pressed. No `:has()` may look for a mark of the hand:
 * each press would work out the styles of the whole page again.
 */
export function answerTheHand() {
  let [x, y] = [NaN, NaN];
  let under: HTMLElement[] = [];
  let rolled = -Infinity;
  let held: HTMLElement | undefined;
  /** By the space bar: where the pointer goes changes nothing to it. */
  let keyed = false;
  let soon: ReturnType<typeof setTimeout>;
  const ends = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

  const near = (from: EventTarget | null, what: string) => (from instanceof Element ? from.closest<HTMLElement>(what) : null);
  const back = (el: HTMLElement, from: 'press' | 'hover') => {
    clearTimeout(ends.get(el));
    el.dataset.back = from;
    ends.set(el, setTimeout(() => el.removeAttribute('data-back'), rest));
  };
  const letGo = () => {
    clearTimeout(soon);
    if (held && 'press' in held.dataset) {
      held.removeAttribute('data-press');
      document.querySelector('[data-held]')?.removeAttribute('data-held');
      if (held.dataset.back !== 'hover') back(held, 'press');
    }
    held = undefined;
  };
  /** Once the hand slides off it, or the page takes it away. */
  const slid = () => {
    if (!held || keyed) return;
    const { left, top, right, bottom } = held.getBoundingClientRect();
    if (x < left || x > right || y < top || y > bottom) letGo();
  };
  const take = (from: EventTarget | null, by: 'mouse' | 'finger' | 'key') => {
    letGo();
    const el = near(from, pressable);
    if (!el || el.matches(off)) return;
    keyed = by === 'key';
    const box = (held = el.matches('.order-pick') ? el.closest<HTMLElement>('.order-row')! : el.matches('.word > select') ? el.closest<HTMLElement>('.word')! : el);
    const show = () => {
      box.removeAttribute('data-back');
      box.dataset.press = '';
      if (box.matches('.choice-row')) box.closest('[role$=group]')?.toggleAttribute('data-held', true);
    };
    if (by === 'finger' && el.matches(lines)) soon = setTimeout(show, hold);
    else show();
  };
  const over = (to: EventTarget | null, { clientX, clientY, pointerType }: PointerEvent) => {
    const pointed = pointerType !== 'touch' && (clientX !== x || clientY !== y || performance.now() - rolled < roll);
    const before = under;
    under = [];
    for (let el = near(to, shown); el; el = near(el.parentElement, shown)) under.push(el);
    for (const el of before)
      if (!under.includes(el)) {
        // Without a shade it has none to lose. Under a finger the click comes after this: what it changes is at once.
        if ('still' in el.dataset) el.removeAttribute('data-still');
        else back(el, 'hover');
      }
    for (const el of under)
      if (!before.includes(el)) {
        if (pointed) el.removeAttribute('data-back');
        else el.dataset.still = '';
      }
  };

  const how = { capture: true, passive: true };
  addEventListener(
    'pointerdown',
    ({ target, button, pointerType, clientX, clientY }) => {
      hand();
      [x, y] = [clientX, clientY];
      if (button) letGo();
      else take(target, pointerType === 'mouse' ? 'mouse' : 'finger');
    },
    how,
  );
  for (const act of ['pointerup', 'pointercancel', 'dragstart', 'contextmenu', 'change', 'click']) addEventListener(act, letGo, how);
  addEventListener('keyup', ({ key }) => key === ' ' && letGo(), how);
  addEventListener('blur', letGo);
  addEventListener('blur', ({ target }) => target instanceof HTMLSelectElement && held?.contains(target) && letGo(), how);
  addEventListener('focus', hand);
  addEventListener(
    'pointermove',
    ({ clientX, clientY, pointerType, buttons }) => {
      // A browser tells of a move there too, once the page has changed under the pointer.
      if (clientX === x && clientY === y) return;
      [x, y] = [clientX, clientY];
      hand();
      if (pointerType !== 'touch') for (const el of under) el.removeAttribute('data-still');
      if (buttons || keyed) slid();
      else letGo();
    },
    how,
  );
  addEventListener('scroll', slid, how);
  // What it leaves is told first. A page that asks for a style in between would end the way back before it starts.
  addEventListener('pointerout', (e) => over(e.relatedTarget, e), how);
  addEventListener('pointerover', (e) => over(e.target, e), how);
  addEventListener(
    'wheel',
    () => {
      rolled = performance.now();
      hand();
    },
    how,
  );
  addEventListener(
    'keydown',
    ({ key, repeat }) => {
      hand();
      if (key === ' ' && !repeat) take(document.activeElement, 'key');
    },
    how,
  );
}
