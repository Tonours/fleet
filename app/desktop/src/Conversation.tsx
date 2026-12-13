import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import {
  cachePrefix,
  clearDrafts,
  exchange,
  operationId,
  type Change,
  type Message,
  type Page,
  type Subject,
  type Watch,
} from './dialogue';
import { dateLabel } from './board';
import type { Scope } from './desktop';

import { Followup } from './Followup';
type Props = {
  inspect?: import('./proofs').ReviewResult;
  consult?: import('./proofs').ReviewResult;
  clearDecisions: () => void;
  scope: Scope;
  subject?: Subject;
  /** Sending is the main action of the space while the missions panel stays closed. */
  main: boolean;
  open: (topic?: Subject) => void;
  /** The palette led here: show a pending message without checking it, until a person asks. */
  deferred: boolean;
  settle: () => void;
};

function WatchLine({
  item,
  at,
  stop,
  busy,
  quiet,
}: {
  item: Watch;
  at: string;
  quiet: boolean;
  stop: () => void;
  busy: boolean;
}) {
  const broken = item.state === 'missing' || item.state === 'failed';
  return (
    <article>
      <div className="subject">
        <h3>{item.label}</h3>
        <Button variant="outline" disabled={busy} onClick={stop}>
          Arrêter le suivi
        </Button>
      </div>
      <StatusLabel as="p" tone={broken ? 'warning' : undefined}>
        {broken
          ? 'Suivi à vérifier'
          : item.state === 'complete'
            ? 'Mission terminée'
            : 'Je vérifie la fin de la mission et je la signale ici.'}
      </StatusLabel>
      <p>
        Dernière vérification <time>{dateLabel(item.checked, at)}</time>
        {broken && (
          <>
            {' '}
            · Dernier succès <time>{dateLabel(item.success, at)}</time>
          </>
        )}
      </p>
      {item.deadline != null && (
        <p>
          Échéance <time>{dateLabel(item.deadline, at)}</time> · {item.source} · {item.action}
        </p>
      )}
      {item.deadline != null &&
        item.state === 'active' &&
        !item.alert &&
        (item.checked > item.deadline || Date.parse(at) > item.deadline ? (
          <p>Échéance dépassée</p>
        ) : (
          !quiet && <p>Alerte inactive · Active le silence coordonné dans « Avec Fleet ».</p>
        ))}
      {item.alert && <p>{item.alert === 'sent' ? 'Alerte transmise' : 'Envoi de l’alerte à vérifier'}</p>}
    </article>
  );
}

function Tracking({
  inspect,
  consult,
  page,
  at,
  disabled,
  change,
}: {
  inspect?: Props['inspect'];
  consult?: Props['consult'];
  page: Page;
  at: string;
  disabled: boolean;
  change: (c: Change) => void;
}) {
  const [dated, setDated] = useState(false);
  const global = page.id === 'global';
  const watches = page.watches.filter((w) => global || w.conversation === page.id);
  function start(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const data = new FormData(e.currentTarget);
    if (!page.root) return;
    change({
      kind: 'start',
      conversation: page.id,
      thread: page.root,
      deadline: dated ? Date.parse(String(data.get('deadline'))) : null,
      source: dated ? String(data.get('source')).trim() : null,
      action: dated ? String(data.get('action')).trim() : null,
    });
  }
  if (!global && !page.root && !watches.length) return null;
  const doubtful =
    watches.some((w) => w.state === 'missing' || w.state === 'failed') ||
    (global && page.reviews?.some((w) => ['unavailable', 'stalled', 'unknown'].includes(w.phase)));
  return (
    <Disclosure
      data-part="tracking"
      className="tracking"
      summary={
        <>
          {global
            ? 'Ce que je suis pour toi'
            : watches.length
              ? 'Suivi de la mission'
              : 'Suivre cette mission'}
          {doubtful && (
            <>
              {' '}
              <StatusLabel tone="warning">· Suivi à vérifier</StatusLabel>
            </>
          )}
        </>
      }
    >
      {watches.map((item) => (
        <WatchLine
          key={item.conversation}
          item={item}
          at={at}
          quiet={page.quiet}
          stop={() => change({ kind: 'stop', conversation: item.conversation })}
          busy={disabled}
        />
      ))}
      {global && (
        <>
          {page.reviews?.map((w) => (
            <Followup key={w.request} watch={w} at={at} inspect={inspect} consult={consult} />
          ))}
          {!watches.length && !page.reviews?.length && <p>Aucun suivi en cours.</p>}
          <label>
            <input
              type="checkbox"
              checked={page.quiet}
              disabled={disabled}
              onChange={() => change({ kind: 'policy', quiet: !page.quiet })}
            />{' '}
            Silence coordonné avec Herdr et Slack
          </label>
          <p>
            Active-le après mise à jour du mod Herdr. Les alertes d’exploitation restent actives. En le
            désactivant, tu peux recevoir les demandes encore ouvertes.
          </p>
        </>
      )}
      {!global && !watches.length && (
        <form onSubmit={start}>
          <p>
            Je vérifie la fin de cette mission. Tu retrouveras le résultat dans « Ce que je suis pour toi ».
          </p>
          <label>
            <input type="checkbox" checked={dated} onChange={(e) => setDated(e.target.checked)} /> Ajouter une
            échéance
          </label>
          {dated && (
            <>
              <label>
                Échéance locale
                <Input className="mt-1" name="deadline" type="datetime-local" required />
              </label>
              <label>
                Source de l’échéance
                <Input
                  className="mt-1"
                  name="source"
                  placeholder="Ticket ou décision produit"
                  required
                  maxLength={100}
                />
              </label>
              <label>
                Action utile en cas de blocage
                <Input className="mt-1" name="action" required maxLength={100} />
              </label>
              <p>
                {page.quiet
                  ? 'Une seule alerte si cette mission est bloquée dans la dernière heure.'
                  : 'Active le silence coordonné dans Avec Fleet pour recevoir l’alerte de risque.'}
              </p>
            </>
          )}
          <Button type="submit" variant="outline" disabled={disabled}>
            Activer le suivi
          </Button>
        </form>
      )}
    </Disclosure>
  );
}

export function Conversation({
  inspect,
  consult,
  scope,
  subject,
  main,
  open,
  clearDecisions,
  deferred,
  settle,
}: Props) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const prefix = cachePrefix(scope);
  const [page, setPage] = useState<Page & { loadedBefore?: number }>();
  const id = useRef<string | undefined>(subject?.saved ?? (!subject ? 'global' : undefined));
  const [offset, setOffset] = useState(0);
  const [before, setBefore] = useState<number[]>([]);
  const [revision, reload] = useState(0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [draft, setDraft] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const [feedback, setFeedback] = useState('');
  const [notRecorded, setNotRecorded] = useState(false);
  const transcript = useRef<HTMLDivElement>(null);
  const [storageIssue, setStorageIssue] = useState(false);
  const alive = useRef(true);
  const sequence = useRef(0);
  const loading = useRef(false);
  const paused = scope.board.paused;
  const disabled = scope.disabled || paused || busy;
  const last = page?.turns.at(-1);
  // Reveal the latest response on entry and after sending. Never move a reader browsing older turns.
  const follow = useRef(true);
  useEffect(() => {
    const el = transcript.current;
    if (el && follow.current && !before.length) el.scrollTop = el.scrollHeight;
  }, [last?.seq, last?.state, before]);
  useEffect(
    () => () => {
      alive.current = false;
    },
    [],
  );
  function issue(reason: unknown) {
    if (reason === 'refused') return;
    setError(
      reason === 'rejected'
        ? 'Demande refusée ou état modifié. Vérifie les informations avant de réessayer.'
        : 'Lecture à vérifier. Les données affichées peuvent être anciennes.',
    );
  }
  function save(value: string) {
    setDraft(value);
    try {
      if (value) localStorage.setItem(prefix + id.current + ':draft', value);
      else localStorage.removeItem(prefix + id.current + ':draft');
      setStorageIssue(false);
    } catch {
      setStorageIssue(true);
    }
  }

  useEffect(() => {
    if (scope.disabled || busy || (!id.current && paused)) return;
    const n = ++sequence.current;
    const active = () => alive.current && sequence.current === n;
    async function load() {
      const data = await exchange(scope, 'conversation', {
        epoch,
        conversation: id.current,
        open:
          !id.current && subject
            ? { key: subject.id, thread: subject.thread, root: subject.root }
            : undefined,
        before: before.at(-1),
        offset,
      });
      if (!active()) return;
      if (id.current && data.id !== id.current) throw 'invalid';
      id.current = data.id;
      const key = prefix + data.id;
      setPage({ ...data, loadedBefore: before.at(-1) });
      setError('');
      let pending: string | null;
      try {
        if (!page) setDraft(localStorage.getItem(key + ':draft') ?? '');
        pending = localStorage.getItem(key + ':pending');
      } catch {
        setStorageIssue(true);
        return;
      }
      // A late rejection can clear the receipt after this view has reopened.
      if (!pending) {
        setUncertain(false);
        setNotRecorded(false);
        return;
      }
      setUncertain(true);
      if (deferred) return;
      const request = JSON.parse(pending) as Message;
      const { turn } = await exchange(scope, 'operation', { epoch, operation: request.operation });
      if (!active()) return;
      if (!turn) {
        setNotRecorded(true);
        return;
      }
      if (
        turn.operation !== request.operation ||
        turn.conversation !== data.id ||
        turn.message !== request.message ||
        turn.previous !== request.previous
      )
        throw 'invalid';
      if (localStorage.getItem(key + ':pending') !== pending) return;
      localStorage.removeItem(key + ':pending');
      if (localStorage.getItem(key + ':draft') === request.message) save('');
      setUncertain(false);
    }
    loading.current = true;
    load()
      .catch((reason) => {
        if (active()) issue(reason);
      })
      .finally(() => {
        if (active()) loading.current = false;
      });
    return () => {
      loading.current = false;
      sequence.current++;
    };
  }, [revision, offset, before, scope.disabled, busy, paused, deferred]);

  // A slow operation lookup must finish even when snapshots arrive faster.
  useEffect(() => {
    if (!loading.current && !scope.disabled && !busy) reload((n) => n + 1);
  }, [scope.board.at]);

  async function send() {
    if (
      !page ||
      disabled ||
      uncertain ||
      !draft.trim() ||
      !page.available ||
      before.length ||
      page.loadedBefore !== undefined ||
      page.turns.at(-1)?.state === 'pending'
    )
      return;
    if (new TextEncoder().encode(draft).length > 8192) {
      setFeedback('Message trop long. Limite de 8 Kio.');
      return;
    }
    setFeedback('');
    setNotRecorded(false);
    follow.current = true;
    const message: Message = {
      epoch,
      operation: operationId(),
      conversation: page.id,
      message: draft,
      previous: page.turns.at(-1)?.seq ?? 0,
    };
    const key = prefix + page.id;
    try {
      localStorage.setItem(key + ':pending', JSON.stringify(message));
    } catch {
      setStorageIssue(true);
      return;
    }
    sequence.current++;
    setBusy(true);
    try {
      const { turn } = await exchange(scope, 'message', message);
      if (
        !turn ||
        turn.operation !== message.operation ||
        turn.conversation !== page.id ||
        turn.message !== message.message ||
        turn.previous !== message.previous
      )
        throw 'invalid';
      if (!alive.current) return;
      if (localStorage.getItem(key + ':pending') === JSON.stringify(message)) {
        localStorage.removeItem(key + ':pending');
        if (localStorage.getItem(key + ':draft') === message.message) save('');
        else setDraft(localStorage.getItem(key + ':draft') ?? '');
      }
    } catch (reason) {
      if (reason === 'rejected' || reason === 'refused') {
        if (localStorage.getItem(key + ':pending') === JSON.stringify(message))
          localStorage.removeItem(key + ':pending');
        if (alive.current && reason === 'rejected')
          setFeedback('Envoi refusé. Vérifie la dernière réponse avant de réessayer.');
      } else if (alive.current) setUncertain(true);
    } finally {
      if (alive.current) setBusy(false);
    }
  }
  async function change(input: Change) {
    if (disabled) return;
    setFeedback('');
    sequence.current++;
    setBusy(true);
    try {
      const data = await exchange(scope, 'watch', { epoch, change: input });
      if (alive.current) setPage((p) => p && { ...p, ...data });
    } catch (reason) {
      if (!alive.current || reason === 'refused') return;
      setFeedback(
        reason === 'rejected'
          ? 'Suivi refusé. Vérifie la mission et l’échéance.'
          : 'Modification à vérifier. Relis le suivi avant de réessayer.',
      );
    } finally {
      if (alive.current) setBusy(false);
    }
  }
  function history(id: string, label: string) {
    open({ id, label, saved: id });
  }

  const paging = page?.loadedBefore !== before.at(-1);
  const waiting = page?.turns.at(-1)?.state === 'pending';
  return (
    <div className="conversation">
      {error && (
        <StatusLabel as="p" tone="warning" role="alert">
          {error}{' '}
          <Button variant="outline" onClick={() => reload((v) => v + 1)}>
            Recharger
          </Button>
        </StatusLabel>
      )}
      {storageIssue && (
        <StatusLabel as="p" tone="warning" role="alert">
          Stockage local indisponible. Le brouillon ne sera pas conservé.
        </StatusLabel>
      )}
      {!page && !error && (
        <p>{disabled ? 'Dialogue indisponible pour le moment.' : 'Lecture de la conversation…'}</p>
      )}
      {page && (
        <>
          {subject && (
            <Button variant="link" className="mr-3 px-0" onClick={() => open()}>
              Conversation générale
            </Button>
          )}
          {page.parent && (
            <Button
              variant="link"
              className="mr-3 px-0"
              onClick={() => history(page.parent!, 'Conversation du coordinateur')}
            >
              Conversation du coordinateur
            </Button>
          )}
          <Tracking
            inspect={inspect}
            consult={consult}
            page={page}
            at={scope.board.at}
            disabled={disabled}
            change={change}
          />
          {page.more && (
            <Button
              variant="link"
              className="px-0"
              aria-disabled={paging}
              onClick={() => {
                if (!paging) setBefore((v) => [...v, page.turns[0].seq]);
              }}
            >
              Messages précédents
            </Button>
          )}
          {feedback && (
            <StatusLabel as="p" tone="warning" role="alert">
              {feedback}
            </StatusLabel>
          )}
          <div
            data-part="transcript"
            className="transcript"
            ref={transcript}
            onScroll={(e) => {
              const el = e.currentTarget;
              follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 16;
            }}
            aria-live="polite"
          >
            {page.turns.map((t) => (
              <article key={t.operation} data-part="message">
                <h3>
                  Toi <time>{dateLabel(t.sent, scope.board.at)}</time>
                </h3>
                <p>{t.message}</p>
                <h3>Fleet {t.finished && <time>{dateLabel(t.finished, scope.board.at)}</time>}</h3>
                <p>
                  {t.state === 'pending'
                    ? 'Je regarde…'
                    : t.state === 'answered'
                      ? t.reply
                      : t.state === 'interrupted'
                        ? 'Réponse interrompue au redémarrage.'
                        : 'Fleet n’a pas pu répondre.'}
                </p>
              </article>
            ))}
          </div>
          {before.length > 0 ? (
            <Button variant="outline" onClick={() => setBefore((v) => v.slice(0, -1))}>
              Messages suivants
            </Button>
          ) : paging ? null : (
            <>
              <form
                className="composer"
                onSubmit={(e) => {
                  e.preventDefault();
                  void send();
                }}
              >
                <textarea
                  aria-label="Message à Fleet"
                  aria-keyshortcuts="Control+Enter Meta+Enter"
                  placeholder={subject ? 'Parler de cette mission…' : 'Écrire à Fleet…'}
                  rows={3}
                  readOnly={busy || uncertain}
                  value={draft}
                  onChange={(e) => save(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.nativeEvent.isComposing) {
                      e.preventDefault();
                      void send();
                    }
                  }}
                />
                <div className="actions">
                  <small>
                    {page.available
                      ? 'Conseil uniquement · Aucun travail lancé'
                      : 'Dialogue indisponible · Configure un profil Claude ou Pi pour le coordinateur.'}
                  </small>
                  <Kbd aria-hidden>Ctrl/⌘ Entrée</Kbd>
                  <Button
                    type="submit"
                    variant={main ? 'default' : 'outline'}
                    disabled={disabled || uncertain || waiting || !page.available || !draft.trim()}
                  >
                    Envoyer
                  </Button>
                </div>
              </form>
              {uncertain && (
                <StatusLabel as="p" tone="warning" role="alert">
                  Envoi à vérifier. Aucun renvoi automatique.{' '}
                  <Button
                    variant="outline"
                    onClick={() => {
                      settle();
                      reload((v) => v + 1);
                    }}
                  >
                    Vérifier l’envoi
                  </Button>{' '}
                  <Button
                    variant="outline"
                    disabled={disabled || !notRecorded}
                    onClick={() => {
                      localStorage.removeItem(prefix + page.id + ':pending');
                      setUncertain(false);
                    }}
                  >
                    Reprendre le brouillon
                  </Button>
                </StatusLabel>
              )}
            </>
          )}
          {!subject && (
            <>
              <Disclosure summary="Historique des missions">
                {!page.index.length && <p>Aucune conversation de mission.</p>}
                {page.index.map((item) => (
                  <Button
                    key={item.id}
                    variant="ghost"
                    size="row"
                    onClick={() => history(item.id, item.label)}
                  >
                    {item.label}
                  </Button>
                ))}
                {offset > 0 && (
                  <Button variant="ghost" onClick={() => setOffset((n) => n - 20)}>
                    Précédentes
                  </Button>
                )}
                {page.moreIndex && (
                  <Button variant="ghost" onClick={() => setOffset((n) => n + 20)}>
                    Suivantes
                  </Button>
                )}
                <AlertDialog
                  trigger={
                    <Button variant="outline" className="mt-2" disabled={busy}>
                      Effacer les brouillons de ce poste pour cette instance
                    </Button>
                  }
                  title="Effacer les brouillons ?"
                  action="Effacer les brouillons"
                  confirm={() => {
                    clearDecisions();
                    clearDrafts(scope);
                    save('');
                  }}
                >
                  <p>
                    Pour la source « {scope.target === 'local' ? 'Ce poste' : scope.target} » et son instance
                    actuelle, tu perds définitivement :
                  </p>
                  <ul className="my-2 list-disc pl-5">
                    <li>messages à Fleet</li>
                    <li>réponses aux décisions</li>
                    <li>idée de mission Linear</li>
                    <li>vérifications et corrections de PR</li>
                    <li>messages de demande de review</li>
                  </ul>
                  <p>
                    Les saisies en cours du panneau Missions seront aussi perdues. Les envois à vérifier
                    restent consultables.
                  </p>
                </AlertDialog>
              </Disclosure>
            </>
          )}
        </>
      )}
    </div>
  );
}
