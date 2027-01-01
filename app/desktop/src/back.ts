import { useEffectEvent, useLayoutEffect, useRef } from 'react';
import { flushSync } from 'react-dom';

/** What a page-level predictive back gesture reveals underneath the leaving surface. */
export interface Peek {
  open: () => {
    container: HTMLElement;
    front: HTMLElement;
    under: HTMLElement | null;
    extra?: HTMLElement;
    day?: boolean;
    side?: boolean;
    exchange?: boolean;
  } | null;
  close: () => void;
}

/** How the top active back layer responds visually to Android's predictive back gesture. */
export type BackGesture =
  | { kind: 'sheet'; el: () => HTMLElement | null }
  | { kind: 'menu'; el: () => HTMLElement | null }
  | { kind: 'page'; peek: () => Peek | undefined };

/** Something open over the home page, and how many presses of the back button lead out of it. */
interface Layer {
  steps: number;
  back: () => void;
  /** It covers the page: a dialog, a menu. */
  over: boolean;
  gesture: () => BackGesture | undefined;
}

/** The one opened last is at the end: it closes first. */
const layers: Layer[] = [];
/** The entries that this page added to the history. Without any, the phone leaves the app. */
let entries = 0;
let listens = false;
/** The page itself goes back in the history, and hears of it later. */
let asked = false;
let later = 0;
let popping = false;
let hooks: {
  beforePop: () => boolean;
  afterPop: () => void;
  onLayerChange: () => void;
} | undefined;

const steps = () => layers.reduce((sum, layer) => sum + layer.steps, 0);

/**
 * One entry for each step, added by the gesture that opens it: Chromium passes over the ones that a page adds by
 * itself. The entry of a layer that closed waits a moment for the next one, as a dialog follows its menu.
 */
function settle() {
  window.clearTimeout(later);
  if (!listens || asked) return;
  while (entries < steps()) history.pushState({ entries: ++entries }, '');
  if (entries > steps())
    later = window.setTimeout(() => {
      asked = true;
      history.go(steps() - entries);
    }, 200);
}

/** The back button of Android reaches a web page as a move in its history. A computer has none. */
export function listenToBack() {
  if (listens) return;
  listens = true;
  entries = history.state?.entries ?? 0;
  window.addEventListener('popstate', ({ state }) => {
    const pressed = !asked;
    asked = false;
    entries = state?.entries ?? 0;
    const top = layers.filter((layer) => layer.steps > 0).at(-1);
    const committed = pressed ? (hooks?.beforePop() ?? false) : false;
    if (pressed && top && entries < steps()) {
      /** It has gone from here on, even while it is still drawn. */
      top.steps--;
      popping = true;
      try {
        if (committed) flushSync(() => top.back());
        else top.back();
      } finally {
        popping = false;
      }
    }
    if (committed) hooks?.afterPop();
    settle();
  });
  settle();
}

/** True while `popstate` is synchronously applying `top.back()`. */
export const isPopping = () => popping;

/** Connects `leaving.ts` to `popstate` and layer stack mutations without circular imports. */
export const onBackHooks = (next: NonNullable<typeof hooks>) => {
  hooks = next;
};

/** The visual gesture descriptor of the exact top layer that `popstate` will close next. */
export const topGesture = (): BackGesture | undefined => layers.filter((layer) => layer.steps > 0).at(-1)?.gesture();

/** Whether something covers the page. What comes on it by itself meanwhile would close first. */
export const covered = () => layers.some(({ over }) => over);

/** Closes all that covers the page, for what leads elsewhere without a press on the page. */
export const uncover = () => {
  hooks?.onLayerChange();
  layers.filter(({ over }) => over).reverse().forEach(({ back }) => back());
};

/** While something is open, the back button of the phone goes back in it before it leaves the app. */
export function useBack(
  open: number | boolean,
  back: () => void,
  over: boolean | 'page' | 'sheet' = false,
  gesture?: BackGesture,
) {
  const leave = useEffectEvent(back);
  const describe = useRef(gesture);
  describe.current = gesture;
  const own = useRef<Layer>(undefined);
  const shown = !!open;
  useLayoutEffect(() => {
    if (!shown) return;
    if (!popping) hooks?.onLayerChange();
    const layer: Layer = { steps: 0, back: () => leave(), over: over === true, gesture: () => describe.current };
    own.current = layer;
    /** The workspace can come back in the same drawing as an exchange over it, or under the list that restored a page. Back still closes what is over it first. */
    const cover = over === 'sheet' ? layers.findIndex((one) => one.over) : -1;
    if (over === 'page') layers.unshift(layer);
    else if (cover >= 0) layers.splice(cover, 0, layer);
    else layers.push(layer);
    return () => {
      if (!popping) hooks?.onLayerChange();
      own.current = undefined;
      layers.splice(layers.indexOf(layer), 1);
      settle();
    };
  }, [shown, over]);
  useLayoutEffect(() => {
    if (!own.current) return;
    own.current.steps = Number(open);
    settle();
  }, [open, over]);
}

/** The same, from inside what covers the page and is only drawn while it is open. */
export function Back({ close, gesture }: { close: () => void; gesture?: BackGesture }) {
  useBack(true, close, true, gesture);
  return null;
}
