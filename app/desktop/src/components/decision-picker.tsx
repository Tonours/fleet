import { Select } from '@base-ui/react/select';
import { Check, ChevronDown, Layers } from 'lucide-react';
import type { Question } from '../board';
import { questionLabel } from '../Titles';

export function questionKey(q: Question) {
  return q.id ? `id:${q.id}` : JSON.stringify([q.project, q.asker, q.createdAt, q.text]);
}

/** Navigation only. Picking a question never selects one of its answers. */
export function DecisionPicker({
  questions,
  current,
  onPick,
}: {
  questions: Question[];
  current: Question;
  onPick: (question: Question) => void;
}) {
  const count = `${questions.length} décisions en attente`;
  return (
    <Select.Root
      value={questionKey(current)}
      onValueChange={(key) => {
        const next = questions.find((q) => questionKey(q) === key);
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
            {questions.map((q) => (
              <Select.Item
                key={questionKey(q)}
                value={questionKey(q)}
                className="flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 data-highlighted:bg-secondary"
              >
                <span className="min-w-0 flex-1 wrap-anywhere">
                  <span className="block text-xs text-muted-foreground">{q.project}</span>
                  <Select.ItemText className="block text-sm/5">{questionLabel(q.text)}</Select.ItemText>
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
