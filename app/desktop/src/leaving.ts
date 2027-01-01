import { onBackHooks, topGesture, type Peek } from './back.ts';
import { moving, spring } from './motion.ts';

/** Event payload sent by `Back.kt` from Android 14+ predictive back callbacks. */
export interface BackDetail {
  phase: 'start' | 'progress' | 'cancel' | 'commit';
  progress?: number;
  edge?: 1 | -1;
  y?: number;
}

const finite = (v: unknown, fallback = 0) => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);
const clamp = (p: number) => Math.max(0, Math.min(1, finite(p)));
const round = (v: number) => {
  const n = Number(finite(v).toFixed(4));
  return Object.is(n, -0) ? 0 : n;
};

/** Opacity of the independent shade box between the two pages: 0 at start and 0 at end so corners come and go smoothly. */
export const shadeOf = (p: number) => {
  const k = clamp(p);
  return Math.min(1, k / 0.1) * (1 - k);
};

/** Transform of the leaving page under the finger: down to 90% and 18 px aside, with subtle vertical follow. */
export const transformOf = (p: number, edge: 1 | -1, dy: number) => {
  const k = clamp(p);
  return `translate(${round(edge * k * 18)}px, ${round(finite(dy) * 0.04 * k)}px) scale(${round(1 - 0.1 * k)})`;
};

/** Downward displacement of a bottom sheet or dialog during back gesture, in pixels. */
export const sheetDrop = (p: number) => clamp(p) * 72;

/** Opacity of a dialog veil or a hung menu during back gesture. */
export const overlayDim = (p: number) => 1 - clamp(p) * 0.5;

/** Critically damped return spring (`pull = 0.03`, ending within 0.5 px in 220-260 ms) as progress values `p..0`. */
export const cancelSteps = (p: number) => spring(clamp(p) * 100, 0, 0, 0.03).map((v) => v / 100);

/** Off-screen exit spring (`pull = 0.02`) in pixels from current offset to past the far edge. */
export const leaveSteps = (from: number, edge: 1 | -1, wide: number, speed: number) =>
  spring(from, edge * (wide + 30), edge * Math.max(speed, 0.9), 0.02);

/** Critically damped return spring for a sheet returning from `sheetDrop(p)` to `0`. */
export const sheetCancelSteps = (p: number) => spring(sheetDrop(p), 0, 0, 0.03);

/** Where Android starts a back gesture, in pixels from each side. */
const edgeWidth = 30;

/** Only the last 90 ms of finger travel count for throw speed. */
const recent = 90;
function velocityOf(points: { x: number; at: number }[], now: number) {
  const last = points.at(-1);
  if (!last || now - last.at >= recent) return 0;
  const from = points.find(({ at }) => now - at < recent && at < last.at) ?? points.at(-2);
  return from && from.at < last.at ? (last.x - from.x) / (last.at - from.at) : 0;
}

const veilOf = (box: Element) =>
  box.closest('[data-base-ui-portal]')?.querySelector<HTMLElement>(':scope > .veil') ?? null;

/** Scroll containers whose scroll offset matters when freezing the leaving surface for the exit glide. */
const scrollers =
  '.scroller, [data-part=subject], [data-part=sheet], [data-part=day], [data-part=machine], [data-part=chief-page], [data-sheet-page], [data-part=factory], [data-part=project], main, .order-notes, pre';

/** Clones only the visible branch of the leaving surface as an inert exit picture, stripping `name`/`id`/`role`. */
function takePicture(front: HTMLElement, container: HTMLElement) {
  const style = getComputedStyle(front);
  const paneHost = front.id === 'factory-pane' || front.id === 'day-pane';
  const picture = (paneHost ? front.cloneNode(false) : front.cloneNode(true)) as HTMLElement;
  const visibleChildren: HTMLElement[] = [];
  if (paneHost) {
    for (const child of Array.from(front.children)) {
      if (!(child instanceof HTMLElement)) continue;
      if (child.hidden || child.hasAttribute('data-kept-hidden') || child.style.display === 'none' || child.hasAttribute('data-back-shade')) continue;
      visibleChildren.push(child);
      picture.append(child.cloneNode(true));
    }
  }

  const srcRoot = paneHost ? visibleChildren : [front];
  const srcScrollers = srcRoot.flatMap((el) => [
    ...(el.matches(scrollers) ? [el] : []),
    ...el.querySelectorAll<HTMLElement>(scrollers),
  ]);
  const scrolls = srcScrollers.map((el) => [el.scrollTop, el.scrollLeft] as const);
  const fields = srcRoot.flatMap((el) => [
    ...el.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select'),
  ]);

  picture.inert = true;
  picture.setAttribute('aria-hidden', 'true');
  picture.setAttribute('data-back-leave', '');
  picture.dataset.layer = 'front';
  picture.style.pointerEvents = 'none';
  picture.style.display = style.display;
  if (style.display === 'flex') picture.style.flexDirection = style.flexDirection;
  if (style.display === 'grid') {
    picture.style.gridTemplateColumns = style.gridTemplateColumns;
    picture.style.gridTemplateRows = style.gridTemplateRows;
  }
  for (const prop of ['--inset', '--background', '--secondary', '--accent']) {
    const val = style.getPropertyValue(prop);
    if (val) picture.style.setProperty(prop, val);
  }
  if (style.backgroundColor) picture.style.backgroundColor = style.backgroundColor;

  for (const shade of picture.querySelectorAll('[data-back-shade], #back-shade')) shade.remove();
  // Strip `name` before inserting into the document so cloned radio buttons never untick the live ones.
  for (const attr of ['id', 'role', 'name'])
    for (const one of [picture, ...picture.querySelectorAll(`[${attr}]`)]) one.removeAttribute(attr);

  const clonedFields = [
    ...picture.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select'),
  ];
  fields.forEach((src, i) => {
    const dst = clonedFields[i];
    if (!dst) return;
    if (src instanceof HTMLInputElement && dst instanceof HTMLInputElement && (src.type === 'checkbox' || src.type === 'radio')) {
      dst.checked = src.checked;
    } else {
      dst.value = src.value;
    }
  });

  container.append(picture);
  const dstRoot = paneHost ? (Array.from(picture.children) as HTMLElement[]) : [picture];
  const dstScrollers = dstRoot.flatMap((el) => [
    ...(el.matches(scrollers) ? [el] : []),
    ...el.querySelectorAll<HTMLElement>(scrollers),
  ]);
  scrolls.forEach(([top, left], i) => {
    if (!top && !left) return;
    const dst = dstScrollers[i];
    if (dst) {
      dst.scrollTop = top;
      dst.scrollLeft = left;
    }
  });
  return picture;
}

type PageSession = {
  kind: 'page';
  peek: Peek;
  container: HTMLElement;
  front: HTMLElement;
  under: HTMLElement | null;
  extra?: HTMLElement;
  addedUnderInert?: boolean;
  addedExtraInert?: boolean;
  shade: HTMLElement | null;
  fixedShade?: boolean;
  p: number;
  dy: number;
  edge: 1 | -1;
  y0: number;
  points: { x: number; at: number }[];
};

type Session =
  | { kind: 'sheet'; el: HTMLElement; veil: HTMLElement | null; p: number; edge: 1 | -1; y0: number; points: { x: number; at: number }[] }
  | { kind: 'menu'; el: HTMLElement; p: number; edge: 1 | -1; y0: number; points: { x: number; at: number }[] }
  | PageSession;

let listens = false;
let suppressArrive = false;
let suppressScrollIntoView = false;
let abortNow: (() => void) | undefined;

/** Consumed once by `Workspace` in its arrival effect so `arrive()` does not replay after a committed back gesture. */
export function consumeLeft() {
  if (!suppressArrive) return false;
  suppressArrive = false;
  return true;
}

/** Consumed once by `Workspace` in its scroll-restore effect so the behind list does not jump after a committed back gesture. */
export function consumeBackScroll() {
  if (!suppressScrollIntoView) return false;
  suppressScrollIntoView = false;
  return true;
}

/** Immediately ends any in-progress gesture when navigation or a dialog changes the page on its own. */
export function cancelLeaving() {
  abortNow?.();
}

/**
 * Listens for Android 14+ predictive back events (`fleet:back`) and drives the leaving page (or sheet/menu) live under
 * the finger. When `prefers-reduced-motion: reduce` is active, does nothing visually and lets `popstate` perform back.
 */
export function listenToLeaving() {
  if (listens) return;
  listens = true;

  let active: Session | undefined;
  let pendingCommit: PageSession | undefined;
  let pendingTimer = 0;
  let settling: (() => void) | undefined;
  let resetTimer = 0;

  function flushSettling() {
    const done = settling;
    settling = undefined;
    done?.();
  }

  function releaseShade(session: PageSession) {
    if (!session.shade) return;
    if (session.fixedShade) {
      session.shade.removeAttribute('data-back-shade');
      session.shade.style.opacity = '';
    } else {
      session.shade.remove();
    }
  }

  function releasePage(session: PageSession) {
    session.front.style.transform = '';
    session.front.removeAttribute('data-layer');
    if (session.under) {
      session.under.removeAttribute('data-layer');
      if (session.addedUnderInert) session.under.inert = false;
    }
    if (session.extra) {
      session.extra.removeAttribute('data-layer');
      if (session.addedExtraInert) session.extra.inert = false;
    }
    session.container.removeAttribute('data-leaving');
    session.container.removeAttribute('data-stack');
    session.peek.close();
  }

  function releasePendingCommit() {
    window.clearTimeout(pendingTimer);
    if (!pendingCommit) return;
    const session = pendingCommit;
    pendingCommit = undefined;
    releasePage(session);
  }

  function clearActive() {
    if (!active) return;
    const session = active;
    active = undefined;
    if (session.kind === 'sheet') {
      session.el.style.translate = '';
      if (session.veil) session.veil.style.opacity = '';
    } else if (session.kind === 'menu') {
      session.el.style.opacity = '';
    } else {
      releaseShade(session);
      releasePage(session);
    }
  }

  abortNow = () => {
    clearActive();
    releasePendingCommit();
  };

  function begin(detail: BackDetail) {
    // While a committed swipe waits for its `popstate`, never release it or start a second visual gesture.
    if (pendingCommit) return;
    flushSettling();
    clearActive();
    if (!moving()) return;
    const gesture = topGesture();
    if (!gesture) return;
    const edge: 1 | -1 = detail.edge === -1 ? -1 : 1;
    const p = clamp(detail.progress ?? 0);
    const y0 = finite(detail.y, 0);
    const points = [{ x: p * innerWidth * 0.62, at: performance.now() }];

    if (gesture.kind === 'sheet') {
      const el = gesture.el();
      if (!el?.isConnected) return;
      const veil = veilOf(el);
      for (const part of [el, veil]) {
        if (!part) continue;
        for (const anim of part.getAnimations()) anim.cancel();
      }
      el.style.translate = `0 ${sheetDrop(p)}px`;
      if (veil) veil.style.opacity = String(overlayDim(p));
      active = { kind: 'sheet', el, veil, p, edge, y0, points };
      return;
    }

    if (gesture.kind === 'menu') {
      const el = gesture.el();
      if (!el?.isConnected) return;
      for (const anim of el.getAnimations()) anim.cancel();
      el.style.opacity = String(overlayDim(p));
      active = { kind: 'menu', el, p, edge, y0, points };
      return;
    }

    const peek = gesture.peek();
    if (!peek) return;
    const layers = peek.open();
    if (!layers) return;
    const { container, front, under, extra, day, side, exchange } = layers;
    // Finish any entrance animation (`arrive`) still running on the leaving layer so it never turns translucent mid-drag.
    for (const anim of front.getAnimations()) anim.cancel();
    const fixed = under ? container.querySelector<HTMLElement>(':scope > #back-shade') : null;
    const shade = under ? (fixed ?? document.createElement('div')) : null;
    if (shade) {
      shade.setAttribute('data-back-shade', '');
      shade.setAttribute('aria-hidden', 'true');
      shade.style.opacity = String(shadeOf(p));
      if (!fixed) container.append(shade);
    }

    const isSplit = container.matches('[data-part=split]');
    if (isSplit) container.setAttribute('data-leaving', day ? 'day' : side ? 'side' : exchange ? 'exchange' : '');
    else container.setAttribute('data-stack', under ? '' : 'plain');

    const alreadyInert = (el: HTMLElement) =>
      el.inert || (el.children.length > 0 && Array.from(el.children).every((c) => !(c instanceof HTMLElement) || c.inert || c.hidden));

    let addedUnderInert = false;
    if (under) {
      under.setAttribute('data-layer', 'under');
      addedUnderInert = !alreadyInert(under);
      if (addedUnderInert) under.inert = true;
    }
    let addedExtraInert = false;
    if (extra) {
      extra.setAttribute('data-layer', 'under-foot');
      addedExtraInert = !alreadyInert(extra);
      if (addedExtraInert) extra.inert = true;
    }
    front.setAttribute('data-layer', 'front');
    front.style.transform = transformOf(p, edge, 0);

    active = { kind: 'page', peek, container, front, under, extra, addedUnderInert, addedExtraInert, shade, fixedShade: !!fixed, p, dy: 0, edge, y0, points };
  }

  function progress(detail: BackDetail) {
    if (!moving()) {
      clearActive();
      return;
    }
    if (!active) begin(detail);
    if (!active) return;
    const p = clamp(detail.progress ?? active.p);
    active.p = p;
    active.points.push({ x: p * innerWidth * 0.62, at: performance.now() });

    if (active.kind === 'sheet') {
      active.el.style.translate = `0 ${sheetDrop(p)}px`;
      if (active.veil) active.veil.style.opacity = String(overlayDim(p));
    } else if (active.kind === 'menu') {
      active.el.style.opacity = String(overlayDim(p));
    } else {
      if (typeof detail.y === 'number' && Number.isFinite(detail.y)) active.dy = detail.y - active.y0;
      active.front.style.transform = transformOf(p, active.edge, active.dy);
      if (active.shade) active.shade.style.opacity = String(shadeOf(p));
    }
  }

  function cancel() {
    if (!active) return;
    const session = active;
    active = undefined;

    if (!moving()) {
      if (session.kind === 'sheet') {
        session.el.style.translate = '';
        if (session.veil) session.veil.style.opacity = '';
      } else if (session.kind === 'menu') {
        session.el.style.opacity = '';
      } else {
        releaseShade(session);
        releasePage(session);
      }
      return;
    }

    if (session.kind === 'sheet') {
      const steps = sheetCancelSteps(session.p);
      const duration = (steps.length - 1) * 16;
      session.el.style.translate = '';
      if (session.veil) session.veil.style.opacity = '';
      const a = session.el.animate({ translate: steps.map((y) => `0 ${round(y)}px`) }, { duration });
      const b = session.veil?.animate([{ opacity: overlayDim(session.p) }, { opacity: 1 }], { duration });
      settling = () => {
        a.cancel();
        b?.cancel();
      };
      void a.finished.catch(() => {}).finally(() => {
        if (settling) settling = undefined;
      });
      return;
    }

    if (session.kind === 'menu') {
      session.el.style.opacity = '';
      const a = session.el.animate([{ opacity: overlayDim(session.p) }, { opacity: 1 }], { duration: 120, easing: 'ease-out' });
      settling = () => a.cancel();
      void a.finished.catch(() => {}).finally(() => {
        if (settling) settling = undefined;
      });
      return;
    }

    const steps = cancelSteps(session.p);
    const duration = (steps.length - 1) * 16;
    session.front.style.transform = '';
    if (session.shade) session.shade.style.opacity = '';
    const a = session.front.animate(
      steps.map((k) => ({ transform: transformOf(k, session.edge, session.dy) })),
      { duration },
    );
    const b = session.shade?.animate(
      steps.map((k) => ({ opacity: shadeOf(k) })),
      { duration },
    );
    const finish = () => {
      a.cancel();
      b?.cancel();
      releaseShade(session);
      releasePage(session);
    };
    settling = finish;
    void a.finished.catch(() => {}).finally(() => {
      if (settling === finish) {
        settling = undefined;
        finish();
      }
    });
  }

  function commit() {
    if (!active) return;
    const session = active;
    active = undefined;

    if (!moving()) {
      if (session.kind === 'sheet') {
        session.el.style.translate = '';
        if (session.veil) session.veil.style.opacity = '';
      } else if (session.kind === 'menu') {
        session.el.style.opacity = '';
      } else {
        releaseShade(session);
        releasePage(session);
      }
      return;
    }

    if (session.kind === 'sheet') {
      const { el, veil } = session;
      window.setTimeout(() => {
        if (el.isConnected) el.style.translate = '';
        if (veil?.isConnected) veil.style.opacity = '';
      }, 150);
      return;
    }

    if (session.kind === 'menu') {
      const { el } = session;
      window.setTimeout(() => {
        if (el.isConnected) el.style.opacity = '';
      }, 150);
      return;
    }

    const speed = velocityOf(session.points, performance.now());
    const wide = session.container.clientWidth || innerWidth;
    const from = session.edge * session.p * 18;
    const y = round(session.dy * 0.04 * session.p);
    const scale = round(1 - 0.1 * session.p);
    const steps = leaveSteps(from, session.edge, wide, speed);
    const duration = (steps.length - 1) * 16;

    if (session.container.getAttribute('data-stack') === 'plain') session.container.setAttribute('data-stack', '');
    const picture = takePicture(session.front, session.container);
    picture.style.transform = `translate(${round(from)}px, ${y}px) scale(${scale})`;

    // Keep the behind page mounted and the real front hidden until the render after `popstate` finishes (H1).
    session.front.style.transform = '';
    session.front.setAttribute('data-layer', 'gone');
    session.container.setAttribute('data-flying', '');
    pendingCommit = session;
    window.clearTimeout(pendingTimer);
    pendingTimer = window.setTimeout(releasePendingCommit, 2000);

    suppressArrive = true;
    suppressScrollIntoView = true;
    window.clearTimeout(resetTimer);
    resetTimer = window.setTimeout(() => {
      suppressArrive = false;
      suppressScrollIntoView = false;
    }, 2500);

    const a = picture.animate(
      steps.map((x) => ({ transform: `translate(${round(x)}px, ${y}px) scale(${scale})` })),
      { duration, fill: 'forwards' },
    );
    const b = session.shade?.animate([{ opacity: shadeOf(session.p) }, { opacity: 0 }], { duration, fill: 'forwards' });
    const finish = () => {
      a.cancel();
      b?.cancel();
      picture.remove();
      releaseShade(session);
      session.container.removeAttribute('data-flying');
    };
    settling = finish;
    void a.finished.catch(() => {}).finally(() => {
      if (settling === finish) {
        settling = undefined;
        finish();
      }
    });
  }

  onBackHooks({
    beforePop() {
      if (active) clearActive();
      if (!pendingCommit) return false;
      // Lift temporary `inert` on the arriving page before `flushSync(() => top.back())` restores focus into it.
      if (pendingCommit.under && pendingCommit.addedUnderInert) {
        pendingCommit.under.inert = false;
        pendingCommit.addedUnderInert = false;
      }
      if (pendingCommit.extra && pendingCommit.addedExtraInert) {
        pendingCommit.extra.inert = false;
        pendingCommit.addedExtraInert = false;
      }
      return true;
    },
    afterPop() {
      releasePendingCommit();
    },
    onLayerChange() {
      clearActive();
      releasePendingCommit();
    },
  });

  /**
   * A finger that rests at an edge before it swipes would select the nearest text, and the menu of that text takes the
   * end of the gesture. A field keeps the selection of its words.
   */
  let atEdge = false;
  const quiet = { capture: true, passive: true };
  window.addEventListener('touchstart', ({ touches }) => {
    atEdge = touches.length === 1 && (touches[0].clientX <= edgeWidth || touches[0].clientX >= innerWidth - edgeWidth);
  }, quiet);
  for (const end of ['touchend', 'touchcancel']) window.addEventListener(end, () => (atEdge = false), quiet);
  window.addEventListener('selectstart', (event) => {
    const at = event.target instanceof Element ? event.target : (event.target as Node | null)?.parentElement;
    if (atEdge && !at?.closest('input, textarea')) event.preventDefault();
  }, true);

  /**
   * Android can lose the end of a gesture, as when its own menu opens on a text held under the finger: the page would
   * stay halfway. The next touch puts it back, once it has pressed what the owner saw under it. The touch that began
   * the gesture is older than it.
   */
  let stuck: Session | undefined;
  window.addEventListener('pointerdown', (event) => {
    stuck = active && event.timeStamp > active.points[0].at ? active : undefined;
  }, quiet);
  for (const end of ['pointerup', 'pointercancel'])
    window.addEventListener(end, () => {
      const session = stuck;
      stuck = undefined;
      if (session) window.setTimeout(() => active === session && cancel());
    }, quiet);

  window.addEventListener('fleet:back', (event: Event) => {
    const detail = (event as CustomEvent<BackDetail>).detail;
    if (!detail) return;
    if (detail.phase === 'start') begin(detail);
    else if (detail.phase === 'progress') progress(detail);
    else if (detail.phase === 'cancel') cancel();
    else if (detail.phase === 'commit') commit();
  });
}
