import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, type Wait } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { dateLabel } from './board';
import type { Scope } from './desktop';
import { cachePrefix } from './dialogue';
import { draftAt, Unkept } from './draft';
import { argumentsOf, effectOf, pieces, reasons, type Proposal, type RejectReason, type Verdict } from './proposals';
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
  const facts = [
    ['Action', proposal.tool],
    ['Agent', proposal.agent],
    ['Projet', proposal.project ?? 'Aucun'],
    ['Demandée', when(proposal.createdAt)],
    ['Expire', when(proposal.expiresAt)],
  ];
  return (
    <section aria-label="Proposition" className="grid gap-4">
      <h2 tabIndex={-1} data-part="exact" className="m-0 text-base/6 font-semibold">
        Proposition
      </h2>
      <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2 text-sm/5">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-muted-foreground">{name}</dt>
            <dd className="m-0 wrap-anywhere">
              <Exactly text={value} />
            </dd>
          </div>
        ))}
      </dl>
      <div className="grid gap-1 text-sm/5">
        <h3 className="m-0 text-sm/5 font-medium">Ce que dit l’agent, sans vérification</h3>
        <p className="m-0 whitespace-pre-wrap wrap-anywhere">
          <Exactly text={proposal.summary} />
        </p>
      </div>
      <div className="grid gap-2">
        <h3 className="m-0 text-sm/5 font-medium">Ce que Fleet recevra</h3>
        <dl className="m-0 grid gap-2" data-part="arguments">
          {passed.map(({ name, text, note }, i) => (
            <div key={i} className="grid gap-1">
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
      <div className="flex flex-wrap gap-2 border-t border-border pt-4">
        <AlertDialog
          trigger={<Button variant="default" disabled={busy}>Approuver…</Button>}
          title="Approuver cette proposition ?"
          action="Approuver"
          variant="default"
          disabled={busy}
          during="Envoi…"
          wait={wait}
          problem={problem}
          confirm={() => decide({ act: 'approve' })}
        >
          <p className="m-0 text-muted-foreground">{effectOf(proposal.tool)}</p>
        </AlertDialog>
        <AlertDialog
          trigger={
            <Button variant="outline" disabled={busy}>
              Refuser…
            </Button>
          }
          title="Refuser cette proposition ?"
          action="Refuser"
          disabled={busy || !reason || !!limit.past}
          during="Envoi…"
          wait={wait}
          problem={problem}
          confirm={() => reason && decide({ act: 'reject', reason, ...(note.trim() && { note: note.trim() }) })}
        >
          <p className="m-0 text-muted-foreground">Fleet n’exécute rien et garde ta raison.</p>
          <label className="mt-3 grid gap-1 text-sm/5">
            Raison
            <NativeSelect value={reason} onChange={(e) => draft.set({ reason: e.currentTarget.value as RejectReason, note })}>
              <option value="" disabled>
                Choisis une raison
              </option>
              {Object.entries(reasons).map(([key, label]) => (
                <option key={key} value={key}>
                  {label}
                </option>
              ))}
            </NativeSelect>
          </label>
          <label className="mt-3 grid gap-1 text-sm/5">
            Précision, facultative
            <Textarea
              rows={3}
              limit={limit}
              value={note}
              onChange={(e) => draft.set({ reason, note: e.currentTarget.value })}
            />
          </label>
          {draft.refused() && <Unkept className="mt-3" />}
        </AlertDialog>
        <WaitingLine wait={wait} problem={problem} />
      </div>
    </section>
  );
}
