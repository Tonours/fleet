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

/** Damped resistance at the first or last work in the bar, matching `drag.ts` (`stiff = 1.6`). */
export const swipeResist = (dx: number) => {
  const n = finite(dx);
  return n ? round(Math.sign(n) * Math.sqrt(Math.abs(n)) * 1.6) : 0;
};

/** Whether a horizontal swipe on the phone bar commits: past a third of width (unless thrown back) or a quick throw. */
export const swipeCommits = (dx: number, wide: number, speed: number, side: 1 | -1) => {
  const toward = -side * finite(speed);
  return toward > 0.35 || (Math.abs(finite(dx)) > Math.max(1, finite(wide)) / 3 && toward > -0.15);
};

/** Critically damped spring steps for a bar swipe returning to 0 (`pull = 0.03`) or gliding to the next work (`pull = 0.024`). */
export const swipeSteps = (from: number, to: number, speed: number) => spring(finite(from), finite(to), finite(speed), to === 0 ? 0.03 : 0.024);

/** Surfaces revealed and moved by a horizontal swipe on the phone bottom bar. */
export interface BarSwipeLayers {
  container: HTMLElement;
  front: HTMLElement;
  /** Second surface moving with `front` (e.g. `#main-pane` Chief strip/column when leaving `Aujourd'hui`). */
  frontExtra?: HTMLElement;
  /** Already-warm surface sliding in edge-to-edge beside `front`, or `null` for plain window ground. */
  under: HTMLElement | null;
  /** Warm hidden child inside `under` whose `opacity` is raised to `1` during the swipe (zero style recalc). */
  underPage?: HTMLElement | null;
  /** Second warm behind surface moving with `under` (e.g. warm `#main-pane` Chief strip/column when returning to `Aujourd'hui`). */
  extra?: HTMLElement;
  fromDay?: boolean;
  close: () => void;
}

/** Hooks supplied by `Workspace` to drive horizontal work swipes along the phone bottom bar. */
export interface BarSwipeSpec {
  target: (side: 1 | -1) => string | undefined;
  open: (to: string | undefined) => BarSwipeLayers | null;
  go: (to: string) => void;
  arrived: (to: string) => HTMLElement[];
  blocked: () => boolean;
}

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
function takePicture(front: HTMLElement, container: HTMLElement, layer: 'front' | 'swipe-card' = 'front') {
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
  picture.dataset.layer = layer;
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
let abortSwipe: (() => void) | undefined;
let backBusy = () => false;
let swipingCommit = false;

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
  if (swipingCommit) return;
  abortNow?.();
  abortSwipe?.();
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
    session.container.removeAttribute('data-leaving-exchange');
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
  backBusy = () => !!active || !!pendingCommit;

  function begin(detail: BackDetail) {
    // While a committed swipe waits for its `popstate`, never release it or start a second visual gesture.
    if (pendingCommit) return;
    abortSwipe?.();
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
    if (isSplit) {
      if (exchange) container.setAttribute('data-leaving-exchange', '');
      else container.setAttribute('data-leaving', day ? 'day' : side ? 'side' : '');
    } else container.setAttribute('data-stack', under ? '' : 'plain');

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

  window.addEventListener('fleet:back', (event: Event) => {
    const detail = (event as CustomEvent<BackDetail>).detail;
    if (!detail) return;
    if (detail.phase === 'start') begin(detail);
    else if (detail.phase === 'progress') progress(detail);
    else if (detail.phase === 'cancel') cancel();
    else if (detail.phase === 'commit') commit();
  });
}

const barSlop = 7;

/** True when an ancestor inside `bar` can still scroll horizontally in the direction of `dx`. */
function canScrollX(from: Element, bar: HTMLElement, dx: number) {
  // Phone bottom bar (`nav[data-part=thumb]`) has no horizontal scroll container; only inspect explicit scrollers.
  if (bar.dataset.part === 'thumb') return false;
  for (let el: Element | null = from; el; el = el === bar ? null : el.parentElement) {
    if (el.scrollWidth <= el.clientWidth + 1) continue;
    if (!/auto|scroll/.test(getComputedStyle(el).overflowX)) continue;
    if (dx > 0 ? el.scrollLeft > 0 : el.scrollLeft + el.clientWidth < el.scrollWidth - 1) return true;
  }
  return false;
}

/** Pins a cloned exit picture at its exact box inside `container` so grid changes after navigation never shift it. */
function pinPicture(src: HTMLElement, container: HTMLElement) {
  const box = src.getBoundingClientRect();
  const base = container.getBoundingClientRect();
  const pic = takePicture(src, container, 'swipe-card');
  Object.assign(pic.style, {
    position: 'absolute',
    inset: 'auto',
    gridArea: 'auto',
    margin: '0',
    left: `${round(box.left - base.left)}px`,
    top: `${round(box.top - base.top)}px`,
    width: `${round(box.width)}px`,
    height: `${round(box.height)}px`,
  });
  return pic;
}

/**
 * Attaches horizontal work-switching swipe listeners to the phone bottom bar (`nav[data-part=thumb]`).
 * Shares `takePicture`, `consumeLeft`, `cancelLeaving`, and `spring` with the back gesture; inactive on computers.
 */
export function attachBarSwipe(bar: HTMLElement, getSpec: () => BarSwipeSpec | undefined) {
  let finger = new AbortController();
  let settling: (() => void) | undefined;
  let activeLayers:
    | {
        layers: BarSwipeLayers;
        wide: number;
        addedUnderInert: boolean;
        addedExtraInert: boolean;
      }
    | undefined;
  let clickGuard: (() => void) | undefined;

  const alreadyInert = (el: HTMLElement) =>
    el.inert || (el.children.length > 0 && Array.from(el.children).every((c) => !(c instanceof HTMLElement) || c.inert || c.hidden));

  function clearClickGuard() {
    clickGuard?.();
    clickGuard = undefined;
  }

  function swallowNextClick() {
    clearClickGuard();
    const block = (e: Event) => {
      e.preventDefault();
      e.stopPropagation();
      clearClickGuard();
    };
    const timer = window.setTimeout(clearClickGuard, 400);
    bar.addEventListener('click', block, true);
    clickGuard = () => {
      window.clearTimeout(timer);
      bar.removeEventListener('click', block, true);
    };
  }

  function flushSettling() {
    const done = settling;
    settling = undefined;
    done?.();
  }

  function releaseLayers() {
    if (!activeLayers) return;
    const { layers, addedUnderInert, addedExtraInert } = activeLayers;
    activeLayers = undefined;
    layers.front.style.transform = '';
    if (layers.frontExtra) layers.frontExtra.style.transform = '';
    if (layers.under) {
      layers.under.style.transform = '';
      layers.under.style.opacity = '';
      if (addedUnderInert) layers.under.inert = false;
    }
    if (layers.underPage) layers.underPage.style.opacity = '';
    if (layers.extra) {
      layers.extra.style.transform = '';
      layers.extra.style.opacity = '';
      if (addedExtraInert) layers.extra.inert = false;
    }
    layers.close();
  }

  function openLayers(spec: BarSwipeSpec, to: string | undefined) {
    releaseLayers();
    const layers = spec.open(to);
    if (!layers) return undefined;
    // Use viewport width without forcing layout; cancel any running animations before mutating styles.
    const wide = innerWidth;
    for (const part of [layers.front, layers.frontExtra]) {
      if (!part) continue;
      for (const anim of part.getAnimations()) anim.cancel();
    }
    let addedUnderInert = false;
    let addedExtraInert = false;
    if (layers.under) {
      layers.under.style.opacity = '1';
      addedUnderInert = !alreadyInert(layers.under);
      if (addedUnderInert) layers.under.inert = true;
      if (layers.underPage) layers.underPage.style.opacity = '1';
      if (layers.extra) {
        layers.extra.style.opacity = '1';
        addedExtraInert = !alreadyInert(layers.extra);
        if (addedExtraInert) layers.extra.inert = true;
      }
    }
    activeLayers = { layers, wide, addedUnderInert, addedExtraInert };
    return layers;
  }

  const abort = () => {
    finger.abort();
    flushSettling();
    releaseLayers();
  };
  abortSwipe = abort;

  const onTouchStart = (startEvent: TouchEvent) => {
    if (startEvent.touches.length !== 1 || !(startEvent.target instanceof Element)) return;
    if (!matchMedia('(pointer: coarse)').matches || backBusy()) return;
    const spec = getSpec();
    if (!spec || spec.blocked()) return;

    finger.abort();
    const first = startEvent.touches[0];
    const id = first.identifier;
    const [x0, y0] = [first.clientX, first.clientY];
    const touchTarget = first.target;
    const moves = !matchMedia('(prefers-reduced-motion: reduce)').matches;
    let startX: number | undefined;
    let side: 1 | -1 | 0 = 0;
    let to: string | undefined;
    let dx = 0;
    let at = 0;
    const points = [{ x: 0, at: startEvent.timeStamp }];

    const controller = new AbortController();
    finger = controller;
    const { signal } = controller;
    const find = ({ touches }: TouchEvent) => Array.from(touches).find((one) => one.identifier === id);

    const onMove = (e: TouchEvent) => {
      const point = find(e);
      if (!point) return;
      if (backBusy()) {
        controller.abort();
        releaseLayers();
        return;
      }
      if (startX === undefined) {
        const [mx, my] = [point.clientX - x0, point.clientY - y0];
        if (Math.hypot(mx, my) < barSlop) return;
        if (!e.cancelable || e.touches.length > 1 || Math.abs(mx) <= Math.abs(my) * 1.4 || canScrollX(startEvent.target as Element, bar, mx)) {
          controller.abort();
          return;
        }
        startX = point.clientX;
        flushSettling();
      }
      if (e.cancelable) e.preventDefault();
      dx = point.clientX - startX;
      const nextSide: 1 | -1 = (dx || point.clientX - x0) < 0 ? 1 : -1;
      points.push({ x: dx, at: e.timeStamp });

      if (nextSide !== side) {
        const curSpec = getSpec();
        if (!curSpec) {
          controller.abort();
          releaseLayers();
          return;
        }
        side = nextSide;
        to = curSpec.target(side);
        if (moves) {
          const opened = openLayers(curSpec, to);
          if (!opened) {
            controller.abort();
            return;
          }
        }
      }

      if (!moves || !activeLayers) return;
      const { layers, wide } = activeLayers;
      at = to ? dx : swipeResist(dx);
      const tf = `translateX(${round(at)}px)`;
      layers.front.style.transform = tf;
      if (layers.frontExtra) layers.frontExtra.style.transform = tf;
      if (layers.under) {
        const underTf = `translateX(${round(at + side * wide)}px)`;
        layers.under.style.transform = underTf;
        if (layers.extra) layers.extra.style.transform = underTf;
      }
    };

    const onEnd = (e: TouchEvent) => {
      if (find(e)) return;
      controller.abort();
      if (startX === undefined || side === 0) return;
      if (e.cancelable) e.preventDefault();
      swallowNextClick();

      const curSpec = getSpec();
      const canceled = e.type === 'touchcancel' || !curSpec || curSpec.blocked() || backBusy();
      const speed = canceled ? 0 : velocityOf(points, e.timeStamp);
      const wide = activeLayers?.wide || innerWidth;
      const shouldCommit = !canceled && !!to && swipeCommits(dx, wide, speed, side);

      if (!moves) {
        releaseLayers();
        if (shouldCommit && to && curSpec) {
          swipingCommit = true;
          try {
            curSpec.go(to);
          } finally {
            swipingCommit = false;
          }
        }
        return;
      }

      if (!activeLayers) return;
      const { layers } = activeLayers;
      const dir = side;

      if (!shouldCommit || !to || !curSpec) {
        const steps = swipeSteps(at, 0, to ? speed : 0);
        const duration = (steps.length - 1) * 16;
        layers.front.style.transform = '';
        if (layers.frontExtra) layers.frontExtra.style.transform = '';
        if (layers.under) layers.under.style.transform = '';
        if (layers.extra) layers.extra.style.transform = '';
        const anims: Animation[] = [
          layers.front.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration }),
        ];
        if (layers.frontExtra) {
          anims.push(layers.frontExtra.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration }));
        }
        if (layers.under) {
          anims.push(layers.under.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration }));
        }
        if (layers.extra) {
          anims.push(layers.extra.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration }));
        }
        const finish = () => {
          for (const a of anims) a.cancel();
          releaseLayers();
        };
        settling = finish;
        void anims[0].finished.catch(() => {}).finally(() => {
          if (settling === finish) {
            settling = undefined;
            finish();
          }
        });
        return;
      }

      // Commit: snapshot the leaving surface(s), navigate immediately so the bar lights `to`, and glide both edge-to-edge.
      const container = layers.container;
      const steps = swipeSteps(at, -dir * wide, speed);
      const duration = (steps.length - 1) * 16;
      const pictures: HTMLElement[] = layers.fromDay
        ? [pinPicture(layers.front, container), ...(layers.frontExtra ? [pinPicture(layers.frontExtra, container)] : [])]
        : [takePicture(layers.front, container, 'swipe-card')];
      for (const pic of pictures) pic.style.transform = `translateX(${round(at)}px)`;

      releaseLayers();
      container.setAttribute('data-flying', 'swipe');
      suppressArrive = true;
      swipingCommit = true;
      try {
        curSpec.go(to);
      } finally {
        swipingCommit = false;
        suppressArrive = false;
      }

      const incoming = curSpec.arrived(to);
      const anims: Animation[] = [
        ...pictures.map((pic) => pic.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration, fill: 'forwards' })),
        ...incoming.map((el) => el.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration, fill: 'forwards' })),
      ];
      const finish = () => {
        for (const a of anims) a.cancel();
        for (const pic of pictures) pic.remove();
        container.removeAttribute('data-flying');
      };
      settling = finish;
      void anims[0].finished.catch(() => {}).finally(() => {
        if (settling === finish) {
          settling = undefined;
          finish();
        }
      });
    };

    const onTarget = touchTarget instanceof EventTarget ? touchTarget : bar;
    onTarget.addEventListener('touchmove', onMove as EventListener, { signal, passive: false });
    onTarget.addEventListener('touchend', onEnd as EventListener, { signal, passive: false });
    onTarget.addEventListener('touchcancel', onEnd as EventListener, { signal });
  };

  const asks = () => {};
  bar.addEventListener('touchstart', onTouchStart, { passive: true });
  bar.addEventListener('touchmove', asks, { passive: false });
  return () => {
    abort();
    clearClickGuard();
    if (abortSwipe === abort) abortSwipe = undefined;
    bar.removeEventListener('touchstart', onTouchStart);
    bar.removeEventListener('touchmove', asks);
  };
}
