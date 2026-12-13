import { Dialog as Base } from '@base-ui/react/dialog';
import type { ReactNode, RefObject } from 'react';
import { cn } from '#lib/utils';
import { useReturnFocus } from '../../modal';
import { Button } from './button';

/**
 * A modal that is open while it is mounted. The header and the footer stay in
 * place, only the body scrolls. A click beside it never closes it.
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
            'fixed inset-0 z-40 m-auto flex h-fit max-h-[min(94vh,48rem)] w-[min(94vw,30rem)] flex-col rounded-lg border border-border bg-popover wrap-anywhere text-popover-foreground',
            className,
          )}
        >
          <div className="flex items-start justify-between gap-3 border-b border-border px-4 py-2.5">
            <div className="min-w-0 flex-1 py-1">{header}</div>
            <Base.Close render={<Button variant="ghost" className="shrink-0" />}>{dismiss}</Base.Close>
          </div>
          <div ref={body} className="min-h-0 flex-1 overflow-y-auto px-4 py-3.5 [scrollbar-width:thin]">
            {children}
          </div>
          {footer && (
            <div className="flex flex-wrap items-center justify-end gap-2 border-t border-border px-4 py-3">
              {footer}
            </div>
          )}
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
