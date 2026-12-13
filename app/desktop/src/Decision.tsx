import { Check } from 'lucide-react';
import { useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Textarea } from '#components/ui/textarea';
import { exchange, operationId } from './dialogue';
import {
  compare,
  display,
  nature,
  peek,
  ready,
  recommendation,
  resume,
  slot,
  type Answer,
  type Change,
  type Draft,
  type Prompt,
  type Receipt,
  type Detail,
} from './decisions';
import type { Scope } from './desktop';

const title = 'm-0 text-base/6 font-semibold @max-[20rem]:text-sm/5 whitespace-pre-wrap text-foreground';
const note = 'm-0 text-[0.8125rem]/5 whitespace-pre-wrap text-muted-foreground';
const card = 'grid gap-1 rounded-md border border-border px-3 py-2.5';

/**
 * The words of an option, unchanged. What follows the first line break describes it;
 * a long title that wraps stays a title, which `first-line:` would not know.
 */
function Label({ text }: { text: string }) {
  const end = text.indexOf('\n');
  return (
    <span className="min-w-0 whitespace-pre-wrap">
      {end < 0 ? text : text.slice(0, end)}
      {end >= 0 && <span className="text-[0.8125rem]/5 text-muted-foreground">{text.slice(end)}</span>}
    </span>
  );
}

function Question({ q, answer, change }: { q: Prompt; answer: Answer; change: (a: Answer) => void }) {
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  const advised = q.options.some((o) => o.key === q.recommended);
  const field = useRef<HTMLTextAreaElement>(null);
  const writing = useRef(false);
  const kind = nature(q, answer);
  useLayoutEffect(() => {
    if (writing.current) field.current?.focus();
    writing.current = false;
  }, [kind]);
  return (
    <div className="grid gap-3.5">
      <div className="grid gap-1">
        <p className={note}>
          {q.project} · {q.asker}
        </p>
        <h1 className={title}>{q.text}</h1>
      </div>
      {advice && !advised && <p className={note}>Recommandation · {advice}</p>}
      {q.reason && (
        <p className={note}>
          {advice ? 'Pourquoi cette recommandation' : 'Raison'} · {q.reason}
        </p>
      )}
      {q.comparison && (
        <Disclosure summary="Comparer les options">
          <p className={note}>{q.comparison}</p>
        </Disclosure>
      )}
      {multiple && (
        <p className={note} aria-live="polite">
          Choisis entre {q.min} et {q.max} options · {answer.keys.length} choisie
          {answer.keys.length > 1 ? 's' : ''}
        </p>
      )}
      {q.options.length > 0 && (
        <div role={multiple ? 'group' : 'radiogroup'} aria-label={q.text} className="grid gap-2">
          {q.options.map((o) => {
            const checked = answer.keys.includes(o.key);
            return (
              <label
                key={o.key}
                data-part="option"
                className="flex cursor-pointer items-start gap-2.5 rounded-md border border-border px-3 py-2.5 text-sm/5 text-foreground hover:bg-surface-subtle has-checked:border-foreground has-checked:bg-secondary"
              >
                <input
                  type={multiple ? 'checkbox' : 'radio'}
                  name="choice"
                  className="m-0 mt-0.5 size-4 shrink-0 accent-foreground"
                  checked={checked}
                  onChange={() =>
                    change({
                      ...answer,
                      keys: multiple
                        ? checked
                          ? answer.keys.filter((k) => k !== o.key)
                          : [...answer.keys, o.key]
                        : [o.key],
                    })
                  }
                />
                <span className="flex min-w-0 flex-1 flex-wrap items-start gap-x-2 gap-y-1">
                  <Label text={o.label} />
                  {o.key === q.recommended && (
                    <StatusLabel badge className="shrink-0 bg-surface-strong">
                      Recommandé
                    </StatusLabel>
                  )}
                </span>
                <Check className={'mt-0.5 size-4 shrink-0' + (checked ? '' : ' invisible')} />
              </label>
            );
          })}
        </div>
      )}
      {answer.keys.length > 0 && !multiple && (
        <div>
          <Button
            variant="outline"
            onClick={() => {
              writing.current = true;
              change({ ...answer, keys: [] });
            }}
          >
            Répondre autrement
          </Button>
        </div>
      )}
      {/* One element per nature: the meaning of a field never changes under the cursor. */}
      <label key={kind} className="grid gap-1.5 text-[0.8125rem] text-muted-foreground">
        {kind === 'Précision' ? 'Précision (facultative)' : kind}
        <Textarea
          ref={field}
          maxLength={4096}
          rows={2}
          value={answer.text ?? ''}
          onChange={(e) => change({ ...answer, text: e.currentTarget.value })}
        />
      </label>
    </div>
  );
}

function Version({ name, q }: { name: string; q: Prompt }) {
  const advice = recommendation(q);
  return (
    <div>
      <h4 className="m-0 text-xs font-medium text-muted-foreground">{name}</h4>
      <p className="m-0 text-[0.8125rem]/5 whitespace-pre-wrap text-foreground">{q.text}</p>
      {q.options.length > 0 && (
        <ul className="m-0 list-disc pl-5 text-[0.8125rem]/5">
          {q.options.map((o) => (
            <li key={o.key}>{o.label}</li>
          ))}
        </ul>
      )}
      {q.mode === 'multiple' && (
        <p className={note}>
          Entre {q.min} et {q.max} options
        </p>
      )}
      {advice && <p className={note}>Recommandation · {advice}</p>}
    </div>
  );
}

/** One question of the decision: what became of it, and what was typed for it. */
function Compared({ row: { label, before, now }, typed }: { row: Change; typed?: Answer }) {
  const given = now?.answer;
  const text = typed && before && display(before, typed);
  return (
    <section data-part="change" className={card}>
      <StatusLabel tone={label === 'Inchangée' || label === 'Encore ouverte' ? undefined : 'warning'}>
        {label}
      </StatusLabel>
      {label === 'Modifiée' && before && now ? (
        <>
          <Version name="Avant" q={before} />
          <Version name="Maintenant" q={now} />
        </>
      ) : (
        <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">
          {(now ?? before)?.text ?? 'Question indisponible'}
        </h3>
      )}
      {given && now && (
        <p className={note}>
          Réponse enregistrée{now.by ? ' · ' + now.by : ''} ·{' '}
          {display(now, { id: now.id, keys: given.key ? [given.key] : [], text: given.text })}
        </p>
      )}
      {text && <p className={note}>Ancienne saisie · {text}</p>}
    </section>
  );
}

function Changes({ now, old }: { now: Prompt[]; old?: Draft['previous'] }) {
  return (
    <div className="grid gap-2">
      {compare(old?.questions, now).map((row) => (
        <Compared
          key={row.id}
          row={row}
          typed={old?.answers[old.questions.findIndex((q) => q.id === row.id)]}
        />
      ))}
    </div>
  );
}

const changed = (
  <StatusLabel as="p" tone="warning" role="status">
    La décision a changé. Vérifie les réponses avant tout nouvel envoi.
  </StatusLabel>
);

function Conflict({
  view,
  old,
  open,
}: {
  view: Detail;
  old?: Draft['previous'];
  open: (id: string) => void;
}) {
  return (
    <>
      {changed}
      <h1 className={title}>Envoi suspendu</h1>
      {view.questions.length === 0 && <p className={note}>Cette décision n’est plus disponible.</p>}
      <Changes now={view.questions} old={old} />
      {!view.successor &&
        view.questions
          .filter((q) => q.status === 'open' && q.canReview !== false)
          .map((q) => (
            <div key={q.id}>
              <Button variant="outline" className="text-left wrap-anywhere" onClick={() => open(q.id)}>
                Revoir · {q.text}
              </Button>
            </div>
          ))}
    </>
  );
}

function Confirmation({ receipt }: { receipt: Receipt }) {
  return (
    <>
      <h1 role="status" className={title}>
        Réponses enregistrées
      </h1>
      {receipt.recipients.map((r) => (
        <p key={r.thread} className={note}>
          {r.label ?? 'Agent'} ·{' '}
          {
            {
              delivered: 'Réponses transmises',
              pending: 'En attente de transmission',
              unreachable: 'Agent indisponible',
            }[r.state]
          }
        </p>
      ))}
    </>
  );
}

/** One answer before sending: each choice, then the free text under its nature. */
function Response({ q, answer }: { q: Prompt; answer: Answer }) {
  return (
    <>
      {answer.keys.map((key) => (
        <p key={key} className="m-0 text-[0.8125rem]/5 whitespace-pre-wrap text-foreground">
          {q.options.find((o) => o.key === key)?.label}
        </p>
      ))}
      {answer.text?.trim() && (
        <div>
          <small className="text-xs text-muted-foreground">{nature(q, answer)}</small>
          <p className="m-0 text-[0.8125rem]/5 whitespace-pre-wrap text-foreground">{answer.text}</p>
        </div>
      )}
    </>
  );
}

/** Opened while disconnected: nothing to edit, only what this device already knows. */
function Offline({ sent, draft }: { sent: boolean; draft?: Draft }) {
  return (
    <>
      <StatusLabel as="p" tone="warning" role="status">
        {sent
          ? 'Hors connexion · Envoi à vérifier à la reconnexion'
          : 'Hors connexion · Les questions seront chargées à la reconnexion'}
      </StatusLabel>
      {draft && (
        <section data-part="saved" className="grid gap-2">
          <h2 className={note}>Brouillon enregistré · à vérifier à la reconnexion</h2>
          {draft.detail.questions.map((q, i) => (
            <div key={q.id} className={card}>
              <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">{q.text}</h3>
              <p className={note}>{display(q, draft.answers[i]) || 'Sans réponse'}</p>
            </div>
          ))}
        </section>
      )}
    </>
  );
}

interface Props {
  memory: Map<string, Draft>;
  scope: Scope;
  id: string;
  open: (id: string) => void;
  close: () => void;
  refresh: () => void;
}

export function Decision({ memory, scope, id, open, close, refresh }: Props) {
  const body = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLElement>(null);
  const live = useRef(false);
  const running = useRef(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const [unsaved, setUnsaved] = useState(false);
  const [draft, setDraft] = useState<Draft>();
  const [conflict, setConflict] = useState<Detail>();
  const [receipt, setReceipt] = useState<Receipt>();
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const key = slot(scope, id);
  const pending = key + ':pending';
  const cache = key + ':draft';
  const [operation, setOperation] = useState(() => localStorage.getItem(pending));
  const view = draft?.detail;
  const step = draft?.step;
  const count = view?.questions.length ?? 0;
  const reviewing = step === count;
  const next = scope.board.needsYou.questions.items.find((q) => q.actionable && q.id !== id)?.id;

  function save(d: Draft) {
    setDraft(d);
    try {
      localStorage.setItem(cache, JSON.stringify(d));
      memory.delete(id);
      setUnsaved(false);
    } catch {
      memory.set(id, d);
      setUnsaved(true);
    }
  }
  function forget(op: string) {
    if (localStorage.getItem(pending) === op) localStorage.removeItem(pending);
    setOperation(null);
  }
  function confirm(r: Receipt) {
    forget(r.operation);
    memory.delete(id);
    localStorage.removeItem(cache);
    setReceipt(r);
  }
  async function load() {
    if (running.current || scope.disabled) return;
    running.current = true;
    setBusy(true);
    setProblem('');
    try {
      const op = operation ?? receipt?.operation;
      const result = await exchange(scope, 'decision', op ? { epoch, operation: op } : { epoch, id });
      if (!live.current) return;
      if (result.state === 'committed') confirm(result);
      else if (result.state === 'absent' && op) {
        forget(op);
        setProblem('Aucun envoi enregistré. Recharge le brouillon pour le relire.');
      } else if (result.state === 'conflict') setConflict(result);
      else if (result.state === 'open') {
        setConflict(undefined);
        if (result.revision !== view?.revision) save(resume(scope, result, memory));
      }
    } catch {
      if (live.current) setProblem('Lecture impossible. Ton brouillon est conservé.');
    } finally {
      running.current = false;
      if (live.current) setBusy(false);
    }
  }

  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load();
  }, [scope.board, scope.disabled]);
  useLayoutEffect(() => {
    if (body.current) body.current.scrollTop = 0;
    heading.current?.focus();
  }, [step, conflict?.revision, receipt?.operation]);

  async function send() {
    if (
      !draft ||
      !reviewing ||
      running.current ||
      scope.board.paused ||
      scope.disabled ||
      operation ||
      conflict ||
      receipt ||
      problem
    )
      return;
    if (!draft.detail.questions.every((q, i) => ready(q, draft.answers[i]))) return;
    const op = operationId();
    try {
      localStorage.setItem(pending, op);
    } catch {
      setProblem('Envoi impossible. Libère de l’espace local pour enregistrer le suivi de cet envoi.');
      return;
    }
    setProblem('');
    setOperation(op);
    running.current = true;
    setBusy(true);
    try {
      const response = await exchange(scope, 'answer', {
        epoch,
        id,
        revision: draft.detail.revision,
        operation: op,
        answers: draft.answers.map((a) => ({ ...a, text: a.text?.trim() ? a.text : null })),
      });
      if (!live.current) return;
      if (response.state === 'committed') {
        confirm(response);
        refresh();
      } else {
        forget(op);
        setConflict(response);
        refresh();
      }
    } catch (error) {
      if (!live.current) return;
      if (error === 'rejected') {
        forget(op);
        setProblem('Envoi refusé. Vérifie la taille des réponses et l’état de Fleet.');
      } else setProblem('Réception à vérifier. Aucun renvoi automatique.');
    } finally {
      running.current = false;
      if (live.current) setBusy(false);
    }
  }

  const primary = receipt
    ? next && (
        <Button variant="default" onClick={() => open(next)}>
          Décision suivante
        </Button>
      )
    : conflict
      ? conflict.successor && (
          <Button variant="default" onClick={() => open(conflict.successor!)}>
            Ouvrir la version actuelle
          </Button>
        )
      : !operation &&
        draft &&
        view &&
        (reviewing ? (
          <Button
            variant="default"
            aria-disabled={busy || scope.disabled || scope.board.paused || !!problem}
            onClick={firstClick(() => void send())}
          >
            {count === 1 ? 'Envoyer la réponse' : 'Envoyer les ' + count + ' réponses'}
          </Button>
        ) : (
          <>
            {draft.step > 0 && (
              <Button
                variant="ghost"
                className="mr-auto"
                onClick={() => save({ ...draft, step: draft.step - 1 })}
              >
                Retour
              </Button>
            )}
            <Button
              variant="default"
              disabled={!ready(view.questions[draft.step], draft.answers[draft.step])}
              onClick={() => save({ ...draft, step: draft.step + 1 })}
            >
              {draft.step === count - 1 ? 'Relire' : 'Continuer'}
            </Button>
          </>
        ));
  const retry = (problem || operation) && !scope.disabled && (
    <Button variant="outline" disabled={busy} onClick={load}>
      {operation ? 'Vérifier l’envoi' : 'Recharger'}
    </Button>
  );

  return (
    <Dialog
      label="Décision"
      dismiss={receipt || conflict ? 'Fermer' : 'Plus tard'}
      close={close}
      focus={heading}
      body={body}
      className="h-[min(88vh,38rem)] max-h-none w-[min(94vw,34rem)]"
      header={
        <strong
          ref={heading}
          tabIndex={-1}
          aria-live="polite"
          className="block text-[0.8125rem]/5 font-semibold outline-none"
        >
          {view?.title ?? 'Décision'}
          {draft &&
            !conflict &&
            !receipt &&
            (reviewing ? ' · Relecture' : ' · ' + (draft.step + 1) + '/' + count)}
        </strong>
      }
      footer={
        (primary || retry) && (
          <>
            {retry}
            {primary}
          </>
        )
      }
    >
      <div className="grid gap-3.5">
        {scope.disabled && view && !operation && (
          <StatusLabel as="p" tone="warning">
            Hors connexion · Envoi suspendu
          </StatusLabel>
        )}
        {scope.board.paused && (
          <StatusLabel as="p" tone="warning">
            Fleet en pause · Envoi suspendu
          </StatusLabel>
        )}
        {unsaved && !receipt && (
          <StatusLabel as="p" tone="warning" role="status">
            Brouillon non enregistré. Garde cette fenêtre ouverte. Le brouillon sera perdu en changeant de
            source ou de base, ou si le tableau devient inaccessible.
          </StatusLabel>
        )}
        {problem && (
          <StatusLabel as="p" tone="warning" role="status">
            {problem}
          </StatusLabel>
        )}
        {receipt ? (
          <Confirmation receipt={receipt} />
        ) : conflict ? (
          <Conflict
            view={conflict}
            old={draft && { questions: draft.detail.questions, answers: draft.answers }}
            open={(target) => (target === id ? void load() : open(target))}
          />
        ) : scope.disabled && (operation || !view) ? (
          <Offline sent={!!operation} draft={peek(scope, id, memory)} />
        ) : operation ? (
          <p className={note}>Vérification de l’envoi…</p>
        ) : draft && view ? (
          <>
            {draft.previous && (
              <>
                {changed}
                <Disclosure summary="Voir les changements">
                  <Changes now={view.questions} old={draft.previous} />
                </Disclosure>
              </>
            )}
            {view.cost && <p className={note}>{view.cost}</p>}
            {reviewing ? (
              <>
                <h1 className={title}>Relis tes réponses</h1>
                {view.questions.map((q, i) => (
                  <section key={q.id} className={card}>
                    <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">{q.text}</h3>
                    <Response q={q} answer={draft.answers[i]} />
                    <div className="mt-1">
                      <Button
                        variant="outline"
                        aria-label={'Modifier la réponse ' + (i + 1)}
                        onClick={() => save({ ...draft, step: i })}
                      >
                        Modifier
                      </Button>
                    </div>
                  </section>
                ))}
              </>
            ) : (
              <Question
                key={draft.step}
                q={view.questions[draft.step]}
                answer={draft.answers[draft.step]}
                change={(a) => {
                  const answers = draft.answers.slice();
                  answers[draft.step] = a;
                  const edits = draft.edits?.slice() ?? draft.answers.map(() => 0);
                  edits[draft.step] = Math.max(Date.now(), edits[draft.step] + 1);
                  save({ ...draft, answers, edits });
                }}
              />
            )}
          </>
        ) : (
          busy && <p className={note}>Lecture en cours…</p>
        )}
      </div>
    </Dialog>
  );
}
