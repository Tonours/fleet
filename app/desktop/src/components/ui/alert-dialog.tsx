import { AlertDialog as Base } from '@base-ui/react/alert-dialog';
import { cloneElement, useRef, type ReactElement, type ReactNode } from 'react';
import { Back } from '../../back';
import { fades } from '../../fades';
import { Keyboard } from '../../modal';
import { host } from '../../phone';
import { WaitingLine } from '../../waiting-line';
import { Button, firstClick, useFollowed, type Wait } from './button';
import { Grip } from './grip';

/**
 * Ask before something that cannot be taken back. Focus starts on `Annuler`. When `confirm` gives a promise, the button
 * that asked waits for it, and says `during`. One that no button asked waits itself, with `sent`, until it is closed.
 * Its field opens no keyboard on a phone before it is touched.
 */
export function AlertDialog({
  trigger,
  open,
  title,
  action,
  confirm,
  during = 'Un instant…',
  variant = 'destructive',
  disabled,
  toggled,
  back,
  sent,
  children,
}: {
  /** The button that asks. A question asked from a menu, whose lines leave with it, takes `open` instead. */
  trigger?: ReactElement<{ waiting?: string }>;
  open?: boolean;
  title: string;
  /** The label of the confirming button. */
  action: string;
  confirm: () => unknown;
  during?: string;
  /** `default` when the action sends something instead of stopping or erasing it. */
  variant?: 'default' | 'destructive';
  /** The action became impossible while the question was open. */
  disabled?: boolean;
  toggled?: (open: boolean) => void;
  /** What has the focus once it closes, when that is not what had it before. */
  back?: () => HTMLElement | null;
  /** What it sent, and why it did not leave. One can close it before the reply: what was asked goes on. */
  sent?: { busy?: boolean; wait?: Wait; problem?: string };
  /** What happens, and what does not. */
  children: ReactNode;
}) {
  const root = useRef<Base.Root.Actions>(null);
  const popup = useRef<HTMLDivElement>(null);
  const [going, follow] = useFollowed();
  return (
    <Base.Root open={open} onOpenChange={toggled} actionsRef={root}>
      {trigger && <Base.Trigger render={going ? cloneElement(trigger, { waiting: during }) : trigger} />}
      <Base.Portal>
        {/* Base UI draws no veil above another dialog by default. This one also covers the trigger at once. */}
        <Base.Backdrop ref={fades} forceRender className="veil fixed inset-0 z-50 bg-(--scrim)" />
        <Base.Popup ref={popup} initialFocus={sent && host ? popup : undefined} finalFocus={back} className="layer rises [--ground:var(--surface-subtle)] fixed inset-x-0 top-(--above) bottom-(--below) z-50 m-auto flex h-fit max-h-[calc(85vh-var(--above)-var(--below))] thin:max-h-[calc(100vh-var(--above)-var(--below))] w-[min(90vw,30rem)] flex-col rounded-lg border border-transparent text-foreground shadow-overlay upright:border-x-0 upright:border-b-0">
          <Back close={() => root.current?.close()} />
          <Keyboard />
          <Grip close={() => root.current?.close()} />
          <div data-part="dialog-body" className="min-h-0 overflow-y-auto p-4 wrap-anywhere upright:px-5 upright:pt-1">
            <Base.Title className="m-0 text-base font-semibold text-foreground">{title}</Base.Title>
            <Base.Description render={<div />} className="mt-3 text-sm">
              {children}
            </Base.Description>
          </div>
          <div className="flex flex-wrap justify-end gap-2 rounded-b-lg bg-surface-subtle px-4 py-3 thin:py-1 upright:rounded-none upright:px-5 upright:pb-[max(0.75rem,calc(0.625rem+var(--below)))] upright:[&>button]:flex-1">
            {sent && <WaitingLine wait={sent.wait} problem={sent.problem} />}
            <Base.Close render={<Button variant="outline" />}>{sent?.wait ? 'Fermer' : 'Annuler'}</Base.Close>
            {sent ? (
              <Button variant={variant} disabled={disabled} waiting={sent.busy && during} wait={sent.wait} onClick={firstClick(confirm)}>
                {action}
              </Button>
            ) : (
              <Base.Close
                render={<Button variant={variant} disabled={disabled} />}
                onClick={(e) => {
                  // The second click of a double click on the trigger is not the answer.
                  if (e.detail > 1) e.preventBaseUIHandler();
                  else follow(confirm());
                }}
              >
                {action}
              </Base.Close>
            )}
          </div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
