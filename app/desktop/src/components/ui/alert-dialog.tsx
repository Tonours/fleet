import { AlertDialog as Base } from '@base-ui/react/alert-dialog';
import { cloneElement, useLayoutEffect, useRef, useState, type ReactElement, type ReactNode, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { Back } from '../../back';
import { fades } from '../../fades';
import { Keyboard } from '../../modal';
import { host } from '../../phone';
import { leave, silent, useStands, WaitingLine } from '../../waiting-line';
import { Button, firstClick, useLate, type Wait } from './button';
import { Grip } from './grip';

/**
 * In a question: when it leaves by itself, a press that was meant for it does not reach what stood behind. For a moment
 * something that nobody sees is there to take it. `hand` tells whether it was closed by hand.
 */
function Closes({ hand }: { hand: RefObject<boolean> }) {
  useLayoutEffect(() => {
    hand.current = false;
    return () => {
      if (hand.current) return;
      const cover = document.createElement('div');
      cover.className = 'fixed inset-0 z-50';
      /** The button that asked keeps the focus that it has back. */
      cover.onmousedown = (e) => e.preventDefault();
      document.body.append(cover);
      setTimeout(() => cover.remove(), 300);
    };
  }, []);
  return null;
}

/**
 * Ask before something that cannot be taken back. Focus starts on `Annuler`. When `confirm` gives a promise, the question
 * stays with its act until it is done, and says what it waits for. One can close it before: the act goes on, and its page
 * says so. When it gives `false` it was not done: the question says why, and keeps what was typed. One asked from a menu
 * opens no keyboard on a phone before its field is touched.
 */
export function AlertDialog({
  trigger,
  open,
  title,
  action,
  confirm,
  during,
  wait,
  problem,
  variant = 'destructive',
  disabled,
  toggled,
  back,
  children,
}: {
  /** The button that asks. A question asked from a menu, whose lines leave with it, takes `open` instead. */
  trigger?: ReactElement<{ waiting?: string | false; wait?: Wait }>;
  open?: boolean;
  title: string;
  /** The label of the confirming button. */
  action: string;
  confirm: () => unknown;
  during?: string;
  /** What the act waits for, when its page knows more than its seconds. */
  wait?: Wait;
  /** Why it was not done. */
  problem?: string;
  /** `default` when the action sends something instead of stopping or erasing it. */
  variant?: 'default' | 'destructive';
  /** The action became impossible while the question was open. */
  disabled?: boolean;
  toggled?: (open: boolean) => void;
  /** What has the focus once it closes, when that is not what had it before. */
  back?: () => HTMLElement | null;
  /** What happens, and what does not. */
  children: ReactNode;
}) {
  const [asks, ask] = useState(false);
  const [sent, set] = useState<Wait>();
  const [failed, fail] = useState(false);
  /** When what it still waits for left. Nothing once it was not done, or once its owner has closed it. */
  const left = useRef<number>(undefined);
  const hand = useRef(false);
  const button = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const stands = open ?? asks;
  useStands(stands, button);
  const late = useLate(!!sent);
  const word = during ?? 'Un instant…';
  const goesOn = sent && (wait ?? sent);
  const show = (open: boolean) => {
    ask(open);
    toggled?.(open);
  };
  const close = () => {
    left.current = undefined;
    hand.current = true;
    show(false);
  };
  const send = () => {
    hand.current = false;
    const given = confirm();
    fail(false);
    if (!(given instanceof Promise)) {
      left.current = undefined;
      return show(false);
    }
    left.current = Date.now();
    set({ since: left.current, says: silent });
    /** Its end shows in the same update as what came of it, as that of a button. */
    const over = (done: unknown) =>
      flushSync(() => {
        if (done !== false && left.current !== undefined) return show(false);
        fail(done === false && left.current !== undefined);
        left.current = undefined;
        set(undefined);
      });
    void given.then(over, (error) => {
      over(false);
      throw error;
    });
  };
  return (
    <Base.Root
      open={stands}
      onOpenChange={(open) => (open ? show(true) : close())}
      /** It keeps its words until it has gone. */
      onOpenChangeComplete={(open) => {
        if (open) return;
        fail(false);
        if (left.current !== undefined) set(undefined);
      }}
    >
      {/* One mark turns at a time: that of the question, as long as it stands. */}
      {trigger && <Base.Trigger ref={button} render={sent && !asks ? cloneElement(trigger, { waiting: word, wait: goesOn }) : trigger} />}
      <Base.Portal>
        {/* Base UI draws no veil above another dialog by default. This one also covers the trigger at once. */}
        <Base.Backdrop ref={fades} forceRender className="veil fixed inset-0 z-50 bg-(--scrim)" />
        <Base.Popup ref={popup} initialFocus={!trigger && host ? popup : undefined} finalFocus={back} className="layer rises [--ground:var(--surface-subtle)] fixed inset-x-0 top-(--above) bottom-(--below) z-50 m-auto flex h-fit max-h-[calc(85vh-var(--above)-var(--below))] thin:max-h-[calc(100vh-var(--above)-var(--below))] w-[min(90vw,30rem)] [translate:0_var(--held,0)] flex-col rounded-lg border border-transparent text-foreground shadow-overlay upright:[translate:none] upright:border-x-0 upright:border-b-0">
          <Back close={close} gesture={{ kind: 'sheet', el: () => popup.current }} />
          <Keyboard />
          <Closes hand={hand} />
          <Grip close={close} />
          <div data-part="dialog-body" className="min-h-0 overflow-y-auto p-4 wrap-anywhere upright:px-5 upright:pt-1">
            <Base.Title className="m-0 text-lead font-semibold text-foreground">{title}</Base.Title>
            {/* What is on its way keeps its look, and takes no letter. Once nobody knows, its words can be copied. */}
            <Base.Description render={<div inert={goesOn?.since !== undefined} />} className="mt-3 text-sm">
              {children}
            </Base.Description>
          </div>
          <div className="flex flex-wrap justify-end gap-2 rounded-b-lg bg-surface-subtle px-4 py-3 thin:py-1 upright:rounded-none upright:px-5 upright:pb-[max(0.75rem,calc(0.625rem+var(--below)))] upright:[&>button]:flex-1">
            <Base.Close render={<Button variant="outline" />}>{late ? 'Fermer' : 'Annuler'}</Base.Close>
            {/* The second click of a double click on the trigger is not the answer. */}
            <Button variant={variant} className={during ? 'min-w-32! upright:min-w-0! thin:min-w-0!' : undefined} disabled={disabled} waiting={sent && word} wait={goesOn} onClick={firstClick(send)}>
              {action}
            </Button>
            <WaitingLine asks wait={goesOn && { ...goesOn, says: goesOn.says.split(leave)[0] }} problem={failed ? problem : undefined} className="my-0 basis-full thin:-order-1" />
          </div>
        </Base.Popup>
      </Base.Portal>
    </Base.Root>
  );
}
