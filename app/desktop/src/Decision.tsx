import { localStore } from './localKeys';
import { usePoll } from './pollClock';
import { QuestionHeading } from './Titles';
import { OptionPreview, previewHeight, useOptionImages } from './OptionPreview';
import { compareQuestions, dateLabel } from './board';
import { Check, Clock3, CornerDownRight, MessageCircle, PenLine } from 'lucide-react';
import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject, type Ref } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Kbd } from '#components/ui/kbd';
import { Textarea } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { exchange, operationId } from './dialogue';
import { bringBack, broughtBack } from './inView';
import { useSingleKeys } from './singleKeys';
import { takeFirstDecision } from './firstDecision';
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

const title = 'm-0 text-base/6 font-semibold @max-[20rem]:text-sm/5 whitespace-pre-wrap text-foreground';
const note = 'm-0 text-sm whitespace-pre-wrap text-muted-foreground';
const limit = 'm-0 text-sm/5 whitespace-pre-wrap text-muted-foreground';
const card = 'grid gap-1 rounded-md border border-border p-3';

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
      className="flex items-center gap-2 text-sm font-semibold whitespace-normal text-foreground"
    >
      <Clock3 aria-hidden className="size-4 shrink-0 text-attention" />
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
        <span className="text-sm/5 font-normal text-muted-foreground">{text.slice(end)}</span>
      )}
    </span>
  );
}

function orderedOptions(q: Prompt, images: ReturnType<typeof useOptionImages>) {
  // Always pair each option with its decoded render by stable option key BEFORE reordering.
  const entries = q.options.map((option, originalIndex) => ({
    option,
    image: images ? images[originalIndex] : undefined,
  }));
  if (!q.recommended) return entries;
  const preferred = entries.filter((entry) => entry.option.key === q.recommended);
  if (!preferred.length) return entries;
  return [...preferred, ...entries.filter((entry) => entry.option.key !== q.recommended)];
}

function Question({
  q,
  answer,
  change,
  desk,
  onSubmitShortcut,
  keyHandlerRef,
}: {
  desk?: boolean;
  q: Prompt;
  answer: Answer;
  change: (a: Answer) => void;
  onSubmitShortcut?: () => void;
  keyHandlerRef?: RefObject<((e: KeyboardEvent<HTMLElement>) => void) | null>;
}) {
  const choice = useId();
  const images = useOptionImages(q);
  const ordered = orderedOptions(q, images);
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  const advised = q.options.some((o) => o.key === q.recommended);
  const field = useRef<HTMLTextAreaElement>(null);
  const groupRef = useRef<HTMLDivElement>(null);
  const [customOpen, setCustomOpen] = useState(
    () => !multiple && q.options.length > 0 && answer.keys.length === 0 && !!answer.text,
  );
  const [noteOpen, setNoteOpen] = useState(
    () => (multiple || answer.keys.length > 0) && !!answer.text,
  );
  const writing = useRef(false);
  const kind = nature(q, answer);
  // Dialogs expose free text immediately. Keep the same textarea through the first keystroke.
  const isCustomActive =
    !multiple && q.options.length > 0 && (customOpen || (answer.keys.length === 0 && (!desk || !!answer.text)));
  const showDetailField = q.options.length === 0 || (!desk && !isCustomActive) || noteOpen || (answer.keys.length > 0 && !!answer.text);

  useLayoutEffect(() => {
    if (writing.current) field.current?.focus();
    writing.current = false;
  }, [kind, isCustomActive, showDetailField]);

  function toggleOption(key: string) {
    const checked = answer.keys.includes(key);
    if (!multiple) setCustomOpen(false);
    change({
      ...answer,
      keys: multiple
        ? checked
          ? answer.keys.filter((k) => k !== key)
          : [...answer.keys, key]
        : [key],
    });
    // Once drawn: a pick can add a line to the question.
    requestAnimationFrame(() => groupRef.current && bringBack(groupRef.current));
  }

  function openCustom() {
    writing.current = true;
    setCustomOpen(true);
    setNoteOpen(false);
    if (answer.keys.length > 0) change({ ...answer, keys: [] });
  }

  function handleKeyDown(e: KeyboardEvent<HTMLElement>) {
    if (
      e.nativeEvent.isComposing ||
      e.defaultPrevented ||
      e.metaKey ||
      e.ctrlKey ||
      e.altKey ||
      e.shiftKey ||
      e.repeat
    )
      return;
    if (!(e.target instanceof HTMLElement)) return;

    if (desk && /^[1-9]$/.test(e.key) && ordered.length > 0) {
      const idx = Number(e.key) - 1;
      const choice = groupRef.current?.querySelectorAll<HTMLElement>('input[data-option-input], button[data-option-other]')[idx];
      if (choice) {
        e.preventDefault();
        e.stopPropagation();
        broughtBack(choice);
        if (idx === ordered.length) return openCustom();
        toggleOption(ordered[idx].option.key);
        choice.focus();
        return;
      }
    }

    if (desk && (e.key === 'ArrowDown' || e.key === 'ArrowUp') && ordered.length > 0) {
      const focusables = [
        ...(groupRef.current?.querySelectorAll<HTMLElement>(
          'input[data-option-input], button[data-option-other]',
        ) ?? []),
      ];
      if (!focusables.length) return;
      const currentIdx = focusables.indexOf(e.target);
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      const nextIdx =
        currentIdx === -1
          ? delta > 0
            ? 0
            : focusables.length - 1
          : (currentIdx + delta + focusables.length) % focusables.length;
      e.preventDefault();
      e.stopPropagation();
      const target = focusables[nextIdx];
      target.focus();
      if (!multiple) {
        const optionKey = target.getAttribute('data-option-key');
        if (optionKey) toggleOption(optionKey);
      }
      return;
    }

    if (desk && e.key === 'Enter' && onSubmitShortcut) {
      if (!e.target.closest('input[data-option-input]')) return;
      if (ready(q, answer)) {
        e.preventDefault();
        e.stopPropagation();
        onSubmitShortcut();
      }
    }
  }

  useLayoutEffect(() => {
    if (!keyHandlerRef) return;
    keyHandlerRef.current = handleKeyDown;
    return () => {
      if (keyHandlerRef.current === handleKeyDown) keyHandlerRef.current = null;
    };
  });

  const addNote = (
    <Button
      variant="ghost"
      onClick={() => {
        writing.current = true;
        setNoteOpen(true);
      }}
    >
      <MessageCircle aria-hidden className="size-3.5 shrink-0" />
      Ajouter une précision
    </Button>
  );

  const maxChoices = q.max ?? q.options.length;
  const overMax = multiple && answer.keys.length > maxChoices;

  return (
    <div className="grid gap-2 short:gap-1">
      {!desk && (
        <div className="grid gap-1">
          <p className={note}>
            {q.project} · {q.asker}
          </p>
          <QuestionHeading text={q.text} compact />
        </div>
      )}
      {advice && !advised && (
        <p data-part="recommendation-note" className="m-0 text-sm/5 whitespace-pre-wrap text-foreground">
          <strong>Recommandation · {advice}</strong>
          {q.reason ? <span className="text-muted-foreground"> — {q.reason}</span> : ''}
        </p>
      )}
      {!advice && q.reason && <p className={limit}>Raison · {q.reason}</p>}
      {multiple && (
        <p
          className={cn(
            'm-0 text-sm/5 whitespace-pre-wrap',
            overMax ? 'font-medium text-warning' : 'text-muted-foreground',
          )}
          aria-live="polite"
        >
          Choisis entre {q.min ?? 1} et {maxChoices} options · {answer.keys.length} choisie
          {answer.keys.length > 1 ? 's' : ''}
          {overMax ? ' · limite dépassée' : ''}
        </p>
      )}
      {ordered.length > 0 && (
        <div
          ref={groupRef}
          role={multiple ? 'group' : 'radiogroup'}
          aria-label={q.text}
          className={
            images !== undefined
              ? 'grid grid-cols-1 gap-4 min-[64rem]:grid-cols-2'
              : 'grid gap-2'
          }
        >
          {ordered.map(({ option: o, image }, index) => {
            const checked = answer.keys.includes(o.key);
            const isRecommended = o.key === q.recommended;
            return (
              <div key={o.key} className="min-w-0">
                {images === null && <div aria-hidden className={previewHeight} />}
                {image && <OptionPreview {...image} label={o.label.split('\n')[0]} />}
                <label
                  data-part="option"
                  className={cn(
                    'choice-row relative flex cursor-pointer items-start gap-3 px-3 py-2.75 text-sm/5 text-foreground short:py-1.75',
                    desk && 'text-base',
                    image && 'rounded-t-none',
                  )}
                >
                  {desk && index < 9 && (
                    <Kbd
                      aria-hidden
                      data-part="choice-key"
                      className={cn(
                        'mt-0.5 size-5 shrink-0 px-0 tabular-nums',
                        checked && 'bg-foreground text-background',
                      )}
                    >
                      {index + 1}
                    </Kbd>
                  )}
                  <input
                    type={multiple ? 'checkbox' : 'radio'}
                    name={choice}
                    data-option-input=""
                    data-option-key={o.key}
                    className={multiple
                      ? 'mt-0.5 size-4 shrink-0 cursor-pointer accent-foreground'
                      : 'absolute inset-0 m-0 size-full cursor-pointer opacity-0'}
                    checked={checked}
                    onChange={() => toggleOption(o.key)}
                  />
                  <span className="grid min-w-0 flex-1 gap-1">
                    <span className="flex min-w-0 flex-wrap items-start gap-x-2 gap-y-1 font-medium">
                      <Label text={o.label} />
                      {isRecommended && !q.reason && (
                        <StatusLabel className="shrink-0 text-xs/5 font-normal text-muted-foreground">
                          Recommandé
                        </StatusLabel>
                      )}
                    </span>
                    {isRecommended && q.reason && (
                      <span className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-sm/5 font-normal text-muted-foreground">
                        <StatusLabel className="shrink-0 text-xs/5 font-normal text-muted-foreground">
                          Recommandé
                        </StatusLabel>
                        <span data-part="recommendation-reason">{q.reason}</span>
                      </span>
                    )}
                  </span>
                  {!multiple && <Check aria-hidden className={'mt-0.5 size-4 shrink-0' + (checked ? '' : ' invisible')} />}
                </label>
              </div>
            );
          })}
          {!multiple && (
            <div
              data-part="option-other"
              className={cn(
                'rounded-xl motion-safe:transition-colors',
                images !== undefined && 'min-[64rem]:col-span-2',
                isCustomActive ? 'bg-background p-3' : '@container flex flex-wrap items-center justify-between',
              )}
            >
              {!isCustomActive ? (
                <button
                  type="button"
                  data-option-other=""
                  className="flex cursor-pointer items-center gap-3 rounded-xl px-3 py-3 text-left text-sm/5 text-muted-foreground hover:bg-secondary hover:text-foreground short:py-2"
                  onClick={openCustom}
                >
                  {desk && ordered.length < 9 && (
                    <Kbd aria-hidden data-part="choice-key" className="size-5 shrink-0 px-0 tabular-nums">
                      {ordered.length + 1}
                    </Kbd>
                  )}
                  <PenLine aria-hidden className="size-4 shrink-0" />
                  <span className="font-medium">Autre…</span>
                  <span className="hidden text-xs text-muted-foreground @min-[28rem]:inline">Répondre librement</span>
                </button>
              ) : (
                <label className="grid gap-2 text-sm/5 font-medium text-foreground">
                  <span className="flex items-center gap-2">
                    {desk && ordered.length < 9 && (
                      <Kbd
                        aria-hidden
                        data-part="choice-key"
                        className="size-5 shrink-0 bg-foreground px-0 text-background tabular-nums"
                      >
                        {ordered.length + 1}
                      </Kbd>
                    )}
                    <span>Autre réponse</span>
                  </span>
                  <Textarea
                    ref={field}
                    maxLength={4096}
                    rows={2}
                    placeholder="Écris ta réponse…"
                    value={answer.text ?? ''}
                    onChange={(e) => change({ ...answer, keys: [], text: e.currentTarget.value })}
                  />
                </label>
              )}
              {/* Its place is kept before the pick: in a narrow window it takes a second line. */}
              {!isCustomActive && !showDetailField && (
                <div className={answer.keys.length > 0 ? undefined : 'invisible'}>{addNote}</div>
              )}
            </div>
          )}
        </div>
      )}
      {q.comparison && (
        <Disclosure summary={<><span>Comparer les options</span> et leurs contraintes</>}>
          <p className="m-0 text-sm/5 whitespace-pre-wrap text-foreground">{q.comparison}</p>
        </Disclosure>
      )}
      {/* Optional precision for multiple-select or selected single option, or free-text answer when no options exist. */}
      {!isCustomActive &&
        (showDetailField ? (
          <label key={kind} className="grid gap-2 text-sm/5 text-muted-foreground">
            {kind === 'Précision' ? 'Précision (facultative)' : kind}
            <Textarea
              ref={field}
              onFocus={() => setNoteOpen(true)}
              maxLength={4096}
              rows={2}
              value={answer.text ?? ''}
              onChange={(e) => change({ ...answer, text: e.currentTarget.value })}
            />
          </label>
        ) : (
          multiple && <div>{addNote}</div>
        ))}
    </div>
  );
}

function Version({ name, q }: { name: string; q: Prompt }) {
  const advice = recommendation(q);
  return (
    <div>
      <h4 className="m-0 text-xs font-medium text-muted-foreground">{name}</h4>
      <p className="m-0 text-sm whitespace-pre-wrap text-foreground">{q.text}</p>
      {q.options.length > 0 && (
        <ul className="m-0 list-disc pl-4 text-sm">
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
          {!compatibleImages(before, now) && <p className={limit}>Les aperçus ont changé.</p>}
          <Version name="Avant" q={before} />
          <Version name="Maintenant" q={now} />
        </>
      ) : (
        <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">
          {(now ?? before)?.text ?? 'Question indisponible'}
        </h3>
      )}
      {given && now && (
        <p className={limit}>
          Réponse enregistrée{now.by ? ' · ' + now.by : ''} ·{' '}
          {display(now, { id: now.id, keys: given.key ? [given.key] : [], text: given.text })}
        </p>
      )}
      {text && <p className={limit}>Ancienne saisie · {text}</p>}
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

const changedBanner = (
  <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
    La décision a changé. Vérifie les réponses avant tout nouvel envoi.
  </StatusLabel>
);

function Conflict({
  view,
  old,
  open,
  headingLevel = 'h1',
  headingRef,
}: {
  view: Detail;
  old?: Draft['previous'];
  open: (id: string) => void;
  headingLevel?: 'h1' | 'h2';
  headingRef?: Ref<HTMLHeadingElement>;
}) {
  const Heading = headingLevel;
  return (
    <>
      {changedBanner}
      <Heading ref={headingRef} tabIndex={headingRef ? -1 : undefined} className={title}>
        Envoi suspendu
      </Heading>
      {view.questions.length === 0 && <p className={limit}>Cette décision n’est plus disponible.</p>}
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

function Confirmation({
  receipt,
  headingLevel = 'h1',
  headingRef,
}: {
  receipt: Receipt;
  headingLevel?: 'h1' | 'h2';
  headingRef?: Ref<HTMLHeadingElement>;
}) {
  const Heading = headingLevel;
  return (
    <>
      <Heading ref={headingRef} tabIndex={headingRef ? -1 : undefined} role="status" className={title}>
        Réponses enregistrées
      </Heading>
      {receipt.recipients.map((r) => (
        <p key={r.thread} className={limit}>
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
        <p key={key} className="m-0 text-sm/5 font-semibold whitespace-pre-wrap text-foreground">
          {q.options.find((o) => o.key === key)?.label}
        </p>
      ))}
      {answer.text?.trim() && (
        <div>
          <small className="text-xs text-muted-foreground">{nature(q, answer)}</small>
          <p className="m-0 text-sm/5 font-semibold whitespace-pre-wrap text-foreground">{answer.text}</p>
        </div>
      )}
    </>
  );
}

/** Opened while disconnected: nothing to edit, only what this device already knows. */
function Offline({ sent, draft }: { sent: boolean; draft?: Draft }) {
  return (
    <>
      <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
        {sent
          ? 'Hors connexion · Envoi à vérifier à la reconnexion'
          : 'Hors connexion · Les questions seront chargées à la reconnexion'}
      </StatusLabel>
      {draft && (
        <section data-part="saved" className="grid gap-2">
          <h2 className={limit}>Brouillon enregistré · à vérifier à la reconnexion</h2>
          {draft.detail.questions.map((q, i) => (
            <div key={q.id} className={card}>
              <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">{q.text}</h3>
              <p className={limit}>{display(q, draft.answers[i]) || 'Sans réponse'}</p>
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
  onConflict?: (id: string) => void;
  onDismiss?: () => void;
  idle?: boolean;
  memory: Map<string, Draft>;
  scope: Scope;
  id: string;
  open: (id: string, detail?: Detail) => void;
  initialDetail?: Detail;
}
type Presentation =
  | { inline: string; close?: never; refresh?: () => void }
  | { inline?: undefined; close: (state: DeskReturn, next?: string) => void; refresh: () => void };

export function Decision({
  memory,
  scope,
  id,
  open: show,
  initialDetail,
  close,
  refresh,
  inline,
  idle,
  returned,
  onCommit,
  onConflict,
  onDismiss,
  committed,
}: Props & Presentation) {
  const cardRef = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLElement>(null);
  const inlineHeading = useRef<HTMLHeadingElement>(null);
  const keyHandlerRef = useRef<((e: KeyboardEvent<HTMLElement>) => void) | null>(null);
  const moveFocus = useRef(false);
  const letters = useSingleKeys();
  const [editingFromReview, setEditingFromReview] = useState(false);
  const initial = useRef(initialDetail);
  const live = useRef(false);
  const loading = useRef(false);
  const sending = useRef(false);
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
  // Both inline AskDecisionCard and modal dialog own pending recovery for their decision id.
  const [operation, setOperation] = useState(() => localStorage.getItem(pending));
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

  const other =
    next &&
    items
      .filter((q) => q.actionable && q.id && q.project === previousProject)
      .sort(compareQuestions)[0];
  const tied = other && (other.priority ?? 2) === (next?.priority ?? 2);

  function open(nextId: string) {
    if (close) close({ id, draft, conflict, refused }, nextId);
    else if (conflict) void load(nextId);
    else show(nextId);
  }

  function keepFocusInCard(allowBody = false) {
    if (inline === undefined) return;
    const active = document.activeElement;
    if (cardRef.current?.contains(active) || (allowBody && (!active || active === document.body))) {
      moveFocus.current = true;
    }
  }

  function save(d: Draft) {
    if (
      inline !== undefined &&
      draft &&
      (draft.step !== d.step || draft.checkedRevision !== d.checkedRevision)
    ) {
      moveFocus.current = true;
      if (d.step >= d.detail.questions.length) setEditingFromReview(false);
    }
    if (
      d.previous &&
      d !== draft &&
      draft &&
      draft.detail.revision === d.detail.revision
    ) {
      d = { ...d, checkedRevision: d.detail.revision };
    }
    setDraft(d);
    try {
      localStore.setItem(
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
    if (localStorage.getItem(pending) === op) localStore.removeItem(pending);
    setOperation(null);
  }
  function confirm(r: Receipt, focusHeading = false) {
    // Recovery by operation has no loaded view. Read the lineage before clearing its draft.
    const detail = view ?? peek(scope, id, memory)?.detail;
    if (detail?.id === id) {
      for (const prior of predecessors(detail)) onCommit?.(prior);
      for (const question of detail.questions) onCommit?.(question.id);
    }
    if (focusHeading) keepFocusInCard(true);
    setEditingFromReview(false);
    setRefused('');
    forget(r.operation);
    memory.delete(id);
    localStore.removeItem(cache);
    setReceipt(r);
    onCommit?.(id);
  }
  async function load(follow?: string) {
    if (idle || loading.current || sending.current || scope.disabled) return;
    const request = ++reading.current;
    loading.current = true;
    setBusy(true);
    setProblem('');
    try {
      const op = operation ?? receipt?.operation;
      const verified = initial.current;
      initial.current = undefined;
      // Keep the conflict and its draft visible until the requested decision is verified.
      if (follow) {
        const target = await exchange(scope, 'decision', { epoch, id: follow });
        if (!live.current || request !== reading.current) return;
        if (
          (target.state !== 'open' && target.state !== 'conflict') ||
          target.id !== follow ||
          (target.state === 'open' && !target.questions.length)
        ) throw new Error('Unexpected successor');
        show(follow, target);
        return;
      }
      const result = !op && verified
        ? verified
        : await ((!op && takeFirstDecision(id)) ||
            exchange(scope, 'decision', op ? { epoch, operation: op } : { epoch, id }));
      if (!live.current || request !== reading.current) return;
      if (!op && (!('id' in result) || result.id !== id || !['open', 'conflict'].includes(result.state)))
        throw new Error('Unexpected decision');
      if (result.state === 'committed') confirm(result, !!op);
      else if (result.state === 'absent' && op) {
        forget(op);
        setProblem('Aucun envoi enregistré. Recharge le brouillon pour le relire.');
      } else if (result.state === 'conflict') {
        keepFocusInCard(false);
        setEditingFromReview(false);
        setConflict(result);
        onConflict?.(id);
      } else if (result.state === 'open') {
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
      if (live.current && request === reading.current)
        setProblem(
          follow
            ? 'Version demandée indisponible. Ton brouillon est conservé.'
            : 'Lecture impossible. Ton brouillon est conservé.',
        );
    } finally {
      if (request === reading.current) {
        loading.current = false;
        if (live.current && !sending.current) setBusy(false);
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
      // Cancel in-flight reads on tab switch, never an active send().
      reading.current++;
      loading.current = false;
      if (!sending.current) setBusy(false);
    }
    if (returned?.id !== id || (!returned.draft && !returned.conflict)) return;
    const latest = returned.draft;
    if (latest) {
      setDraft(view?.revision === latest.detail.revision ? { ...latest, detail: view } : latest);
      setUnsaved(memory.has(id));
      setProblem('');
    }
    setConflict(returned.conflict);
    setRefused(returned.refused);
  }, [idle, returned]);
  const poll = usePoll(!idle);
  useLayoutEffect(() => {
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load();
  }, [scope.board, poll, scope.disabled, idle]);
  useLayoutEffect(() => {
    if (body.current) body.current.scrollTop = 0;
    heading.current?.focus();
    if (moveFocus.current) {
      inlineHeading.current?.focus();
      moveFocus.current = false;
    }
  }, [step, draft?.checkedRevision, conflict?.revision, receipt?.operation]);
  useLayoutEffect(() => {
    if (!moveFocus.current) return;
    (inline === undefined ? heading : inlineHeading).current?.focus();
    moveFocus.current = false;
  }, [refused, problem]);

  async function send() {
    const canSendInlineSingle =
      inline !== undefined &&
      draft &&
      count === 1 &&
      !reviewing &&
      !(draft.previous && draft.checkedRevision !== draft.detail.revision);
    if (
      !draft ||
      (!reviewing && !canSendInlineSingle) ||
      loading.current ||
      sending.current ||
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
      localStore.setItem(pending, op);
    } catch {
      setProblem('Envoi impossible. Libère de l’espace local pour enregistrer le suivi de cet envoi.');
      return;
    }
    setProblem('');
    setRefused('');
    // The button that sends goes away with the send.
    const held = inline === undefined || !!cardRef.current?.contains(document.activeElement);
    setOperation(op);
    sending.current = true;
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
        confirm(response, true);
        refresh?.();
      } else {
        forget(op);
        // Inactive conflicts omit these facts. Absence is not a new deadline or an empty queue.
        const changed =
          response.waiting != null &&
          ((response.deadline ?? null) !== (draft.detail.deadline ?? null) ||
            JSON.stringify(response.waiting) !== JSON.stringify(draft.detail.waiting ?? []));
        setRefused(
          changed ? 'Envoi non effectué. Le contexte a changé. Relis tes réponses.' : 'Envoi non effectué.',
        );
        keepFocusInCard(true);
        setEditingFromReview(false);
        setConflict(response);
        onConflict?.(id);
        refresh?.();
      }
    } catch (error) {
      if (!live.current) return;
      moveFocus.current = held && document.activeElement === document.body;
      if (error === 'rejected') {
        forget(op);
        setRefused('Envoi refusé. Vérifie la taille des réponses et l’état de Fleet.');
      } else setProblem('Réception à vérifier. Aucun renvoi automatique.');
    } finally {
      sending.current = false;
      if (live.current && !loading.current) setBusy(false);
    }
  }

  function advanceInline() {
    if (!draft || !view) return;
    const current = view.questions[draft.step];
    if (!current || !ready(current, draft.answers[draft.step])) return;
    if (count === 1) {
      void send();
    } else {
      save({ ...draft, step: draft.step + 1 });
    }
  }

  const question = draft && view && !reviewing && (
    <Question
      key={view.questions[draft.step].id + view.questions[draft.step].seen + ':' + draft.step}
      desk={inline !== undefined}
      q={view.questions[draft.step]}
      answer={draft.answers[draft.step]}
      onSubmitShortcut={inline !== undefined ? advanceInline : undefined}
      keyHandlerRef={inline !== undefined ? keyHandlerRef : undefined}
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

  const retryButton = (problem || operation) && !scope.disabled && (
    <Button variant="outline" disabled={busy} onClick={() => void load()}>
      {operation ? 'Vérifier l’envoi' : 'Recharger'}
    </Button>
  );

  if (inline !== undefined) {
    const hasChanges = !!(draft?.previous && draft.checkedRevision !== view?.revision);
    const current =
      draft && !reviewing && !conflict && !operation && !receipt && !hasChanges
        ? draft.detail.questions[draft.step]
        : undefined;
    const sendDisabled = busy || scope.disabled || scope.board.paused || !!problem;
    const maxKey = current ? Math.min(9, current.options.length + (current.mode === 'single' ? 1 : 0)) : 0;
    const allReady = !!(draft && view && view.questions.every((q, i) => ready(q, draft.answers[i])));
    return (
      <div
        ref={cardRef}
        data-part="ask-decision"
        data-settled={receipt && !next ? '' : undefined}
        aria-busy={busy}
        className="decision-surface group/decision"
        onKeyDown={(e) => {
          // A preview dialog bubbles through this card too. Only the heading and
          // actual answer controls may handle choice keys.
          if (!current || !(e.target instanceof HTMLElement)) return;
          if (e.target === inlineHeading.current || e.target.matches('input[data-option-input], button[data-option-other]')) {
            keyHandlerRef.current?.(e);
          }
        }}
      >
        {!receipt && (
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
            <DecisionTiming deadline={current ? view?.deadline : context?.deadline} at={poll.at} />
            {initialDetail && !conflict && onDismiss && (
              <Button variant="ghost" onClick={onDismiss}>Fermer</Button>
            )}
            {draft && !conflict && !operation && count > 1 && (
              <span className="text-xs font-medium text-muted-foreground tabular-nums">
                {reviewing ? `Relecture · ${count} questions` : `Question ${draft.step + 1} sur ${count}`}
              </span>
            )}
          </div>
        )}
        {!receipt && !conflict && (
          <QuestionHeading as="h2" heading={inlineHeading} text={current?.text ?? inline} compact />
        )}
        <div className="mt-3 grid gap-3 short:mt-2 short:gap-2">
          {scope.disabled && view && !operation && (
            <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
              Hors connexion · Envoi suspendu
            </StatusLabel>
          )}
          {scope.board.paused && (
            <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
              Fleet en pause · Envoi suspendu
            </StatusLabel>
          )}
          {unsaved && !receipt && (
            <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
              Brouillon en mémoire uniquement. Garde cette fenêtre ouverte.
            </StatusLabel>
          )}
          {problem && (
            <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
              {problem}
            </StatusLabel>
          )}
          {refused && (
            <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
              {refused}
            </StatusLabel>
          )}

          {receipt ? (
            <div className="grid gap-3">
              <Confirmation receipt={receipt} headingLevel="h2" headingRef={inlineHeading} />
              {previousProject && next?.project && next.project !== previousProject && (
                <p className={limit}>
                  {next.project} passe en premier{' '}
                  {!other
                    ? 'selon l’ordre des demandes visibles.'
                    : tied
                      ? next.createdAt && other.createdAt && next.createdAt !== other.createdAt
                        ? 'car sa demande est plus ancienne à priorité égale.'
                        : 'selon l’ordre des demandes de même priorité.'
                      : next.priorityReason === 'deadline'
                        ? 'en raison de son échéance.'
                        : next.priorityReason === 'blocked'
                          ? 'pour débloquer un agent.'
                          : 'car sa demande a une priorité supérieure.'}
                </p>
              )}
              <div className="flex flex-wrap items-center gap-2">
                {next && (
                  <Button data-action="next-decision" variant="default" onClick={() => open(next.id!)}>
                    Décision suivante
                  </Button>
                )}
                {onDismiss && (
                  <Button variant="outline" onClick={onDismiss}>
                    Fermer
                  </Button>
                )}
              </div>
            </div>
          ) : conflict ? (
            <div className="grid gap-3">
              <Conflict
                headingLevel="h2"
                headingRef={inlineHeading}
                view={conflict}
                old={draft && { questions: draft.detail.questions, answers: draft.answers }}
                open={(target) => (target === id ? void load() : open(target))}
              />
              <div className="flex flex-wrap items-center gap-2">
                {retryButton}
                {conflict.successor && (
                  <Button variant="default" disabled={busy || scope.disabled} onClick={() => open(conflict.successor!)}>
                    Ouvrir la version actuelle
                  </Button>
                )}
                {onDismiss && (
                  <Button variant="outline" onClick={onDismiss}>
                    Fermer
                  </Button>
                )}
              </div>
            </div>
          ) : scope.disabled && (operation || !view) ? (
            <Offline sent={!!operation} draft={peek(scope, id, memory)} />
          ) : operation ? (
            <div className="flex flex-wrap items-center gap-3">
              <p role="status" className={limit}>
                Vérification de l’envoi…
              </p>
              {retryButton}
            </div>
          ) : hasChanges && draft && view ? (
            <div className="grid gap-3">
              {changedBanner}
              <Changes now={view.questions} old={draft.previous} />
              <div className="flex flex-wrap items-center gap-2">
                {retryButton}
                <Button
                  variant="default"
                  onClick={() => save({ ...draft, checkedRevision: view.revision })}
                >
                  Vérifier et continuer
                </Button>
              </div>
            </div>
          ) : reviewing && draft && view ? (
            <div className="grid gap-3">
              <h2 className={title}>Relis tes réponses</h2>
              {view.questions.map((q, i) => (
                <section key={q.id} className={card}>
                  <h3 className="m-0 text-sm/5 font-medium whitespace-pre-wrap">{q.text}</h3>
                  <Response q={q} answer={draft.answers[i]} />
                  <div className="mt-1">
                    <Button
                      variant="outline"
                      aria-label={'Modifier la réponse ' + (i + 1)}
                      onClick={firstClick(() => {
                        setEditingFromReview(true);
                        save({ ...draft, step: i });
                      })}
                    >
                      Modifier
                    </Button>
                  </div>
                </section>
              ))}
              <div className="flex flex-wrap items-center gap-2 pt-1">
                {retryButton}
                <Button
                  variant="default"
                  aria-disabled={sendDisabled}
                  onClick={firstClick(() => void send())}
                >
                  {count === 1 ? 'Envoyer la réponse' : 'Envoyer les ' + count + ' réponses'}
                </Button>
                <Button variant="ghost" onClick={() => save({ ...draft, step: Math.max(0, count - 1) })}>
                  Retour
                </Button>
              </div>
            </div>
          ) : current && draft ? (
            <>
              <div data-part="decision-context" className="grid gap-1 text-sm">
                {waiting.length > 0 ? (
                  <p className="m-0 text-sm/5 text-muted-foreground">
                    {new Intl.ListFormat('fr').format(waiting)}
                    {waiting.length === 1 ? ' attend ton choix' : ' attendent ton choix'}
                  </p>
                ) : (
                  !view?.cost && (
                    <p className="m-0 text-sm/5 text-muted-foreground">
                      {current.project ? `${current.project} · ` : ''}
                      {current.asker} demande ton choix.
                    </p>
                  )
                )}
                {view?.cost && (
                  <p className="m-0 flex items-start gap-2 text-sm/5 font-medium text-foreground">
                    <CornerDownRight aria-hidden className="mt-0.5 size-4 shrink-0" />
                    <span>{view.cost}</span>
                  </p>
                )}
              </div>
              {draft.previous && (
                <Disclosure summary="Voir les changements">
                  <Changes now={view!.questions} old={draft.previous} />
                </Disclosure>
              )}
              {question}
              <div className="mt-1 flex flex-wrap items-center gap-2">
                {retryButton}
                {count === 1 ? (
                  <Button
                    variant="default"
                    disabled={!ready(current, draft.answers[draft.step])}
                    aria-disabled={sendDisabled || !ready(current, draft.answers[draft.step])}
                    onClick={firstClick(() => void send())}
                  >
                    Envoyer la réponse
                  </Button>
                ) : (
                  <Button
                    variant="default"
                    disabled={!ready(current, draft.answers[draft.step])}
                    onClick={() => save({ ...draft, step: draft.step + 1 })}
                  >
                    {draft.step + 1 === count ? 'Relire' : 'Continuer'}
                  </Button>
                )}
                {count > 1 && draft.step < count - 1 && (editingFromReview || allReady) && (
                  <Button
                    variant="outline"
                    disabled={!allReady}
                    onClick={() => save({ ...draft, step: count })}
                  >
                    Revenir à la relecture
                  </Button>
                )}
                {draft.step > 0 && (
                  <Button variant="ghost" onClick={() => save({ ...draft, step: draft.step - 1 })}>
                    Retour
                  </Button>
                )}
                {letters && current.options.length > 0 && (
                  <span className="ml-auto hidden items-center gap-2 text-xs text-muted-foreground sm:inline-flex sm:group-focus-within/decision:hidden [body:has(:is(input,textarea):focus)_&]:hidden">
                    <Kbd aria-hidden>1</Kbd>
                    <span>répondre au clavier</span>
                  </span>
                )}
                {current.options.length > 0 && (
                  <span className="ml-auto hidden items-center gap-2 text-xs text-muted-foreground sm:group-has-[:is(h2,[data-option-input],[data-option-other]):focus]/decision:inline-flex">
                    <Kbd aria-hidden>{maxKey === 1 ? '1' : `1–${maxKey}`}</Kbd>
                    <span>choisir</span>
                    {ready(current, draft.answers[draft.step]) && !(count === 1 && sendDisabled) && (
                      <span className="hidden items-center gap-2 group-has-[[data-option-input]:focus]/decision:inline-flex">
                        <Kbd aria-hidden>Entrée</Kbd>
                        <span>{count === 1 ? 'envoyer' : draft.step + 1 === count ? 'relire' : 'continuer'}</span>
                      </span>
                    )}
                  </span>
                )}
              </div>
            </>
          ) : (
            <div className="flex flex-wrap items-center gap-3">
              <p role="status" className={limit}>
                {problem || (busy ? 'Lecture en cours…' : 'Décision en attente de chargement.')}
              </p>
              {retryButton}
            </div>
          )}
        </div>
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
          <Button variant="default" disabled={busy || scope.disabled} onClick={() => open(conflict.successor!)}>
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
          className="block text-sm font-semibold outline-none"
        >
          {view?.title ?? 'Décision'}
          {draft &&
            !conflict &&
            !receipt &&
            (reviewing ? ' · Relecture' : ' · ' + (draft.step + 1) + '/' + count)}
        </strong>
      }
      footer={
        (primary || retryButton) && (
          <>
            {retryButton}
            {primary}
          </>
        )
      }
    >
      <div className="grid gap-4">
        {scope.disabled && view && !operation && (
          <StatusLabel as="p" tone="warning" role="status">
            Hors connexion · Envoi suspendu
          </StatusLabel>
        )}
        {scope.board.paused && (
          <StatusLabel as="p" tone="warning" role="status">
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
            {context.deadline != null && <>Échéance · {dateLabel(context.deadline, poll.at)}</>}
          </p>
        )}
        {receipt ? (
          <>
            <Confirmation receipt={receipt} />
            {previousProject && next?.project && next.project !== previousProject && (
              <p>
                {next.project} passe en premier{' '}
                {!other
                  ? 'selon l’ordre des demandes visibles.'
                  : tied
                    ? next.createdAt && other.createdAt && next.createdAt !== other.createdAt
                      ? 'car sa demande est plus ancienne à priorité égale.'
                      : 'selon l’ordre des demandes de même priorité.'
                    : next.priorityReason === 'deadline'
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
                {changedBanner}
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
