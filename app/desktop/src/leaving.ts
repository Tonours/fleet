import { onBackHooks, topGesture, type Peek } from './back.ts';
import { heed, moving, resists, slop, speedOf, spring } from './motion.ts';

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

/** Whether a horizontal swipe on the phone bar commits: past 40 % of width (unless thrown back) or a quick throw. */
export const swipeCommits = (dx: number, wide: number, speed: number, side: 1 | -1) => {
  const toward = -side * finite(speed);
  return toward > 0.35 || (Math.abs(finite(dx)) > Math.max(1, finite(wide)) * 0.4 && toward > -0.15);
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
  /** True when `Aujourd'hui` stays warm behind the destination on Android, so its live panes can glide out without cloning. */
  keepWarmDay?: boolean;
  /** Holds `daySnapshot` on while a warm `Aujourd'hui` with an active question glides out, then releases it. */
  freezeDay?: (on: boolean) => void;
  close: () => void;
}

/** Hooks supplied by `Workspace` to drive horizontal work swipes along the phone bottom bar. */
export interface BarSwipeSpec {
  lit: () => string;
  target: (side: 1 | -1) => string | undefined;
  open: (to: string | undefined) => BarSwipeLayers | null;
  go: (to: string) => void;
  arrived: (to: string) => HTMLElement[];
  blocked: () => boolean;
}

const veilOf = (box: Element) =>
  box.closest('[data-base-ui-portal]')?.querySelector<HTMLElement>(':scope > .veil') ?? null;

/** Scroll containers whose scroll offset matters when freezing the leaving surface for the exit glide. */
const scrollers =
  '.scroller, [data-part=subject], [data-part=sheet], [data-part=day], [data-part=machine], [data-part=chief-page], [data-sheet-page], [data-part=factory], [data-part=project], main, .order-notes, pre';

/** Monotonic tag identifying the exit pictures created by one gesture so cleanup never removes another gesture's picture. */
let nextPictureTag = 0;

/** Clones only the visible branch of the leaving surface as an inert exit picture, stripping `name`/`id`/`role`. */
function takePicture(front: HTMLElement, container: HTMLElement, layer: 'front' | 'swipe-card' = 'front', tag = '') {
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
  picture.setAttribute('data-back-leave', tag);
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

  // Strip `name`, `id`, `role` and any shade before inserting into the document so cloned radios never untick live ones.
  for (const one of [picture, ...picture.querySelectorAll('[id], [role], [name], [data-back-shade]')]) {
    if (one.hasAttribute('data-back-shade') || one.id === 'back-shade') {
      one.remove();
      continue;
    }
    one.removeAttribute('id');
    one.removeAttribute('role');
    one.removeAttribute('name');
  }

  if (fields.length > 0) {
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
  }

  container.append(picture);
  if (scrolls.some(([top, left]) => top || left)) {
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
  }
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
  points: { v: number; at: number }[];
};

type Session =
  | { kind: 'sheet'; el: HTMLElement; veil: HTMLElement | null; p: number; edge: 1 | -1; y0: number; points: { v: number; at: number }[] }
  | { kind: 'menu'; el: HTMLElement; p: number; edge: 1 | -1; y0: number; points: { v: number; at: number }[] }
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
    const points = [{ v: p * innerWidth * 0.62, at: performance.now() }];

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
    active.points.push({ v: p * innerWidth * 0.62, at: performance.now() });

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

    const speed = speedOf(session.points, performance.now());
    const wide = session.container.clientWidth || innerWidth;
    const from = session.edge * session.p * 18;
    const y = round(session.dy * 0.04 * session.p);
    const scale = round(1 - 0.1 * session.p);
    const steps = leaveSteps(from, session.edge, wide, speed);
    const duration = (steps.length - 1) * 16;

    if (session.container.getAttribute('data-stack') === 'plain') session.container.setAttribute('data-stack', '');
    const tag = String(++nextPictureTag);
    let a: Animation | undefined;
    let b: Animation | undefined;
    const finish = () => {
      a?.cancel();
      b?.cancel();
      for (const pic of session.container.querySelectorAll(`[data-back-leave="${tag}"]`)) pic.remove();
      releaseShade(session);
      session.container.removeAttribute('data-flying');
    };
    try {
      const picture = takePicture(session.front, session.container, 'front', tag);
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

      a = picture.animate(
        steps.map((x) => ({ transform: `translate(${round(x)}px, ${y}px) scale(${scale})` })),
        { duration, fill: 'forwards' },
      );
      b = session.shade?.animate([{ opacity: shadeOf(session.p) }, { opacity: 0 }], { duration, fill: 'forwards' });
    } catch (err) {
      finish();
      if (pendingCommit === session) releasePendingCommit();
      else releasePage(session);
      throw err;
    }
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

/** Pins cloned exit pictures at their exact boxes inside `container`, reading all rects before any DOM mutation. */
function pinPictures(srcs: HTMLElement[], container: HTMLElement, tag: string) {
  const base = container.getBoundingClientRect();
  const boxes = srcs.map((src) => src.getBoundingClientRect());
  return srcs.map((src, i) => {
    const box = boxes[i];
    const pic = takePicture(src, container, 'swipe-card', tag);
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
  });
}

/**
 * Attaches horizontal work-switching swipe listeners to the phone bottom bar (`nav[data-part=thumb]`).
 * Shares `takePicture`, `consumeLeft`, `cancelLeaving`, `heed`, `resists`, `speedOf`, and `spring`; inactive on computers.
 */
export function attachBarSwipe(bar: HTMLElement, getSpec: () => BarSwipeSpec | undefined) {
  let finger = new AbortController();
  let settling: (() => void) | undefined;
  let activeLayers: { layers: BarSwipeLayers; wide: number } | undefined;

  function flushSettling() {
    const done = settling;
    settling = undefined;
    done?.();
  }

  function releaseLayers() {
    if (!activeLayers) return;
    const { layers } = activeLayers;
    activeLayers = undefined;
    layers.front.style.transform = '';
    if (layers.frontExtra) layers.frontExtra.style.transform = '';
    if (layers.under) {
      layers.under.style.transform = '';
      layers.under.style.opacity = '';
    }
    if (layers.underPage) layers.underPage.style.opacity = '';
    if (layers.extra) {
      layers.extra.style.transform = '';
      layers.extra.style.opacity = '';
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
    // Warm behind panes (`#day-pane` and `#main-pane` strip) are already kept `inert` by `Workspace`.
    if (layers.under) {
      layers.under.style.opacity = '1';
      if (layers.underPage) layers.underPage.style.opacity = '1';
      if (layers.extra) layers.extra.style.opacity = '1';
    }
    activeLayers = { layers, wide };
    return layers;
  }

  function restoreFocus() {
    const active = document.activeElement;
    if (!active || active === document.body || active.closest('[inert], [hidden], [aria-hidden=true]')) {
      bar.querySelector<HTMLElement>('[data-lit] [data-tab]')?.focus({ preventScroll: true });
    }
  }

  const abort = () => {
    finger.abort();
    flushSettling();
    releaseLayers();
  };
  abortSwipe = abort;

  const onTouchStart = (startEvent: TouchEvent) => {
    if (startEvent.touches.length !== 1 || !(startEvent.target instanceof Element)) {
      if (startEvent.touches.length > 1) abort();
      return;
    }
    if (!matchMedia('(pointer: coarse)').matches || backBusy()) return;
    const spec = getSpec();
    if (!spec || spec.blocked()) return;

    finger.abort();
    const first = startEvent.touches[0];
    const [x0, y0] = [first.clientX, first.clientY];
    const moves = !matchMedia('(prefers-reduced-motion: reduce)').matches;
    let startX: number | undefined;
    let fromLit: string | undefined;
    let side: 1 | -1 | 0 = 0;
    let to: string | undefined;
    let dx = 0;
    let at = 0;
    const points = [{ v: 0, at: startEvent.timeStamp }];

    const onMove = (point: Touch, e: TouchEvent) => {
      if (backBusy() || e.touches.length > 1) {
        abort();
        return;
      }
      if (startX === undefined) {
        const [mx, my] = [point.clientX - x0, point.clientY - y0];
        if (Math.hypot(mx, my) < slop) return;
        if (!e.cancelable || Math.abs(mx) <= Math.abs(my) * 1.4) {
          finger.abort();
          return;
        }
        startX = point.clientX;
        fromLit = getSpec()?.lit();
        flushSettling();
        // Release any `data-press` state on the touched tab, matching `drag.ts`.
        bar.dispatchEvent(new Event('dragstart', { bubbles: true }));
      }
      if (e.cancelable) e.preventDefault();
      dx = point.clientX - startX;
      const nextSide: 1 | -1 = (dx || point.clientX - x0) < 0 ? 1 : -1;
      points.push({ v: dx, at: e.timeStamp });

      if (nextSide !== side) {
        const curSpec = getSpec();
        if (!curSpec) {
          abort();
          return;
        }
        side = nextSide;
        to = curSpec.target(side);
        if (moves) {
          const opened = openLayers(curSpec, to);
          if (!opened) {
            finger.abort();
            return;
          }
        }
      }

      if (!moves || !activeLayers) return;
      const { layers, wide } = activeLayers;
      at = to ? dx : resists(dx);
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
      if (startX === undefined || side === 0) return;
      if (e.cancelable) e.preventDefault();

      const curSpec = getSpec();
      const canceled = e.type === 'touchcancel' || e.touches.length > 0 || !curSpec || curSpec.blocked() || backBusy();
      const speed = canceled ? 0 : speedOf(points, e.timeStamp);
      const wide = activeLayers?.wide || innerWidth;
      // Re-verify live bar state right before commit: a reading may have merged, closed, emptied, or replaced a tab under the finger.
      const validTarget = !!to && !!curSpec && curSpec.lit() === fromLit && curSpec.target(side) === to;
      const shouldCommit = !canceled && validTarget && swipeCommits(dx, wide, speed, side);

      if (!moves) {
        releaseLayers();
        if (shouldCommit && to && curSpec) {
          suppressScrollIntoView = to === 'day';
          swipingCommit = true;
          try {
            curSpec.go(to);
            restoreFocus();
          } finally {
            swipingCommit = false;
            suppressScrollIntoView = false;
          }
        }
        return;
      }

      if (!activeLayers) return;
      const { layers } = activeLayers;
      const dir = side;

      if (!shouldCommit || !to || !curSpec) {
        if (!layers.front.isConnected) {
          releaseLayers();
          return;
        }
        const steps = swipeSteps(at, 0, validTarget ? speed : 0);
        const duration = (steps.length - 1) * 16;
        layers.front.style.transform = '';
        if (layers.frontExtra) layers.frontExtra.style.transform = '';
        if (layers.under) layers.under.style.transform = '';
        if (layers.extra) layers.extra.style.transform = '';
        const anims: Animation[] = [];
        const finish = () => {
          for (const a of anims) a.cancel();
          releaseLayers();
        };
        try {
          anims.push(layers.front.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration }));
          if (layers.frontExtra?.isConnected) {
            anims.push(layers.frontExtra.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration }));
          }
          if (layers.under?.isConnected) {
            anims.push(layers.under.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration }));
          }
          if (layers.extra?.isConnected) {
            anims.push(layers.extra.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration }));
          }
        } catch (err) {
          finish();
          throw err;
        }
        settling = finish;
        void anims[0].finished.catch(() => {}).finally(() => {
          if (settling === finish) {
            settling = undefined;
            finish();
          }
        });
        return;
      }

      // Commit: tag every exit picture with this gesture's ID so cleanup always removes all of them and never another gesture's.
      const container = layers.container;
      const tag = String(++nextPictureTag);
      const steps = swipeSteps(at, -dir * wide, speed);
      const duration = (steps.length - 1) * 16;
      const anims: Animation[] = [];
      let warmDayPage: HTMLElement | null = null;
      let frozeDay = false;
      const finish = () => {
        for (const a of anims) a.cancel();
        for (const pic of container.querySelectorAll(`[data-back-leave="${tag}"]`)) pic.remove();
        if (warmDayPage) warmDayPage.style.opacity = '';
        if (frozeDay) {
          frozeDay = false;
          layers.freezeDay?.(false);
        }
        container.removeAttribute('data-flying');
      };

      try {
        if (!layers.keepWarmDay) {
          const taken = layers.fromDay
            ? pinPictures([layers.front, ...(layers.frontExtra ? [layers.frontExtra] : [])], container, tag)
            : [takePicture(layers.front, container, 'swipe-card', tag)];
          for (const pic of taken) pic.style.transform = `translateX(${round(at)}px)`;
        }

        releaseLayers();
        container.setAttribute('data-flying', '');
        if (layers.keepWarmDay && layers.freezeDay) {
          layers.freezeDay(true);
          frozeDay = true;
        }
        suppressArrive = true;
        suppressScrollIntoView = to === 'day';
        swipingCommit = true;
        try {
          curSpec.go(to);
          restoreFocus();
        } finally {
          swipingCommit = false;
          suppressArrive = false;
          suppressScrollIntoView = false;
        }

        if (layers.keepWarmDay && container.querySelector('[data-part=workspace][data-warm-day="strip"]')) {
          warmDayPage = layers.front.querySelector<HTMLElement>('[data-part=day]');
          if (warmDayPage) warmDayPage.style.opacity = '1';
          const outKeyframes = steps.map((x) => ({ opacity: 1, transform: `translateX(${round(x)}px)` }));
          for (const el of [layers.front, layers.frontExtra]) {
            if (el?.isConnected) anims.push(el.animate(outKeyframes, { duration }));
          }
        } else {
          for (const pic of container.querySelectorAll<HTMLElement>(`[data-back-leave="${tag}"]`)) {
            anims.push(pic.animate(steps.map((x) => ({ transform: `translateX(${round(x)}px)` })), { duration, fill: 'forwards' }));
          }
        }
        const incoming = curSpec.arrived(to);
        for (const el of incoming) {
          anims.push(el.animate(steps.map((x) => ({ transform: `translateX(${round(x + dir * wide)}px)` })), { duration, fill: 'forwards' }));
        }
      } catch (err) {
        finish();
        releaseLayers();
        throw err;
      }

      if (anims.length === 0) {
        finish();
        return;
      }
      settling = finish;
      void anims[0].finished.catch(() => {}).finally(() => {
        if (settling === finish) {
          settling = undefined;
          finish();
        }
      });
    };

    const target = first.target instanceof EventTarget ? first.target : bar;
    finger = heed({ target, identifier: first.identifier }, onEnd, onMove, false);
  };

  const asks = () => {};
  bar.addEventListener('touchstart', onTouchStart, { passive: true });
  bar.addEventListener('touchmove', asks, { passive: false });
  return () => {
    abort();
    if (abortSwipe === abort) abortSwipe = undefined;
    bar.removeEventListener('touchstart', onTouchStart);
    bar.removeEventListener('touchmove', asks);
  };
}
