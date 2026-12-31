import { Menu } from '@base-ui/react/menu';
import { Check, Monitor } from 'lucide-react';
import { useState } from 'react';
import { cn } from '#lib/utils';
import { toolLook, toolSign, toolWords } from './spaces';
import { menuRow, MenuRule, ToolLine, ToolMenu, type Tool } from './tool-menu';
import { Button } from './ui/button';

/** The only menu of the bar: every subject, where Fleet is read, how fresh that is, and the tools. */
export function SourceMenu<Target extends string>({
  names,
  target,
  choose,
  state,
  late,
  elsewhere,
  first,
  tools,
}: {
  names: Record<Target, string>;
  target: Target;
  choose: (target: Target) => void;
  /** Read after the name of the source. */
  state: string;
  /** Said by a dot. */
  late: boolean;
  /** It is not the usual one: its name stays in a narrow window, as when it is late. */
  elsewhere: boolean;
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
          id="source"
          variant="ghost"
          data-part="source"
          aria-label={`Source Fleet : ${names[target]}, ${state}`}
          title={`${names[target]}, ${state}`}
          className={cn(toolLook, (late || elsewhere) && 'phone:w-auto phone:px-3.5')}
        >
          <Monitor aria-hidden className={toolSign} />
          {late && <span aria-hidden data-part="late-dot" className="size-2 shrink-0 rounded-full bg-warning" />}
          <span className={late || elsewhere ? undefined : toolWords}>{names[target]}</span>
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
