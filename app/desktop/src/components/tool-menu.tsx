import { Menu } from '@base-ui/react/menu';
import { Check } from 'lucide-react';
import { createContext, useContext, useId, useRef, useState, type ReactElement, type ReactNode } from 'react';
import { cn } from '#lib/utils';
import { Back } from '../back';
import { fades, Lines } from '../fades';
import { phone } from '../media';
import { Grip } from './ui/grip';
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
  'flex min-h-8 cursor-pointer items-center justify-between gap-4 rounded-sm px-2 py-1.5 text-sm/5 data-disabled:cursor-default data-disabled:opacity-50 phone:min-h-11 upright:min-h-12';

export const MenuRule = () => <Menu.Separator className="-mx-1 my-1 h-px bg-border upright:-mx-3" />;

/** On a phone held upright what one chooses from stands on the bottom edge: its veil, and what holds it there. */
export const sheet = {
  veil: 'veil hidden bg-(--scrim) upright:block',
  edge: 'upright:fixed! upright:inset-[auto_0_0]! upright:w-full! upright:transform-none!',
};

/** What was chosen in a menu that leaves, and that still has to open. */
let leaving: { current?: Tool } | undefined;

/** A key of the app that did something in between goes first: what was chosen before it no longer opens. */
export const forgetChosen = () => {
  if (leaving) leaving.current = undefined;
};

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

/** One of some, chosen in a menu that closes on it. The one of now has its mark. */
export function MenuChoice({ name, value, all, choose }: { name: string; value: string; all: readonly (readonly [value: string, label: string])[]; choose: (value: string) => void }) {
  const close = useContext(Choose);
  const id = useId();
  return (
    <Menu.RadioGroup value={value} aria-labelledby={id}>
      <div id={id} className="px-2 pt-1.5 pb-0.5 text-sm/5 text-muted-foreground">
        {name}
      </div>
      {all.map(([one, label]) => (
        <Menu.RadioItem key={one} value={one} closeOnClick className={menuRow} onClick={() => close({ label, open: () => choose(one) })}>
          <span>{label}</span>
          <Menu.RadioItemIndicator className="shrink-0">
            <Check aria-hidden className="size-4 text-muted-foreground" />
          </Menu.RadioItemIndicator>
        </Menu.RadioItem>
      ))}
    </Menu.RadioGroup>
  );
}

/** What a menu hangs on when no button opens it, and its name. It is still there while the menu leaves. */
export interface Hung {
  on: HTMLElement;
  name: string;
  open: boolean;
}

/**
 * A menu whose tools can open a dialog. The focus comes back to its button, unless the owner has moved it. On a phone
 * held upright it stands on the bottom edge, over a veil, and follows the finger. One that is `hung` stays where it is.
 */
export function ToolMenu({
  trigger,
  hung,
  side,
  align,
  toggled,
  children,
}: {
  trigger?: ReactElement;
  hung?: Hung;
  side: 'top' | 'bottom';
  align: 'start' | 'end';
  toggled?: (open: boolean) => void;
  children: ReactNode;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const root = useRef<Menu.Root.Actions>(null);
  const chosen = useRef<Tool>(undefined);
  const [opened, setOpen] = useState(false);
  const open = hung ? hung.open : opened;
  /** The menu leaves a frame after it closes: a click or a key can have given the focus to something else by then. */
  const elsewhere = () => document.activeElement !== document.body && !popup.current?.contains(document.activeElement);
  return (
    <Menu.Root
      open={hung?.open}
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
        (hung?.on ?? button.current)?.focus({ preventScroll: !!hung });
        tool.open();
      }}
    >
      {trigger && <Menu.Trigger ref={button} render={trigger} />}
      <Menu.Portal>
        {/* A finger that presses beside what it hung only closes it. */}
        <Menu.Backdrop className={cn('fixed inset-0 z-30', !hung && sheet.veil)} />
        <Menu.Positioner
          ref={fades}
          anchor={hung?.on}
          side={side}
          align={align}
          sideOffset={4}
          className={cn('z-30', !hung && sheet.edge)}
        >
          <Menu.Popup
            ref={popup}
            aria-label={hung?.name}
            finalFocus={() => !chosen.current && !elsewhere() && (hung?.on ?? true)}
            className={cn('picker-list', hung ? 'hung w-65' : 'rises w-60')}
          >
            <Back close={() => root.current?.close()} gesture={{ kind: hung ? 'menu' : 'sheet', el: () => popup.current }} />
            {!hung && <Grip close={() => root.current?.close()} />}
            <Lines open={open}>
              <Choose
                value={(tool) => {
                  chosen.current = tool;
                  leaving = chosen;
                }}
              >
                {children}
              </Choose>
            </Lines>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
