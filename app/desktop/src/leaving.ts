import { onBackPop, topGesture, type Peek } from './back.ts';
import { moving, spring } from './motion.ts';

/** Event payload sent by `Back.kt` from Android 14+ predictive back callbacks. */
export interface BackDetail {
  phase: 'start' | 'progress' | 'cancel' | 'commit' | 'end';
  progress?: number;
  edge?: 1 | -1;
  y?: number;
}

const clamp = (p: number) => Math.max(0, Math.min(1, p));
const round = (v: number) => {
  const n = Number(v.toFixed(4));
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
  return `translate(${round(edge * k * 18)}px, ${round(dy * 0.04 * k)}px) scale(${round(1 - 0.1 * k)})`;
};

/** Downward displacement of a bottom sheet or dialog during back gesture, in pixels. */
export const sheetDrop = (p: number) => clamp(p) * 72;

/** Opacity of a dialog veil or a hung menu during back gesture. */
export const overlayDim = (p: number) => 1 - clamp(p) * 0.5;

/** Past 42% (unless pulled back) or a quick throw (> 0.3 px/ms), the gesture goes on out whole. */
export const shouldCommit = (p: number, speed: number) => speed > 0.3 || (p > 0.42 && speed > -0.12);

/** Critically damped return spring (`pull = 0.03`, ending within 0.5 px in 220-260 ms) as progress values `p..0`. */
export const cancelSteps = (p: number) => spring(clamp(p) * 100, 0, 0, 0.03).map((v) => v / 100);

/** Off-screen exit spring (`pull = 0.02`) in pixels from current offset to past the far edge. */
export const leaveSteps = (from: number, edge: 1 | -1, wide: number, speed: number) =>
  spring(from, edge * (wide + 30), edge * Math.max(speed, 0.9), 0.02);

/** Critically damped return spring for a sheet returning from `sheetDrop(p)` to `0`. */
export const sheetCancelSteps = (p: number) => spring(sheetDrop(p), 0, 0, 0.03);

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

/** Clones the leaving surface as an inert picture for the post-commit exit glide, keeping scroll offsets and field values. */
function takePicture(front: HTMLElement, container: HTMLElement) {
  const style = getComputedStyle(front);
  const sources = [front, ...front.querySelectorAll<HTMLElement>('*')];
  const scrolls = sources.map((el) => [el.scrollTop, el.scrollLeft] as const);
  const fields = [...front.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select')];

  const picture = front.cloneNode(true) as HTMLElement;
  picture.inert = true;
  picture.setAttribute('aria-hidden', 'true');
  picture.dataset.part = 'back-leave';
  picture.dataset.layer = 'front';
  picture.style.pointerEvents = 'none';
  picture.style.display = style.display;
  if (style.display === 'flex') picture.style.flexDirection = style.flexDirection;
  const inset = style.getPropertyValue('--inset');
  if (inset) picture.style.setProperty('--inset', inset);

  for (const shade of picture.querySelectorAll('[data-part=back-shade]')) shade.remove();
  for (const name of ['id', 'role'])
    for (const one of [picture, ...picture.querySelectorAll(`[${name}]`)]) one.removeAttribute(name);

  const clonedFields = [...picture.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select')];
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
  const targets = [picture, ...picture.querySelectorAll<HTMLElement>('*')];
  scrolls.forEach(([top, left], i) => {
    if (!top && !left) return;
    const dst = targets[i];
    if (dst) {
      dst.scrollTop = top;
      dst.scrollLeft = left;
    }
  });
  return picture;
}

type Session =
  | { kind: 'sheet'; el: HTMLElement; veil: HTMLElement | null; p: number; edge: 1 | -1; y0: number; points: { x: number; at: number }[] }
  | { kind: 'menu'; el: HTMLElement; p: number; edge: 1 | -1; y0: number; points: { x: number; at: number }[] }
  | {
      kind: 'page';
      peek: Peek;
      container: HTMLElement;
      front: HTMLElement;
      under: HTMLElement;
      extra?: HTMLElement;
      shade: HTMLElement;
      p: number;
      dy: number;
      edge: 1 | -1;
      y0: number;
      points: { x: number; at: number }[];
    };

let listens = false;
let suppressed = false;

/** True right after a predictive back commit so `Workspace` skips its 16 px `arrive()` entrance. */
export const justLeft = () => suppressed;

/**
 * Listens for Android 14+ predictive back events (`fleet:back`) and drives the leaving page (or sheet/menu) live under
 * the finger. When `prefers-reduced-motion: reduce` is active, does nothing visually and lets `popstate` perform back.
 */
export function listenToLeaving() {
  if (listens) return;
  listens = true;

  let active: Session | undefined;
  let settling: (() => void) | undefined;
  let resetTimer = 0;

  function flushSettling() {
    const done = settling;
    settling = undefined;
    done?.();
  }

  function releasePage(session: Extract<Session, { kind: 'page' }>) {
    session.front.style.transform = '';
    session.front.removeAttribute('data-layer');
    session.under.removeAttribute('data-layer');
    session.under.inert = false;
    if (session.extra) {
      session.extra.removeAttribute('data-layer');
      session.extra.inert = false;
    }
    session.container.removeAttribute('data-leaving');
    session.container.removeAttribute('data-stack');
    session.peek.close();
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
      session.shade.remove();
      releasePage(session);
    }
  }

  function begin(detail: BackDetail) {
    flushSettling();
    clearActive();
    if (!moving()) return;
    const gesture = topGesture();
    if (!gesture) return;
    const edge: 1 | -1 = detail.edge === -1 ? -1 : 1;
    const p = clamp(detail.progress ?? 0);
    const y0 = detail.y ?? 0;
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
    const { container, front, under, extra, day, side } = layers;
    // Finish any entrance animation (`arrive`) still running on the leaving layer so it never turns translucent mid-drag.
    for (const anim of front.getAnimations()) anim.cancel();
    const shade = document.createElement('div');
    shade.dataset.part = 'back-shade';
    shade.setAttribute('aria-hidden', 'true');
    shade.style.opacity = String(shadeOf(p));
    container.append(shade);

    const isSplit = container.matches('[data-part=split]');
    if (isSplit) container.setAttribute('data-leaving', day ? 'day' : side ? 'side' : '');
    else container.setAttribute('data-stack', '');

    under.setAttribute('data-layer', 'under');
    under.inert = true;
    if (extra) {
      extra.setAttribute('data-layer', 'under-foot');
      extra.inert = true;
    }
    front.setAttribute('data-layer', 'front');
    front.style.transform = transformOf(p, edge, 0);

    active = { kind: 'page', peek, container, front, under, extra, shade, p, dy: 0, edge, y0, points };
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
      if (detail.y !== undefined) active.dy = detail.y - active.y0;
      active.front.style.transform = transformOf(p, active.edge, active.dy);
      active.shade.style.opacity = String(shadeOf(p));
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
        session.shade.remove();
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
    session.shade.style.opacity = '';
    const a = session.front.animate(
      steps.map((k) => ({ transform: transformOf(k, session.edge, session.dy) })),
      { duration },
    );
    const b = session.shade.animate(
      steps.map((k) => ({ opacity: shadeOf(k) })),
      { duration },
    );
    const finish = () => {
      a.cancel();
      b.cancel();
      session.shade.remove();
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
        session.shade.remove();
        releasePage(session);
      }
      return;
    }

    if (session.kind === 'sheet') {
      // Leave `translate` and veil opacity at their current values so `fades()` / `sink()` glides smoothly from here.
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

    const picture = takePicture(session.front, session.container);
    picture.style.transform = `translate(${round(from)}px, ${y}px) scale(${scale})`;

    suppressed = true;
    window.clearTimeout(resetTimer);
    resetTimer = window.setTimeout(() => {
      suppressed = false;
    }, 300);

    releasePage(session);
    session.container.setAttribute('data-flying', '');

    const a = picture.animate(
      steps.map((x) => ({ transform: `translate(${round(x)}px, ${y}px) scale(${scale})` })),
      { duration, fill: 'forwards' },
    );
    const b = session.shade.animate([{ opacity: shadeOf(session.p) }, { opacity: 0 }], { duration, fill: 'forwards' });
    const finish = () => {
      a.cancel();
      b.cancel();
      picture.remove();
      session.shade.remove();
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

  onBackPop(() => {
    // If a non-predictive popstate arrives while an active gesture is somehow open, clean it up cleanly.
    if (active) clearActive();
    queueMicrotask(() => {
      suppressed = false;
    });
  });

  window.addEventListener('fleet:back', (event: Event) => {
    const detail = (event as CustomEvent<BackDetail>).detail;
    if (!detail) return;
    if (detail.phase === 'start') begin(detail);
    else if (detail.phase === 'progress') progress(detail);
    else if (detail.phase === 'cancel') cancel();
    else if (detail.phase === 'commit') commit();
    else if (detail.phase === 'end' && active) {
      const speed = velocityOf(active.points, performance.now());
      if (shouldCommit(active.p, speed)) commit();
      else cancel();
    }
  });
}
