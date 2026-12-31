import { Menu } from '@base-ui/react/menu';
import { Check, ChevronDown } from 'lucide-react';
import { useState } from 'react';
import { cn } from '#lib/utils';
import { menuRow, MenuRule, ToolLine, ToolMenu, type Tool } from './tool-menu';
import { Button } from './ui/button';

/** The only menu of the bar: every subject, where Fleet is read, how fresh that is, and the tools. */
export function SourceMenu<Target extends string>({
  names,
  target,
  choose,
  state,
  late,
  first,
  tools,
}: {
  names: Record<Target, string>;
  target: Target;
  choose: (target: Target) => void;
  /** Read after the name of the source. */
  state: string;
  /** Said by a dot. Under 375 px it takes the room of the arrow: the name stays whole. */
  late: boolean;
  first?: Tool;
  tools: Tool[];
}) {
  // The lines stay while the menu is open. One whose tool left does nothing: the next one must not slide under the key.
  const [held, hold] = useState<{ first?: Tool; tools: Tool[] }>();
  const offered = first ? [first, ...tools] : tools;
  const keep = (old: Tool) => offered.find((tool) => tool.label === old.label) ?? { ...old, disabled: true };
  const top = held ? held.first && keep(held.first) : first;
  const lines = held?.tools.map(keep) ?? tools;
  return (
    <ToolMenu
      side="bottom"
      align="end"
      toggled={(open) => hold(open ? { first, tools } : undefined)}
      trigger={
        <Button
          variant="ghost"
          data-part="source"
          aria-label={`Source Fleet : ${names[target]}, ${state}`}
          className="my-1 -mr-2.5 -ml-22 h-8 max-w-max min-w-0 grow basis-22 gap-1.5 self-center px-2.5 py-0 data-popup-open:bg-accent data-popup-open:text-foreground phone:my-0 phone:-mr-2 phone:h-11 phone:basis-22.5 phone:gap-0.5 phone:pr-2 phone:pl-0.5"
        >
          {late && <span aria-hidden data-part="late-dot" className="size-2 shrink-0 rounded-full bg-warning phone:mr-1" />}
          <span className="min-w-0 truncate">{names[target]}</span>
          <ChevronDown aria-hidden className={cn('size-3.5 shrink-0', late && 'max-[23.4rem]:hidden')} />
        </Button>
      }
    >
      {top && (
        <>
          <ToolLine tool={top} />
          <MenuRule />
        </>
      )}
      <Menu.RadioGroup value={target} onValueChange={choose} aria-label="Source Fleet">
        {(Object.keys(names) as Target[]).map((id) => (
          <Menu.RadioItem key={id} value={id} closeOnClick className={menuRow}>
            {names[id]}
            <Menu.RadioItemIndicator>
              <Check aria-hidden className="size-4 text-muted-foreground" />
            </Menu.RadioItemIndicator>
          </Menu.RadioItem>
        ))}
      </Menu.RadioGroup>
      <MenuRule />
      {lines.map((tool) => (
        <ToolLine key={tool.label} tool={tool} />
      ))}
    </ToolMenu>
  );
}
