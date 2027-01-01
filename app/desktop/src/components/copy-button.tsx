import { Check, Copy } from 'lucide-react';
import { useEffect, useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';

/** Copy a text. It says so only once the system has taken it, and shows the text when it refuses. `inPlace`, it says so itself, as wide. */
export function CopyButton({ value, label, compact = false, inPlace = false, className }: { value: string; label: string; compact?: boolean; inPlace?: boolean; className?: string }) {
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
    <span data-part="copy" className={cn('inline-flex max-w-full flex-wrap items-center gap-x-2 gap-y-1', className)}>
      <Button
        variant={compact ? 'ghost' : 'outline'}
        size={compact ? 'icon' : 'default'}
        aria-label={compact ? label : undefined}
        title={compact ? label : undefined}
        onClick={() => void copy()}
      >
        {state ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
        {!compact && (
          <span className="grid *:col-start-1 *:row-start-1">
            <span className={inPlace && state ? 'invisible' : undefined}>{label}</span>
            {inPlace && state && <span>Copié</span>}
          </span>
        )}
      </Button>
      <span aria-live="polite" className={inPlace && state ? 'sr-only' : 'min-w-0 text-xs'}>
        {state === true && 'Copié'}
        {state === false && (
          <StatusLabel tone="warning">
            Copie impossible. Sélectionne ce texte : <code className="select-all whitespace-pre-wrap wrap-anywhere">{value}</code>
          </StatusLabel>
        )}
      </span>
    </span>
  );
}
