import { Revision, shortRevision } from './Revision';
import { keySelection, localStore } from './localKeys';
import { Fragment, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { ImagePreview } from '#components/image-preview';
import { StatusLabel, type BadgeTone } from '#components/status-label';
import { CopyButton } from '#components/copy-button';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, firstClick, type Wait } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Input, verbatim } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { actions, ReviewRequest, shown as text, type Offer } from './ReviewRequest';
import { read, useProofReceipts } from './useProofReceipts';
import { useBack } from './back';
import { dateLabel, unsent } from './board';
import { cachePrefix, exchange, operationId } from './dialogue';
import type { Scope } from './desktop';
import { Unkept } from './draft';
import { pullState } from './facts';
import {
  asPng,
  picture,
  visibility,
  message,
  type Proof,
  type Pull,
  type Check,
  type Command,
  type ResultView,
  type Preview,
} from './proofs';
import { decodeImage } from './result';
import { parts } from './tally';
import { Leaving, underway, until, WaitingLine } from './waiting-line';
import { limited } from './writing';

/** French verdict labels shared between the Result section and the verification dialog. */
export const proofLabel: Record<Proof['check']['result'], string> = {
  passed: 'Réussi',
  failed: 'Échec',
  blocked: 'Bloqué',
  untested: 'À vérifier',
};
/** Badge tones matching each proof verdict. */
export const proofTone: Record<Proof['check']['result'], BadgeTone> = {
  passed: 'success',
  failed: 'destructive',
  blocked: 'warning',
  untested: 'muted',
};
const by = {
  owner: 'Vérification manuelle',
  implementation: 'Agent de réalisation',
  verification: 'Agent de vérification',
};
type Pair = [string | null, string | null];
type Editor = { editId?: string; slot: string; action: 'record' | 'correct'; check: Check; request: string };
const corrections = keySelection((names, prefix) =>
  names.filter((key) => key.startsWith(prefix) && key.endsWith(':correct:draft')),
);
// These drafts belong to another commit. They can be read but never
// become the current correction or take part in an operation retry.
function previousCorrections(prefix: string, current: string) {
  try {
    return corrections(prefix).flatMap((key) => {
      const head = /^([a-f0-9]{40}):correct:draft$/i.exec(key.slice(prefix.length))?.[1];
      if (!head || head === current) return [];
      const old = read<Editor>(key);
      if (old?.action !== 'correct' || typeof old.request !== 'string' || !old.request.trim()) return [];
      return [
        <Disclosure key={head} summary={'Brouillon de correction de la révision ' + head.slice(0, 8)}>
          <p className="whitespace-pre-wrap">{old.request}</p>
        </Disclosure>,
      ];
    });
  } catch {
    return [];
  }
}

/** What goes on when nothing is sent. */
const goesOn: Partial<Record<Command['action'], string>> = {
  detail: 'Fleet relit le résultat.',
  operation: 'Fleet relit son reçu.',
  preview: 'Fleet prépare la section.',
  prepare: 'Fleet prépare le partage.',
  release: 'Fleet relit la PR.',
};
type Screen = Preview & { proof?: Proof; pair?: Pair; textOnly?: boolean };
const field = 'mt-3 block';
/** The bytes that the daemon takes of each text of a check. */
const most = { title: 180, steps: 2048, after: 4096, data: 4096, before: 4096 };
const entry = 'border-t border-border py-4';
const sides = 'my-3 grid grid-cols-[repeat(auto-fit,minmax(min(100%,14.875rem),1fr))] gap-3';
const side = 'mb-1 text-xs font-medium text-muted-foreground';
const blank: Editor = {
  slot: '',
  action: 'record',
  check: { title: '', scenario: '', kind: 'manual', result: 'passed', steps: '' },
  request: '',
};
/** Plain-text body of one proof check, shared by `Observation` and the Result section's picture-free list. */
export function PlainObservation({ proof }: { proof: Proof }) {
  const c = proof.check;
  return (
    <li className="rounded-lg border border-border bg-background p-3">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="font-medium text-foreground">{c.title}</span>
        <StatusLabel badge tone={proofTone[c.result]}>
          {proofLabel[c.result]}
        </StatusLabel>
      </div>
      {c.kind === 'api' && (c.input || c.output) && (
        <div className={sides}>
          {c.input && (
            <figure className="min-w-0">
              <figcaption className={side}>Entrée</figcaption>
              <pre className={text}>{c.input}</pre>
            </figure>
          )}
          {c.output && (
            <figure className="min-w-0">
              <figcaption className={side}>Sortie observée</figcaption>
              <pre className={text}>{c.output}</pre>
            </figure>
          )}
        </div>
      )}
      {c.kind === 'ui' && (c.before || c.after) && (
        <div className="mt-2 grid gap-1 text-sm text-muted-foreground">
          {c.before && <p className="m-0">Avant : {c.before}</p>}
          {c.after && <p className="m-0 text-foreground">Après : {c.after}</p>}
        </div>
      )}
      {c.kind === 'manual' && c.after && <p className="mt-1.5 mb-0 text-sm text-foreground">{c.after}</p>}
      {c.reason && <p className="mt-1.5 mb-0 text-sm text-muted-foreground">{c.reason}</p>}
      {(c.reason || c.result === 'untested') && c.steps && (
        <p className="mt-1 mb-0 text-xs text-muted-foreground">
          <strong>À reproduire</strong> · {c.steps}
        </p>
      )}
    </li>
  );
}

function Observation({ proof, pair, at, past, peers = [] }: {
  proof: Proof;
  pair?: Pair;
  at: string;
  past?: boolean;
  peers?: (string | null | undefined)[];
}) {
  const c = proof.check;
  return (
    <>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <h3
          tabIndex={-1}
          data-blocked={!past && c.result === 'blocked' ? '' : undefined}
          className="scroll-my-3 rounded-sm focus:bg-secondary"
        >{c.title}</h3>
        <StatusLabel badge tone={proofTone[c.result]}>
          {proofLabel[c.result]}
        </StatusLabel>
      </div>
      <small className="text-sm">
        {by[proof.role]} · {dateLabel(proof.at, at)}
        {past && <> · <Revision head={proof.head} peers={peers} /></>}
      </small>
      {c.kind === 'ui' && (c.before || c.after) && (
        <div className={sides}>
          {(['Avant', 'Après'] as const).map((name, i) => (
            <figure key={name} className="min-w-0 rounded-lg border p-3">
              <figcaption className={side}>{name}</figcaption>
              {pair &&
                (pair[i] ? (
                  <ImagePreview
                    src={pair[i]!}
                    name={name + ' · ' + c.title}
                    className="block w-full cursor-zoom-in rounded-sm p-0"
                  >
                    <img
                      src={pair[i]!}
                      alt={name + ' · ' + c.title}
                      className="block h-auto w-full rounded-sm border border-edge"
                    />
                  </ImagePreview>
                ) : (
                  <p role="status" data-part="broken-image" className="my-2 rounded-sm bg-surface-subtle p-3 text-center text-sm text-muted-foreground">
                    Image illisible.
                  </p>
                ))}
              <p>{i === 0 ? c.before : c.after}</p>
            </figure>
          ))}
        </div>
      )}
      {c.kind === 'api' && (
        <div className={sides}>
          <figure className="min-w-0">
            <figcaption className={side}>Entrée</figcaption>
            <pre className={text}>{c.input}</pre>
          </figure>
          <figure className="min-w-0">
            <figcaption className={side}>Sortie observée</figcaption>
            <pre className={text}>{c.output}</pre>
          </figure>
        </div>
      )}
      {c.kind === 'manual' && <p>{c.after}</p>}
      {c.reason && <p>{c.reason}</p>}
      {c.reason || c.result === 'untested' ? (
        <p>
          <strong>À reproduire</strong> · {c.steps}
        </p>
      ) : (
        <Disclosure summary="Étapes et référence" className="mt-2 border-0 text-sm">
          <p>{c.steps}</p>
          {c.data && <p>Données · {c.data}</p>}
          <small>{c.base ? 'Comparaison · ' + c.base : 'Référence de comparaison non renseignée'}</small>
        </Disclosure>
      )}
    </>
  );
}

/** The last reading: current, answered without a usable result, or out of reach. */
type Standing = 'ok' | 'gone' | 'stale';
const offers: Record<Standing, Offer> = { ok: 'new', gone: 'none', stale: 'frozen' };

export function ResultDialog({
  scope,
  pr,
  review: asked,
  close,
}: {
  scope: Scope;
  pr: Pull;
  /** Open on the review request. */
  review: boolean;
  close: () => void;
}) {
  const prefix = cachePrefix(scope) + 'proof:' + pr.repo.toLowerCase() + '#' + pr.number + ':';
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const { pending, reserve, settle, draft, unresolved } = useProofReceipts(prefix);
  const { proofs, reviewRequest } = scope.board.desktop;
  // The last result read. Only `live` may back an action, only `shown` is displayed.
  const [v, set] = useState<ResultView>();
  const [standing, setStanding] = useState<Standing>();
  // Only a successful private read can restore evidence withdrawn by the daemon.
  function stand(next?: Standing) {
    setStanding((current) => (current === 'gone' && next !== 'ok' ? current : next));
  }
  const [readAt, date] = useState(0);
  const live = proofs && standing === 'ok' ? v : undefined;
  const shown = proofs && standing !== 'gone' ? v : undefined;
  // Losing the proofs hides these steps without erasing them.
  const [editing, edit] = useState<Editor>();
  const [previewed, review] = useState<Screen>();
  const [pairs, display] = useState<Record<number, Pair>>({});
  const [files, attach] = useState<[string?, string?]>([]);
  const [releasable, offer] = useState<{ operation: string; preview: string }>();
  const editor = shown && editing;
  const preview = shown && previewed;
  const release = shown && releasable;
  const [notice, notify] = useState('');
  const acknowledged = useRef('');
  const [quota, warn] = useState(false);
  const [busy, wait] = useState(false);
  /** What is awaited, whether a button asked for it, and why that was not done: its foot says it, always in sight. */
  const [sent, say] = useState<Wait>();
  const [pressed, by] = useState(false);
  const [problem, blame] = useState('');
  /** The last receipt that stood for a reply. It can be of what left first, and not of what was changed since. */
  const found = useRef<object>(undefined);
  const [asking, ask] = useState(asked);
  const title = useRef<HTMLHeadingElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const alive = useRef(false),
    running = useRef(false);
  // Each loss of the proofs starts a new era: an older answer says nothing about it.
  const era = useRef(0),
    due = useRef(true);
  const connection = useRef(0);
  useLayoutEffect(() => {
    if (scope.disabled) connection.current++;
  }, [scope.disabled]);
  const held = scope.disabled || scope.board.paused || !!v?.held;
  const disabled = busy || held || unresolved || !live;
  const local = scope.board.prs?.groups
    ?.flatMap((g) => g.items)
    .find((x) => x.repo.toLowerCase() === pr.repo.toLowerCase() && x.number === pr.number);
  const heads = [
    local?.head, shown?.head, shown?.base, shown?.publication?.head, shown?.correction?.head,
    ...pending.map(entry => entry.head),
    ...(shown?.history ?? []).map(proof => proof.head),
  ];
  // The PR list and the evidence are read independently. Neither timestamp orders two commits.
  const differentHead = shown && local?.head && /^[0-9a-f]{40}$/i.test(local.head) &&
    local.head.toLowerCase() !== shown.head.toLowerCase() ? local.head : undefined;
  const listedHead = useRef(local?.head);
  useLayoutEffect(() => {
    const head = local?.head;
    if (!head || !/^[0-9a-f]{40}$/i.test(head) || head === listedHead.current) return;
    listedHead.current = head;
    if (!proofs || head === v?.head) return;
    // A snapshot can invalidate a result. Only the private read can restore it.
    era.current++;
    if (v) stand('stale');
    if (!v || running.current) due.current = true;
  }, [local?.head, proofs, v]);
  const inputs = useRef([0, 0]);

  function change(next: Editor) {
    next = { ...next, editId: operationId() };
    edit(next);
    try {
      localStore.setItem(draft(v!.head, next.slot), JSON.stringify(next));
      warn(false);
    } catch {
      warn(true);
    }
  }
  function begin(action: Editor['action'], c?: Pick<Check, 'title' | 'scenario' | 'steps'>) {
    offer(undefined);
    const key = c?.scenario;
    const slot = key ? 'scenario:' + key : action;
    const previous = read<Editor>(draft(v!.head, slot));
    edit(
      previous?.action === action && (!key || previous.check.scenario === key)
        ? previous
        : {
            ...blank,
            slot,
            action,
            check: {
              ...blank.check,
              title: c?.title ?? '',
              scenario: key ?? operationId(),
              steps: c?.steps ?? '',
            },
          },
    );
    inputs.current = inputs.current.map((n) => n + 1);
    attach([]);
    notify('');
    blame('');
  }
  function update(fields: Partial<Check>) {
    change({ ...editor!, check: { ...editor!.check, ...fields } });
  }
  async function send(q: Command) {
    const reach = (q: Command) => exchange(scope, 'proof', { repo: pr.repo, number: pr.number, epoch, ...q });
    const { operation } = q;
    const result = await until(reach(q), {
      says: goesOn[q.action],
      told: say,
      ...(!goesOn[q.action] && {
        async receipt() {
          const kept = await reach({ action: 'operation', operation });
          if (kept.state === 'absent') return undefined;
          /** A publication can report a changed section without returning its receipt. */
          if (q.action === 'publish' && kept.state === 'conflict') return (found.current = kept);
          if (kept.state === 'uncertain' || kept.operation !== operation) throw 'timeout';
          return kept.state === 'unknown' ? underway : (found.current = kept);
        },
      }),
    });
    // Loss of the mission link applies across revisions, even during a command.
    if (alive.current && (result.state === 'unlinked' || result.state === 'ambiguous')) stand('gone');
    return result;
  }
  /** `false` when it was not done, for sure. */
  async function run(q: Command = { action: 'detail' }, asked = true) {
    const mutation = ['record', 'correct', 'publish', 'share'].includes(q.action);
    if (scope.disabled || running.current || (mutation && disabled)) return false;
    running.current = true;
    by(asked);
    blame('');
    /** The button of a release waits in its place. */
    if (q.action !== 'release') offer(undefined);
    wait(true);
    notify('');
    let stored: ReturnType<typeof reserve> | undefined;
    let deferred: ReturnType<typeof reserve> | undefined;
    let note = acknowledged.current;
    acknowledged.current = '';
    const session = connection.current;
    let candidate: typeof releasable;
    let offered: typeof releasable;
    let reading = false;
    const started = era.current;
    due.current = false;
    try {
      if (q.action !== 'detail') {
        if (mutation) {
          try {
            stored = reserve(q, v!.head, editor);
          } catch {
            blame('Stockage local indisponible. Rien n’a été envoyé.');
            return false;
          }
          q.operation = stored.operation;
        }
        const res = await send({ ...q, head: v?.head, seen: v?.seen });
        if (!alive.current) return;
        if (res.state === 'prepared') {
          if (started !== era.current || session !== connection.current) return;
          const proof = v?.current.find((p) => p.id === q.proof);
          review({ ...res, proof, pair: proof ? pairs[proof.id] : undefined, textOnly: q.textOnly });
          return;
        }
        const first = pending.find((p) => p.operation === q.operation);
        const lookup = q.action === 'operation' || res === found.current;
        const entry = (lookup && first) || stored || first;
        if (res.state === 'unknown' || res.state === 'notObserved') {
          if (entry && res.operation === entry.operation) deferred = entry;
          else if (stored) settle('reserved', stored);
        } else if (entry && (!lookup || res.operation === entry.operation || res.state === 'absent')) {
          // A refusal of a retry says nothing about the original attempt.
          const retry = stored && first;
          settle(retry && !res.operation && res.state !== 'uncertain' ? 'absent' : res.state, entry);
        }
        if (res.state === 'notObserved' && res.operation && res.preview) {
          review(undefined);
          candidate = { operation: res.operation, preview: res.preview };
        } else if (res.state === 'unknown' && res.operation) {
          // A durable remote intent fences the affected pair or publication.
          // Other observations and a text-only preview can still proceed.
          note = message('unknown');
          review(undefined);
        } else if (res.state === 'interrupted') {
          review(undefined);
        } else if (
          ['recorded', 'answered', 'waiting', 'verified', 'unreachable', 'released'].includes(res.state)
        ) {
          note = res.action === 'share' ? 'Partage confirmé sur GitHub.' : message(res.state);
          review(undefined);
          if (!editor || (entry?.slot === editor.slot && entry.editId === editor.editId)) {
            edit(undefined);
            attach([]);
          }
        } else {
          if (res.state === 'absent') notify('Aucune trace pour l’instant. Tu peux reprendre avec la même clé.');
          else blame(message(res.state));
          if (res.state === 'changed' || res.state === 'conflict') review(undefined);
          return false;
        }
      }
      // A failure from here on concerns the refresh, not the write.
      stored = undefined;
      if (started !== era.current) return;
      reading = true;
      const result = await send({ action: 'detail', before: q.before });
      if (!alive.current || started !== era.current) return;
      if (result.state !== 'ok') {
        stand('stale');
        notify([note, message(result.state)].filter(Boolean).join(' · '));
        return;
      }
      if (result.current.some(proof => proof.head !== result.head)) {
        stand('stale');
        notify(message('changed'));
        return;
      }
      if (q.before && v && v.head === result.head && v.seen === result.seen) {
        result.history = [...v.history, ...result.history];
      } else if (q.before) {
        stand('stale');
        notify('Le résultat a changé. Recharge les vérifications.');
        return;
      }
      if (v && (v.head !== result.head || v.seen !== result.seen)) {
        edit(undefined);
        review(undefined);
        attach([]);
        display({});
        if (!note) note = 'Résultat actualisé. Vérifie les scénarios sur la nouvelle révision.';
      }
      // A successful read hands recovery back to the durable publication
      // or upload, including older uploads reached through paged history.
      if (deferred) settle('unknown', deferred);
      set(result);
      stand('ok');
      date(Date.now());
      if (
        candidate &&
        result.publication?.state === 'unknown' &&
        result.publication.operation === candidate.operation
      )
        offered = candidate;
      notify(note);
    } catch (error) {
      if (!alive.current) return;
      if (reading) {
        if (started !== era.current) return;
        stand('stale');
      }
      const kept = reading ? undefined : unsent(error);
      const again = pending.some((p) => p.operation === stored?.operation);
      if (stored && !deferred && (kept || (!again && (error === 'rejected' || error === 'refused'))))
        settle(again ? 'absent' : 'rejected', stored);
      if (reading) notify([note, message(String(error))].filter(Boolean).join(' · '));
      else if (kept || !stored || error === 'rejected') {
        notify(note);
        blame(kept ?? message(String(error)));
        return false;
      } else notify(message('unknown'));
    } finally {
      // Carry a write receipt across the scheduled reread, never a stale read error.
      if (started !== era.current && note) acknowledged.current = note;
      running.current = false;
      if (alive.current) {
        offer(offered);
        wait(false);
      }
    }
  }
  async function loadPair(p: Proof) {
    if (running.current || scope.disabled) return;
    running.current = true;
    wait(true);
    by(true);
    notify('');
    blame('');
    const started = era.current;
    const wanted = () => alive.current && started === era.current;
    try {
      const get = async (side: 'before' | 'after') => {
        const src = await picture(scope, pr, p, side, wanted);
        await decodeImage(src);
        return src;
      };
      const results = await until(Promise.allSettled([get('before'), get('after')]), {
        says: 'Fleet lit les captures.',
        told: say,
      });
      if (!wanted()) return;
      const pair: Pair = [
        results[0].status === 'fulfilled' ? results[0].value : null,
        results[1].status === 'fulfilled' ? results[1].value : null,
      ];
      if (!pair[0] && !pair[1]) {
        blame('Captures incomplètes ou illisibles. Réessaie.');
        return;
      }
      display((old) => ({ ...old, [p.id]: pair }));
      if (!pair[0] || !pair[1]) blame('Une capture est illisible. L’autre reste consultable.');
    } catch {
      if (wanted()) blame('Captures incomplètes ou illisibles. Réessaie.');
    } finally {
      running.current = false;
      wait(false);
    }
  }
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    if (proofs) return;
    era.current++;
    due.current = true;
    stand(undefined);
  }, [proofs]);
  useLayoutEffect(() => {
    // On opening, and again once the proofs are back.
    if (proofs && !busy && due.current) void run(undefined, false);
  }, [proofs, busy, scope.disabled]);
  useLayoutEffect(() => {
    // What was read to be shared or published belongs to that reading, even when the same result comes back.
    if (!live || scope.disabled) review(undefined);
  }, [!live, scope.disabled, previewed]);
  useLayoutEffect(() => {
    // What disappeared may have held the focus.
    if (document.activeElement === document.body) title.current?.focus();
  }, [proofs, standing]);
  useLayoutEffect(() => {
    if (body.current) body.current.scrollTop = 0;
    title.current?.focus();
  }, [!!preview, !!editor, !!release, asking]);

  const jumpRequested = useRef(false);
  function focusBlocker() {
    const target = body.current?.querySelector<HTMLElement>('[data-blocked]');
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: 'center' });
  }
  useLayoutEffect(() => {
    if (!asking && jumpRequested.current) {
      jumpRequested.current = false;
      focusBlocker();
    }
  }, [asking]);

  function row(p: Proof, past = false) {
    return (
      <section key={p.id} className={past ? 'pb-2' : entry}>
        <Observation proof={p} pair={pairs[p.id]} at={scope.board.at} past={past} peers={heads} />
        <div className={actions}>
          {p.images && (!pairs[p.id] || !pairs[p.id][0] || !pairs[p.id][1]) && (
            <Button variant="outline" disabled={busy || scope.disabled} during="Lecture…" onClick={() => loadPair(p)}>
              Voir les captures
            </Button>
          )}
          {!past && pairs[p.id]?.[0] && pairs[p.id]?.[1] && !p.upload && (
            <Button
              variant="outline"
              disabled={disabled}
              during="Préparation…"
              onClick={() => run({ action: 'prepare', proof: p.id })}
            >
              Préparer le partage des captures
            </Button>
          )}
          {p.shared && <small>Captures partagées · {p.shared.slice(0, 8)}</small>}
          {p.interrupted && <p>{message('interrupted')}</p>}
          {p.upload && !p.shared && !p.interrupted && (
            <Button
              variant="outline"
              disabled={busy || scope.disabled}
              during="Vérification…"
              onClick={() => run({ action: 'operation', operation: p.upload })}
            >
              Vérifier le partage
            </Button>
          )}
          {(!past || p.head !== v?.head) && (
            <Button variant="outline" disabled={disabled} onClick={() => begin('record', p.check)}>
              {p.check.result === 'blocked' || p.check.result === 'untested'
                ? 'Compléter'
                : 'Tester à nouveau'}
            </Button>
          )}
        </div>
      </section>
    );
  }
  const c = editor?.check;
  const correcting = editor?.action === 'correct';
  const limit = (name: keyof typeof most) => limited(c?.[name] ?? '', { bytes: most[name] });
  const requestLimit = limited(editor?.request ?? '', { bytes: 4096 });
  const complete = correcting
    ? editor.request.trim() && !requestLimit.past
    : c &&
      c.title.trim() &&
      c.steps.trim() &&
      c.after?.trim() &&
      !limit('title').past &&
      !limit('steps').past &&
      !limit('after').past &&
      (c.kind !== 'ui' ||
        (c.before?.trim() && c.data?.trim() && !limit('before').past && !limit('data').past && /^[a-f0-9]{40}$/i.test(c.base ?? '') && files[0] && files[1]));
  const published = v?.publication?.state === 'verified' && v.publication.head === v.head;
  // The one action to put forward once no step, release or review panel is open.
  const next =
    !live || editor || preview || release || asking
      ? undefined
      : !live.current.length
        ? 'record'
        : published
          ? 'review'
          : 'publish';
  const origin = 'https://github.com/' + pr.repo + '/pull/' + pr.number;
  // The checks and the request are two views. Without proofs only the request is left.
  const requesting = !editor && !preview && !release && reviewRequest && (asking || !proofs);
  const home = !editor && !preview && !requesting;
  const repeat = !!v?.repeat?.length && (
    <section data-part="repeat" className={entry}>
      <h3>À rejouer sur cette révision</h3>
      {v.repeat.slice(0, 12).map((s) => (
        <div key={s.scenario} className="my-2 flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
          <span className="min-w-0 flex-[1_1_12rem] text-sm">{s.title}</span>
          <Button variant="outline" disabled={disabled} onClick={() => begin('record', s)}>
            Rejouer ce scénario
          </Button>
        </div>
      ))}
      {v.repeat.length > 12 && <p>D’autres scénarios sont disponibles dans l’historique.</p>}
    </section>
  );
  const reload = proofs && (home || requesting || !live) && (
    <Button variant="outline" className="mr-auto" disabled={busy || scope.disabled} during="Lecture…" onClick={() => run()}>
      Recharger le résultat
    </Button>
  );
  /** Each has its key: a button that waits would hand its wait over to the one that takes its place. */
  const step = preview ? (
    <Fragment key="preview">
      <Button variant="ghost" disabled={busy} onClick={() => review(undefined)}>
        Retour
      </Button>
      {preview.proof ? (
        <AlertDialog
          variant="default"
          trigger={
            <Button variant="default" disabled={disabled}>
              Partager ces deux captures
            </Button>
          }
          title={`Partager les captures dans ${pr.repo} ?`}
          action="Partager les captures"
          disabled={disabled}
          during="Partage…"
          wait={sent}
          problem={problem}
          confirm={() => run({ action: 'share', proof: preview.proof!.id, preview: preview.preview })}
        >
          <p>
            {visibility(preview.visibility)}. Les images entrent dans l’historique Git du dépôt et pourront y
            rester après suppression de la branche.
          </p>
        </AlertDialog>
      ) : (
        <Button
          variant="default"
          disabled={disabled}
          during="Publication…"
          wait={sent}
          onClick={firstClick(() => run({ action: 'publish', preview: preview.preview, textOnly: preview.textOnly }))}
        >
          Publier sur la PR
        </Button>
      )}
    </Fragment>
  ) : editor && c ? (
    <Fragment key="editor">
      <Button variant="ghost" disabled={busy} onClick={() => edit(undefined)}>
        Plus tard
      </Button>
      <Button
        variant={live ? 'default' : 'outline'}
        disabled={disabled || !complete}
        during={correcting ? 'Envoi…' : 'Enregistrement…'}
        wait={sent}
        onClick={firstClick(() =>
          run(
            correcting
              ? { action: 'correct', request: editor.request }
              : {
                  action: 'record',
                  check:
                    c.kind === 'ui'
                      ? c
                      : {
                          scenario: c.scenario,
                          title: c.title,
                          steps: c.steps,
                          after: c.after,
                          kind: 'manual',
                          result: c.result,
                        },
                  images: c.kind === 'ui' ? (files as [string, string]) : undefined,
                },
          ),
        )}
      >
        {correcting ? 'Envoyer à l’agent' : 'Enregistrer mon observation'}
      </Button>
    </Fragment>
  ) : requesting ? (
    proofs && (
      <Button variant="ghost" onClick={() => ask(false)}>
        Retour au résultat
      </Button>
    )
  ) : (
    shown && (
      <Fragment key="home">
        <Button
          variant={next === 'record' ? 'default' : 'outline'}
          disabled={disabled}
          onClick={() => begin('record')}
        >
          Ajouter une vérification
        </Button>
        <Button
          variant={next === 'publish' ? 'default' : 'outline'}
          disabled={disabled || !shown.current.length || shown.publication?.state === 'unknown'}
          during="Préparation…"
          onClick={() => run({ action: 'preview' })}
        >
          Préparer la section Vérifications
        </Button>
      </Fragment>
    )
  );
  /** What covers the result, one over the other. Closing it is all that is left while something is on its way. */
  const inner = [
    preview && (() => review(undefined)),
    editor && (() => edit(undefined)),
    release && (() => offer(undefined)),
    proofs && reviewRequest && asking && (() => ask(false)),
  ].filter((back) => !!back);
  useBack(busy ? 0 : inner.length, () => inner[0]());
  const known = local?.title ? ' · ' + local.title : '';
  return (
    <Dialog
      label={proofs ? 'Résultat de la PR' : 'Demande de review'}
      className="h-[min(92vh-var(--above)-var(--below),48rem)] w-[min(94vw,48rem)]"
      focus={title}
      body={body}
      close={close}
      header={
        <>
          <h1 ref={title} tabIndex={-1} className="m-0 text-base font-semibold outline-none">
            {preview
              ? preview.proof
                ? 'Partager les captures'
                : 'Section de la PR'
              : editor
                ? correcting
                  ? 'Demander une correction'
                  : 'Vérification manuelle'
                : requesting || !proofs
                  ? 'Demande de review'
                  : // Delivered by a mission: only a successful reading tells.
                    shown
                    ? 'Résultat livré'
                    : 'Résultat de la PR'}
          </h1>
          <div className="mt-1 flex flex-wrap items-center gap-x-3 text-muted-foreground">
            <p className="m-0 text-sm">{pr.repo} #{pr.number}{known}</p>
            {shown && <Revision head={shown.head} peers={heads} />}
          </div>
        </>
      }
      footer={
        (reload || step) && (
          <>
            {reload}
            {step}
            <WaitingLine wait={pressed ? sent : undefined} problem={problem || undefined} className="-order-1 my-0 basis-full" />
          </>
        )
      }
    >
      {differentHead && (
        <StatusLabel as="p" data-part="revision-difference" tone="warning" className="mt-0 mb-2 text-sm/5">
          Mes PR indique une autre révision · <span className="font-mono">{shortRevision(differentHead, heads)}</span>
        </StatusLabel>
      )}
      {shown && (
        <small className="mb-2 block text-sm">
          {visibility(shown.visibility)}
        </small>
      )}
      {shown && standing === 'stale' && (
        <StatusLabel as="p" tone="warning" className="text-sm">
          Dernière lecture du résultat · {dateLabel(readAt, scope.board.at)} · consultation seule
        </StatusLabel>
      )}
      {scope.lost ? (
        <StatusLabel as="p" tone="warning">
          {scope.lost} · envoi suspendu
        </StatusLabel>
      ) : scope.board.paused ? (
        <StatusLabel as="p" tone="warning">
          Fleet en pause
        </StatusLabel>
      ) : (
        shown?.held && (
          <StatusLabel as="p" tone="warning">
            {message(shown.held)}
          </StatusLabel>
        )
      )}
      {proofs && notice && (
        <p role="status" className="text-foreground">
          {notice}
        </p>
      )}
      {busy && !pressed && (
        <p role="status">
          <Leaving wait={sent}>Vérification en cours…</Leaving>
        </p>
      )}
      {proofs && (home || requesting) && (shown || standing) && (
        <p data-part="tally" className="my-2 flex flex-wrap gap-2 pointer-coarse:items-center text-sm font-medium text-foreground">
          {shown
            ? parts(shown).map((part, i) => (
                <Fragment key={part.text}>
                  {/* Read, not shown. At its own width, so that it never overflows a hidden box. */}
                  {i > 0 && <span className="sr-only w-auto"> · </span>}
                  {part.tone === 'warning' && !release ? (
                    <Button
                      variant="link"
                      className="h-auto p-0 text-sm"
                      onClick={() => {
                        if (asking) {
                          jumpRequested.current = true;
                          ask(false);
                        } else focusBlocker();
                      }}
                    >
                      <StatusLabel badge tone={part.tone} className="text-sm underline underline-offset-2">
                        {part.text}
                      </StatusLabel>
                    </Button>
                  ) : (
                    <StatusLabel badge tone={part.tone} className="text-sm">{part.text}</StatusLabel>
                  )}
                </Fragment>
              ))
            : 'Bilan inconnu'}
        </p>
      )}
      {/* What has just left says it in the foot. It is to be verified once its reply is lost. */}
      {proofs &&
        pending.filter((entry) => entry.absent || !sent?.check).map((entry) => (
          <div key={entry.operation} className={actions}>
            <span className="text-sm">
              {entry.absent ? 'Sans reçu' : 'Envoi à vérifier'} · {shortRevision(entry.head, heads)}
            </span>
            <Button
              variant="outline"
              disabled={busy || scope.disabled}
              during="Vérification…"
              onClick={() => run({ action: 'operation', operation: entry.operation })}
            >
              {entry.absent ? 'Revérifier cette demande' : 'Consulter l’opération'}
            </Button>
          </div>
        ))}
      {/* Nothing is proven on this revision: what to replay comes before anything else. */}
      {home && shown && !shown.current.length && repeat}
      {reviewRequest && !release && (home || requesting) && (
        <ReviewRequest
          scope={scope}
          pr={pr}
          offer={proofs ? standing && offers[standing] : 'none'}
          result={live}
          disabled={disabled}
          open={asking}
          show={ask}
          main={next === 'review'}
          published={published}
        />
      )}
      {release && (
        <section className={entry}>
          <h3>Publication non retrouvée</h3>
          <p>
            GitHub ne montre pas la section attendue. Un envoi peut encore arriver. Lever le blocage ne publie
            rien.
          </p>
          <div className={actions}>
            <Button variant="ghost" onClick={() => offer(undefined)}>
              Attendre
            </Button>
            <Button
              variant="default"
              disabled={disabled}
              during="Lecture…"
              onClick={() => run({ action: 'release', ...release })}
            >
              Relire la PR et lever le blocage
            </Button>
          </div>
        </section>
      )}
      {preview ? (
        preview.proof ? (
          <>
            <Observation proof={preview.proof} pair={preview.pair} at={scope.board.at} />
            <p>
              Les deux captures entreront dans l’historique Git de {pr.repo}. Elles pourront y rester après
              suppression de la branche et déclencher la CI.
            </p>
            <p>{preview.reference}</p>
            <p>Le partage laisse la description de la PR intacte.</p>
          </>
        ) : (
          <>
            <p>
              Seule cette section sera mise à jour. Relis le texte et vérifie que les données peuvent être
              partagées.
            </p>
            <pre className={text}>{preview.markdown}</pre>
          </>
        )
      ) : editor && c ? (
        <>
          {/* What is on its way keeps its look, and takes no letter. */}
          <fieldset inert={busy && pressed} disabled={!busy && unresolved}>
            {correcting ? (
              <label className={field}>
                Ce qui doit changer
                <Textarea
                  className="mt-2"
                  rows={4}
                  limit={requestLimit}
                  value={editor.request}
                  onChange={(e) => change({ ...editor, request: e.target.value })}
                />
              </label>
            ) : (
              <>
                <label className={field}>
                  Scénario
                  <Textarea
                    className="mt-2"
                    rows={1}
                    limit={limit('title')}
                    value={c.title}
                    onChange={(e) => update({ title: e.target.value })}
                  />
                </label>
                <label className={field}>
                  Étapes suivies
                  <Textarea
                    className="mt-2"
                    rows={2}
                    limit={limit('steps')}
                    value={c.steps}
                    onChange={(e) => update({ steps: e.target.value })}
                  />
                </label>
                <label className={field}>
                  Résultat
                  <NativeSelect
                    className="mt-2"
                    value={c.result}
                    onChange={(e) => update({ result: e.target.value as Check['result'] })}
                  >
                    <option value="passed">Réussi</option>
                    <option value="failed">Échec</option>
                  </NativeSelect>
                </label>
                <label className={field}>
                  Comportement observé
                  <Textarea
                    className="mt-2"
                    rows={3}
                    limit={limit('after')}
                    value={c.after ?? ''}
                    onChange={(e) => update({ after: e.target.value })}
                  />
                </label>
                <label className="mt-4 flex items-start gap-2">
                  <input
                    type="checkbox"
                    className="mt-1 accent-foreground"
                    checked={c.kind === 'ui'}
                    onChange={(e) => {
                      inputs.current = inputs.current.map((n) => n + 1);
                      attach([]);
                      update({ kind: e.target.checked ? 'ui' : 'manual' });
                    }}
                  />
                  Joindre deux captures PNG · 300 Kio par image, 4 096 px par côté, 32 Mio après décodage
                </label>
                {c.kind === 'ui' && (
                  <>
                    <label className={field}>
                      Commit de référence testé
                      <Input
                        className="mt-2"
                        value={c.base ?? ''}
                        onChange={(e) => update({ base: e.target.value.trim() })}
                      />
                    </label>
                    <label className={field}>
                      Données identiques utilisées
                      <Textarea
                        {...verbatim}
                        className="mt-2"
                        rows={1}
                        limit={limit('data')}
                        value={c.data ?? ''}
                        onChange={(e) => update({ data: e.target.value })}
                      />
                    </label>
                    <label className={field}>
                      Comportement avant
                      <Textarea
                        className="mt-2"
                        rows={2}
                        limit={limit('before')}
                        value={c.before ?? ''}
                        onChange={(e) => update({ before: e.target.value })}
                      />
                    </label>
                    {['Avant', 'Après'].map((side, i) => (
                      <label key={side} className={field}>
                        {side} · PNG de 300 Kio maximum
                        <Input
                          className="mt-2"
                          type="file"
                          accept="image/png"
                          onChange={async (e) => {
                            const seq = ++inputs.current[i];
                            attach((old) => (i === 0 ? [undefined, old[1]] : [old[0], undefined]));
                            const file = e.target.files?.[0];
                            const raw = file ? await asPng(file).catch(() => undefined) : undefined;
                            if (!alive.current || seq !== inputs.current[i]) return;
                            if (file && !raw) notify('Choisis un PNG de 300 Kio maximum.');
                            attach((old) => (i === 0 ? [raw, old[1]] : [old[0], raw]));
                          }}
                        />
                      </label>
                    ))}
                    <small className="mt-2 block">Sélectionne à nouveau les fichiers après fermeture.</small>
                  </>
                )}
              </>
            )}
          </fieldset>
          {quota && <Unkept className="mt-3" />}
        </>
      ) : (
        home &&
        shown &&
        v && (
          <>
            {v.correction && (
              <p>
                {message(v.correction.state)} · {shortRevision(v.correction.head, heads)}
              </p>
            )}
            {v.current.map((p) => row(p))}
            {!!v.current.length && repeat}
            <section className={entry}>
              {v.publication && (
                <p>
                  {v.publication.head !== v.head && 'Ancienne révision · '}
                  {message(v.publication.state)} · {shortRevision(v.publication.head, heads)}
                </p>
              )}
              {previousCorrections(prefix, v.head)}
              {!v.canCorrect && (
                <p>Aucun travailleur actif unique. Pour une correction, ouvre un suivi de PR avec Fleet.</p>
              )}
              <div className={actions}>
                {v.publication?.state === 'unknown' && (
                  <Button
                    variant="outline"
                    disabled={busy || scope.disabled}
                    during="Vérification…"
                    onClick={() => run({ action: 'operation', operation: v.publication!.operation })}
                  >
                    Vérifier la publication
                  </Button>
                )}
                {v.current.some((p) => p.upload) && (
                  <Button
                    variant="outline"
                    disabled={disabled || v.publication?.state === 'unknown'}
                    during="Préparation…"
                    onClick={() => run({ action: 'preview', textOnly: true })}
                  >
                    Texte seul
                  </Button>
                )}
                {v.canCorrect && (
                  <Button variant="outline" disabled={disabled} onClick={() => begin('correct')}>
                    Demander une correction
                  </Button>
                )}
              </div>
            </section>
            {!!v.history.length && (
              <Disclosure summary="Vérifications précédentes">
                {v.history.map((p) => row(p, true))}
                {v.more && (
                  <Button
                    variant="outline"
                    disabled={busy || scope.disabled}
                    during="Lecture…"
                    onClick={() => run({ action: 'detail', before: v.history.at(-1)!.id })}
                  >
                    Plus anciennes
                  </Button>
                )}
              </Disclosure>
            )}
            <Disclosure summary="Tests et diff" className="border-0">
              {local && (
                <p>
                  Dernier relevé de Mes PR · {pullState(local.fact, scope.board)} {local.head && '· ' + local.head}
                </p>
              )}
              <div className={actions}>
                <CopyButton value={origin + '/checks'} label="Copier le lien des contrôles" />
                <CopyButton value={origin + '/files'} label="Copier le lien du diff" />
              </div>
              <small>Commit {v.head}</small>
            </Disclosure>
          </>
        )
      )}
    </Dialog>
  );
}
