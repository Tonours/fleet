import { AlertDialog as Base } from '@base-ui/react/alert-dialog';
import type { ReactElement, ReactNode } from 'react';
import { Button } from './button';

/**
 * Ask before something that cannot be taken back. Focus starts on `Annuler`.
 */
export function AlertDialog({
  trigger,
  title,
  action,
  confirm,
  variant = 'destructive',
  disabled,
  toggled,
  children,
}: {
  trigger: ReactElement;
  title: string;
  /** The label of the confirming button. */
  action: string;
  confirm: () => void;
  /** `default` when the action sends something instead of stopping or erasing it. */
  variant?: 'default' | 'destructive';
  /** The action became impossible while the question was open. */
  disabled?: boolean;
  toggled?: (open: boolean) => void;
  /** What happens, and what does not. */
  children: ReactNode;
}) {
  return (
    <Base.Root onOpenChange={toggled}>
      <Base.Trigger render={trigger} />
      <Base.Portal>
        {/* Base UI draws no veil above another dialog by default. This one also covers the trigger at once. */}
        <Base.Backdrop forceRender className="fixed inset-0 z-50 bg-black/35 backdrop-blur-[2px]" />
        <Base.Popup className="fixed top-1/2 left-1/2 z-50 flex max-h-[85vh] w-[min(90vw,30rem)] -translate-x-1/2 -translate-y-1/2 flex-col rounded-2xl border border-border bg-background text-foreground shadow-overlay">
          <div data-part="dialog-body" className="min-h-0 overflow-y-auto p-5 wrap-anywhere">
            <Base.Title className="m-0 text-base font-semibold text-foreground">{title}</Base.Title>
            <Base.Description render={<div />} className="mt-3 text-[0.8125rem]/5">
              {children}
            </Base.Description>
          </div>
          <div className="flex flex-wrap justify-end gap-2 rounded-b-2xl bg-surface-subtle px-5 py-3">
            <Base.Close render={<Button variant="outline" />}>Annuler</Base.Close>
            <Base.Close
              render={<Button variant={variant} disabled={disabled} />}
              onClick={(e) => {
                // The second click of a double click on the trigger is not the answer.
                if (e.detail > 1) e.preventBaseUIHandler();
                else confirm();
              }}
            >
              {action}
            </Base.Close>
          </div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
