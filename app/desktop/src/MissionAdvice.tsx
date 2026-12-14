import { useEffect, useRef, useState } from 'react';
import { MessageCircle } from 'lucide-react';
import { Button, firstClick } from '#components/ui/button';
import { cachePrefix, exchange, operationId, type Advice } from './dialogue';
import type { Mission, Scope } from './desktop';

type Action = 'retry' | 'ask' | 'read' | 'approve';

export function MissionAdvice({ scope, mission, root }: { scope: Scope; mission: Mission; root: string }) {
  const key = cachePrefix(scope) + 'advice:' + root;
  const [notice, inform] = useState('');
  const paused = scope.board.paused;
  const starting = mission.members.some((m) => m.id === root && m.state === 'starting');
  const [missing, markMissing] = useState(false);
  const [declined, markDeclined] = useState(false);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  // Persist the two identifiers together. A renewal can be refused after
  // a timeout and remount, before the daemon has created the next turn.
  function readReceipt(): { id: string; previous?: string; pending?: boolean } {
    try {
      const stored = JSON.parse(localStorage.getItem(key) ?? 'null');
      if (typeof stored?.id === 'string') {
        return {
          id: stored.id,
          pending: stored.pending === true ? true : undefined,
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
    if (action === 'ask' || action === 'approve') {
      const current = readReceipt();
      if (current.id && current.id !== operation) {
        remember(current);
        show(undefined);
        markMissing(false);
        markDeclined(false);
        warn('');
        inform('Un autre reçu est arrivé. Vérifie le conseil avant de poursuivre.');
        return;
      }
    }
    const next =
      action === 'ask' ? { id: operationId(), pending: true, previous: operation || undefined } : receipt;
    const { id, previous } = next;
    if (!id) return;
    const revision = result?.proposal?.revision;
    if (action === 'approve' && (!revision || !scope.board.desktop.approveAdvice)) return;
    if (action === 'ask' || action === 'retry') {
      try {
        localStorage.setItem(key, JSON.stringify(next));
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
      remember({ id: saved });
      try {
        const stored = localStorage.getItem(key);
        const rolledBack = previous ? JSON.stringify({ id: previous }) : null;
        if (stored !== JSON.stringify(next) && !(saved === id && stored === rolledBack)) return;
        if (saved) localStorage.setItem(key, JSON.stringify({ id: saved }));
        else localStorage.removeItem(key);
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
      if (next.pending || previous || action === 'ask' || action === 'retry') keep(id);
    } catch (reason) {
      if (reason === 'rejected' && (action === 'ask' || action === 'retry') && previous) {
        show(result?.turn?.operation === previous ? result : undefined);
        inform('Nouvelle demande refusée. Conseil précédent conservé.');
        keep(previous);
      } else if (reason === 'rejected' && action === 'retry') {
        warn('Nouvel essai refusé. Vérifie le reçu de la première demande.');
      } else if (reason === 'rejected' && action === 'approve') {
        markDeclined(true);
        warn('Approbation refusée. Vérifie le reçu ou demande un nouveau conseil.');
      } else if (reason === 'rejected') {
        warn('La mission a changé ou Fleet est indisponible. Demande un nouveau conseil.');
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

  const targetName = (id: string) => mission.members.find((m) => m.id === id)?.slug ?? id;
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
            <p className="mt-1">{result.turn.reply}</p>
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
