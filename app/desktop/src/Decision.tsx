import { localStore } from './localKeys';
import { usePoll } from './pollClock';
import { QuestionHeading } from './Titles';
import { OptionPreview, pictured, previewHeight, useOptionImages } from './OptionPreview';
import { compareQuestions, dateLabel, unsent } from './board';
import { Check, Plus } from 'lucide-react';
import {
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
  type Ref,
} from 'react';
import { Disclosure } from '#components/disclosure';
import { Acts, Asked, Beside, Go, Lead, prose } from '#components/request';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick, type Wait } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Kbd } from '#components/ui/kbd';
import { Field } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { composing, exchange, operationId } from './dialogue';
import { bringBack, broughtBack, holds, questionsOf } from './inView';
import { ThreadLinks } from './Markdown';
import { presses } from './presses';
import { takeFirstDecision } from './firstDecision';
import { singleKeys, useSingleKeys } from './singleKeys';
import { agentOf, type Waiting } from './waiting';
import { until } from './waiting-line';
import {
  compare,
  compatibleImages,
  display,
  limitOf,
  nature,
  peek,
  ready,
  recommendation,
  resume,
  slot,
  unready,
  type Answer,
  type Change,
  type Draft,
  type Prompt,
  type Receipt,
  type Detail,
} from './decisions';
import type { Scope } from './desktop';
import type { Limit } from './writing';
import { distinctNames, wholeName } from './names';

const title = 'm-0 text-base/6 font-semibold @max-[20rem]:text-sm/5 whitespace-pre-wrap text-foreground';
const note = 'm-0 text-sm whitespace-pre-wrap text-muted-foreground';
const limit = 'm-0 text-sm/5 whitespace-pre-wrap text-muted-foreground';
const card = 'grid gap-1 rounded-lg border border-border p-3';

/** What a digit, an arrow or Enter does to the question that shows. The headline shares it with the answers. */
export type AnswerKeys = RefObject<((e: KeyboardEvent<HTMLElement>) => void) | null>;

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

/** One line of the answers: its mark at the left, its words, its key at the right. */
const row =
  'choice-row grid w-full grid-cols-[1rem_minmax(0,1fr)_auto] items-start gap-x-3 px-3 py-2 text-left phone:py-2.75 text-base text-foreground short:py-1.75';

/** The key of a choice, shown while it acts. */
function ChoiceKey({ children }: { children: ReactNode }) {
  const letters = useSingleKeys();
  return (
    <Kbd
      aria-hidden
      data-part="choice-key"
      className={cn(
        'invisible my-0.5 size-5 shrink-0 px-0 tabular-nums group-has-[:is([data-option-input],[data-option-other]):focus]/decision:visible in-[[data-held]]:visible phone:hidden',
        letters &&
          'group-has-[:is(h1,h2):focus]/decision:visible in-[[data-part=split]:has([data-asks]_:focus:not(textarea))]:visible',
      )}
    >
      {children}
    </Kbd>
  );
}

/** The free answer is a choice too. Its mark is the one of the others, on a line that is no radio. */
function Mark({ on }: { on: boolean }) {
  return (
    <svg aria-hidden viewBox="0 0 16 16" className={cn('my-1 size-4', on ? 'text-primary' : 'text-input')}>
      <circle cx="8" cy="8" r={on ? 5.5 : 7.5} strokeWidth={on ? 5 : 1} fill="none" stroke="currentColor" />
    </svg>
  );
}

function Question({
  q,
  answer,
  room,
  change,
  frozen,
  label,
  onSubmitShortcut,
  keyHandlerRef,
}: {
  q: Prompt;
  answer: Answer;
  /** Where the answer stands to its limits. */
  room: Limit;
  change: (a: Answer) => void;
  /** Nothing changes while the answer is on its way. */
  frozen?: boolean;
  /** The id of the heading that asks. */
  label?: string;
  onSubmitShortcut?: () => void;
  keyHandlerRef?: AnswerKeys;
}) {
  const choice = useId();
  const images = useOptionImages(useContext(Beside) ? null : q);
  const ordered = orderedOptions(q, images);
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  const advised = q.options.some((o) => o.key === q.recommended);
  const field = useRef<HTMLTextAreaElement>(null);
  const groupRef = useRef<HTMLDivElement>(null);
  const [writing, write] = useState(!!answer.text);
  const refocus = useRef<'field' | 'line'>(undefined);
  const kind = nature(q, answer);
  const added = kind === 'Précision';
  const open = writing || !!answer.text || !ordered.length;

  useLayoutEffect(() => {
    if (refocus.current === 'field') field.current?.focus();
    if (refocus.current === 'line') groupRef.current?.querySelector<HTMLElement>('[data-option-other]')?.focus();
    refocus.current = undefined;
  }, [open]);

  function toggleOption(key: string) {
    if (frozen) return;
    if (!answer.text && !added) write(false);
    const checked = answer.keys.includes(key);
    change({
      ...answer,
      keys: !multiple ? [key] : checked ? answer.keys.filter((k) => k !== key) : [...answer.keys, key],
    });
  }

  function openField() {
    if (frozen) return;
    if (open) return field.current?.focus();
    refocus.current = 'field';
    write(true);
  }

  function handleKeyDown(e: KeyboardEvent<HTMLElement>) {
    if (
      frozen ||
      composing(e.nativeEvent) ||
      e.defaultPrevented ||
      e.metaKey ||
      e.ctrlKey ||
      e.altKey ||
      e.shiftKey ||
      e.repeat
    )
      return;
    if (!(e.target instanceof HTMLElement) || !ordered.length) return;
    const lines = [
      ...(groupRef.current?.querySelectorAll<HTMLElement>('input[data-option-input], button[data-option-other]') ?? []),
    ];

    if (/^[1-9]$/.test(e.key)) {
      const idx = Number(e.key) - 1;
      const target = idx === ordered.length ? (lines[idx] ?? field.current) : lines[idx];
      if (!target) return;
      e.preventDefault();
      e.stopPropagation();
      broughtBack(target);
      if (idx === ordered.length) return openField();
      toggleOption(ordered[idx].option.key);
      target.focus();
      return;
    }

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const currentIdx = lines.indexOf(e.target);
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      const nextIdx =
        currentIdx === -1 ? (delta > 0 ? 0 : lines.length - 1) : (currentIdx + delta + lines.length) % lines.length;
      e.preventDefault();
      e.stopPropagation();
      const target = lines[nextIdx];
      target.focus();
      const optionKey = target.getAttribute('data-option-key');
      if (!multiple && optionKey) toggleOption(optionKey);
      return;
    }

    if (e.key === 'Enter' && onSubmitShortcut && e.target.matches('[data-enter]')) {
      e.preventDefault();
      e.stopPropagation();
      onSubmitShortcut();
    }
  }

  useLayoutEffect(() => {
    if (!keyHandlerRef) return;
    keyHandlerRef.current = handleKeyDown;
    return () => {
      if (keyHandlerRef.current === handleKeyDown) keyHandlerRef.current = null;
    };
  });

  const maxChoices = q.max ?? q.options.length;
  const overMax = multiple && answer.keys.length > maxChoices;
  const sign = added ? <Plus aria-hidden className="my-1 size-4 text-muted-foreground" /> : <Mark on={open} />;

  const free = open ? (
    <div data-part="option-other" className={cn(row, ordered.length ? 'grid-cols-[1rem_minmax(0,1fr)]' : 'grid-cols-1')}>
      {ordered.length > 0 && sign}
      <label className="min-w-0 cursor-text scroll-my-3 pointer-coarse:-my-2.75 pointer-coarse:py-2.75">
        {added && <span className="block text-sm/6">Précision (facultative)</span>}
        <Field
          ref={field}
          aria-label={added ? 'Précision (facultative)' : kind}
          placeholder={added ? undefined : 'Ta réponse…'}
          limit={room}
          rows={1}
          readOnly={frozen}
          className="block w-[calc(100%+0.5rem)] pr-2 text-base text-foreground disabled:opacity-50 [--over:0px] [--under:0px] [--rows:6]"
          value={answer.text ?? ''}
          onFocus={() => write(true)}
          onChange={(e) => change({ ...answer, text: e.currentTarget.value })}
          onKeyDown={(e) => {
            if (e.key !== 'Escape' || composing(e.nativeEvent) || answer.text || !ordered.length) return;
            e.preventDefault();
            e.stopPropagation();
            refocus.current = 'line';
            write(false);
          }}
        />
      </label>
      {added && !multiple && (
        <Button
          variant="ghost"
          aria-disabled={frozen}
          className="col-start-2 -ml-3.25 justify-self-start"
          onClick={() => {
            if (frozen) return;
            change({ ...answer, keys: [] });
            field.current?.focus();
          }}
        >
          Reprendre ta réponse
        </Button>
      )}
    </div>
  ) : (
    <button
      type="button"
      data-option-other=""
      data-part="option-other"
      aria-disabled={frozen}
      className={cn(row, 'cursor-pointer')}
      onClick={openField}
    >
      {sign}
      <span className="font-medium">{added ? 'Ajouter une précision' : 'Autre réponse'}</span>
      {ordered.length < 9 && <ChoiceKey>{ordered.length + 1}</ChoiceKey>}
    </button>
  );

  return (
    <div className="mt-4 grid gap-2">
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
      {ordered.length > 0 ? (
        <div
          ref={groupRef}
          role={multiple ? 'group' : 'radiogroup'}
          aria-label={label ? undefined : q.text}
          aria-labelledby={label}
          className={cn(
            'grid',
            images !== undefined ? 'grid-cols-1 gap-4 min-[64rem]:grid-cols-2' : 'gap-2',
            frozen && 'pointer-events-none',
          )}
        >
          {ordered.map(({ option: o, image }, index) => {
            const checked = answer.keys.includes(o.key);
            const recommended = o.key === q.recommended;
            const [first, ...others] = o.label.split('\n');
            return (
              <div key={o.key} className="min-w-0">
                {images === null && <div aria-hidden className={previewHeight} />}
                {image && <OptionPreview {...image} label={first} />}
                {/* A click leaves the keyboard on the answer. Safari would not, nor any browser after a second one. */}
                <label
                  data-part="option"
                  className={cn(row, 'cursor-pointer', image && 'rounded-t-none')}
                  onClick={(e) => e.currentTarget.control?.focus({ preventScroll: true })}
                >
                  <input
                    type={multiple ? 'checkbox' : 'radio'}
                    name={choice}
                    data-option-input=""
                    data-option-key={o.key}
                    data-enter={multiple || checked ? '' : undefined}
                    aria-disabled={frozen}
                    className={cn(
                      'peer col-start-1 row-start-1 m-0 my-1 size-4 cursor-pointer appearance-none border border-input bg-transparent checked:border-primary',
                      multiple ? 'rounded-xs checked:bg-primary' : 'rounded-full checked:border-[5px]',
                    )}
                    checked={checked}
                    onChange={() => toggleOption(o.key)}
                  />
                  {multiple && (
                    <Check
                      aria-hidden
                      strokeWidth={3}
                      className="pointer-events-none invisible col-start-1 row-start-1 my-1 size-4 p-0.5 text-primary-foreground peer-checked:visible"
                    />
                  )}
                  <span className="min-w-0 wrap-anywhere">
                    <span className="font-medium whitespace-pre-wrap">{first}</span>
                    {recommended && (
                      <>
                        <span className="[word-spacing:0.25rem]"> </span>
                        <span className="text-sm whitespace-nowrap text-muted-foreground">Conseillé</span>
                      </>
                    )}
                    {others.length > 0 && (
                      <span className="block text-sm whitespace-pre-wrap text-muted-foreground">{others.join('\n')}</span>
                    )}
                    {recommended && q.reason && (
                      <span data-part="recommendation-reason" className="block text-sm whitespace-pre-wrap text-muted-foreground">
                        {q.reason}
                      </span>
                    )}
                  </span>
                  {index < 9 && <ChoiceKey>{index + 1}</ChoiceKey>}
                </label>
              </div>
            );
          })}
          <div className={images !== undefined ? 'min-[64rem]:col-span-2' : undefined}>{free}</div>
        </div>
      ) : (
        free
      )}
      {!open && room.past && (
        <p role="status" className="m-0 text-sm/5 text-destructive">
          {room.says}
        </p>
      )}
      {q.comparison && (
        <Disclosure className="border-0" summary={<><span>Comparer les options</span> et leurs contraintes</>}>
          <p className="m-0 text-sm/5 whitespace-pre-wrap text-foreground">{q.comparison}</p>
        </Disclosure>
      )}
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
  open: (id: string) => unknown;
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
              <Button variant="outline" className="text-left wrap-anywhere" during="Ouverture…" onClick={() => open(q.id)}>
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
function Offline({ lost, sent, draft }: { lost: string; sent: boolean; draft?: Draft }) {
  return (
    <>
      <StatusLabel as="p" tone="warning" role="status" className="m-0 text-sm/5">
        {lost} · {sent ? 'Envoi à vérifier au prochain relevé' : 'Les questions seront lues au prochain relevé'}
      </StatusLabel>
      {draft && (
        <section data-part="saved" className="grid gap-2">
          <h2 className={limit}>Brouillon enregistré · à vérifier au prochain relevé</h2>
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
  onConflict?: (id: string) => void;
  onDismiss?: () => void;
  /** The question that shows, or the first one when they show together, and the name of its agent. Null when none can be read. */
  onAsk?: (question?: Prompt | null, name?: string) => void;
  /**
   * The daemon has the answer. The draft it was made from is unknown when it left before this window opened.
   * `sent` is false when the receipt was found again.
   */
  onAnswered?: (receipt: Receipt, draft: Draft | undefined, sent: boolean) => void;
  /** The id of what is asked. */
  headingId?: string;
  keys?: AnswerKeys;
  /** What waits after this one, and what puts one of them first. */
  next?: Waiting[];
  reach?: (item: Waiting) => () => void;
  /** « Ce qui t’attend ». */
  openAll?: () => void;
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
  onConflict,
  onDismiss,
  onAsk,
  onAnswered,
  headingId,
  keys,
  next: coming,
  reach,
  openAll,
}: Props & Presentation) {
  const subjects = useContext(ThreadLinks);
  const cardRef = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLElement>(null);
  const inlineHeading = useRef<HTMLHeadingElement>(null);
  const moveFocus = useRef(false);
  const picked = useRef(false);
  /** The questions that showed at a press of the button, or came back with it, since an answer changed. */
  const reread = useRef<{ answers: Answer[]; questions: Set<Element> }>(undefined);
  const [editingFromReview, setEditingFromReview] = useState(false);
  const initial = useRef(initialDetail);
  const live = useRef(false);
  const loading = useRef(false);
  const sending = useRef(false);
  const reading = useRef(0);
  const [asked] = useState(presses);
  /** The owner waits: for what shows first, for a reading that they asked for, or for a send. */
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
  const [operation, setOperation] = useState(() => {
    try {
      return localStorage.getItem(pending);
    } catch {
      return null;
    }
  });
  const [inFlight, setInFlight] = useState(false);
  const [wait, tell] = useState<Wait>();
  const [refused, setRefused] = useState('');
  const view = draft?.detail;
  const context = conflict ?? view;
  const linked = context?.questions ?? [];
  /** What this decision asks for, and what waits after it: two agents never read the same. */
  const agents = [...linked.map(agentOf), ...(coming ?? []).map(({ agent }) => agent)];
  const nameOf = distinctNames(agents.flatMap((agent) => agent || []), scope.board);
  const named = (agent?: string) => (agent ? nameOf(agent) : 'Un agent');
  const waiting = [
    ...new Set(linked.filter((q) => context?.waiting?.includes(q.thread)).map((q) => named(agentOf(q)))),
  ];
  const step = draft?.step;
  const count = view?.questions.length ?? 0;
  const reviewing = step === count;
  const from = (!conflict && view?.questions[step ?? 0]) || context?.questions[0];
  const unreadable = !from && !!problem;
  const items = scope.board.needsYou.questions.items;
  const asker = from ?? items.find((q) => q.id === id);
  const agent = asker && agentOf(asker);
  const name = named(agent);
  useLayoutEffect(() => onAsk?.(unreadable ? null : from, name), [from, unreadable, name]);
  const previousProject = view?.questions[0]?.project;
  const next =
    receipt && !scope.disabled && !items.some((q) => q.id === id)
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
    else if (conflict) return press(nextId);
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
  function confirm(r: Receipt, sent = false) {
    // Recovery by operation has no loaded view. Read the lineage before clearing its draft.
    const answered = draft ?? peek(scope, id, memory);
    setEditingFromReview(false);
    setRefused('');
    forget(r.operation);
    memory.delete(id);
    localStore.removeItem(cache);
    setReceipt(r);
    onAnswered?.(r, answered?.detail.id === id ? answered : undefined, sent);
  }
  /** The reading on its way is of no use any more: whoever pressed for it waits no longer. */
  function dropReading() {
    reading.current++;
    loading.current = false;
    asked.end();
  }
  const press = (follow?: string) => Promise.race([load(follow), asked.wait()]);
  /** One that comes with a poll is quiet: what shows stays as it is until the reply. One that the owner asks for takes its place. */
  async function load(follow?: string, quiet = false) {
    if (idle || (quiet && loading.current) || sending.current || scope.disabled) return;
    const request = ++reading.current;
    loading.current = true;
    if (!quiet || !context) setBusy(true);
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
        setProblem('');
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
      setProblem('');
      if (result.state === 'committed') confirm(result);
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
      dropReading();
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
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load(undefined, true);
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
  useLayoutEffect(() => {
    if (picked.current && cardRef.current) bringBack(cardRef.current, true);
    picked.current = false;
  }, [draft?.answers]);

  /**
   * No answer leaves without its question: one that does not show comes back first. Where the first question
   * and the button can show together, so can all that is between them: every question shows after one press, and
   * the next one sends. Where they cannot, each question comes back once. A key pressed on an answer that this put
   * out of view does not come here: `Workspace` shows that answer again first (`broughtBack`), and the next key sends.
   */
  function recalls(request: Element, answers: Answer[]) {
    if (reread.current?.answers !== answers) reread.current = { answers, questions: new Set() };
    const { questions } = reread.current;
    const look = () => {
      const { shown, hidden } = questionsOf(request);
      for (const question of shown) questions.add(question);
      return hidden;
    };
    const next = look().find((question) => holds(request) || !questions.has(question));
    if (!next) return false;
    bringBack(request, false, next);
    questions.add(next);
    look();
    return true;
  }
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
      busy ||
      sending.current ||
      scope.board.paused ||
      scope.disabled ||
      operation ||
      conflict ||
      receipt ||
      problem
    )
      return;
    const first = unready(draft);
    if (first >= 0) return save({ ...draft, step: first });
    if (inline !== undefined && cardRef.current && recalls(cardRef.current, draft.answers)) return;
    const op = operationId();
    try {
      localStore.setItem(pending, op);
    } catch {
      setProblem('Envoi impossible. Libère de l’espace local pour enregistrer le suivi de cet envoi.');
      return;
    }
    setProblem('');
    setRefused('');
    const held = inline === undefined || !!cardRef.current?.contains(document.activeElement);
    dropReading();
    setOperation(op);
    sending.current = true;
    setInFlight(true);
    setBusy(true);
    try {
      const answer = exchange(scope, 'answer', {
        epoch,
        id,
        revision: draft.detail.revision,
        operation: op,
        answers: draft.answers.map((a) => ({ ...a, text: a.text?.trim() ? a.text : null })),
      });
      const response = await until(answer, {
        says: `Fleet n’a pas encore répondu. Tu peux aller ailleurs, ${count > 1 ? 'elles sont' : 'elle est'} en route.`,
        told: tell,
        receipt: async () => {
          const found = await exchange(scope, 'decision', { epoch, operation: op });
          return found.state === 'committed' ? found : undefined;
        },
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
      const at = document.activeElement;
      moveFocus.current = held && (at === document.body || !!cardRef.current?.contains(at));
      const kept = unsent(error);
      if (kept || error === 'rejected') {
        forget(op);
        setRefused(kept ?? 'Envoi refusé. Vérifie la taille des réponses et l’état de Fleet.');
      } else setProblem('Réception à vérifier. Aucun renvoi automatique.');
    } finally {
      sending.current = false;
      if (live.current) {
        setInFlight(false);
        if (!loading.current) setBusy(false);
      }
    }
  }

  function advanceInline() {
    if (!draft || !view) return;
    if (count === 1) {
      void send();
    } else {
      save({ ...draft, step: draft.step + 1 });
    }
  }

  const question = draft && view && !reviewing && (
    <Question
      key={view.questions[draft.step].id + view.questions[draft.step].seen + ':' + draft.step}
      q={view.questions[draft.step]}
      answer={draft.answers[draft.step]}
      frozen={inFlight}
      label={headingId}
      room={limitOf(draft, draft.step)}
      onSubmitShortcut={inline !== undefined && ready(draft, draft.step) ? advanceInline : undefined}
      keyHandlerRef={keys}
      change={(a) => {
        setRefused('');
        picked.current = a.keys !== draft.answers[draft.step].keys;
        const answers = draft.answers.slice();
        answers[draft.step] = a;
        const edits = draft.edits?.slice() ?? draft.answers.map(() => 0);
        edits[draft.step] = Math.max(Date.now(), edits[draft.step] + 1);
        save({ ...draft, answers, edits });
      }}
    />
  );

  const retryButton = (problem || operation) && !inFlight && !scope.disabled && (
    <Button variant="outline" disabled={busy} during={operation ? 'Vérification…' : 'Lecture…'} onClick={() => press()}>
      {operation ? 'Vérifier l’envoi' : 'Recharger'}
    </Button>
  );

  if (inline !== undefined) {
    if (receipt) return null;
    const hasChanges = !!(draft?.previous && draft.checkedRevision !== view?.revision);
    const asking = !conflict && !hasChanges && (!operation || inFlight) ? draft : undefined;
    const current = asking && !reviewing ? asking.detail.questions[asking.step] : undefined;
    const answered = !!current && ready(asking!, asking!.step);
    const allReady = !!asking && unready(asking) < 0;
    const sendable = !busy && !scope.disabled && !scope.board.paused && !problem;
    const lead = {
      name,
      whole: agent && wholeName(agent, scope.board),
      ...(from && subjects?.(from.thread)),
      heading: inlineHeading,
      headingId,
      aside: initialDetail && onDismiss && (
        <Button variant="ghost" onClick={onDismiss}>
          Fermer
        </Button>
      ),
    };
    const others = waiting.filter((one) => one !== name);
    const notices = [
      scope.lost && view && !operation && `${scope.lost} · Envoi suspendu`,
      scope.board.paused && 'Fleet en pause · Envoi suspendu',
      unsaved && 'Brouillon en mémoire uniquement. Garde cette fenêtre ouverte.',
      problem,
      refused,
    ].flatMap((notice) => notice || []);
    /** Over the button, not over the answer: coming and leaving, it would move what the owner writes. */
    const under = !!current && !!view;
    const stops = notices.length > 0 && (
      <div className="mt-3 grid gap-2 first:mt-0">
        {notices.map((notice) => (
          <StatusLabel key={notice} as="p" tone="warning" role="status" className="m-0 text-sm/5">
            {notice}
          </StatusLabel>
        ))}
      </div>
    );
    return (
      <div
        ref={cardRef}
        data-part="ask-decision"
        aria-busy={busy}
        onKeyDown={(e) => {
          // A preview dialog bubbles through this card too. Only the heading and
          // actual answer controls may handle choice keys.
          if (!current || !(e.target instanceof HTMLElement)) return;
          const asked = e.target === inlineHeading.current && (e.key.length !== 1 || singleKeys());
          if (asked || e.target.matches('input[data-option-input], button[data-option-other]')) keys?.current?.(e);
        }}
      >
        {!conflict &&
          (asking && reviewing ? (
            <Lead {...lead} says=" attend ta décision." asked="Relis tes réponses" />
          ) : (
            <Asked
              {...lead}
              text={(count === 1 ? from?.text : current?.text) ?? inline}
              until={view?.deadline}
              at={poll.at}
              pictured={!!current && pictured(current)}
            >
              {current && (view?.cost || others.length > 0) && (
                <div data-part="decision-context">
                  {view?.cost && <p className={prose}>{view.cost}</p>}
                  {others.length > 0 && (
                    <p className={prose}>
                      {new Intl.ListFormat('fr').format(others)}{' '}
                      {others.length === 1 ? 'attend aussi ta réponse.' : 'attendent aussi ta réponse.'}
                    </p>
                  )}
                </div>
              )}
            </Asked>
          ))}
        {!under && stops}

        {conflict ? (
          <div className="grid gap-3">
            <Conflict
              headingLevel="h2"
              headingRef={inlineHeading}
              view={conflict}
              old={draft && { questions: draft.detail.questions, answers: draft.answers }}
              open={(target) => (target === id ? press() : open(target))}
            />
            <div className="flex flex-wrap items-center gap-2">
              {retryButton}
              {conflict.successor && (
                <Button variant="default" disabled={busy || scope.disabled} during="Ouverture…" onClick={() => open(conflict.successor!)}>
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
        ) : scope.lost && (operation || !view) && !inFlight ? (
          <div className="mt-4 grid gap-3">
            <Offline lost={scope.lost} sent={!!operation} draft={peek(scope, id, memory)} />
          </div>
        ) : hasChanges && draft && view && !operation ? (
          <div className="mt-4 grid gap-3">
            {changedBanner}
            <Changes now={view.questions} old={draft.previous} />
            <div className="flex flex-wrap items-center gap-2">
              {retryButton}
              <Button variant="default" onClick={() => save({ ...draft, checkedRevision: view.revision })}>
                Vérifier et continuer
              </Button>
            </div>
          </div>
        ) : asking && reviewing ? (
          <>
            <div className="mt-4 grid gap-2">
              {asking.detail.questions.map((q, i) => (
                <section key={q.id} className={card}>
                  <h3 data-part="request-text" className="m-0 text-sm/5 font-medium whitespace-pre-wrap">
                    {q.text}
                  </h3>
                  <Response q={q} answer={asking.answers[i]} />
                  <div className="mt-1">
                    <Button
                      variant="outline"
                      disabled={inFlight}
                      aria-label={'Modifier la réponse ' + (i + 1)}
                      onClick={firstClick(() => {
                        setEditingFromReview(true);
                        save({ ...asking, step: i });
                      })}
                    >
                      Modifier
                    </Button>
                  </div>
                </section>
              ))}
            </div>
            <Acts step={`Relecture · ${count} questions`} next={coming} reach={reach} openAll={openAll} wait={wait}>
              <Go able={sendable} waiting={inFlight && 'Envoi…'} wait={wait} onClick={firstClick(() => void send())}>
                {count === 1 ? 'Envoyer la réponse' : `Envoyer les ${count} réponses`}
              </Go>
              {retryButton}
              <Button
                variant="ghost"
                disabled={inFlight}
                onClick={() => save({ ...asking, step: Math.max(0, count - 1) })}
              >
                Retour
              </Button>
            </Acts>
          </>
        ) : current && asking ? (
          <>
            {asking.previous && (
              <Disclosure summary="Voir les changements" className="mt-3">
                <Changes now={asking.detail.questions} old={asking.previous} />
              </Disclosure>
            )}
            {question}
            {under && stops}
            <Acts
              step={count > 1 ? `Question ${asking.step + 1} sur ${count}` : undefined}
              next={coming}
              reach={reach}
              openAll={openAll}
              wait={wait}
            >
              {count === 1 ? (
                <Go
                  able={answered && sendable}
                  disabled={!answered}
                  waiting={inFlight && 'Envoi…'}
                  wait={wait}
                  aria-label="Envoyer la réponse"
                  onClick={firstClick(() => void send())}
                >
                  Envoyer
                </Go>
              ) : (
                <Go able={answered} disabled={!answered} onClick={() => save({ ...asking, step: asking.step + 1 })}>
                  {asking.step + 1 === count ? 'Relire' : 'Continuer'}
                </Go>
              )}
              {retryButton}
              {asking.step < count - 1 && (editingFromReview || allReady) && (
                <Button variant="outline" disabled={!allReady} onClick={() => save({ ...asking, step: count })}>
                  Revenir à la relecture
                </Button>
              )}
              {asking.step > 0 && (
                <Button variant="ghost" onClick={() => save({ ...asking, step: asking.step - 1 })}>
                  Retour
                </Button>
              )}
            </Acts>
          </>
        ) : (
          <div className="mt-4 flex flex-wrap items-center gap-3">
            <p role="status" className={limit}>
              {operation && (busy || !problem)
                ? 'Vérification de l’envoi…'
                : problem
                  ? ''
                  : busy
                    ? 'Lecture en cours…'
                    : 'Décision en attente de chargement.'}
            </p>
            {retryButton}
          </div>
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
            waiting={inFlight && 'Envoi…'}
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
              disabled={!ready(draft, draft.step)}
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
      className="h-[min(88vh-var(--above)-var(--below),38rem)] max-h-none w-[min(94vw,34rem)]"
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
        {scope.lost && view && !operation && (
          <StatusLabel as="p" tone="warning" role="status">
            {scope.lost} · Envoi suspendu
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
            open={(target) => (target === id ? press() : open(target))}
          />
        ) : scope.lost && (operation || !view) ? (
          <Offline lost={scope.lost} sent={!!operation} draft={peek(scope, id, memory)} />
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
              <>
                <p className={note}>
                  {view.questions[draft.step].project} · {view.questions[draft.step].asker}
                </p>
                <QuestionHeading text={view.questions[draft.step].text} compact />
                {question}
              </>
            )}
          </>
        ) : (
          busy && <p className={note}>Lecture en cours…</p>
        )}
      </div>
    </Dialog>
  );
}
