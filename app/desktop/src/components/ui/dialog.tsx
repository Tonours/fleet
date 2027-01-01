import { Dialog as Base } from '@base-ui/react/dialog';
import { useLayoutEffect, useState, type ReactNode, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { cn } from '#lib/utils';
import { useBack } from '../../back';
import { fades } from '../../fades';
import { Keyboard, useReturnFocus } from '../../modal';
import { Button } from './button';
import { Grip } from './grip';

/**
 * A modal that is open while it is mounted. The header and the footer stay in
 * place, only the body scrolls. A click beside it closes it only when it is
 * dismissible. When a large text leaves the body too little height, the whole
 * modal scrolls to its footer. On a phone held upright it stands on the bottom
 * edge and follows the finger, but the search, which has no header: its field
 * would go up and down with its results.
 */
export function Dialog({
  label,
  header,
  footer,
  dismiss = 'Fermer',
  close,
  dismissible = false,
  focus,
  body,
  className,
  children,
}: {
  /** The accessible name. */
  label: string;
  /** Pass null when the body includes its own close button, as in the search bar. */
  header: ReactNode;
  footer?: ReactNode;
  /** The label of the closing button. */
  dismiss?: string;
  close: () => void;
  /** A click beside it closes it, for a modal that holds nothing to lose. */
  dismissible?: boolean;
  /** What takes the focus first, when it is not the closing button. */
  focus?: RefObject<HTMLElement | null>;
  /** The scrolling part. */
  body?: RefObject<HTMLDivElement | null>;
  className?: string;
  children: ReactNode;
}) {
  useReturnFocus();
  const [popup, setPopup] = useState<HTMLDivElement | null>(null);
  useBack(true, close, true, { kind: 'sheet', el: () => popup });
  const [whole, setWhole] = useState(false);
  const hasHeader = header != null;
  const hasFooter = !!footer;
  // A large text leaves little width: the margins stop growing with it.
  const inset = cn('px-[min(1rem,5vw)]', hasHeader && 'upright:px-[min(1.25rem,5.5vw)]');
  useLayoutEffect(() => {
    if (!popup) return;
    const content = popup.querySelector<HTMLElement>('[data-part=dialog-body]')!;
    const controls = [...popup.children].filter((el) => el !== content);
    // Wrapping and text zoom can change either bar without a window resize.
    const measure = () => {
      const bars = controls.reduce((sum, el) => sum + el.getBoundingClientRect().height, 0);
      const minimum = parseFloat(getComputedStyle(content).minHeight);
      setWhole(popup.clientHeight + 1 < bars + minimum);
      /** A foot that stays over the keyboard: each field comes into view over it. */
      const foot = content.nextElementSibling;
      const stays = foot && getComputedStyle(foot).position === 'sticky';
      popup.style.setProperty('--foot', (stays ? foot.clientHeight : 0) + 'px');
    };
    /** Drawn in the same frame: in the next one a field comes into view over the keyboard, where it then stays. */
    const observer = new ResizeObserver(() => flushSync(measure));
    observer.observe(popup);
    for (const el of controls) observer.observe(el);
    /** A field that comes in the body asks for more room there, and no size tells it. */
    const changes = new MutationObserver(() => flushSync(measure));
    changes.observe(content, { childList: true, subtree: true });
    measure();
    return () => {
      observer.disconnect();
      changes.disconnect();
    };
  }, [popup, hasHeader, hasFooter]);
  return (
    <Base.Root open onOpenChange={(open) => !open && close()} disablePointerDismissal={!dismissible}>
      <Base.Portal>
        <Base.Backdrop ref={fades} className="veil fixed inset-0 z-40 bg-(--scrim)" />
        <Base.Popup
          ref={setPopup}
          aria-label={label}
          // Keyboard focuses an explicit target as the dialog opens.
          // Focusing it again on the next frame would undo a Tab or click.
          initialFocus={focus ? false : undefined}
          finalFocus={false}
          className={cn(
            // Its parts follow its width in rem. A media query would ignore the size of the text.
            // The clear border shows in forced colours, where nothing draws the shadow.
            'layer group/dialog @container fixed inset-x-0 top-(--above) bottom-(--below) z-40 m-auto flex h-fit max-h-[min(94vh-var(--above)-var(--below),48rem)] w-[min(94vw,30rem)] flex-col rounded-lg border border-transparent wrap-anywhere shadow-overlay text-foreground',
            whole ? 'overflow-y-auto overscroll-contain' : 'overflow-hidden',
            hasHeader && 'rises upright:border-x-0 upright:border-b-0',
            hasFooter && '[--ground:var(--surface-subtle)]',
            className,
          )}
        >
          <Keyboard first={focus} />
          {hasHeader && <Grip close={close} />}
          {header != null && (
            <div className={cn('flex shrink-0 flex-wrap items-start justify-between gap-x-3 border-b border-border py-3 upright:pt-0', inset)}>
              <div className="min-w-0 flex-[1_1_9rem] py-1">{header}</div>
              <Base.Close render={<Button variant="ghost" className="ml-auto shrink-0" />}>{dismiss}</Base.Close>
            </div>
          )}
          <div
            data-part="dialog-body"
            ref={body}
            className={cn(
              // Its last 16 px are no padding: what is pinned in it would stand over them.
              'min-h-16 after:block after:h-4 half:has-[textarea]:min-h-72',
              // A 0% basis inside h-fit collapses the body to min-h-16 in macOS WebKit.
              whole ? 'flex-none' : 'flex-auto overflow-y-auto overscroll-contain',
              // A header inside the scroller stays still as its results change.
              header == null ? 'rounded-t-lg [scrollbar-gutter:stable]' : 'pt-4',
              hasHeader && !hasFooter && 'upright:pb-(--below)',
              inset,
            )}
          >
            {children}
          </div>
          {footer && (
            <div
              data-part="dialog-foot"
              className={cn(
                'flex shrink-0 flex-wrap items-center justify-end gap-2 rounded-b-lg border-t border-border bg-surface-subtle py-3 thin:py-1 upright:rounded-none upright:pb-[max(0.75rem,calc(0.625rem+var(--below)))] half:group-not-has-data-[part=sends]/dialog:sticky half:bottom-0',
                inset,
              )}
            >
              {footer}
            </div>
          )}
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
