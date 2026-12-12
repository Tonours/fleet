import { useLayoutEffect, useRef, useState } from 'react';
import { exchange, operationId } from './dialogue';
import {
  display,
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
        <details>
          <summary>Comparer les options</summary>
          <p>{q.comparison}</p>
        </details>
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
        <button onClick={() => change({ ...answer, keys: [] })}>Répondre autrement</button>
      )}
      <label>
        {answer.keys.length || multiple ? 'Précision (facultative)' : 'Ta réponse'}
        <textarea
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
      <p className="warning" role="status">
        La décision a changé. Vérifie les réponses avant tout nouvel envoi.
      </p>
      {old && (
        <details>
          <summary>Voir les changements</summary>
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
        </details>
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
        <button onClick={() => open(view.successor!)}>Ouvrir la version actuelle</button>
      ) : (
        view.questions
          .filter((q) => q.status === 'open' && q.canReview !== false)
          .map((q) => (
            <button key={q.id} onClick={() => open(q.id)}>
              Revoir · {q.text}
            </button>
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
    const node = dialog.current!;
    node.showModal();
    return () => {
      live.current = false;
      node.close();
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
        <button onClick={close}>{receipt || conflict ? 'Fermer' : 'Plus tard'}</button>
      </div>
      {scope.disabled && <p className="warning">Hors connexion · Envoi suspendu</p>}
      {scope.board.paused && <p className="warning">Fleet en pause · Envoi suspendu</p>}
      {unsaved && !receipt && (
        <p className="warning" role="status">
          Brouillon non enregistré. Garde cette fenêtre ouverte. Le brouillon sera perdu en changeant de
          source ou de base, ou si le tableau devient inaccessible.
        </p>
      )}
      {problem && <p role="status">{problem}</p>}
      {receipt ? (
        <>
          <Confirmation receipt={receipt} />
          {next && <button onClick={() => open(next)}>Décision suivante</button>}
        </>
      ) : conflict ? (
        <>
          <Changed
            view={conflict}
            old={draft ? { questions: draft.detail.questions, answers: draft.answers } : undefined}
          />
          <Outcome view={conflict} open={(target) => (target === id ? void load() : open(target))} />
        </>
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
                  <button
                    aria-label={'Modifier la réponse ' + (i + 1)}
                    onClick={() => save({ ...draft, step: i })}
                  >
                    Modifier
                  </button>
                </section>
              ))}
              <div className="actions">
                <button
                  className="primary"
                  aria-disabled={busy || scope.disabled || scope.board.paused || !!problem}
                  onClick={send}
                >
                  {count === 1 ? 'Envoyer la réponse' : 'Envoyer les ' + count + ' réponses'}
                </button>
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
                  <button onClick={() => save({ ...draft, step: draft.step - 1 })}>Retour</button>
                )}
                <button
                  className="primary"
                  disabled={!ready(view.questions[draft.step], draft.answers[draft.step])}
                  onClick={() => save({ ...draft, step: draft.step + 1 })}
                >
                  {draft.step === count - 1 ? 'Relire' : 'Continuer'}
                </button>
              </div>
            </>
          )}
        </>
      ) : (
        busy && <p>Lecture en cours…</p>
      )}
      {(problem || operation) && !scope.disabled && (
        <button disabled={busy} onClick={load}>
          {operation ? 'Vérifier l’envoi' : 'Recharger'}
        </button>
      )}
    </dialog>
  );
}
