import { useEffect, useRef, useState } from 'react';
import { MessageCircle } from 'lucide-react';
import { Button, firstClick } from '#components/ui/button';
import { cachePrefix, exchange, operationId, type Advice } from './dialogue';
import type { Mission, Scope } from './desktop';

type Action = 'ask' | 'read' | 'approve';

export function MissionAdvice({ scope, mission, root }: { scope: Scope; mission: Mission; root: string }) {
  const key = cachePrefix(scope) + 'advice:' + JSON.stringify([mission.id, root]);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const [operation, remember] = useState(() => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  });
  const [result, show] = useState<Advice>();
  const [error, warn] = useState('');
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);

  async function run(action: Action) {
    if (sending.current || scope.disabled) return;
    const id = action === 'ask' ? operationId() : operation;
    if (!id) return;
    const revision = result?.proposal?.revision;
    if (action === 'approve' && !revision) return;
    if (action === 'ask') {
      try {
        localStorage.setItem(key, id);
      } catch {
        warn('Impossible de conserver le reçu. Aucune demande envoyée.');
        return;
      }
      remember(id);
      show(undefined);
    }
    sending.current = true;
    setBusy(true);
    warn('');
    const params = { epoch, operation: id };
    try {
      const reading = await (action === 'ask'
        ? exchange(scope, 'advice', { ...params, mission: mission.id, thread: root })
        : action === 'approve'
          ? exchange(scope, 'approve-advice', { ...params, revision: revision! })
          : exchange(scope, 'operation', params));
      if (!reading.turn) {
        warn('Aucune demande enregistrée.');
        remember(null);
        if (localStorage.getItem(key) === id) localStorage.removeItem(key);
        return;
      }
      if (reading.turn.operation !== id || reading.mission !== mission.id) throw new Error();
      show(reading);
    } catch (reason) {
      if (reason === 'rejected') {
        warn('La mission a changé ou Fleet est indisponible. Demande un nouveau conseil.');
        remember(null);
        if (localStorage.getItem(key) === id) localStorage.removeItem(key);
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
      : operation && proposal && !result?.deliveries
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
        {error && <p>{error}</p>}
      </div>
      <Button
        variant="default"
        disabled={busy || (pending && !error)}
        onClick={firstClick(() => void run(action))}
      >
        <MessageCircle className="size-4" />
        {busy || (pending && !error)
          ? 'Lecture en cours…'
          : action === 'read'
            ? 'Vérifier le reçu'
            : action === 'approve'
              ? 'Approuver la recommandation'
              : 'Demander conseil à Fleet'}
      </Button>
    </section>
  );
}
