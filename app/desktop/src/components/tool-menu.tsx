import { Menu } from '@base-ui/react/menu';
import { Check } from 'lucide-react';
import { createContext, useContext, useRef, useState, type ReactElement, type ReactNode } from 'react';
import { cn } from '#lib/utils';
import { Back } from '../back';
import { fades, Lines } from '../fades';
import { phone } from '../media';
import { Kbd } from './ui/kbd';

/** One tool of a menu. The search lists the ones of the bar too. */
export interface Tool {
  label: string;
  open: () => void;
  /** What it says of itself, at the right. */
  detail?: string;
  /** It cannot answer now. It keeps its place. */
  disabled?: boolean;
  /** The key that does the same, empty while single keys are off. A phone has none, and does not show the line. */
  shortcut?: string;
  /** The key that does the same. The line stays on a phone, without it. */
  key?: string;
  /** Its page shows. */
  current?: boolean;
  /** It acts during the click and opens nothing here. The browser only lets a file be chosen like that. */
  now?: boolean;
}

export const menuRow =
  'flex min-h-8 cursor-pointer items-center justify-between gap-4 rounded-sm px-2 py-1.5 text-sm/5 data-disabled:cursor-default data-disabled:opacity-50 phone:min-h-11';

export const MenuRule = () => <Menu.Separator className="-mx-1 my-1 h-px bg-border" />;

const Choose = createContext<(tool: Tool) => void>(() => {});

export function ToolLine({ tool }: { tool: Tool }) {
  const choose = useContext(Choose);
  // Only read when the menu opens.
  const touched = matchMedia(phone).matches;
  if (tool.shortcut !== undefined && touched) return null;
  const key = tool.shortcut || (!touched && tool.key);
  return (
    <Menu.Item
      className={menuRow}
      disabled={tool.disabled}
      aria-current={tool.current ? 'page' : undefined}
      aria-keyshortcuts={key || undefined}
      onClick={() => (tool.now ? tool.open() : choose(tool))}
    >
      <span className="shrink-0">{tool.label}</span>
      {tool.detail && <span className={cn('text-right text-balance text-muted-foreground tabular-nums', key && 'ml-auto')}>{tool.detail}</span>}
      {tool.current && <Check aria-hidden className="ml-auto size-4 shrink-0 text-muted-foreground" />}
      {key && <Kbd aria-hidden>{key}</Kbd>}
    </Menu.Item>
  );
}

/** A menu whose tools can open a dialog. The focus comes back to its button, unless the owner has moved it. */
export function ToolMenu({
  trigger,
  side,
  align,
  toggled,
  children,
}: {
  trigger: ReactElement;
  side: 'top' | 'bottom';
  align: 'start' | 'end';
  toggled?: (open: boolean) => void;
  children: ReactNode;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const root = useRef<Menu.Root.Actions>(null);
  const chosen = useRef<Tool>(undefined);
  const [open, setOpen] = useState(false);
  /** The menu leaves a frame after it closes: a click or a key can have given the focus to something else by then. */
  const elsewhere = () => document.activeElement !== document.body && !popup.current?.contains(document.activeElement);
  return (
    <Menu.Root
      actionsRef={root}
      modal={false}
      onOpenChange={(open) => {
        setOpen(open);
        toggled?.(open);
      }}
      // The line leaves with its menu. A dialog opened before that would give the focus back to
      // nothing, so it opens once the menu is gone, from the button that stays.
      onOpenChangeComplete={(open) => {
        const tool = chosen.current;
        chosen.current = undefined;
        if (open || !tool) return;
        button.current?.focus();
        tool.open();
      }}
    >
      <Menu.Trigger ref={button} render={trigger} />
      <Menu.Portal>
        <Menu.Positioner ref={fades} side={side} align={align} sideOffset={4} className="z-30">
          <Menu.Popup ref={popup} finalFocus={() => !chosen.current && !elsewhere()} className="picker-list w-60">
            <Back close={() => root.current?.close()} />
            <Lines open={open}>
              <Choose value={(tool) => (chosen.current = tool)}>{children}</Choose>
            </Lines>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
