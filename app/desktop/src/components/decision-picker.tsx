import { Select } from '@base-ui/react/select';
import { Check, ChevronDown, Layers } from 'lucide-react';
import { questionKey, type QuestionEntry } from '../board';
import { questionLabel } from '../Titles';

export { questionKey };

/** Navigation only. Picking a question never selects one of its answers. */
export function DecisionPicker({
  entries,
  current,
  onPick,
}: {
  entries: QuestionEntry[];
  current: QuestionEntry;
  onPick: (entry: QuestionEntry) => void;
}) {
  const count = `${entries.length} décisions en attente`;
  return (
    <Select.Root
      value={current.key}
      onValueChange={(key) => {
        const next = entries.find((entry) => entry.key === key);
        if (next) onPick(next);
      }}
    >
      <Select.Trigger
        data-part="decision-picker"
        aria-label={count}
        onKeyDown={(event) => {
          // Closed-select typeahead would change the decision when pressing a space shortcut.
          if (event.key.length === 1 && event.key !== ' ') event.preventBaseUIHandler();
        }}
        className="flex min-h-8 max-w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 text-[0.8125rem] font-medium text-muted-foreground hover:bg-secondary hover:text-foreground data-popup-open:bg-secondary"
      >
        <Layers className="size-4 shrink-0" aria-hidden />
        <span>{count}</span>
        <ChevronDown className="size-3.5 shrink-0" aria-hidden />
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner align="end" sideOffset={6} alignItemWithTrigger={false} className="z-30">
          <Select.Popup aria-label="Décisions en attente" className="picker-list w-[26rem]">
            {entries.map((entry) => (
              <Select.Item
                key={entry.key}
                value={entry.key}
                className="flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 data-highlighted:bg-secondary"
              >
                <span className="min-w-0 flex-1 wrap-anywhere">
                  <span className="block text-xs text-muted-foreground">{entry.question.project}</span>
                  <Select.ItemText className="block text-sm/5">{questionLabel(entry.question.text)}</Select.ItemText>
                </span>
                <Select.ItemIndicator><Check className="size-4" aria-hidden /></Select.ItemIndicator>
              </Select.Item>
            ))}
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}
