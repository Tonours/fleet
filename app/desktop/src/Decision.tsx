import { OptionPreview, previewHeight, useOptionImages } from './OptionPreview';
import { compareQuestions, dateLabel } from './board';
import { Check, Clock3, CornerDownRight, MessageCircle } from 'lucide-react';
import { useId, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Textarea } from '#components/ui/textarea';
import { exchange, operationId } from './dialogue';
import {
  compare,
  compatibleImages,
  display,
  nature,
  peek,
  predecessors,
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

export function questionTitle(text: string) {
  return text.length > 180
    ? 'mt-3 mb-4 text-xl/7 min-[64rem]:text-2xl/8 font-semibold whitespace-pre-wrap'
    : decisionTitle;
}

export const decisionTitle =
  'mt-3 mb-4 text-[clamp(1.625rem,2.1vw,2.5625rem)] leading-[1.18] font-semibold tracking-[-0.035em] text-balance';
const title = 'm-0 text-base/6 font-semibold @max-[20rem]:text-sm/5 whitespace-pre-wrap text-foreground';
const note = 'm-0 text-[0.8125rem]/5 whitespace-pre-wrap text-muted-foreground';
const card = 'grid gap-1 rounded-md border border-border px-3 py-2.5';

function DecisionTiming({ deadline, at }: { deadline?: number | null; at: string }) {
  if (deadline == null || !Number.isFinite(new Date(deadline).getTime())) {
    return (
      <StatusLabel as="p" tone="attention" className="m-0 font-semibold">
        À décider
      </StatusLabel>
    );
  }
  return (
    <time
      dateTime={new Date(deadline).toISOString()}
      data-tone="attention"
      className="flex items-center gap-2 text-[1.0625rem]/6 font-semibold whitespace-normal text-attention"
    >
      <Clock3 aria-hidden className="size-5 shrink-0" />
      {deadline <= Date.parse(at) ? 'Échéance dépassée · ' : 'À décider avant '}
      {dateLabel(deadline, at)}
    </time>
  );
}

/**
 * The words of an option, unchanged. What follows the first line break describes it;
 * a long title that wraps stays a title, which `first-line:` would not know.
 */
function Label({ text }: { text: string }) {
  const end = text.indexOf('\n');
  return (
    <span className="min-w-0 whitespace-pre-wrap">
      {end < 0 ? text : text.slice(0, end)}
      {end >= 0 && (
        <span className="text-[0.8125rem]/5 font-normal text-muted-foreground">{text.slice(end)}</span>
      )}
    </span>
  );
}

function Question({
  q,
  answer,
  change,
  desk,
}: {
  desk?: boolean;
  q: Prompt;
  answer: Answer;
  change: (a: Answer) => void;
}) {
  const choice = useId();
  const images = useOptionImages(q);
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  const advised = q.options.some((o) => o.key === q.recommended);
  const field = useRef<HTMLTextAreaElement>(null);
  const [writingDetail, expand] = useState(false);
  const expanded = writingDetail || !desk || !q.options.length || !!answer.text;
  const writing = useRef(false);
  const kind = nature(q, answer);
  useLayoutEffect(() => {
    if (writing.current) field.current?.focus();
    writing.current = false;
  }, [kind, expanded]);
  return (
    <div className="grid gap-3.5">
      {!desk && (
        <div className="grid gap-1">
          <p className={note}>
            {q.project} · {q.asker}
          </p>
          <h1 className={title}>{q.text}</h1>
        </div>
      )}
      {desk && advice && (
        <p className="m-0 text-sm/6 text-foreground">
          <strong>Je recommande « {advice} ».</strong> {q.reason}
        </p>
      )}
      {!desk && advice && !advised && <p className={note}>Recommandation · {advice}</p>}
      {q.reason && (!desk || !advice) && (
        <p className={note}>
          {advice ? 'Pourquoi cette recommandation' : 'Raison'} · {q.reason}
        </p>
      )}
      {multiple && (
        <p className={note} aria-live="polite">
          Choisis entre {q.min} et {q.max} options · {answer.keys.length} choisie
          {answer.keys.length > 1 ? 's' : ''}
        </p>
      )}
      {q.options.length > 0 && (
        <div
          role={multiple ? 'group' : 'radiogroup'}
          aria-label={q.text}
          className={
            images !== undefined
              ? 'grid grid-cols-1 gap-5 min-[64rem]:grid-cols-2'
              : desk
                ? 'grid divide-y divide-border border-y border-border'
                : 'grid gap-2'
          }
        >
          {q.options.map((o, index) => {
            const checked = answer.keys.includes(o.key);
            return (
              <div key={o.key} className="min-w-0">
                {images === null && <div aria-hidden className={previewHeight} />}
                {images && <OptionPreview {...images[index]} label={o.label.split('\n')[0]} />}
                <label
                  data-part="option"
                  className={
                    desk
                      ? 'flex cursor-pointer items-start gap-3 px-1 py-3.5 text-[0.9375rem]/5 font-semibold text-foreground hover:bg-surface-subtle has-checked:bg-secondary'
                      : 'flex cursor-pointer items-start gap-2.5 rounded-md border border-border px-3 py-2.5 text-sm/5 text-foreground hover:bg-surface-subtle has-checked:border-foreground has-checked:bg-secondary'
                  }
                >
                  <input
                    type={multiple ? 'checkbox' : 'radio'}
                    name={choice}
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
                    {!desk && o.key === q.recommended && (
                      <StatusLabel badge className="shrink-0 bg-surface-strong">
                        Recommandé
                      </StatusLabel>
                    )}
                  </span>
                  <Check className={'mt-0.5 size-4 shrink-0' + (checked ? '' : ' invisible')} />
                </label>
              </div>
            );
          })}
        </div>
      )}
      {q.comparison && (
        <Disclosure summary="Comparer les options">
          <p className={note}>{q.comparison}</p>
        </Disclosure>
      )}
      {answer.keys.length > 0 && !multiple && expanded && (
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
      {!expanded ? (
        <div>
          <Button
            variant="ghost"
            onClick={() => {
              writing.current = true;
              expand(true);
            }}
          >
            <MessageCircle className="size-4" />
            {kind === 'Précision' ? 'Ajouter une précision' : 'Proposer une autre réponse'}
          </Button>
        </div>
      ) : (
        <label key={kind} className="grid gap-1.5 text-[0.8125rem] text-muted-foreground">
          {kind === 'Précision' ? 'Précision (facultative)' : kind}
          <Textarea
            ref={field}
            onFocus={() => expand(true)}
            maxLength={4096}
            rows={2}
            value={answer.text ?? ''}
            onChange={(e) => change({ ...answer, text: e.currentTarget.value })}
          />
        </label>
      )}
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
          {!compatibleImages(before, now) && <p className={note}>Les aperçus ont changé.</p>}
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

export interface DeskReturn {
  id: string;
  draft?: Draft;
  conflict?: Detail;
  refused: string;
}

interface Props {
  returned?: DeskReturn;
  committed?: string[];
  onCommit?: (id: string) => void;
  idle?: boolean;
  memory: Map<string, Draft>;
  scope: Scope;
  id: string;
  open: (id: string) => void;
}
type Presentation =
  | { inline: string; close?: never; refresh?: never }
  | { inline?: undefined; close: (state: DeskReturn, next?: string) => void; refresh: () => void };

export function Decision({
  memory, scope, id, open: show, close, refresh, inline, idle, returned, onCommit, committed,
}: Props & Presentation) {
  const body = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLElement>(null);
  const inlineHeading = useRef<HTMLHeadingElement>(null);
  const moveFocus = useRef(false);
  const live = useRef(false);
  const running = useRef(false);
  const reading = useRef(0);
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
  // Workspace owns pending recovery. Only a dialog can query its receipt.
  const [operation, setOperation] = useState(() => inline === undefined ? localStorage.getItem(pending) : null);
  const [refused, setRefused] = useState('');
  const view = draft?.detail;
  const context = conflict ?? view;
  const waiting = [
    ...new Set(context?.questions.filter((q) => context.waiting?.includes(q.thread)).map((q) => q.asker)),
  ];
  const step = draft?.step;
  const count = view?.questions.length ?? 0;
  const reviewing = step === count;
  const items = scope.board.needsYou.questions.items;
  const previousProject = view?.questions[0]?.project;
  const next =
    receipt && !scope.disabled && !items.some((q) => q.id && (q.id === id || committed?.includes(q.id)))
      ? [...items].sort(compareQuestions).find((q) => q.actionable && q.id)
      : undefined;

  const other = next && items.filter(q => q.actionable && q.id && q.project === previousProject).sort(compareQuestions)[0];
  const tied = other && (other.priority ?? 2) === (next?.priority ?? 2);

  function open(next: string) {
    if (close) close({ id, draft, conflict, refused }, next);
    else show(next);
  }

  function save(d: Draft) {
    if (inline !== undefined && draft && draft.step !== d.step) moveFocus.current = true;
    if (
      inline === undefined &&
      d.previous &&
      d !== draft &&
      draft &&
      draft.detail.revision === d.detail.revision
    ) {
      d = { ...d, checkedRevision: d.detail.revision };
    }
    setDraft(d);
    try {
      localStorage.setItem(
        cache,
        JSON.stringify(d, (key, value) => (key === 'png' ? undefined : value)),
      );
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
    // Recovery by operation has no loaded view. Read the lineage before clearing its draft.
    const detail = view ?? peek(scope, id, memory)?.detail;
    if (detail?.id === id) {
      for (const prior of predecessors(detail)) onCommit?.(prior);
      for (const question of detail.questions) onCommit?.(question.id);
    }
    setRefused('');
    forget(r.operation);
    memory.delete(id);
    localStorage.removeItem(cache);
    setReceipt(r);
    onCommit?.(id);
  }
  async function load() {
    if (idle || running.current || scope.disabled) return;
    const request = ++reading.current;
    running.current = true;
    setBusy(true);
    setProblem('');
    try {
      const op = operation ?? receipt?.operation;
      const result = await exchange(scope, 'decision', op ? { epoch, operation: op } : { epoch, id });
      if (!live.current || request !== reading.current) return;
      if (result.state === 'committed') confirm(result);
      else if (result.state === 'absent' && op) {
        forget(op);
        setProblem('Aucun envoi enregistré. Recharge le brouillon pour le relire.');
      } else if (result.state === 'conflict') setConflict(result);
      else if (result.state === 'open') {
        setConflict(undefined);
        const current = returned?.id === id && returned.draft ? returned.draft.detail : view;
        if (result.revision !== current?.revision) {
          // Preserve the decoded comparison and its open zoom across a change in timing alone.
          if (current && JSON.stringify(current.questions) === JSON.stringify(result.questions))
            result.questions = current.questions;
          const restored = resume(scope, result, memory);
          // Browsing decisions is read-only until the owner actually edits one.
          if (inline !== undefined) {
            setDraft(restored);
            setUnsaved(memory.has(id));
          } else save(restored);
        }
      }
    } catch {
      if (live.current && request === reading.current) setProblem('Lecture impossible. Ton brouillon est conservé.');
    } finally {
      if (request === reading.current) {
        running.current = false;
        if (live.current) setBusy(false);
      }
    }
  }

  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    if (idle) {
      // Ignore any private read started before the dialog took over.
      reading.current++;
      running.current = false;
      setBusy(false);
    }
    if (returned?.id !== id || (!returned.draft && !returned.conflict)) return;
    // The dialog has seen a possibly newer revision, including its private images.
    const latest = returned.draft;
    if (latest) {
      setDraft(view?.revision === latest.detail.revision ? { ...latest, detail: view } : latest);
      setUnsaved(memory.has(id));
      setProblem('');
    }
    setConflict(returned.conflict);
    setRefused(returned.refused);
  }, [idle, returned]);
  useLayoutEffect(() => {
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load();
  }, [scope.board, scope.disabled, idle]);
  useLayoutEffect(() => {
    if (body.current) body.current.scrollTop = 0;
    heading.current?.focus();
    if (moveFocus.current) {
      inlineHeading.current?.focus();
      moveFocus.current = false;
    }
  }, [step, conflict?.revision, receipt?.operation]);

  async function send() {
    if (inline !== undefined) return;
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
    setRefused('');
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
        // Inactive conflicts omit these facts. Absence is not a new deadline or an empty queue.
        const changed =
          response.waiting != null &&
          ((response.deadline ?? null) !== (draft.detail.deadline ?? null) ||
            JSON.stringify(response.waiting) !== JSON.stringify(draft.detail.waiting ?? []));
        setRefused(changed ? 'Envoi non effectué. Le contexte a changé. Relis tes réponses.' : 'Envoi non effectué.');
        setConflict(response);
        refresh();
      }
    } catch (error) {
      if (!live.current) return;
      if (error === 'rejected') {
        forget(op);
        setRefused('Envoi refusé. Vérifie la taille des réponses et l’état de Fleet.');
      } else setProblem('Réception à vérifier. Aucun renvoi automatique.');
    } finally {
      running.current = false;
      if (live.current) setBusy(false);
    }
  }

  const question = draft && view && !reviewing && (
    <Question
      key={view.questions[draft.step].id + view.questions[draft.step].seen + ':' + draft.step}
      desk={inline !== undefined}
      q={view.questions[draft.step]}
      answer={draft.answers[draft.step]}
      change={(a) => {
        setRefused('');
        const answers = draft.answers.slice();
        answers[draft.step] = a;
        const edits = draft.edits?.slice() ?? draft.answers.map(() => 0);
        edits[draft.step] = Math.max(Date.now(), edits[draft.step] + 1);
        save({ ...draft, answers, edits });
      }}
    />
  );

  if (inline !== undefined) {
    const changed = draft?.previous && draft.checkedRevision !== view?.revision;
    const current =
      draft && !reviewing && !conflict && !operation && !changed
        ? draft.detail.questions[draft.step]
        : undefined;
    return (
      <div data-part="inline-decision" aria-busy={busy}>
        <DecisionTiming deadline={current ? view?.deadline : undefined} at={scope.board.at} />
        <h1 ref={inlineHeading} tabIndex={-1} className={questionTitle(current?.text ?? inline)}>
          {current?.text ?? inline}
        </h1>
        {draft && (problem || scope.disabled) && (
          <StatusLabel as="p" tone="warning" role="status">
            {problem || 'Hors connexion · Envoi suspendu'}
          </StatusLabel>
        )}
        {unsaved && (
          <StatusLabel as="p" tone="warning">
            Brouillon en mémoire uniquement. Garde cette fenêtre ouverte.
          </StatusLabel>
        )}
        {refused && <StatusLabel as="p" tone="warning" role="status">{refused}</StatusLabel>}
        {current && draft ? (
          <>
            <div data-part="decision-context" className="mb-5 grid gap-1 text-[0.9375rem]/5">
              {waiting.length > 0 ? (
                <p className="m-0 text-[0.9375rem]/5 text-muted-foreground">
                  {new Intl.ListFormat('fr').format(waiting)}
                  {waiting.length === 1 ? ' attend ton choix' : ' attendent ton choix'}
                </p>
              ) : !view?.cost && (
                <p className="m-0 text-muted-foreground">
                  {current.asker} demande ton avis. La suite du travail n’est pas précisée.
                </p>
              )}
              {view?.cost && (
                <p className="m-0 flex items-start gap-2 text-[0.9375rem]/5 font-semibold text-foreground">
                  <CornerDownRight aria-hidden className="size-5 shrink-0" />
                  <span>{view.cost}</span>
                </p>
              )}
            </div>
            {question}
            <div className="mt-4 flex flex-wrap items-center gap-3">
              <Button
                variant="default"
                disabled={!ready(current, draft.answers[draft.step])}
                onClick={() => {
                  const step = draft.step + 1;
                  save({ ...draft, step });
                  if (step === count) open(id);
                }}
              >
                {draft.step + 1 === count ? 'Relire' : 'Continuer'}
              </Button>
              {draft.step > 0 && (
                <Button variant="ghost" onClick={() => save({ ...draft, step: draft.step - 1 })}>
                  Retour
                </Button>
              )}
              <span className="text-[0.8125rem] text-muted-foreground">
                Question {draft.step + 1} sur {count}
              </span>
            </div>
          </>
        ) : draft && !operation && (reviewing || changed || conflict) ? (
          <div className="grid gap-3">
            <p role="status">
              {conflict || changed
                ? 'La question a changé. Vérifie la nouvelle version.'
                : 'Brouillon à relire'}
            </p>
            {conflict || changed ? (
              <Changes
                now={conflict?.questions ?? draft.detail.questions}
                old={draft.previous ?? { questions: draft.detail.questions, answers: draft.answers }}
              />
            ) : (
              draft.detail.questions.map((q, i) => (
                <section key={q.id} className="grid gap-1 border-b border-border pb-3">
                  <h3 className="text-sm font-semibold">{q.text}</h3>
                  <Response q={q} answer={draft.answers[i]} />
                </section>
              ))
            )}
            <div>
              <Button variant="default" onClick={() => open(id)}>
                {conflict || changed ? 'Vérifier la version' : 'Reprendre la relecture'}
              </Button>
            </div>
          </div>
        ) : (
          <p role="status">
            {problem ||
              (busy
                ? 'Lecture en cours…'
                : reviewing
                  ? 'Brouillon à relire'
                  : 'Ouvre la décision pour vérifier sa version.')}
          </p>
        )}
      </div>
    );
  }

  const primary = receipt
    ? next && (
        <Button variant="default" onClick={() => open(next.id!)}>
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
      close={() => close({ id, draft, conflict, refused })}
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
        {refused && (
          <StatusLabel as="p" tone="warning" role="status">
            {refused}
          </StatusLabel>
        )}
        {!receipt && !operation && context && (waiting.length > 0 || context.deadline != null) && (
          <p className={note}>
            {waiting.length > 0 && <>En attente · {waiting.join(', ')} </>}
            {context.deadline != null && <>Échéance · {dateLabel(context.deadline, scope.board.at)}</>}
          </p>
        )}
        {receipt ? (
          <>
            <Confirmation receipt={receipt} />
            {previousProject && next?.project && next.project !== previousProject && (
              <p>
                {next.project} passe en premier{' '}
                {!other ? 'selon l’ordre des demandes visibles.' :
                  tied ? (next.createdAt && other.createdAt && next.createdAt !== other.createdAt
                    ? 'car sa demande est plus ancienne à priorité égale.' : 'selon l’ordre des demandes de même priorité.') :
                  next.priorityReason === 'deadline'
                  ? 'en raison de son échéance.'
                  : next.priorityReason === 'blocked'
                    ? 'pour débloquer un agent.'
                    : 'car sa demande a une priorité supérieure.'}
              </p>
            )}
          </>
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
              question
            )}
          </>
        ) : (
          busy && <p className={note}>Lecture en cours…</p>
        )}
      </div>
    </Dialog>
  );
}
