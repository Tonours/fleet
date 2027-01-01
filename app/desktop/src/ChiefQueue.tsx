import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronRight, X } from 'lucide-react';
import { unsent } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange, stoppedByOwner, type Message, type Turn } from './dialogue';
import {
  parsePendingMessage,
  resolveConversationCapability,
  verifyTurnReceipt,
  type ProfileIdentity,
} from './dialogueState';
import { localStore } from './localKeys';
import { Leaving, until } from './waiting-line';
import { Button, type Wait } from '#components/ui/button';
import { cn } from '#lib/utils';

type Item = Message & { profileIdentity: ProfileIdentity; useDefault: boolean };
type Queue = { after: string; items: Item[]; checking: boolean };
const empty: Queue = { after: '', items: [], checking: false };
const changed = 'La conversation a changé. Vérifie le dernier message.';
const interrupted = 'Réponse interrompue. Vérifie le dernier message.';
const missing = 'Reçu introuvable. Un envoi en cours peut encore arriver.';

function restore(key: string, epoch: string) {
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(key);
    if (!raw) return { raw, queue: empty };
    const queue: Queue = JSON.parse(raw);
    if (
      typeof queue.after !== 'string' ||
      !queue.after ||
      typeof queue.checking !== 'boolean' ||
      !Array.isArray(queue.items) ||
      !queue.items.length ||
      !queue.items.every(
        (item) =>
          parsePendingMessage(JSON.stringify(item))?.profileIdentity &&
          item.epoch === epoch &&
          item.conversation === 'global' &&
          typeof item.useDefault === 'boolean',
      )
    )
      return { raw, queue: empty };
    return { raw, queue };
  } catch {
    return { raw, queue: empty };
  }
}

// Workspace is keyed by host, journal epoch and generation. Keep working across
// tab changes, but never start sending a queue read from disk without a gesture.
export function useChiefQueue(scope: Scope) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const prefix = cachePrefix(scope) + 'global';
  const key = prefix + ':outbox';
  const [stored, setStored] = useState(() => restore(key, epoch));
  const { queue } = stored;
  const [stop, pause] = useState(queue.items.length ? 'File restaurée en pause.' : '');
  const [latest, setLatest] = useState<Turn>();
  const [confirmed, confirm] = useState<string>();
  /** What the message that leaves waits for. */
  const [wait, tell] = useState<Wait>();
  const current = useRef(queue);
  const expectedRaw = useRef(stored.raw);
  const owner = useRef(scope);
  const blocked = scope.disabled || scope.board.paused || !scope.board.desktop.dialogue;
  const first = queue.items[0];

  useLayoutEffect(() => {
    owner.current = scope;
  }, [scope]);

  function persist(next: Queue) {
    // A rejected record looks empty in the UI. Only replace the exact
    // value we read, and only when the owner actually queues a new message.
    if (localStorage.getItem(key) !== expectedRaw.current) throw Error('changed');
    const raw = next.items.length ? JSON.stringify(next) : null;
    if (raw === null) localStore.removeItem(key);
    else localStore.setItem(key, raw);
    expectedRaw.current = raw;
    current.current = next;
    setStored({ raw, queue: next });
    if (!next.items.length) pause('');
  }

  function add(item: Item, last: Turn | undefined) {
    const data = current.current;
    const previous = latest && (!last || latest.seq > last.seq) ? latest : last;
    const after = data.items.length ? data.after : previous?.operation;
    if (!after) return false;
    try {
      persist({ ...data, after, items: [...data.items, item] });
      return true;
    } catch {
      return false;
    }
  }

  function remove(operation: string) {
    const data = current.current;
    const head = data.items[0]?.operation === operation;
    if (data.checking && head && stop !== missing) return;
    try {
      persist({
        ...data,
        checking: data.checking && !head,
        items: data.items.filter((item) => item.operation !== operation),
      });
      if (head && data.items.length > 1 && stop) pause('File en pause.');
    } catch {
      pause('La file locale a changé. Rouvre Fleet avant de poursuivre.');
    }
  }

  const review = stop === changed || stop === interrupted;
  function resume(last?: Turn) {
    if (blocked) return;
    if (review) {
      if (!last || last.state === 'pending') return;
      try {
        persist({ ...current.current, after: last.operation });
        confirm(last.operation);
      } catch {
        pause('File locale indisponible.');
        return;
      }
    }
    pause('');
  }

  useEffect(() => {
    if (!first || blocked || stop) return;
    let active = true;
    let timer: number;
    /** The page has shown the turn that these messages follow, still being written. */
    let written = false;
    const valid = () =>
      active &&
      !owner.current.disabled &&
      !owner.current.board.paused &&
      owner.current.board.desktop.dialogue &&
      current.current.items[0]?.operation === first.operation;
    function accepted(item: Item, turn: Turn | null) {
      if (!valid()) return;
      if (!turn || !verifyTurnReceipt(item, turn, 'global', epoch).ok) {
        pause(turn ? 'Reçu non confirmé. Aucun renvoi automatique.' : missing);
        return;
      }
      persist({ after: turn.operation, items: current.current.items.slice(1), checking: false });
      setLatest(turn);
    }
    async function run() {
      try {
        if (current.current.checking) {
          const { turn } = await exchange(owner.current, 'operation', { epoch, operation: first.operation });
          accepted(current.current.items[0], turn);
          return;
        }
        if (written) {
          const { turn } = await exchange(owner.current, 'operation', { epoch, operation: current.current.after });
          if (!valid()) return;
          if (turn?.state === 'pending') {
            timer = window.setTimeout(run, 1000);
            return;
          }
        }
        const page = await exchange(owner.current, 'conversation', { epoch, conversation: 'global' });
        if (!valid()) return;
        const last = page.turns.at(-1);
        if (!last || page.id !== 'global' || last.operation !== current.current.after) {
          pause(changed);
          return;
        }
        if (last.state === 'pending') {
          written = true;
          timer = window.setTimeout(run, 1000);
          return;
        }
        if (last.state !== 'answered' && !stoppedByOwner(last) && last.operation !== confirmed) {
          pause(interrupted);
          return;
        }
        const identity = first.profileIdentity;
        const capability = resolveConversationCapability({
          desktop: owner.current.board.desktop,
          page,
          selection: first.useDefault
            ? { kind: 'default' }
            : { kind: 'bound', id: identity.id, fingerprint: identity.fingerprint },
        });
        if (
          !capability.available ||
          capability.effectiveIdentity?.id !== identity.id ||
          capability.effectiveIdentity.fingerprint !== identity.fingerprint
        ) {
          pause('Profil indisponible ou modifié. Vérifie le profil avant de reprendre.');
          return;
        }
        if (localStorage.getItem(prefix + ':pending') !== null) {
          pause('File suspendue lors de la vérification du reçu précédent.');
          return;
        }
        // Persist the exact predecessor before dispatch. Never replay a
        // message when its acknowledgement is missing.
        const item = { ...first, previous: last.seq };
        persist({ ...current.current, items: [item, ...current.current.items.slice(1)], checking: true });
        const request: Message = {
          epoch,
          conversation: 'global',
          operation: item.operation,
          previous: item.previous,
          message: item.message,
          profile: identity.id,
          fingerprint: identity.fingerprint,
        };
        try {
          const { turn } = await until(exchange(owner.current, 'message', request), {
            told: (wait) => active && tell(wait),
            async receipt() {
              const { turn } = await exchange(owner.current, 'operation', { epoch, operation: item.operation });
              return turn ? { turn } : undefined;
            },
          });
          accepted(item, turn);
        } catch (reason) {
          if (!valid()) return;
          const kept = unsent(reason);
          if (kept || reason === 'rejected' || reason === 'refused') {
            persist({ ...current.current, checking: false });
            pause(kept ?? 'Envoi refusé. Vérifie la conversation avant de reprendre.');
          } else {
            const { turn } = await exchange(owner.current, 'operation', { epoch, operation: item.operation });
            accepted(item, turn);
          }
        }
      } catch {
        if (valid())
          pause(
            current.current.checking
              ? 'Reçu à vérifier. Aucun renvoi automatique.'
              : 'File en pause. Vérifie la connexion et le stockage local.',
          );
      }
    }
    void run();
    return () => {
      active = false;
      tell(undefined);
      window.clearTimeout(timer);
    };
  }, [first?.operation, blocked, stop, epoch, prefix, confirmed]);

  return { ...queue, wait, add, remove, latest, stop, resume, review };
}

export type ChiefQueue = ReturnType<typeof useChiefQueue>;

const numbers = ['Un', 'Deux', 'Trois', 'Quatre', 'Cinq', 'Six', 'Sept', 'Huit', 'Neuf', 'Dix'];

/** On the line above the field, what leaves after the answer. The messages themselves unfold under the whole line. */
export function QueuedMessages({ queue, last, held }: {
  queue: ChiefQueue;
  last?: Turn;
  /** Nothing can be sent, and the line says why just before. */
  held: boolean;
}) {
  const { items, checking, stop } = queue;
  const [open, setOpen] = useState(false);
  if (!items.length) return null;
  const many = items.length > 1;
  const count = `${numbers[items.length - 1] ?? items.length} ${many ? 'messages' : 'message'}`;
  const waits = `${count} ${many ? 'attendent' : 'attend'}.`;
  return (
    <section data-part={stop ? undefined : 'queued'} aria-label="Messages en file" className="contents">
      <div className={cn('flex min-w-0 flex-wrap items-baseline gap-x-2 text-muted-foreground', held ? 'flex-auto' : 'flex-[1_1_16rem]')}>
        <span role="status">
          {held
            ? waits
            : stop
              ? `${waits} ${stop}`
              : checking
                ? queue.wait ? <Leaving wait={queue.wait} /> : 'Vérification de l’envoi…'
                : `${count} ${many ? 'partiront' : 'partira'} ensuite.`}
        </span>
        {stop && !held && (
          <Button
            variant="link"
            className="border-0 p-0 text-foreground"
            disabled={queue.review && (!last || last.state === 'pending')}
            onClick={() => queue.resume(last)}
          >
            {checking ? 'Vérifier l’envoi' : queue.review ? 'Reprendre après ce tour' : 'Reprendre'}
          </Button>
        )}
        <Button variant="link" className="border-0 p-0 text-foreground" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? 'Replier' : 'Voir'}
        </Button>
      </div>
      {open && (
        <ol className="order-last m-0 max-h-[20vh] basis-full list-none overflow-y-auto p-0">
          {items.map((item, index) => (
            <li key={item.operation} className="flex items-center gap-2">
              <details className="group min-w-0 flex-1">
                <summary className="flex cursor-pointer list-none items-start gap-1 py-1.5 hover:bg-accent rounded-sm">
                  <ChevronRight aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground group-open:rotate-90" />
                  <span className="min-w-0 truncate group-open:whitespace-pre-wrap group-open:wrap-anywhere">{item.message}</span>
                </summary>
              </details>
              <span className="max-w-32 truncate text-xs text-muted-foreground">
                {item.profileIdentity.model}
              </span>
              <Button
                variant="ghost"
                size="icon"
                disabled={index === 0 && checking && stop !== missing}
                aria-label={
                  index === 0 && checking ? 'Quitter la vérification' : `Retirer le message ${index + 1}`
                }
                onClick={() => queue.remove(item.operation)}
              >
                <X aria-hidden className="size-4" />
              </Button>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
