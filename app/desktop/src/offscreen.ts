/**
 * Draws the messages of a conversation, in what scrolls it, only near the view. Off screen, each one keeps the height it
 * was measured at, so nothing moves when it comes back. What can change that height has it drawn and measured again. An
 * engine that would cut the tint of a control at the edge of its message, like the one of Safari, draws them all.
 */
export function offscreen(box: HTMLElement, list: HTMLElement) {
  if (!CSS.supports('content-visibility', 'auto') || !CSS.supports('overflow-clip-margin', '1px'))
    return { fits() {}, remove() {} };
  /** What the page gives to all its messages: the sizes that its rules read, and the one that their lines wrap to, exact. */
  const look = () => {
    const { width, fontSize } = getComputedStyle(list);
    return `${innerWidth} ${innerHeight} ${width} ${fontSize}`;
  };
  let looked = look();
  const messages = () => [...list.querySelectorAll<HTMLElement>(':scope > article')];
  /** Those that are being measured, and the height that the others have. */
  const waiting = new Set<Element>();
  const known = new WeakMap<Element, number>();
  /** A wheel can move the page a frame before the browser draws a skipped message. Keep the next screen ready on both
   * sides. Read all positions before changing how any message is drawn. */
  const show = () => {
    const { top, bottom, height } = box.getBoundingClientRect();
    if (!height || !list.getClientRects().length) return;
    const draw: HTMLElement[] = [];
    const defer: HTMLElement[] = [];
    for (const one of messages()) {
      if (waiting.has(one) || !known.has(one)) continue;
      const at = one.getBoundingClientRect();
      const distance = Math.max(top - at.bottom, at.top - bottom);
      /** Give a message another screen before letting it go, so scrolling back a little doesn't toggle it twice. */
      if (one.style.contentVisibility === 'auto') {
        if (distance < height) draw.push(one);
      } else if (distance >= 2 * height) defer.push(one);
    }
    for (const one of draw) one.style.contentVisibility = '';
    for (const one of defer) one.style.contentVisibility = 'auto';
  };
  const heights = new ResizeObserver((all) => {
    let changed = false;
    let measured = false;
    for (const { target, contentRect } of all) {
      /** Behind another space a message has no height. It gets its first one when it shows. */
      if (!contentRect.height) continue;
      if (!waiting.delete(target)) {
        changed ||= contentRect.height !== known.get(target);
        continue;
      }
      known.set(target, contentRect.height);
      const { style } = target as HTMLElement;
      style.containIntrinsicBlockSize = `auto ${contentRect.height}px`;
      measured = true;
    }
    /** One that is drawn has another height, and nothing in it changed: the page did, and those off screen cannot tell. */
    if (changed) again();
    else if (measured) show();
  });
  const measure = (some: Iterable<HTMLElement>) => {
    for (const one of some) {
      if (waiting.has(one)) continue;
      one.style.contentVisibility = '';
      waiting.add(one);
      heights.unobserve(one);
      heights.observe(one);
    }
  };
  const holder = (node: Node) => {
    const el = node instanceof Element ? node : node.parentElement;
    const one = el?.closest<HTMLElement>('[data-part=transcript] > article');
    return one && list.contains(one) ? [one] : [];
  };
  const changes = new MutationObserver((all) => {
    /** On the message itself these are the two properties above, and where the hand is (`press.ts`) only gives a shade. */
    const inside = all.filter(({ type, target, attributeName }) =>
      type !== 'attributes' || (target.parentNode !== list && !/^data-(press|still|back|held)$/.test(attributeName!)),
    );
    /** A message that is taken away is no longer followed. One that only moved is measured again below. */
    for (const { removedNodes } of all)
      for (const one of removedNodes)
        if (one instanceof Element) {
          waiting.delete(one);
          heights.unobserve(one);
        }
    /** The space at the edge of a message depends on what is beside it. */
    const touched = inside.flatMap(({ target, addedNodes, previousSibling, nextSibling }) =>
      target === list ? [...addedNodes, previousSibling, nextSibling].filter((one) => one !== null) : [target],
    );
    measure(new Set(touched.flatMap(holder)));
  });
  const loaded = ({ target }: Event) => measure(holder(target as Node));
  const again = () => measure(messages());
  /** A finger gets more room in a fold, and only messages off screen can have one: no size and nothing drawn tells of it. */
  const finger = matchMedia('(pointer: coarse)');

  again();
  changes.observe(list, { childList: true, characterData: true, attributes: true, subtree: true });
  box.addEventListener('scroll', show, { passive: true });
  list.addEventListener('load', loaded, { capture: true });
  document.fonts.addEventListener('loadingdone', again);
  finger.addEventListener('change', again);
  return {
    /** Every height is right from here, whatever the window has become. The page is about to be read. */
    fits() {
      const now = look();
      if (now === looked) return show();
      looked = now;
      again();
    },
    remove() {
      heights.disconnect();
      changes.disconnect();
      box.removeEventListener('scroll', show);
      list.removeEventListener('load', loaded, { capture: true });
      document.fonts.removeEventListener('loadingdone', again);
      finger.removeEventListener('change', again);
    },
  };
}
