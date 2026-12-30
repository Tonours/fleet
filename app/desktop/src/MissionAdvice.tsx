import { localStore } from './localKeys';
import { Reply } from './Markdown';
import { missionTitle } from './names';
import { unsent } from './board';
import { useEffect, useRef, useState } from 'react';
import { MessageCircle } from 'lucide-react';
import { Button, firstClick } from '#components/ui/button';
import { cachePrefix, exchange, operationId, type Advice } from './dialogue';
import type { Mission, Scope } from './desktop';

type Receipt = { id: string; previous?: string; attempt?: string; candidate?: string };
type Action = 'retry' | 'ask' | 'read' | 'approve';

export function MissionAdvice({ scope, mission, root }: { scope: Scope; mission: Mission; root: string }) {
  const key = cachePrefix(scope) + 'advice:' + root;
  const [notice, inform] = useState('');
  const paused = scope.board.paused;
  const starting = mission.members.some((m) => m.id === root && m.state === 'starting');
  const [missing, markMissing] = useState(false);
  const [declined, markDeclined] = useState(false);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  // Save the operation, attempt and fallback together across remounts.
  function readReceipt(): Receipt {
    try {
      const stored = JSON.parse(localStorage.getItem(key) ?? 'null');
      if (typeof stored?.id === 'string') {
        return {
          id: stored.id,
          candidate: typeof stored.candidate === 'string' ? stored.candidate : undefined,
          attempt:
            typeof stored.attempt === 'string'
              ? stored.attempt
              : stored.pending === true
                ? stored.id
                : undefined,
          previous: typeof stored.previous === 'string' ? stored.previous : undefined,
        };
      }
    } catch {
      // A new request must still be able to save its receipt before dispatch.
    }
    return { id: '' };
  }
  const [receipt, remember] = useState(readReceipt);
  const operation = receipt.id;
  const [result, show] = useState<Advice>();
  const [error, warn] = useState('');
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);

  async function run(action: Action) {
    if (sending.current || scope.disabled || (paused && action !== 'read')) return;
    if (starting && (action === 'ask' || action === 'retry')) return;
    // A previous visit may have received confirmation since this panel
    // restored an older proposal after a rejected retry.
    if (action !== 'read') {
      const current = readReceipt();
      const retryingRollback = action === 'retry' && current.id === receipt.previous && !current.attempt;
      if (
        current.id &&
        !retryingRollback &&
        (current.id !== operation || (action === 'retry' && receipt.attempt && !current.attempt))
      ) {
        remember(current);
        show(undefined);
        markMissing(false);
        markDeclined(false);
        warn('');
        inform('Un autre reçu est arrivé. Vérifie le conseil avant de poursuivre.');
        return;
      }
    }
    // A refused retry does not settle the original renewal. Check it
    // before showing or acting on the fallback proposal.
    if (receipt.candidate) {
      sending.current = true;
      setBusy(true);
      try {
        const candidate = receipt.candidate;
        const latest = await exchange(scope, 'operation', { epoch, operation: candidate });
        if (latest.turn) {
          if (latest.turn.operation !== candidate || latest.root !== root) throw new Error();
          const current = readReceipt();
          if (current.candidate === candidate && current.id === operation) {
            localStore.setItem(key, JSON.stringify({ id: candidate }));
          }
          remember(readReceipt());
          show(undefined);
          warn('');
          inform('Un autre reçu est arrivé. Vérifie le conseil avant de poursuivre.');
          return;
        }
        const current = readReceipt();
        if (current.id !== operation || current.candidate !== candidate) {
          remember(current);
          show(undefined);
          warn('');
          return;
        }
      } catch {
        warn('Vérification indisponible. Vérifie le reçu avant de poursuivre.');
        return;
      } finally {
        sending.current = false;
        setBusy(false);
      }
    }
    // Only the operation goes over the wire. A refusal belongs to one
    // attempt, but success settles every attempt of the same operation.
    const next: Receipt =
      action === 'ask'
        ? { id: receipt.candidate ?? operationId(), attempt: operationId(), previous: operation || undefined }
        : action === 'retry'
          ? { ...receipt, attempt: operationId() }
          : receipt;
    const { id, previous } = next;
    if (!id) return;
    const revision = result?.proposal?.revision;
    if (action === 'approve' && (!revision || !scope.board.desktop.approveAdvice)) return;
    if (action === 'ask' || action === 'retry') {
      try {
        localStore.setItem(key, JSON.stringify(next));
      } catch {
        warn('Impossible de conserver le reçu. Aucune demande envoyée.');
        return;
      }
      remember(next);
      show(undefined);
    }
    sending.current = true;
    setBusy(true);
    warn('');
    if (action !== 'read') inform('');
    markMissing(false);
    markDeclined(false);
    function keep(saved: string) {
      try {
        const current = readReceipt();
        const restored = current.id === (previous ?? '') && !current.attempt;
        const sameOperation = current.id === id;
        // A read already settled this operation. The same receipt can
        // now carry a later renewal, which this reply must leave intact.
        if (saved === id && sameOperation && !current.attempt) {
          remember(current);
          return;
        }
        const owns =
          saved === id ? sameOperation || restored : sameOperation && current.attempt === next.attempt;
        if (!owns) {
          inform('');
          remember(current);
          show(undefined);
          warn('Le reçu a changé. Vérifie le dernier conseil.');
          return;
        }
        const updated = {
          id: saved,
          candidate: (action === 'retry' || receipt.candidate === id) && saved === previous ? id : undefined,
        };
        remember(updated);
        if (saved) localStore.setItem(key, JSON.stringify(updated));
        else localStore.removeItem(key);
      } catch {
        inform('Impossible de mettre à jour le reçu sur ce poste.');
      }
    }
    const params = { epoch, operation: id };
    try {
      const reading = await (action === 'ask' || action === 'retry'
        ? exchange(scope, 'advice', { ...params, thread: root })
        : action === 'approve'
          ? exchange(scope, 'approve-advice', { ...params, revision: revision! })
          : exchange(scope, 'operation', params));
      if (!reading.turn) {
        warn('Demande introuvable pour le moment. Vérifie le reçu ou réessaie la même demande.');
        markMissing(true);
        return;
      }
      if (reading.turn.operation !== id || reading.root !== root) throw new Error();
      show(reading);
      if (next.attempt || previous) keep(id);
    } catch (reason) {
      const kept = unsent(reason);
      const refused = kept || reason === 'rejected';
      if (refused && (action === 'ask' || action === 'retry') && previous) {
        show(result?.turn?.operation === previous ? result : undefined);
        inform(kept ?? 'Nouvelle demande refusée. Conseil précédent conservé.');
        keep(previous);
      } else if (kept && action === 'approve') inform(kept);
      else if (kept && action !== 'ask') warn(kept);
      else if (reason === 'rejected' && action === 'retry') {
        warn('Nouvel essai refusé. Vérifie le reçu de la première demande.');
      } else if (reason === 'rejected' && action === 'approve') {
        markDeclined(true);
        warn('Approbation refusée. Vérifie le reçu ou demande un nouveau conseil.');
      } else if (refused) {
        warn(kept ?? 'La mission a changé ou Fleet est indisponible. Demande un nouveau conseil.');
        keep('');
      } else {
        warn('État inconnu. Vérifie le reçu avant de poursuivre.');
      }
    } finally {
      sending.current = false;
      setBusy(false);
    }
  }

  const pending = result?.turn?.state === 'pending';
  useEffect(() => {
    if (busy || error || !operation || scope.disabled || (result && !pending)) return;
    const handle = window.setTimeout(() => void run('read'), pending ? 1500 : 0);
    return () => window.clearTimeout(handle);
  }, [busy, error, operation, scope.disabled, result]);

  const targetName = (id: string) => missionTitle(mission.members.find((m) => m.id === id)?.slug ?? id);
  const proposal = result?.proposal;
  const action =
    operation && (error || pending || !result)
      ? 'read'
      : operation && proposal && !result?.deliveries && scope.board.desktop.approveAdvice
        ? 'approve'
        : 'ask';
  return (
    <section aria-label="Conseil de Fleet" className="mt-4 space-y-3">
      <div role="status">
        {result?.turn?.reply && (
          <>
            <h3 className="mt-6 flex items-center gap-2">
              <MessageCircle className="size-4" /> Réponse de Fleet
            </h3>
            <Reply body={result.turn.reply} />
          </>
        )}
        {proposal && (
          <>
            <p className="mt-2 text-foreground">{proposal.instruction}</p>
            <p>Effet attendu · {proposal.effect}</p>
            {!result?.deliveries ? (
              <p>Agents concernés · {proposal.targets.map(targetName).join(', ')}</p>
            ) : (
              proposal.targets.map((id) => (
                <p key={id}>
                  {targetName(id)}
                  {result?.deliveries &&
                    (result.deliveries[id] === 'queued' ? ' · En file' : ' · Indisponible')}
                </p>
              ))
            )}
          </>
        )}
        {result?.turn && ['failed', 'interrupted'].includes(result.turn.state) && (
          <p>Conseil interrompu. Aucune consigne envoyée.</p>
        )}
        {notice && <p>{notice}</p>}
        {error && <p>{error}</p>}
      </div>
      {paused && <p>Fleet en pause · Envoi suspendu.</p>}
      {starting && <p>Conseil disponible après le démarrage du responsable.</p>}
      <Button
        variant="default"
        disabled={
          busy || (starting && action === 'ask') || (pending && !error) || (paused && action !== 'read')
        }
        onClick={firstClick(() => void run(action))}
      >
        <MessageCircle className="size-4" />
        {busy || (pending && !error)
          ? 'Lecture en cours…'
          : action === 'read'
            ? 'Vérifier le reçu'
            : action === 'approve'
              ? 'Approuver la recommandation'
              : proposal && !result?.deliveries
                ? 'Demander un nouveau conseil'
                : 'Demander conseil à Fleet'}
      </Button>
      {(action === 'approve' || declined) && (
        <Button
          variant="ghost"
          disabled={busy || paused || starting}
          onClick={firstClick(() => void run('ask'))}
        >
          Demander un nouveau conseil
        </Button>
      )}
      {missing && (
        <Button
          variant="ghost"
          disabled={busy || paused || starting}
          onClick={firstClick(() => void run('retry'))}
        >
          Réessayer la même demande
        </Button>
      )}
    </section>
  );
}
