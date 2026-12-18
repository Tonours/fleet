import { Brain, Check, CircleAlert, Loader2, Terminal } from 'lucide-react';
import { Disclosure } from '#components/disclosure';
import { cn } from '#lib/utils';
import type { LiveStep } from './dialogue';

/** T3 Code–style live thinking & tool execution steps timeline. */
export function TurnSteps({ steps, active }: { steps: LiveStep[]; active: boolean }) {
  if (!steps.length) return null;
  const rows = (
    <div data-part="turn-steps" className="space-y-1.5 py-1">
      {steps.map((step) => {
        const isThinking = step.kind === 'thinking';
        const isRunning = step.status === 'running';
        const isError = step.status === 'error';
        return (
          <div
            key={step.id}
            data-step-kind={step.kind}
            data-step-status={step.status}
            className="rounded-lg border border-border/80 bg-surface-subtle/60 px-3 py-2 text-xs"
          >
            <div className="flex items-center gap-2 text-muted-foreground">
              {isRunning ? (
                <Loader2 aria-hidden className="size-3.5 shrink-0 motion-safe:animate-spin text-foreground" />
              ) : isError ? (
                <CircleAlert aria-hidden className="size-3.5 shrink-0 text-destructive" />
              ) : isThinking ? (
                <Brain aria-hidden className="size-3.5 shrink-0" />
              ) : (
                <Check aria-hidden className="size-3.5 shrink-0 text-success" />
              )}
              {!isThinking && !isRunning && <Terminal aria-hidden className="size-3 shrink-0 opacity-70" />}
              <span
                className={cn(
                  'min-w-0 truncate',
                  isThinking ? 'font-medium text-foreground' : 'font-mono text-[0.75rem] text-foreground',
                )}
              >
                {isThinking && isRunning ? 'Réflexion en cours…' : step.title}
              </span>
            </div>
            {step.detail && (
              <p
                className={cn(
                  'mt-1.5 mb-0 max-h-40 overflow-y-auto whitespace-pre-wrap wrap-anywhere text-[0.75rem]/5 text-muted-foreground',
                  !isThinking && 'font-mono text-[0.6875rem]/4',
                )}
              >
                {step.detail}
              </p>
            )}
          </div>
        );
      })}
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
    <div className="mb-2.5">
      <Disclosure
        className="border-0 py-0 text-xs text-muted-foreground"
        summary={`Étapes · ${parts.join(' · ') || `${steps.length}`}`}
      >
        {rows}
      </Disclosure>
    </div>
  );
}
