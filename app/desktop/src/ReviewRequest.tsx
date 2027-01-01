import { shortRevision } from './Revision';
import { localStore } from './localKeys';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { CopyButton } from '#components/copy-button';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, type Wait } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { Back } from './back';
import { dateLabel, unsent } from './board';
import { exchange, operationId } from './dialogue';
import type { Scope } from './desktop';
import { Unkept } from './draft';
import { visibility, type Pull, type ResultView } from './proofs';
import { ActivityLog, Followup, type Activity, type ReviewWatch } from './Followup';
import { mark, requestKeys } from './requests';
import { read } from './useProofReceipts';
import { Leaving, underway, until, useBehind, WaitingLine } from './waiting-line';
import { inOne, limited } from './writing';

/** A row of buttons. */
export const actions = 'my-3 flex flex-wrap items-center gap-2';
/** A text shown exactly as it will be, or was, read elsewhere. */
export const shown =
  'my-2 rounded-md bg-secondary p-3 text-xs whitespace-pre-wrap wrap-anywhere text-foreground';
const field = 'mt-3 block';

type Choice = { key: string; id: string };
type Destination = Choice & {
  kind: string;
  name: string;
  private: boolean;
  shared: boolean;
  team: string;
  workspace: string;
};
export type Invitation = {
  head: string;
  visibility: string;
  audience: Destination;
  message: string;
  scope: string;
  scopeVersion: number;
  passed: number;
  failed: number;
  blocked: number;
  untested: number;
  outstanding: number;
  missing: number;
};
export type Entry = {
  earlierChoice?: { request: string; question: string; preview: string; text: string };
  watch?: ReviewWatch;
  activity?: Activity[];
  id: number;
  operation: string;
  proposal: Invitation;
  state: string;
  confirmed: number;
  dispatched?: number;
  channel?: string;
  ts?: string;
  revoked?: number;
  reason?: string;
};
type Reply = {
  reference?: string;
  activity?: Activity[];
  state: string;
  routes?: Choice[];
  history?: Entry[];
  more?: boolean;
  proposal?: Invitation;
  preview?: string;
  request?: Entry | null;
};
type Command = {
  action: string;
  operation?: string;
  target?: string;
  ts?: string;
  before?: number;
  route?: string;
  text?: string;
  head?: string;
  seen?: string;
  preview?: string;
};
export type ReviewAPI = { review: [Pull & Command & { epoch: string }, Reply] };
type Draft = { text: string; route: string; edit: string };
type Pending = { operation: string; edit: string };
type Prepared = { seen?: string; proposal: Invitation; preview: string };

/** What goes on when nothing is sent. */
const goesOn: Record<string, string> = {
  detail: 'Fleet relit les demandes.',
  operation: 'Fleet relit son reçu.',
  check: 'Fleet cherche le message dans Slack.',
  inspect: 'Fleet relit la PR.',
  preview: 'Fleet prépare la demande.',
};
const verifyRetirement =
  'Retrait à vérifier. Actualise la demande et consulte « Activité du suivi » avant de continuer.';

function status(s: string) {
  const states: Record<string, string> = {
    retired: 'Question retirée sans réponse. Fleet vérifiera les autres conditions au prochain passage.',
    inspected: 'Retour traité manuellement. Fleet vérifiera la PR au prochain passage.',
    absent: 'Aucun reçu pour le moment. Relis la demande avant une nouvelle confirmation.',
    reserved: 'Demande en préparation. Consulte son état avant de continuer.',
    unknown: 'Envoi à vérifier. Fleet ne renverra pas le message.',
    uncertain: 'Délai dépassé. Consulte le reçu avant de continuer.',
    delivered: 'Message livré dans Slack. La réponse du destinataire reste distincte.',
    refused: 'Envoi refusé par Slack. Relis la demande avant de réessayer.',
    cancelled: 'Envoi annulé avant la publication du message.',
    interrupted: 'La préparation a été interrompue.',
    deadline: 'Le délai restant était trop court pour envoyer le message.',
    withdrawn: 'Le suivi a été retiré avant l’envoi.',
    active: 'Une demande existe déjà. Consulte son état.',
    changed:
      'La PR, les vérifications ou la destination ont changé. Recharge le résultat et relis la demande.',
    paused: 'Envoi suspendu pour cette mission.',
    invalid:
      'Utilise une seule ligne sans mention, lien, barre oblique ni barre inversée. Écris « avant et après ».',
    evidence: 'Publie d’abord les vérifications à jour dans la PR.',
    mediaUnavailable: 'Impossible de vérifier les captures partagées.',
    draft: 'La PR est encore en brouillon ou son état est inconnu.',
    closed: 'Cette PR est fermée.',
    destination: 'Destination Slack indisponible ou différente. Vérifie le destinataire.',
    unconfigured: 'Slack n’est pas configuré.',
    ambiguous: 'Plusieurs missions sont liées à cette PR.',
    unlinked: 'Aucune mission liée à cette PR.',
    unavailable: 'Vérification indisponible. Réessaie plus tard.',
  };
  return states[s] ?? 'Lecture impossible. Actualise la demande.';
}

function receiptStatus(row: Entry) {
  return row.state === 'cancelled' && row.reason
    ? status(row.state) + ' ' + status(row.reason)
    : status(row.state);
}

/** The audience in words. Its identifiers stay in the details. */
function recipient(a: Destination) {
  return a.kind === 'dm' ? a.name : '#' + a.name;
}

function Summary({ p }: { p: Invitation }) {
  const a = p.audience;
  return (
    <>
      <h3>
        {a.kind === 'dm'
          ? 'Message privé à ' + a.name
          : '#' + a.name + (a.private ? ' · privé' : ' · public') + (a.shared ? ' · partagé' : '')}
      </h3>
      <small>
        {a.workspace} · {visibility(p.visibility)}
      </small>
      <pre className={shown}>{p.message}</pre>
      <p>
        {p.passed} réussi{p.passed > 1 ? 's' : ''} · {p.failed} en échec · {p.blocked} bloqué
        {p.blocked > 1 ? 's' : ''} · {p.untested} à vérifier · {p.outstanding >= 13 ? '12+' : p.outstanding} à
        rejouer · {p.missing} {p.missing > 1 ? 'paires de captures absentes' : 'paire de captures absente'}
      </p>
      <Disclosure summary="Détails techniques" className="border-0 text-sm">
        <p>
          Slack · {a.team} · {a.id}
        </p>
        <p>Révision {p.head}</p>
      </Disclosure>
    </>
  );
}

const isWaiting = (row?: Entry) => row?.state === 'unknown' || row?.state === 'reserved';
/** A source gives a person only by its key. */
const choice = (x: Choice) =>
  x.key === 'channel' ? 'Canal de la mission' : x.key.slice(3) + ' · message privé';
const isActive = (row?: Entry) => isWaiting(row) || (row?.state === 'delivered' && !row.revoked);

/**
 * What the last reading of the result allows: a new request, only the form that
 * was already open, or nothing but existing requests. Undefined while it loads.
 */
export type Offer = 'new' | 'frozen' | 'none' | undefined;

export function ReviewRequest({
  scope,
  pr,
  offer,
  result,
  disabled,
  open,
  show,
  main,
  published,
}: {
  scope: Scope;
  pr: Pull;
  offer: Offer;
  /** The result, only while its last reading is current. */
  result?: ResultView;
  disabled: boolean;
  open: boolean;
  show: (open: boolean) => void;
  /** Asking is the next thing to do on this result. */
  main: boolean;
  /** The checks of this revision are in the pull request. */
  published: boolean;
}) {
  const { draft: draftKey, pending: receiptKey, known: knownKey } = requestKeys(scope, pr);
  const [draft, setDraft] = useState<Draft>(() => {
    const saved = read<Draft>(draftKey);
    if (typeof saved?.text === 'string' && typeof saved.route === 'string' && typeof saved.edit === 'string')
      return saved as Draft;
    return {
      text: 'Peux-tu relire cette PR ? Les vérifications sont dans la description.',
      route: '',
      edit: operationId(),
    };
  });
  const [pending, remember] = useState<Pending | undefined>(() => read<Pending>(receiptKey));
  /** What was confirmed is on its way: the button that asked for it waits in its place. */
  const [sending, send] = useState(false);
  const [known, recall] = useState(() => !!read(knownKey));
  const [unread, doubt] = useState(false);
  const [busy, wait] = useState(false),
    [quota, warn] = useState(false);
  /** What is awaited, and the row of buttons that asked for it, if one did. */
  const [sent, say] = useState<{ by: string; wait?: Wait }>({ by: '' });
  const line = (row: string) => <WaitingLine wait={sent.by === row ? sent.wait : undefined} />;
  const [rows, history] = useState<Entry[]>([]),
    [more, page] = useState(false);
  const [examined, examine] = useState<string>();
  const [inspection, inspect] = useState<{ target: string; preview: string; url: string }>();
  const [routes, choices] = useState<Choice[]>([]);
  const [notice, setNotice] = useState({ text: '', failed: false });
  const notify = (text: string, failed = false) => setNotice({ text, failed });
  const { text: told, failed } = useBehind(notice);
  const [ts, at] = useState('');
  const running = useRef(false);
  const retry = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      show(false);
    };
  }, []);
  // Without proofs the dialog is only about this request, so it stays unfolded.
  const { proofs } = scope.board.desktop;
  const unfolded = open || !proofs;
  const current = useRef({ unfolded, disabled: scope.disabled });
  current.current = { unfolded, disabled: scope.disabled };
  useEffect(() => {
    if (!unfolded) {
      retry.current = false;
      return;
    }
    // Nothing can be read while disconnected: that is not an empty history.
    if (scope.disabled) doubt(true);
    else if (running.current) retry.current = true;
    else void run({ action: 'detail' }, '');
  }, [unfolded, scope.disabled]);
  const away = offer === 'frozen' || offer === 'none';
  useEffect(() => {
    if (away && !unfolded) void lookup();
  }, [away, scope.disabled]);
  const [prepared, preview] = useState<Prepared>();
  const reading = useRef(0);
  useLayoutEffect(() => {
    // Drop both the confirmation and any preview still in flight, keeping the draft.
    reading.current++;
    if (away || scope.disabled || !unfolded) preview(undefined);
  }, [away, scope.disabled, unfolded, result?.head]);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    // The button of a confirmed action is gone: the keyboard stays in this view.
    if (!busy && document.activeElement === document.body) panel.current?.focus({ preventScroll: true });
  }, [busy]);
  const outcome = useRef<HTMLParagraphElement>(null);
  /** What came of a press shows, from wherever in the request it was made. */
  useLayoutEffect(() => {
    if (told && !busy) outcome.current?.scrollIntoView({ block: 'nearest' });
  }, [told, busy]);
  // An open form survives an outage until it is folded.
  const kept = useRef(false);
  if (offer === 'new') kept.current = unfolded;
  else if (offer === 'none' || !unfolded) kept.current = false;
  function follow(row: Entry) {
    if (!row.watch) return null;
    const earlier = row.earlierChoice;
    return (
      <>
        <Followup
          inside
          watch={row.watch}
          at={scope.board.at}
          inspected={inspection?.target === row.operation}
        />
        {row === last &&
          active &&
          earlier &&
          (examined === earlier.preview ? (
            <div>
              <p>Question d’une demande précédente</p>
              <blockquote className="my-2 border-l-2 border-border bg-secondary px-3 py-2 text-sm whitespace-pre-wrap">
                {earlier.text}
              </blockquote>
              <p>
                L’intervenant a échoué et ne peut plus recevoir de réponse. Retire cette question seulement si
                elle est devenue inutile. Le suivi pourra reprendre sans transmettre de réponse.
              </p>
              <Disclosure summary="Détails techniques" className="border-0 text-sm">
                <p>
                  Question {earlier.question} · Demande {earlier.request}
                </p>
              </Disclosure>
              <div className={actions}>
                <Button variant="ghost" disabled={blocked} onClick={() => examine(undefined)}>
                  Annuler le retrait
                </Button>
                <AlertDialog
                  trigger={
                    <Button variant="outline" disabled={blocked}>
                      Retirer cette question
                    </Button>
                  }
                  title="Retirer cette question sans y répondre ?"
                  action="Confirmer le retrait de la question"
                  disabled={blocked}
                  during="Retrait…"
                  wait={sent.wait}
                  problem={notice.text}
                  confirm={() => run({ action: 'retire', target: row.operation, preview: earlier.preview })}
                >
                  <p>
                    Elle disparaît définitivement et l’intervenant ne reçoit aucune réponse. Fleet reprendra
                    le suivi avec {recipient(row.proposal.audience)} au prochain passage.
                  </p>
                </AlertDialog>
                {line('retire')}
              </div>
            </div>
          ) : (
            <Button variant="outline" disabled={blocked} onClick={() => examine(earlier.preview)}>
              Examiner la question précédente
            </Button>
          ))}
        {row === last &&
          active &&
          row.watch.phase === 'inspect' &&
          row.watch.detail?.startsWith('https://github.com/') &&
          (inspection?.target === row.operation ? (
            <div>
              <p>
                Lis ce retour sur GitHub et traite-le si nécessaire. Fleet ne répondra pas à cette version.
                Les autres contrôles restent obligatoires.
              </p>
              <p>{inspection.url}</p>
              <div className={actions}>
                <CopyButton value={inspection.url} label="Copier le lien du retour" />
                <Button variant="ghost" disabled={blocked} onClick={() => inspect(undefined)}>
                  Plus tard
                </Button>
                <Button
                  variant={lead}
                  disabled={blocked}
                  onClick={() =>
                    run({ action: 'inspect', target: row.operation, preview: inspection.preview })
                  }
                >
                  J’ai traité ce retour
                </Button>
                {line('inspect')}
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="outline"
                disabled={blocked}
                during="Lecture…"
                onClick={() => run({ action: 'inspect', target: row.operation })}
              >
                Examiner le retour
              </Button>
              {line('inspect')}
            </div>
          ))}
        {!!row.activity?.length && (
          <ActivityLog
            at={scope.board.at}
            key={row.operation + row.activity[0].id}
            items={row.activity}
            audience={row.proposal.audience.name}
            older={async (before) => {
              const r = await call({ action: 'activity', target: row.operation, before });
              if (!r.activity) throw Error('activity');
              return r.activity;
            }}
          />
        )}
      </>
    );
  }
  const last = rows[0];
  const active = isActive(last);
  const blocked = busy || scope.disabled;
  // Without a current result no action leads.
  const lead = result ? 'default' : 'outline';
  const changed = prepared && (result?.head !== prepared.proposal.head || result?.seen !== prepared.seen);
  const chosen = routes.find((x) => x.key === draft.route);
  const audience = prepared?.proposal.audience;
  const reassigned = audience && (!chosen || chosen.id !== audience.id || chosen.key !== audience.key);
  const unsendable = disabled || blocked || !!changed || !!reassigned || !result;
  const newHead = prepared && result && result.head !== prepared.proposal.head;
  const confirmed = sending && !!prepared;
  useLayoutEffect(() => {
    if (!reassigned && !newHead) return;
    preview(undefined);
    notify(status(reassigned ? 'destination' : 'changed'));
  }, [reassigned, newHead]);
  const text = inOne(draft.text);
  const limit = limited(text, { bytes: 1200 });
  const body = { head: result?.head, seen: result?.seen, route: draft.route, text };
  function change(update: Partial<Draft>) {
    const next = { ...draft, ...update, edit: operationId() };
    /** What is being prepared has the words from before. */
    reading.current++;
    setDraft(next);
    preview(undefined);
    notify('');
    try {
      localStore.setItem(draftKey, JSON.stringify(next));
      warn(false);
    } catch {
      warn(true);
    }
  }
  function call(cmd: Command, by?: string) {
    const reach = (cmd: Command) => exchange(scope, 'review', { ...pr, epoch: scope.board.desktop.feed.cursor.epoch, ...cmd });
    const { action, operation } = cmd;
    return until(reach(cmd), {
      says: goesOn[action],
      told: (wait) => by !== undefined && say({ by, wait }),
      ...((action === 'confirm' || action === 'revoke') && {
        /** The key of a withdrawal finds the request that it ends. */
        async receipt() {
          const found = await reach({ action: 'operation', operation });
          if (found.state === 'absent') return undefined;
          if (!found.request) throw 'timeout';
          return action === 'confirm' && isWaiting(found.request) ? underway : found;
        },
      }),
    });
  }
  function record(active: boolean) {
    const saved = mark(knownKey, active ? pr : undefined);
    recall(active);
    return saved;
  }
  function settle(claim: Pending, outcome: string, revoked?: number) {
    if (outcome === 'delivered' && read<Draft>(draftKey)?.edit === claim.edit)
      localStore.removeItem(draftKey);
    // Keep the receipt until something else can lead back to an active request.
    if ((outcome === 'unknown' || (outcome === 'delivered' && !revoked)) && !record(true)) return;
    if (read<Pending>(receiptKey)?.operation === claim.operation) localStore.removeItem(receiptKey);
    remember(undefined);
  }
  async function refresh(by: string, before?: number) {
    let r: Reply;
    try {
      r = await call({ action: 'detail', before }, by);
      if (r.state !== 'ok') throw Error('detail');
    } catch (error) {
      if (alive.current) doubt(true);
      throw error;
    }
    if (!alive.current) return;
    doubt(false);
    if (!before) {
      choices(r.routes ?? []);
      record(isActive(r.history?.[0]));
    }
    history((old) => [...(before ? old : []), ...(r.history ?? [])]);
    page(!!r.more);
    return r.history;
  }
  function finish() {
    running.current = false;
    wait(false);
    if (alive.current && retry.current && current.current.unfolded && !current.current.disabled) {
      retry.current = false;
      void run({ action: 'detail' }, '');
    }
  }
  /** Look for existing requests without unfolding the panel. */
  async function lookup(by = '') {
    if (running.current || scope.disabled) return;
    running.current = true;
    wait(true);
    try {
      await refresh(by);
    } catch {
      // `refresh` has recorded that the history is unknown.
    } finally {
      finish();
    }
  }
  /** `false` when it was not done, for sure. */
  async function run(cmd: Command, by = cmd.action) {
    if (running.current || scope.disabled || (cmd.action === 'confirm' && unsendable)) return false;
    if (
      cmd.action === 'check' &&
      cmd.ts &&
      (!/^\d{1,12}\.\d{6}$/.test(cmd.ts) || Number(cmd.ts.split('.')[0]) < 1)
    ) {
      notify('Indique les secondes et six décimales, par exemple 1234567890.123456.');
      return;
    }
    running.current = true;
    wait(true);
    notify('');
    const started = reading.current;
    let outstanding = pending;
    let inspected: typeof inspection;
    let settled = '';
    let refused = false;
    try {
      if (cmd.action === 'detail') {
        await refresh(by, cmd.before);
        if (!alive.current) return;
        if (!cmd.before && pending) cmd = { action: 'operation', operation: pending.operation };
        else return;
      }
      if (cmd.action === 'confirm') {
        const claim = { operation: operationId(), edit: draft.edit };
        try {
          localStore.setItem(receiptKey, JSON.stringify(claim));
        } catch {
          notify('Impossible de conserver le reçu. Aucun envoi.', true);
          return false;
        }
        remember(claim);
        send(true);
        outstanding = claim;
        cmd.operation = claim.operation;
      }
      const r = await call(cmd, by);
      if (!alive.current) return;
      if (r.state === 'inspection' && r.preview && r.reference && cmd.target) {
        inspected = { target: cmd.target, preview: r.preview, url: r.reference };
        return;
      }
      if (cmd.action === 'preview' && ['prepared', 'invalid'].includes(r.state) && started !== reading.current) return;
      if (r.state === 'prepared' && r.proposal && r.preview) {
        preview({ proposal: r.proposal, preview: r.preview, seen: cmd.seen });
        return;
      }
      preview(undefined);
      settled = r.request?.revoked
        ? 'Suivi retiré. ' + status(r.state)
        : r.request
          ? receiptStatus(r.request)
          : status(r.state);
      if (cmd.action === 'retire') {
        if (r.state === 'uncertain') settled = verifyRetirement;
        if (r.state === 'changed') settled = 'Cette question ne peut plus être retirée. Vérifie le suivi.';
      }
      notify(settled, r.state === 'refused');
      if (r.request) {
        const row = r.request;
        history((old) => [row, ...old.filter((x) => x.id !== row.id)].sort((a, b) => b.id - a.id));
      }
      if (
        outstanding &&
        (cmd.operation === outstanding.operation || r.request?.operation === outstanding.operation) &&
        !['uncertain', 'reserved'].includes(r.state)
      ) {
        settle(outstanding, r.state, r.request?.revoked);
        outstanding = undefined;
      }
      if (cmd.action !== 'preview' || r.state === 'active') {
        /** The row that asked can have left with what was done: the head of the request then says what is read again. */
        const updated = await refresh(['confirm', 'revoke', 'detail'].includes(by) || r.state === 'delivered' ? '' : by);
        // A timeout can race a durable receipt. Hand recovery over to
        // the stored request only after the history has been read.
        const row = updated?.find((x) => x.operation === outstanding?.operation);
        if (outstanding && row && row.state !== 'reserved') {
          settle(outstanding, row.state, row.revoked);
          notify(receiptStatus(row));
        }
      }
    } catch (error) {
      if (!alive.current) return;
      const kept = unsent(error);
      refused = !settled && (!!kept || error === 'rejected');
      if (settled) notify(settled + ' Actualisation impossible.');
      else if (kept) {
        if (outstanding && cmd.action === 'confirm') settle(outstanding, 'rejected');
        notify(kept, true);
      } else if (error === 'rejected')
        notify('Demande refusée. Vérifie les informations et actualise la demande.', true);
      else if (cmd.action === 'retire') notify(verifyRetirement);
      else if (cmd.action === 'operation') notify('Lecture du reçu impossible. Réessaie de le consulter.');
      else if (outstanding && cmd.action === 'confirm')
        notify('Réponse perdue. Consulte le reçu avant de continuer.');
      else notify(status('unavailable'));
    } finally {
      /** Until now, the one of them that asked has waited in its place. */
      inspect(inspected);
      if (!refused) examine(undefined);
      send(false);
      finish();
    }
    return !refused;
  }
  const button = (
    <Button variant={main ? 'default' : 'outline'} disabled={busy} onClick={() => show(true)}>
      {pending
        ? 'Retrouver ma demande de review'
        : offer === 'new'
          ? 'Demander une review'
          : 'Consulter la demande existante'}
    </Button>
  );
  if (!unfolded) {
    const reachable = offer === 'new' || pending || known || rows.length > 0;
    const doubtful = away && unread;
    if (!reachable && !doubtful) return null;
    return (
      <div className={actions}>
        {reachable && button}
        {offer === 'new' && !published && !pending && !known && <small className="text-sm/5">Tu peux préparer la demande. Pour l’envoyer, publie d’abord les vérifications à jour dans la PR.</small>}
        {doubtful && (
          <>
            <StatusLabel tone="warning" role="status">
              Demandes existantes non vérifiées
            </StatusLabel>
            <Button variant="outline" disabled={blocked} during="Vérification…" onClick={() => lookup('lookup')}>
              Vérifier les demandes
            </Button>
            {line('lookup')}
          </>
        )}
      </div>
    );
  }
  return (
    <section ref={panel} tabIndex={-1} aria-label="Première demande de review" className="outline-none">
      <p ref={outcome} role="status" className="text-foreground empty:m-0">
        {busy && !sent.by ? <Leaving wait={sent.wait}>Vérification en cours…</Leaving> : active && told === status(last.state) ? '' : failed ? (
          <StatusLabel tone="destructive">{told}</StatusLabel>
        ) : told}
      </p>
      <div className={actions}>
        <Button variant="ghost" disabled={blocked} during="Lecture…" onClick={() => run({ action: 'detail' })}>
          Actualiser la demande
        </Button>
        {pending && !confirmed && (
          <Button
            variant="outline"
            disabled={blocked}
            during="Lecture…"
            onClick={() => run({ action: 'operation', operation: pending.operation }, 'detail')}
          >
            Consulter le reçu
          </Button>
        )}
        {line('detail')}
      </div>
      {last && active && (
        <>
          <strong>{status(last.state)}</strong>
          {follow(last)}
          {last.state === 'unknown' && (
            <>
              <label className={field}>
                Horodatage Slack du message, si tu le connais
                <Input
                  className="mt-2"
                  value={ts}
                  placeholder="1234567890.123456"
                  onChange={(e) => at(e.target.value)}
                />
              </label>
              <div data-part="sends" className={actions + ' [--inset:min(1rem,5vw)]'}>
                <Button
                  variant="outline"
                  disabled={blocked}
                  during="Vérification…"
                  onClick={() => run({ action: 'check', target: last.operation, ts: ts.trim() || undefined })}
                >
                  Vérifier dans Slack
                </Button>
                {line('check')}
              </div>
            </>
          )}
          {last.state === 'reserved' && (
            <small className="block">Actualise la demande pour consulter la livraison.</small>
          )}
          <p>
            {last.revoked
              ? 'Suivi retiré'
              : last.state === 'delivered'
                ? last.proposal.scope
                : 'Le suivi attend une preuve de livraison.'}
          </p>
          {!last.revoked && (
            <div className={actions}>
              <AlertDialog
                trigger={
                  <Button variant="outline" disabled={blocked}>
                    Retirer le suivi
                  </Button>
                }
                title={`Arrêter le suivi de la demande à ${recipient(last.proposal.audience)} ?`}
                action="Confirmer le retrait"
                disabled={blocked}
                during="Retrait…"
                wait={sent.wait}
                problem={notice.text}
                confirm={() => run({ action: 'revoke', operation: operationId(), target: last.operation })}
              >
                <p>
                  Le suivi s’arrête définitivement. Fleet ne relancera plus cette audience et ne traitera plus
                  ses retours. Un message déjà parti peut encore arriver.
                </p>
              </AlertDialog>
              {line('revoke')}
            </div>
          )}
          <section className="mt-3 border-t border-border pt-4">
            <Summary p={last.proposal} />
          </section>
        </>
      )}
      {away &&
        !busy &&
        !rows.length &&
        !pending &&
        (unread ? (
          <StatusLabel as="p" tone="warning">
            Demandes existantes non vérifiées
          </StatusLabel>
        ) : (
          <p>Aucune demande enregistrée pour cette PR.</p>
        ))}
      {!active &&
        (!pending || confirmed) &&
        (offer === 'new' || kept.current) &&
        (!routes.length ? (
          <p>Aucune destination Slack configurée ou disponible.</p>
        ) : prepared ? (
          <>
            {!busy && <Back close={() => preview(undefined)} />}
            <Summary p={prepared.proposal} />
            <p>Vérifie que cette audience a accès au dépôt et peut voir ces informations.</p>
            <h3>
              {prepared.proposal.scopeVersion === 2
                ? 'Suivi autorisé après livraison'
                : 'Portée de la demande'}
            </h3>
            <p>{prepared.proposal.scope}</p>
            {changed && (
              <StatusLabel as="p" tone="warning">
                {status('changed')}
              </StatusLabel>
            )}
            <div className={actions}>
              <Button variant="outline" disabled={busy} onClick={() => preview(undefined)}>
                Modifier la demande
              </Button>
              <AlertDialog
                variant="default"
                trigger={
                  <Button variant="default" disabled={unsendable}>
                    Confirmer l’envoi dans Slack
                  </Button>
                }
                title={`Envoyer la demande à ${recipient(prepared.proposal.audience)} ?`}
                action="Envoyer la demande"
                disabled={unsendable}
                during="Envoi…"
                wait={sent.wait}
                problem={notice.text}
                confirm={() => run({ action: 'confirm', ...body, preview: prepared.preview })}
              >
                <p>
                  Le message part dans Slack ({prepared.proposal.audience.workspace}) et ne peut plus être
                  rappelé. {prepared.proposal.scopeVersion === 2 && 'Sa livraison autorise le suivi décrit.'}
                </p>
              </AlertDialog>
              {line('confirm')}
            </div>
          </>
        ) : (
          <>
            <label className={field}>
              Destinataire Slack
              <NativeSelect
                className="mt-2"
                disabled={busy || away}
                value={chosen?.key ?? ''}
                onChange={(e) => change({ route: e.target.value })}
              >
                <option value="">Choisir un collègue ou un canal</option>
                {routes.map((x) => (
                  <option value={x.key} key={x.key}>
                    {choice(x)}
                  </option>
                ))}
              </NativeSelect>
            </label>
            {chosen && (
              <Disclosure summary="Détails techniques" className="border-0 text-sm">
                <p>Slack · {chosen.id}</p>
              </Disclosure>
            )}
            <label className={field}>
              Message de review
              <Textarea
                className="mt-2 [--rows:14] phone:[--rows:9]"
                rows={2}
                limit={limit}
                disabled={away}
                value={draft.text}
                onChange={(e) => change({ text: e.target.value })}
              />
            </label>
            <small className="mt-1 block text-xs/5">
              Sans barre oblique ni barre inversée. Écris par exemple « avant et après ». Évite les mentions
              et les liens. Fleet ajoute les deux liens GitHub, et envoie le tout sur une ligne.
            </small>
            {quota && <Unkept className="mt-3" />}
            <div data-part="sends" className={actions + ' [--inset:min(1rem,5vw)]'}>
              <Button
                variant={lead}
                disabled={disabled || blocked || !result || !chosen || !text || !!limit.past}
                during="Préparation…"
                onClick={() => run({ action: 'preview', ...body })}
              >
                Relire la demande
              </Button>
              {line('preview')}
            </div>
          </>
        ))}
      {rows.length > 0 && (
        <Disclosure summary="Historique des demandes">
          {rows.map((x) => (
            <Disclosure
              key={x.operation}
              summary={
                <>
                  {dateLabel(x.confirmed, scope.board.at)} · {x.proposal.audience.name} ·{' '}
                  {shortRevision(x.proposal.head, [result?.head, ...rows.map(row => row.proposal.head)])} · {x.revoked ? 'Suivi retiré · ' : ''}
                  {receiptStatus(x)}
                </>
              }
            >
              <Summary p={x.proposal} />
              <small>
                {x.channel} {x.ts} · {x.operation}
              </small>
              <p>{x.proposal.scope}</p>
              {(!active || x.id !== last?.id) && follow(x)}
            </Disclosure>
          ))}
          {more && (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="outline"
                disabled={blocked}
                during="Lecture…"
                onClick={() => run({ action: 'detail', before: rows.at(-1)?.id }, 'older')}
              >
                Demandes plus anciennes
              </Button>
              {line('older')}
            </div>
          )}
        </Disclosure>
      )}
    </section>
  );
}
