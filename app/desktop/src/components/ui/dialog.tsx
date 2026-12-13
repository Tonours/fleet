import { Dialog as Base } from '@base-ui/react/dialog';
import type { ReactNode, RefObject } from 'react';
import { cn } from '#lib/utils';
import { useReturnFocus } from '../../modal';
import { Button } from './button';

// A large text leaves little width: the margins stop growing with it.
const inset = 'px-[min(1rem,5vw)]';

/**
 * A modal that is open while it is mounted. The header and the footer stay in
 * place, only the body scrolls. A click beside it never closes it. When a large
 * text leaves the body too little height, the whole modal scrolls to its footer.
 */
export function Dialog({
  label,
  header,
  footer,
  dismiss = 'Fermer',
  close,
  focus,
  body,
  className,
  children,
}: {
  /** The accessible name. */
  label: string;
  header: ReactNode;
  footer?: ReactNode;
  /** The label of the closing button. */
  dismiss?: string;
  close: () => void;
  /** What takes the focus first, when it is not the closing button. */
  focus?: RefObject<HTMLElement | null>;
  /** The scrolling part. */
  body?: RefObject<HTMLDivElement | null>;
  className?: string;
  children: ReactNode;
}) {
  useReturnFocus();
  return (
    <Base.Root open onOpenChange={(open) => !open && close()} disablePointerDismissal>
      <Base.Portal>
        <Base.Backdrop className="fixed inset-0 z-40 bg-black/35" />
        <Base.Popup
          aria-label={label}
          initialFocus={focus}
          finalFocus={false}
          className={cn(
            // Its parts follow its width in rem. A media query would ignore the size of the text.
            '@container fixed inset-0 z-40 m-auto flex h-fit max-h-[min(94vh,48rem)] w-[min(94vw,30rem)] flex-col overflow-y-auto rounded-lg border border-border bg-popover wrap-anywhere shadow-overlay text-popover-foreground',
            className,
          )}
        >
          <div
            className={cn('flex flex-wrap items-start justify-between gap-x-3 border-b border-border py-2.5', inset)}
          >
            <div className="min-w-0 flex-[1_1_9rem] py-1.5">{header}</div>
            <Base.Close render={<Button variant="ghost" className="ml-auto shrink-0" />}>{dismiss}</Base.Close>
          </div>
          <div ref={body} className={cn('min-h-16 flex-1 overflow-y-auto py-4 [scrollbar-width:thin]', inset)}>
            {children}
          </div>
          {footer && (
            <div
              className={cn(
                'flex flex-wrap items-center justify-end gap-2 border-t border-border bg-surface-subtle py-3',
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
