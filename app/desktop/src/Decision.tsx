import { useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { exchange, operationId } from './dialogue';
import {
  display,
  peek,
  ready,
  resume,
  slot,
  type Answer,
  type Draft,
  type Prompt,
  type Receipt,
  type Detail,
} from './decisions';
import type { Scope } from './desktop';
import { openModal } from './modal';

function recommendation(q: Prompt) {
  return q.options.find((o) => o.key === q.recommended)?.label ?? q.recommendedText;
}

function Question({ q, answer, change }: { q: Prompt; answer: Answer; change: (a: Answer) => void }) {
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  return (
    <>
      <p>
        {q.project} · {q.asker}
      </p>
      <h1>{q.text}</h1>
      {advice && (
        <p>
          Je recommande « {advice} ». {q.reason}
        </p>
      )}
      {q.comparison && (
        <Disclosure summary="Comparer les options">
          <p>{q.comparison}</p>
        </Disclosure>
      )}
      {multiple && (
        <p>
          Choisis entre {q.min} et {q.max} options.
        </p>
      )}
      {q.options.map((o) => {
        const checked = answer.keys.includes(o.key);
        return (
          <label key={o.key} className="choice">
            <input
              type={multiple ? 'checkbox' : 'radio'}
              name="choice"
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
            <span>{o.label}</span>
          </label>
        );
      })}
      {answer.keys.length > 0 && !multiple && (
        <Button variant="outline" onClick={() => change({ ...answer, keys: [] })}>
          Répondre autrement
        </Button>
      )}
      <label>
        {answer.keys.length || multiple ? 'Précision (facultative)' : 'Ta réponse'}
        <Textarea
          className="mt-1.5"
          maxLength={4096}
          rows={2}
          value={answer.text ?? ''}
          onChange={(e) => change({ ...answer, text: e.currentTarget.value })}
        />
      </label>
    </>
  );
}

function Changed({ view, old }: { view: Detail; old?: Draft['previous'] }) {
  return (
    <>
      <StatusLabel as="p" tone="warning" role="status">
        La décision a changé. Vérifie les réponses avant tout nouvel envoi.
      </StatusLabel>
      {old && (
        <Disclosure summary="Voir les changements">
          {old.questions.map((q, i) => {
            const newer = view.questions.find((v) => v.id === q.id);
            const text = display(q, old.answers[i]);
            if (
              newer?.seen === q.seen &&
              newer?.mode === q.mode &&
              newer?.min === q.min &&
              newer?.max === q.max
            )
              return null;
            return (
              <section key={q.id}>
                <h3>Avant · {q.text}</h3>
                <p>{q.options.map((o) => o.label).join(' · ')}</p>
                {recommendation(q) && <p>Recommandation · {recommendation(q)}</p>}
                {text && <p>Ancienne saisie · {text}</p>}
              </section>
            );
          })}
          <h3>Maintenant</h3>
          {view.questions.map((q) => (
            <p key={q.id}>
              {q.text} {q.options.map((o) => o.label).join(' · ')}
              {recommendation(q) && ' · Recommandation · ' + recommendation(q)}
            </p>
          ))}
        </Disclosure>
      )}
    </>
  );
}

function Outcome({ view, open }: { view: Detail; open: (id: string) => void }) {
  return (
    <>
      <h1>Envoi suspendu</h1>
      {view.questions.length === 0 && <p>Cette décision n’est plus disponible.</p>}
      {view.questions.map((q) => {
        const a = q.answer;
        return (
          <section key={q.id}>
            <h3>{q.text ?? 'Question indisponible'}</h3>
            {a ? (
              <p>
                Réponse enregistrée{q.by ? ' · ' + q.by : ''} ·{' '}
                {display(q, { id: q.id, keys: a.key ? [a.key] : [], text: a.text })}
              </p>
            ) : (
              <p>
                {q.status === 'open'
                  ? q.canReview === false
                    ? 'Reprise par les agents'
                    : 'Encore ouverte'
                  : q.status === 'withdrawn'
                    ? 'Retirée'
                    : 'Indisponible'}
              </p>
            )}
          </section>
        );
      })}
      {view.successor ? (
        <Button variant="default" onClick={() => open(view.successor!)}>
          Ouvrir la version actuelle
        </Button>
      ) : (
        view.questions
          .filter((q) => q.status === 'open' && q.canReview !== false)
          .map((q) => (
            <Button
              key={q.id}
              variant="outline"
              className="mb-2 flex text-left wrap-anywhere"
              onClick={() => open(q.id)}
            >
              Revoir · {q.text}
            </Button>
          ))
      )}
    </>
  );
}

function Confirmation({ receipt }: { receipt: Receipt }) {
  return (
    <>
      <h1 role="status">Réponses enregistrées</h1>
      {receipt.recipients.map((r) => (
        <p key={r.thread}>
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
        <section data-part="saved">
          <h2>Brouillon enregistré · à vérifier à la reconnexion</h2>
          {draft.detail.questions.map((q, i) => (
            <div key={q.id}>
              <h3>{q.text}</h3>
              <p>{display(q, draft.answers[i]) || 'Sans réponse'}</p>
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
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLDivElement>(null);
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
    const shut = openModal(dialog.current!);
    return () => {
      live.current = false;
      shut();
    };
  }, []);
  useLayoutEffect(() => {
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load();
  }, [scope.board, scope.disabled]);
  useLayoutEffect(() => {
    if (dialog.current) dialog.current.scrollTop = 0;
    title.current?.focus({ preventScroll: true });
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

  return (
    <dialog ref={dialog} className="decision" aria-label="Décision" onCancel={close}>
      <div className="subject" tabIndex={-1} ref={title}>
        <strong aria-live="polite">
          {view?.title ?? 'Décision'}
          {draft &&
            !conflict &&
            !receipt &&
            (reviewing ? ' · Relecture' : ' · ' + (draft.step + 1) + '/' + count)}
        </strong>
        <Button variant="ghost" onClick={close}>
          {receipt || conflict ? 'Fermer' : 'Plus tard'}
        </Button>
      </div>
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
        <>
          <Confirmation receipt={receipt} />
          {next && (
            <Button variant="default" onClick={() => open(next)}>
              Décision suivante
            </Button>
          )}
        </>
      ) : conflict ? (
        <>
          <Changed
            view={conflict}
            old={draft ? { questions: draft.detail.questions, answers: draft.answers } : undefined}
          />
          <Outcome view={conflict} open={(target) => (target === id ? void load() : open(target))} />
        </>
      ) : scope.disabled && (operation || !view) ? (
        <Offline sent={!!operation} draft={peek(scope, id, memory)} />
      ) : operation ? (
        <p>Vérification de l’envoi…</p>
      ) : draft && view ? (
        <>
          {draft.previous && <Changed view={view} old={draft.previous} />}
          {view.cost && <p>{view.cost}</p>}
          {reviewing ? (
            <>
              <h1>Relis tes réponses</h1>
              {view.questions.map((q, i) => (
                <section key={q.id}>
                  <h3>{q.text}</h3>
                  <p>{display(q, draft.answers[i])}</p>
                  <Button
                    variant="outline"
                    aria-label={'Modifier la réponse ' + (i + 1)}
                    onClick={() => save({ ...draft, step: i })}
                  >
                    Modifier
                  </Button>
                </section>
              ))}
              <div className="actions">
                <Button
                  variant="default"
                  aria-disabled={busy || scope.disabled || scope.board.paused || !!problem}
                  onClick={send}
                >
                  {count === 1 ? 'Envoyer la réponse' : 'Envoyer les ' + count + ' réponses'}
                </Button>
              </div>
            </>
          ) : (
            <>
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
              <div className="actions">
                {draft.step > 0 && (
                  <Button variant="ghost" onClick={() => save({ ...draft, step: draft.step - 1 })}>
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
              </div>
            </>
          )}
        </>
      ) : (
        busy && <p>Lecture en cours…</p>
      )}
      {(problem || operation) && !scope.disabled && (
        <Button variant="outline" disabled={busy} onClick={load}>
          {operation ? 'Vérifier l’envoi' : 'Recharger'}
        </Button>
      )}
    </dialog>
  );
}
