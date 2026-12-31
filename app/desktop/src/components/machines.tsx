import { Monitor } from 'lucide-react';
import { useState } from 'react';
import { cn } from '#lib/utils';
import { toolLook, toolSign, toolWords } from './spaces';
import { MenuRule, ToolLine, ToolMenu, type Tool } from './tool-menu';
import { Button } from './ui/button';

/** The only menu of the bar: every subject, the machines, how old their reading is, and the tools. */
export function Machines({
  name,
  state,
  late,
  elsewhere,
  silent,
  first,
  machines,
  tools,
}: {
  /** The machine that the window reads. */
  name: string;
  /** Read after its name. */
  state: string;
  /** Said by a dot. */
  late: boolean;
  /** It is not the usual one: its name stays in a narrow window, as when it is late. */
  elsewhere: boolean;
  /** It gives no sign any more: its button says so where the bar has the room, and its page everywhere. */
  silent: boolean;
  first?: Tool;
  machines: Tool[];
  tools: Tool[];
}) {
  // The lines stay while the menu is open. One whose tool left does nothing: the next one must not slide under the key.
  const [held, hold] = useState<{ first?: Tool; tools: Tool[] }>();
  const offered = first ? [first, ...tools] : tools;
  const keep = (old: Tool) => offered.find((tool) => tool.label === old.label) ?? { ...old, disabled: true };
  const top = held ? held.first && keep(held.first) : first;
  const lines = held?.tools.map(keep) ?? tools;
  const says = name + (silent ? ' ne répond plus' : '');
  return (
    <ToolMenu
      side="bottom"
      align="end"
      toggled={(open) => hold(open ? { first, tools } : undefined)}
      trigger={
        <Button
          id="machines"
          variant="ghost"
          data-part="machines"
          aria-label={`Machine : ${says}, ${state}`}
          title={`${says}, ${state}`}
          className={cn(toolLook, (late || elsewhere) && 'phone:w-auto phone:px-3.5', silent && 'text-warning hover:text-warning data-popup-open:text-warning')}
        >
          <Monitor aria-hidden className={toolSign} />
          {late && <span aria-hidden data-part="late-dot" className="size-2 shrink-0 rounded-full bg-warning" />}
          <span className={late || elsewhere ? undefined : toolWords}>
            {name}
            {silent && <span className={toolWords}> ne répond plus</span>}
          </span>
        </Button>
      }
    >
      {top && (
        <>
          <ToolLine tool={top} />
          <MenuRule />
        </>
      )}
      {machines.map((tool) => (
        <ToolLine key={tool.label} tool={tool} />
      ))}
      <MenuRule />
      {lines.map((tool) => (
        <ToolLine key={tool.label} tool={tool} />
      ))}
    </ToolMenu>
  );
}
