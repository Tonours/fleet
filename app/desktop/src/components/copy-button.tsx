import { Check, Copy } from 'lucide-react';
import { useEffect, useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';

/** Copy a text. It says so only once the system has taken it, and shows the text when it refuses. */
export function CopyButton({ value, label }: { value: string; label: string }) {
  const [result, report] = useState<{ value: string; ok: boolean }>();
  // A refresh can bring another text under the same button.
  const state = result?.value === value ? result.ok : undefined;
  useEffect(() => {
    if (!result?.ok) return;
    const timer = setTimeout(() => report(undefined), 4000);
    return () => clearTimeout(timer);
  }, [result]);
  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      report({ value, ok: true });
    } catch {
      report({ value, ok: false });
    }
  }
  return (
    <span data-part="copy" className="inline-flex max-w-full flex-wrap items-center gap-x-2 gap-y-1">
      <Button variant="outline" onClick={() => void copy()}>
        {state ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
        {label}
      </Button>
      <span aria-live="polite" className="min-w-0 text-xs">
        {state === true && 'Copié'}
        {state === false && (
          <StatusLabel tone="warning">
            Copie impossible. Sélectionne ce texte : <code className="select-all">{value}</code>
          </StatusLabel>
        )}
      </span>
    </span>
  );
}
