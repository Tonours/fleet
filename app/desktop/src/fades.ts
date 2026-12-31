import { memo, type ReactNode } from 'react';
import { sink } from './drag';
import { upright } from './media';
import { moving } from './motion';

/** The lines of a menu. What closes keeps the ones that it had: the choice that closes it can change them all. */
export const Lines = memo<{ open: boolean; children: ReactNode }>(({ children }) => children, (was, { open }) => was.open && !open);

/** The veil that leaves in this update, and whether that of another dialog takes its place. */
let leaves: { replaced: boolean } | undefined;

/**
 * A ref for the veil of a dialog, or for what holds a menu: what closes fades where it stood. It has already left React,
 * the page behind answers and has the focus back. What stays is a picture of it, which takes no press and holds nothing
 * up. A dialog that takes the place of another one finds its veil there. On a phone held upright it goes back down to
 * the edge that it came from.
 */
export function fades(el: HTMLElement | null) {
  const portal = el?.closest('[data-base-ui-portal]');
  if (!el || !portal) return;
  const veil = el.matches('.veil');
  if (veil && leaves) {
    leaves.replaced = true;
    el.style.animation = 'none';
  }
  // It is out of the page when React says that it leaves: how high it stands and where it was read are known before.
  const { zIndex } = getComputedStyle(el);
  const since = performance.now();
  const read = new Map<Element, number>();
  const held = [...portal.children];
  portal.addEventListener('scroll', ({ target }) => target instanceof Element && read.set(target, target.scrollTop), true);
  return () => {
    const mine = { replaced: false };
    if (veil) leaves = mine;
    const timed = moving();
    const at = since - performance.now();
    // The veil of a menu stands before it, and has left the page already.
    const parts = [...new Set([...held, ...portal.children])];
    queueMicrotask(() => {
      if (leaves === mine) leaves = undefined;
      if (!timed || el.isConnected) return;
      const left = document.createElement('div');
      left.dataset.part = 'left';
      left.inert = true;
      left.style.zIndex = zIndex;
      left.style.setProperty('--at', at + 'ms');
      left.append(...parts.filter((part) => part !== el || !mine.replaced));
      for (const name of ['id', 'role', 'data-closed'])
        for (const one of left.querySelectorAll(`[${name}]`)) one.removeAttribute(name);
      document.body.prepend(left);
      for (const [box, top] of read) box.scrollTop = top;
      const sheets = matchMedia(upright).matches ? [...left.querySelectorAll<HTMLElement>('.rises')] : [];
      const ways = sheets.length ? sheets.map((sheet) => sink(sheet, timed)) : [left.animate({ opacity: [1, 0] }, timed('leave', 'in'))];
      void Promise.all(ways.map(({ finished }) => finished)).finally(() => left.remove());
    });
  };
}
