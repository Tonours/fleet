import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, type Wait } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { dateLabel } from './board';
import type { Scope } from './desktop';
import { cachePrefix, composing } from './dialogue';
import { draftAt, Unkept } from './draft';
import { moving } from './motion';
import { argumentsOf, effectOf, pieces, reasons, type Proposal, type RejectReason, type Verdict } from './proposals';
import { useSingleKeys } from './singleKeys';
import { WaitingLine } from './waiting-line';
import { limited } from './writing';

/** A text as it is, its lines and blanks kept. */
export const block = 'm-0 rounded-md bg-secondary px-3 py-2 text-sm/5 whitespace-pre-wrap wrap-anywhere';

/** The text as it is, with a name in place of each character that would not show. */
export function Exactly({ text }: { text: string }) {
  return pieces(text).map((piece, i) =>
    piece.named ? (
      <span key={i} data-part="invisible" className="mx-0.5 rounded-sm border border-warning px-1 text-xs text-warning">
        {piece.text}
      </span>
    ) : (
      piece.text
    ),
  );
}

/** Why the owner refuses a proposal, until they have. */
export const refusing = (scope: Scope, id: string) =>
  draftAt<{ reason: RejectReason | ''; note: string }>(`${cachePrefix(scope)}proposal:${id}:draft`);

/** What the agent asks for, whole, then the two answers under it: they come after what they answer. */
export function ProposalDetail({
  scope,
  proposal,
  at,
  busy,
  wait,
  problem,
  decide,
}: {
  scope: Scope;
  proposal: Proposal;
  at: number;
  busy: boolean;
  /** What the verdict waits for, and why it was not taken. */
  wait?: Wait;
  problem?: string;
  decide: (verdict: Verdict) => unknown;
}) {
  const draft = refusing(scope, proposal.id);
  const { reason, note } = draft.use() ?? { reason: '', note: '' };
  const limit = limited(note.trim(), { characters: 1000 });
  const when = (value: string) => dateLabel(Date.parse(value), new Date(at).toISOString());
  const passed = argumentsOf(proposal.args);
  const group = useId();
  const [choice, choose] = useState<Verdict['act']>();
  const trigger = useRef<HTMLButtonElement>(null);
  const keys = useSingleKeys();
  const refusingNow = choice === 'reject';
  const action = refusingNow ? 'Refuser' : 'Approuver';
  const blocked = refusingNow && (!reason || !!limit.past);
  const effect = effectOf(proposal.tool);
  const unsaved = refusingNow && draft.refused();
  const response = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const row = response.current;
    if (!row || !choice) return;
    if (unsaved) row.querySelector('[role=alert]')?.scrollIntoView({ block: 'nearest' });
    else row.scrollIntoView({ block: 'nearest', behavior: row.closest('[data-pointer-focus]') && moving() ? 'smooth' : 'instant' });
  }, [choice, unsaved]);

  function key(e: KeyboardEvent<HTMLElement>) {
    if (busy || e.defaultPrevented || e.repeat || composing(e.nativeEvent) || e.altKey || e.ctrlKey || e.metaKey) return;
    if (!(e.target instanceof HTMLElement) || !e.target.matches('h2, input[type=radio]')) return;
    if ((e.key === '1' || e.key === '2') && (keys || e.target.matches('input'))) {
      const radio = e.currentTarget.querySelectorAll<HTMLInputElement>('input[type=radio]')[Number(e.key) - 1];
      e.preventDefault();
      radio.focus();
      radio.click();
    } else if (e.key === 'Enter' && !e.shiftKey && e.target.matches(':checked')) {
      e.preventDefault();
      trigger.current?.click();
    }
  }

  return (
    <section aria-label="Proposition" className="grid min-w-0 gap-4 [--inset:1rem]" onKeyDown={key}>
      <div>
        <div className="fact flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <strong className="font-medium text-foreground"><Exactly text={proposal.agent} /></strong>
          <span><Exactly text={proposal.project ?? 'Projet non précisé'} /></span>
          <span>Demandée {when(proposal.createdAt)}, expire {when(proposal.expiresAt)}</span>
        </div>
        <h2 tabIndex={-1} data-part="exact" className="m-0 mt-1.5 text-2xl font-semibold text-foreground tracking-[-0.02em] text-balance">
          Autoriser l’action <Exactly text={proposal.tool} /> ?
        </h2>
      </div>
      <div className="grid gap-1 text-sm/5">
        <h3 className="m-0 text-sm/5 font-normal text-muted-foreground">Ce que dit l’agent, sans vérification</h3>
        <p className="m-0 whitespace-pre-wrap wrap-anywhere">
          <Exactly text={proposal.summary} />
        </p>
      </div>
      <div className="grid gap-2">
        <h3 className="m-0 text-sm/5 font-medium">Ce que Fleet fera</h3>
        <p className="m-0 text-sm/5"><Exactly text={effect} /></p>
        <dl className="m-0 grid gap-2" data-part="arguments">
          {passed.map(({ name, text, note }, i) => (
            <div key={i} className="grid min-w-0 gap-x-4 gap-y-1 @min-[30rem]:grid-cols-[8rem_minmax(0,1fr)]">
              <dt className="flex flex-wrap items-baseline gap-x-2 text-sm/5 text-muted-foreground">
                {name !== undefined && (
                  <code className="min-w-0 whitespace-pre-wrap text-foreground wrap-anywhere">
                    <Exactly text={name} />
                  </code>
                )}
                {note && <span className="text-xs/5 italic">{note}</span>}
              </dt>
              <dd className="m-0">
                <pre className={block}>
                  <Exactly text={text} />
                </pre>
              </dd>
            </div>
          ))}
        </dl>
        {!passed.length && <p className="m-0 text-sm/5">Aucun argument.</p>}
      </div>
      {proposal.preconditions.length > 0 && (
        <div className="grid gap-2">
          <h3 className="m-0 text-sm/5 font-medium">Vérifié juste avant d’agir</h3>
          {proposal.preconditions.map((condition, i) => (
            <pre key={i} className={block}>
              <Exactly text={JSON.stringify(condition, null, 2)} />
            </pre>
          ))}
        </div>
      )}
      <div role="radiogroup" aria-label="Ta réponse" className="grid gap-2">
        {([
          ['approve', 'Approuver', 'Fleet pourra exécuter cette action une fois.'],
          ['reject', 'Refuser', 'Fleet n’exécute rien et garde ta raison.'],
        ] as const).map(([value, name, says]) => (
          <label key={value} className="choice-row flex cursor-pointer has-focus-visible:-outline-offset-2 items-start gap-3 px-3 py-3 text-sm/5">
            <input
              type="radio"
              name={group}
              value={value}
              checked={choice === value}
              disabled={busy}
              onChange={() => choose(value)}
              className="m-0 size-5 shrink-0 cursor-pointer appearance-none rounded-full border-[1.5px] border-input checked:border-[6px] checked:border-primary"
            />
            <span>
              <strong className="block font-medium text-foreground">{name}</strong>
              <span className="text-muted-foreground">{says}</span>
            </span>
          </label>
        ))}
      </div>
      {refusingNow && (
        <div ref={response} className="grid gap-3 text-sm/5 scroll-mb-16">
          <label className="grid gap-1">
            Raison
            <NativeSelect disabled={busy} value={reason} onChange={(e) => draft.set({ reason: e.currentTarget.value as RejectReason, note })}>
              <option value="" disabled>Choisis une raison</option>
              {Object.entries(reasons).map(([key, label]) => (
                <option key={key} value={key}>{label}</option>
              ))}
            </NativeSelect>
          </label>
          <label className="grid gap-1">
            Précision, facultative
            <Textarea
              rows={2}
              disabled={busy}
              limit={limit}
              value={note}
              onChange={(e) => draft.set({ reason, note: e.currentTarget.value })}
            />
          </label>
          {unsaved && <Unkept />}
        </div>
      )}
      <div data-part="sends" className="flex flex-wrap items-center gap-3 py-2 phone:*:w-full">
        {!choice ? (
          <Button variant="outline" disabled>Choisis une réponse</Button>
        ) : (
          <AlertDialog
            trigger={<Button ref={trigger} variant="default" disabled={busy || blocked}>{action}…</Button>}
            title={action + ' cette proposition ?'}
            action={action}
            variant={refusingNow ? 'destructive' : 'default'}
            disabled={busy || blocked}
            during="Envoi…"
            wait={wait}
            problem={problem}
            confirm={() => refusingNow
              ? reason && decide({ act: 'reject', reason, ...(note.trim() && { note: note.trim() }) })
              : decide({ act: 'approve' })}
          >
            {refusingNow ? (
              <>
                <p className="m-0">Fleet n’exécute rien et garde ta raison : {reason && reasons[reason]}.</p>
                {note.trim() && <p className="mt-2 mb-0 whitespace-pre-wrap">{note.trim()}</p>}
              </>
            ) : <p className="m-0 text-muted-foreground"><Exactly text={effect} /></p>}
          </AlertDialog>
        )}
        {!choice && keys && <span className="text-sm text-muted-foreground phone:hidden">Touche 1 ou 2, puis Entrée.</span>}
        <WaitingLine wait={wait} problem={problem} />
      </div>
    </section>
  );
}
