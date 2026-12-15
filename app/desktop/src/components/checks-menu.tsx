import { Menu } from '@base-ui/react/menu';
import { ChevronDown } from 'lucide-react';
import { useLayoutEffect, useRef } from 'react';
import { focusTitle } from '../modal';
import { Button } from './ui/button';

export interface Check {
  label: string;
  open: () => void;
}

/** One place in the header for every private observation. Only the chosen one is read. */
export function ChecksMenu({ checks, disabled }: { checks: Check[]; disabled: boolean }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const chosen = useRef<Check>(undefined);
  // A refresh can replace an open menu with a different, direct action.
  // Keep the keyboard in this space without putting Enter on that action.
  useLayoutEffect(() => () => {
    const active = document.activeElement;
    if (active !== trigger.current && !popup.current?.contains(active)) return;
    const space = trigger.current?.closest('section');
    queueMicrotask(() => {
      if (space?.isConnected && !space.hidden && document.activeElement === document.body) focusTitle();
    });
  }, []);
  return (
    <Menu.Root
      modal={false}
      onOpenChange={(open, details) => {
        if (open && disabled) details.cancel();
      }}
      // The item leaves with its menu. A dialog opened before that would give the focus
      // back to nothing, so it opens once the menu is gone, from the button that stays.
      onOpenChangeComplete={(open) => {
        const check = chosen.current;
        chosen.current = undefined;
        if (open || !check) return;
        trigger.current?.focus();
        if (!disabled) check.open();
      }}
    >
      <Menu.Trigger ref={trigger} aria-disabled={disabled} render={<Button variant="outline" />}>
        Vérifications
        <ChevronDown className="size-3.5 shrink-0" aria-hidden />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner align="end" sideOffset={6} className="z-30">
          <Menu.Popup ref={popup} finalFocus={() => !chosen.current} className="picker-list min-w-48">
            {checks.map((check) => (
              <Menu.Item
                key={check.label}
                className="flex cursor-pointer items-center rounded-lg px-3 py-2 text-sm/5 data-highlighted:bg-secondary"
                onClick={() => {
                  chosen.current = check;
                }}
              >
                {check.label}
              </Menu.Item>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
