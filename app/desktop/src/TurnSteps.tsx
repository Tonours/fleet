import { Brain, Check, CircleAlert, Loader2 } from 'lucide-react';
import { Disclosure } from '#components/disclosure';
import { cn } from '#lib/utils';
import type { LiveStep } from './dialogue';

function Sign({ kind, status }: Pick<LiveStep, 'kind' | 'status'>) {
  if (status === 'running') return <Loader2 aria-hidden className="size-3.5 text-foreground motion-safe:animate-spin" />;
  if (status === 'error') return <CircleAlert aria-hidden className="size-3.5 text-destructive" />;
  return kind === 'thinking' ? <Brain aria-hidden className="size-3.5" /> : <Check aria-hidden className="size-3.5" />;
}

/** One line per step, its sign under the mark of the Chief. The whole command unfolds from its line. */
function Step({ step }: { step: LiveStep }) {
  const { kind, status, detail } = step;
  const thinks = kind === 'thinking';
  const line = (
    <>
      <span className="flex h-5 w-5 shrink-0 items-center justify-center">
        <Sign kind={kind} status={status} />
      </span>
      <span
        className={cn(
          'min-w-0 truncate',
          !thinks && 'font-mono',
          (status === 'running' || status === 'error') && 'text-foreground',
        )}
      >
        {thinks && status === 'running' ? 'Réflexion en cours…' : step.title}
      </span>
    </>
  );
  const row = 'flex items-center gap-2 py-1 text-sm/5 text-muted-foreground';
  const said = 'm-0 mb-1 ml-7 max-h-40 overflow-y-auto text-sm/5 whitespace-pre-wrap wrap-anywhere text-muted-foreground';
  const data = { 'data-step-kind': kind, 'data-step-status': status };
  if (thinks || !detail)
    return (
      <div {...data}>
        <div className={row}>{line}</div>
        {detail && <p className={said}>{detail}</p>}
      </div>
    );
  return (
    <details {...data}>
      <summary className={cn(row, 'cursor-pointer list-none rounded-sm hover:text-foreground [&::-webkit-details-marker]:hidden')}>
        {line}
      </summary>
      <p className={cn(said, 'font-mono')}>{detail}</p>
    </details>
  );
}

/** What the Chief thinks and runs: a quiet list while it works, one line once it has answered. */
export function TurnSteps({ steps, active }: { steps: LiveStep[]; active: boolean }) {
  if (!steps.length) return null;
  const rows = (
    <div data-part="turn-steps">
      {steps.map((step) => (
        <Step key={step.id} step={step} />
      ))}
    </div>
  );
  if (active) return <div className="mb-3">{rows}</div>;
  const tools = steps.filter((s) => s.kind === 'tool').length;
  const thoughts = steps.filter((s) => s.kind === 'thinking').length;
  const parts = [
    thoughts > 0 && `${thoughts} réflexion${thoughts > 1 ? 's' : ''}`,
    tools > 0 && `${tools} action${tools > 1 ? 's' : ''}`,
  ].filter(Boolean);
  return (
    <div className="mb-1">
      <Disclosure
        className="border-0 py-0 text-xs text-muted-foreground"
        summary={<span className="text-muted-foreground">{`Étapes · ${parts.join(' · ') || `${steps.length}`}`}</span>}
      >
        {rows}
      </Disclosure>
    </div>
  );
}
