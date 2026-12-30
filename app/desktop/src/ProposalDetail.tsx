import { useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { dateLabel } from './board';
import { argumentsOf, effectOf, pieces, reasons, type Proposal, type RejectReason, type Verdict } from './proposals';

const block = 'm-0 rounded-md bg-secondary px-3 py-2 text-sm/5 whitespace-pre-wrap wrap-anywhere';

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

/** What the agent asks for, whole, then the two answers under it: they come after what they answer. */
export function ProposalDetail({
  proposal,
  at,
  busy,
  decide,
}: {
  proposal: Proposal;
  at: number;
  busy: boolean;
  decide: (verdict: Verdict) => void;
}) {
  const [reason, setReason] = useState<RejectReason | ''>('');
  const [note, setNote] = useState('');
  // The daemon counts characters, where `maxLength` counts UTF-16 units.
  const long = [...note.trim()].length > 1000;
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
          trigger={<Button variant="default" aria-disabled={busy}>Approuver…</Button>}
          title="Approuver cette proposition ?"
          action="Approuver"
          variant="default"
          disabled={busy}
          confirm={() => decide({ act: 'approve' })}
        >
          <p className="m-0 text-muted-foreground">{effectOf(proposal.tool)}</p>
        </AlertDialog>
        <AlertDialog
          trigger={
            <Button variant="outline" aria-disabled={busy}>
              Refuser…
            </Button>
          }
          title="Refuser cette proposition ?"
          action="Refuser"
          disabled={busy || !reason || long}
          confirm={() => reason && decide({ act: 'reject', reason, ...(note.trim() && { note: note.trim() }) })}
        >
          <p className="m-0 text-muted-foreground">Fleet n’exécute rien et garde ta raison.</p>
          <label className="mt-3 grid gap-1 text-sm/5">
            Raison
            <NativeSelect value={reason} onChange={(e) => setReason(e.currentTarget.value as RejectReason | '')}>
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
              aria-invalid={long}
              value={note}
              onChange={(e) => setNote(e.currentTarget.value)}
            />
          </label>
          <p role="status" className="m-0 mt-1 text-xs/5 text-destructive empty:hidden">
            {long && 'La précision dépasse 1 000 caractères.'}
          </p>
        </AlertDialog>
        {busy && <StatusLabel tone="muted" className="self-center text-sm/5">Envoi…</StatusLabel>}
      </div>
    </section>
  );
}
