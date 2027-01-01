import { arrive, riseFrom } from './motion';
import { localStore } from './localKeys';
import { usePoll } from './pollClock';
import { OptionPreview, pictured, previewHeight, useOptionImages } from './OptionPreview';
import { dated, unsent } from './board';
import { Check, Plus } from 'lucide-react';
import {
  useContext,
  useEffect,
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
import { Acts, Asked, Go, Lead, News, onward } from '#components/request';
import { StatusLabel } from '#components/status-label';
import { Button, firstClick, useLate, type Wait } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { Field, Textarea } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { useArrival } from './arrival';
import { composing, exchange, operationId } from './dialogue';
import { asks, bringBack, broughtBack, holds, isRead, questionsOf, revealPick } from './inView';
import { ThreadLinks } from './Markdown';
import { phone, useMedia } from './media';
import { host, keepFieldInView, showField, vibrate } from './phone';
import { presses } from './presses';
import { changed, inOneLine } from './question';
import { takeFirstDecision } from './firstDecision';
import { singleKeys, useSingleKeys } from './singleKeys';
import { questionLabel } from './Titles';
import { agentOf, type Waiting } from './waiting';
import { until } from './waiting-line';
import {
  compare,
  compatibleImages,
  display,
  draftOf,
  limitOf,
  linesOf,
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

const title = 'm-0 text-base/6 font-semibold whitespace-pre-wrap text-foreground';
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

/** One answer: its mark at the left, or its key while the keys act, then its words. */
const row =
  'choice-row grid w-full grid-cols-[1.25rem_minmax(0,1fr)] gap-x-3 py-3 pr-4 pl-3 text-left text-sm text-foreground [@media(height<52rem)]:py-2.25 phone:py-3.5';

/** What shows while the keys of the answers act: their digits, and what is said of them. */
function useKeys() {
  const letters = useSingleKeys();
  return cn(
    'invisible group-has-[:is([data-option-input],[data-option-other]):focus]/decision:visible in-[[data-held]]:visible phone:hidden',
    letters && 'group-has-[:is(h1,h2):focus]/decision:visible',
  );
}

/** The key of a choice stands in the place of its mark. */
function ChoiceKey({ children }: { children: ReactNode }) {
  const acts = useKeys();
  return (
    <Kbd aria-hidden data-part="choice-key" className={cn('pointer-events-none col-start-1 row-start-1 size-5 px-0 tabular-nums', acts)}>
      {children}
    </Kbd>
  );
}

/** The free answer is a choice too. Its mark is the one of the others, on a line that is no radio. */
function Mark({ on }: { on: boolean }) {
  return (
    <svg aria-hidden viewBox="0 0 20 20" className={cn('col-start-1 row-start-1 size-5', on ? 'text-primary' : 'text-input')}>
      <circle cx="10" cy="10" r={on ? 7 : 9.25} strokeWidth={on ? 6 : 1.5} fill="none" stroke="currentColor" />
    </svg>
  );
}

function Question({
  q,
  before,
  answer,
  room,
  change,
  writing,
  write,
  frozen,
  left,
  label,
  onSubmitShortcut,
  keyHandlerRef,
}: {
  q: Prompt;
  /** What it was when the owner answered it: the words that changed since are marked. */
  before?: Prompt;
  answer: Answer;
  /** Where the answer stands to its limits. */
  room?: Limit;
  change: (a: Answer) => void;
  /** The owner opened the text, which can still be empty. */
  writing: boolean;
  write: (on: boolean) => void;
  /** Nothing changes while the answer is on its way. */
  frozen?: boolean;
  /** Its answer has left, from here or from elsewhere: no other one is to choose, and there is nothing to add. */
  left?: boolean;
  /** The id of the heading that asks. */
  label?: string;
  onSubmitShortcut?: () => void;
  keyHandlerRef?: AnswerKeys;
}) {
  const choice = useId();
  const images = useOptionImages(q);
  const ordered = orderedOptions(q, images);
  const multiple = q.mode === 'multiple';
  const advice = recommendation(q);
  const advised = q.options.some((o) => o.key === q.recommended);
  const field = useRef<HTMLTextAreaElement>(null);
  const groupRef = useRef<HTMLDivElement>(null);
  const refocus = useRef<'field' | 'line'>(undefined);
  const kind = nature(q, answer);
  /** The text goes with a choice. It is the answer itself without one: it has one place for each, and keeps its words. */
  const added = kind === 'Précision';
  const open = writing || !!answer.text || !ordered.length;

  useLayoutEffect(() => {
    if (refocus.current === 'field') field.current?.focus();
    if (refocus.current === 'line')
      groupRef.current?.parentElement?.querySelector<HTMLElement>(added ? '[data-option-more]' : '[data-option-other]')?.focus();
    refocus.current = undefined;
  }, [open, added]);

  function toggleOption(key: string) {
    if (frozen) return;
    if (!answer.text && !added) write(false);
    const checked = answer.keys.includes(key);
    change({
      ...answer,
      keys: !multiple ? [key] : checked ? answer.keys.filter((k) => k !== key) : [...answer.keys, key],
    });
  }

  /** `free` is the row « Autre réponse »: the choice leaves, and its text becomes the answer again. */
  function openField(free: boolean) {
    if (frozen) return;
    const moves = free && added && !multiple;
    if (open && !moves) return field.current?.focus();
    refocus.current = 'field';
    write(true);
    if (moves) change({ ...answer, keys: [] });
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
    const lines = [...(groupRef.current?.querySelectorAll<HTMLElement>('input[data-option-input], button[data-option-other]') ?? [])];

    if (/^[1-9]$/.test(e.key)) {
      const idx = Number(e.key) - 1;
      const target = idx === ordered.length ? (lines[idx] ?? field.current) : lines[idx];
      if (!target) return;
      e.preventDefault();
      e.stopPropagation();
      if (broughtBack(target) === 'covered') return;
      if (idx === ordered.length) return openField(true);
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
      if (broughtBack(target) === 'covered') return;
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
  const text = (Text: typeof Field, className: string) => (
    <Text
      ref={field}
      aria-label={added ? undefined : kind}
      placeholder={added ? undefined : ordered.length ? 'Écris-la avec tes mots' : 'Écris ta réponse'}
      limit={room}
      rows={1}
      readOnly={frozen}
      className={className}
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
  );
  /** Its box is the row of the answer. */
  const bare = 'block w-[calc(100%+0.5rem)] pr-2 text-base text-foreground [--over:0px] [--under:0px]';
  const digit = !frozen && ordered.length < 9 && ordered.length + 1;
  const beside = (words: string) => (
    <>
      <span className="[word-spacing:0.375rem]"> </span>
      <span className="whitespace-nowrap text-muted-foreground">{words}</span>
    </>
  );
  const done = beside('Réponse donnée');

  const free = !ordered.length ? (
    <label data-part="option-other" className={cn(row, 'cursor-text grid-cols-1')}>
      {q.answer && <span>{done}</span>}
      {text(Field, bare)}
    </label>
  ) : multiple ? undefined : open && !added ? (
    <label data-part="option-other" data-on="" className={cn(row, 'cursor-text')}>
      <Mark on />
      <span className="col-start-2 row-start-1 min-w-0">
        <span className="font-medium">Autre réponse</span>
        {q.answer && done}
        {text(Field, bare)}
      </span>
      {digit && <ChoiceKey>{digit}</ChoiceKey>}
    </label>
  ) : (
    <button
      type="button"
      data-option-other=""
      data-part="option-other"
      aria-disabled={frozen}
      aria-label="Autre réponse"
      className={cn(row, 'cursor-pointer', left && 'bg-transparent')}
      onClick={() => openField(true)}
    >
      <Mark on={false} />
      <span className="col-start-2 row-start-1 min-w-0">
        <span className="block font-medium">Autre réponse</span>
        <span className="block text-muted-foreground columns:in-data-[part=priority]:hidden">Écris-la avec tes mots</span>
      </span>
      {digit && <ChoiceKey>{digit}</ChoiceKey>}
    </button>
  );

  return (
    /* The line of the act says where the text stands to its limits: it can be taller than the window. */
    <div data-part="answers" className="mt-5.5 grid gap-2 phone:mt-4.5 [&_small]:hidden">
      {q.comparison && (
        <Disclosure className="mb-2 max-w-(--answers) border-0" summary={<><span>Comparer les options</span> et leurs contraintes</>}>
          <p className="m-0 text-sm/5 whitespace-pre-wrap text-foreground">{q.comparison}</p>
        </Disclosure>
      )}
      {advice && !advised && (
        <p data-part="recommendation-note" className="m-0 max-w-(--answers) text-sm/5 whitespace-pre-wrap text-foreground">
          <strong>Recommandation · {advice}</strong>
          {q.reason ? <span className="text-muted-foreground"> — {q.reason}</span> : ''}
        </p>
      )}
      {!advice && q.reason && <p className={cn(limit, 'max-w-(--answers)')}>Raison · {q.reason}</p>}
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
            images !== undefined ? 'grid-cols-1 gap-4 min-[64rem]:grid-cols-2' : 'max-w-(--answers) gap-2',
            frozen && 'pointer-events-none',
          )}
        >
          {ordered.map(({ option: o, image }, index) => {
            const checked = answer.keys.includes(o.key);
            const recommended = o.key === q.recommended;
            const [first, ...others] = linesOf(o.label);
            const old = before && linesOf(before.options.find(({ key }) => key === o.key)?.label ?? '');
            return (
              <div key={o.key} className="min-w-0">
                {images === null && <div aria-hidden className={previewHeight} />}
                {image && <OptionPreview {...image} label={first} />}
                {/* A click leaves the keyboard on the answer. Safari would not, nor any browser after a second one. */}
                <label
                  data-part="option"
                  className={cn(row, 'cursor-pointer', image && 'rounded-t-none', left && !checked && 'bg-transparent')}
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
                      'peer col-start-1 row-start-1 m-0 size-5 cursor-pointer appearance-none border-[1.5px] border-input bg-transparent checked:border-primary',
                      multiple ? 'rounded-xs checked:bg-primary' : 'rounded-full checked:border-[6px]',
                    )}
                    checked={checked}
                    onChange={() => toggleOption(o.key)}
                  />
                  {multiple && (
                    <Check
                      aria-hidden
                      strokeWidth={3}
                      className="pointer-events-none invisible col-start-1 row-start-1 size-5 p-0.75 text-primary-foreground peer-checked:visible"
                    />
                  )}
                  <span className="col-start-2 row-start-1 min-w-0 wrap-anywhere">
                    <span className="font-medium whitespace-pre-wrap">
                      <Marked now={first} was={old?.[0]} />
                    </span>
                    {q.answer && checked ? done : recommended && beside('Conseillé')}
                    {others.length > 0 && (
                      <span className="block whitespace-pre-wrap text-muted-foreground">
                        <Marked now={others.join('\n')} was={old && old.slice(1).join('\n')} />
                      </span>
                    )}
                    {recommended && q.reason && (
                      <span data-part="recommendation-reason" className="block whitespace-pre-wrap text-muted-foreground">
                        {q.reason}
                      </span>
                    )}
                  </span>
                  {!frozen && index < 9 && <ChoiceKey>{index + 1}</ChoiceKey>}
                </label>
              </div>
            );
          })}
          {free && <div className={images !== undefined ? 'min-[64rem]:col-span-2' : undefined}>{free}</div>}
        </div>
      ) : (
        <div className="max-w-(--answers)">{free}</div>
      )}
      {ordered.length > 0 && (!left || (added && open)) && (
        /* Its room is there before it: choosing an answer moves nothing under it. */
        <div data-part="adds" className={cn('max-w-(--answers)', !(added && open) && '-mb-1.5 min-h-8 phone:min-h-11')}>
          {added &&
            (open ? (
              <label className="mt-1 block text-sm/5 text-muted-foreground">
                {q.answer ? 'Précision' : 'Précision, lue avec ta réponse'}
                {text(Textarea, 'mt-1.5 text-base [--over:0.5rem] [--under:0.5rem]')}
              </label>
            ) : (
              <Button
                variant="ghost"
                data-option-more=""
                aria-disabled={frozen}
                className="-ml-3"
                onClick={() => openField(false)}
              >
                <Plus aria-hidden className="size-4" />
                Ajouter une précision
              </Button>
            ))}
        </div>
      )}
    </div>
  );
}

/** The words of an answer that are not the ones that the owner had read. */
function Marked({ now, was }: { now: string; was?: string }) {
  const words = was === undefined ? undefined : changed(was, now);
  if (!words) return now;
  const { from, to } = words.is;
  return (
    <>
      {now.slice(0, from)}
      <ins className="rounded-xs bg-(--warning-wash) box-decoration-clone px-0.75 py-px text-foreground no-underline">{now.slice(from, to)}</ins>
      {now.slice(to)}
    </>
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
          {display(now, answerOf(now))}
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
  heading,
}: {
  view: Detail;
  old?: Draft['previous'];
  open: (id: string) => unknown;
  heading: Ref<HTMLHeadingElement>;
}) {
  return (
    <>
      {changedBanner}
      <h2 ref={heading} tabIndex={-1} className={title}>
        Envoi suspendu
      </h2>
      {view.questions.length === 0 && <p className={limit}>Cette décision n’est plus disponible.</p>}
      <Changes now={view.questions} old={old} />
      {!view.successor &&
        view.questions
          .filter(answerable)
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

/** What a text says beside the act. On a phone it comes over it: the act keeps the thumb. */
const aside = 'm-0 min-w-0 text-sm/5 text-muted-foreground phone:order-first phone:basis-full';

/** What the keys do to a question, while they act. */
function KeysOf({ q: { options, mode } }: { q: Prompt }) {
  const acts = useKeys();
  const several = mode === 'multiple';
  const last = Math.min(9, options.length + (several ? 0 : 1));
  return (
    <p className={cn(aside, acts)}>
      {several
        ? `Une touche de 1 à ${last} pour cocher ou décocher.`
        : last === 2
          ? 'Touche 1 ou 2, puis Entrée.'
          : `Une touche de 1 à ${last}, puis Entrée.`}
    </p>
  );
}

/**
 * Beside the act: what keeps the answer here, then the question once its title is out of sight, which a press brings back.
 * Without either, what is left to know. On a phone these lines come over the act: what is being written goes up by as
 * much, and a finger on the question leaves the keyboard there, or it would go with it before it is pressed.
 */
function Hint({
  card,
  question,
  stops,
  children,
}: {
  card: RefObject<HTMLElement | null>;
  question: string;
  stops: ReactNode[];
  children?: ReactNode;
}) {
  const [away, setAway] = useState(false);
  const writes = useRef(false);
  useEffect(() => {
    const request = card.current;
    if (!request) return;
    const look = () => {
      if (!request.getClientRects().length) return;
      const [field, acts] = [document.activeElement, request.querySelector('.acts')];
      writes.current =
        !!host && !!acts && field instanceof HTMLTextAreaElement && request.contains(field) &&
        field.getBoundingClientRect().bottom <= acts.getBoundingClientRect().top;
      setAway(!asks(request));
    };
    const scrolled = ({ target }: Event) => {
      if (target instanceof Node && target.contains(request)) look();
    };
    const resized = () => {
      look();
      const field = document.activeElement;
      if (field instanceof HTMLTextAreaElement && request.contains(field)) field.scrollIntoView({ block: 'nearest' });
    };
    look();
    const sizes = new ResizeObserver(look);
    sizes.observe(request);
    addEventListener('resize', resized);
    addEventListener('scroll', scrolled, { capture: true, passive: true });
    return () => {
      sizes.disconnect();
      removeEventListener('resize', resized);
      removeEventListener('scroll', scrolled, true);
    };
  }, [card]);
  useLayoutEffect(() => {
    if (writes.current) {
      showField();
      keepFieldInView();
    }
  }, [away, stops.length]);
  const again = away && (
    <Button
      variant="link"
      data-part="asked-again"
      onMouseDown={(e) => {
        if (host) e.preventDefault();
      }}
      onClick={() => {
        bringBack(card.current!);
        card.current!.querySelector('h2')?.focus({ preventScroll: true });
      }}
      className={cn(
        'min-w-0 flex-1 basis-32 justify-start border-0 p-0 text-left text-foreground no-underline hover:underline phone:in-data-[stays=false]:hidden thin:hidden',
        !stops.length && 'phone:order-first phone:basis-full',
      )}
    >
      <span className="truncate phone:line-clamp-2 phone:whitespace-normal">{question}</span>
    </Button>
  );
  if (!stops.length) return again || children;
  return (
    <div className="-my-3.5 grid min-w-0 flex-1 basis-52 phone:order-first phone:my-0 phone:basis-full phone:gap-1">
      {stops}
      {again}
    </div>
  );
}

const answerable = (q: Prompt) => q.status === 'open' && q.canReview !== false;
/** One question, which waits for no answer any more. */
const over = ({ successor, questions }: Detail) => questions.length === 1 && !successor && !answerable(questions[0]);
/** The owner chose or wrote something. */
const prepared = (draft?: Pick<Draft, 'answers'>) => !!draft?.answers.some(({ keys, text }) => keys.length || text?.trim());
/** An answer left, and no reply came. */
const doubt = 'Réception à vérifier. Aucun renvoi automatique.';

/** Where a question stands among those that wait, or in the decision that it came with. The reading can leave others out. */
function standing(next: Waiting[], leftOut: number, step: number, count: number, reviewing: boolean) {
  if (count > 1) return reviewing ? `${count} réponses, pas encore parties` : `Question ${step + 1} sur ${count}, envoyées ensemble`;
  const all = next.filter(({ question }) => question).length + leftOut + 1;
  return all > 1 ? `Question 1 sur ${all}` : 'La seule question';
}

/** Each choice of an answer, by its first line. */
const choicesOf = (q: Prompt, { keys }: Answer) =>
  keys.flatMap((key) => q.options.filter((o) => o.key === key).map(({ label }) => linesOf(label)[0]));

/** What the act says: the answer that it sends, else what is missing. */
function sends(q: Prompt, a: Answer, tooLong: boolean, writing: boolean) {
  if (tooLong) return a.text?.trim() && nature(q, a) === 'Précision' ? 'Précision trop longue' : 'Réponse trop longue';
  const [few, many] = [q.min ?? 1, q.max ?? q.options.length];
  if (q.mode === 'multiple' && (a.keys.length < few || a.keys.length > many))
    return few === many ? `Choisis ${few} réponses` : `Choisis entre ${few} et ${many} réponses`;
  if (a.keys.length > 1) return `Envoyer les ${a.keys.length} réponses`;
  if (a.keys.length) return `Envoyer «\u00a0${choicesOf(q, a)[0]}\u00a0»`;
  if (a.text?.trim()) return 'Envoyer ma réponse';
  return writing || !q.options.length ? 'Écris ta réponse' : 'Choisis une réponse';
}

/** The answers are being read, which is only said when it lasts. */
function Reads({ busy }: { busy: boolean }) {
  const late = useLate(busy);
  return (
    <p role="status" className={cn(limit, 'mt-4 min-h-5')}>
      {busy ? late && 'Lecture en cours…' : 'Décision en attente de chargement.'}
    </p>
  );
}

const quoted = (text: string) => `«\u00a0${inOneLine(text)}\u00a0»`;

/** All that an answer says, each part between its quotes. */
const partsOf = (q: Prompt, a: Answer) => [...choicesOf(q, a), ...(a.text?.trim() ? [a.text] : [])].map(quoted);

/** What a question was when the owner answered it, and what they had answered. */
interface Earlier {
  before: Prompt;
  answer: Answer;
}

/** A decision is told with every question that it took over: only its own id says what was answered to this one. */
function earlier(q?: Prompt, previous?: Draft['previous']): Earlier | undefined {
  const at = q && previous ? previous.questions.findIndex(({ id }) => id === q.id) : -1;
  return at < 0 ? undefined : { before: previous!.questions[at], answer: previous!.answers[at] };
}

/** What the owner had answered, in a sentence. */
function had(q: Prompt, a: Answer) {
  const chosen = choicesOf(q, a);
  const parts = [
    ...(chosen.length ? [`choisi ${new Intl.ListFormat('fr').format(chosen.map(quoted))}`] : []),
    ...(a.text?.trim() ? [`écrit ${quoted(a.text)}`] : []),
  ];
  return parts.length ? `Tu avais ${parts.join(', et ')}. ` : '';
}

/** What reads otherwise than when the owner answered: the words of their answer first. */
function reworded({ before, answer }: Earlier, q: Prompt) {
  const label = (one: Prompt, key: string) => one.options.find((o) => o.key === key)?.label;
  const keys = [...new Set([...answer.keys, ...before.options.map(({ key }) => key)])];
  return [...keys.map((key) => [label(before, key), label(q, key)]), [before.text, q.text]].flatMap(([was, is]) => {
    const words = was && is && changed(was, is);
    return words ? [{ was: was.slice(words.was.from, words.was.to), is: is.slice(words.is.from, words.is.to) }] : [];
  });
}

/** Whether one text reads otherwise, and nothing else changed: the notice says it, unless it has to cut it. */
function toldWhole(was: Earlier, q: Prompt) {
  const wordless = (one: Prompt) => ({ ...one, text: '', options: one.options.map((o) => ({ ...o, label: '' })) });
  const texts = reworded(was, q);
  return (
    texts.length === 1 &&
    Object.values(texts[0]).every((words) => inOneLine(words) === inOneLine(words, Infinity)) &&
    compare([wordless(was.before)], [wordless(q)])[0].label === 'Inchangée'
  );
}

/** The words that the owner had read, against the ones of now. */
function Renewed({
  q,
  was,
  chosen,
  take,
}: {
  q: Prompt;
  was: Earlier;
  chosen: boolean;
  /** Puts back what they had written. */
  take: (text: string) => void;
}) {
  const { before, answer } = was;
  const said = had(before, answer);
  const gone = answer.keys.length > 0 && !answer.keys.some((key) => q.options.some((o) => o.key === key));
  const [first] = reworded(was, q);
  return (
    <News
      warns
      title={said ? 'Ta réponse n’est pas partie\u00a0: la question a changé pendant que tu lisais' : 'La question a changé pendant que tu lisais'}
    >
      {said}
      {gone ? (
        'Cette réponse n’est plus proposée. '
      ) : (
        first && (
          <>
            Il était écrit «{'\u00a0'}<del className="text-muted-foreground">{inOneLine(first.was)}</del>{'\u00a0'}», c’est maintenant «{'\u00a0'}
            <ins className="font-medium no-underline">{inOneLine(first.is)}</ins>{'\u00a0'}».{' '}
          </>
        )
      )}
      {!chosen && (q.options.length ? 'Choisis à nouveau.' : 'Réponds à nouveau.')}
      {!chosen && answer.text?.trim() && (
        <>
          {' '}
          <Button variant="link" className="border-0 p-0 text-foreground" onClick={() => take(answer.text!)}>
            Reprendre mon texte
          </Button>
        </>
      )}
    </News>
  );
}

/** Multiple choices arrive as successive [key] labels, including their line breaks, followed by the owner's note. */
function answerOf({ id, answer, mode, options, max }: Prompt): Answer {
  if (mode !== 'multiple' || answer?.key || !answer?.text) return { id, keys: answer?.key ? [answer.key] : [], text: answer?.text };
  const keys: string[] = [];
  let text = answer.text;
  while (text && keys.length < (max ?? options.length)) {
    const choice = options.find(({ key, label }) => {
      const line = `[${key}] ${label}`;
      return !keys.includes(key) && (text === line || text.startsWith(line + '\n'));
    });
    if (!choice) break;
    keys.push(choice.key);
    text = text.slice(`[${choice.key}] ${choice.label}`.length + 1);
  }
  return { id, keys, text };
}

/** A wording change clears the current answer. Its old choices belong to the old labels. */
function preparedFor(q: Prompt, draft: Draft) {
  const current = earlier(q, { questions: draft.detail.questions, answers: draft.answers });
  const old = earlier(q, draft.previous);
  return (current && had(current.before, current.answer)) || (old && had(old.before, old.answer)) || '';
}

/** A question that waits for no answer any more: who answered it, or that its agent took it back. */
function Ended({ q, at, said }: { q: Prompt; at: string; said: string }) {
  const { answer, by, status } = q;
  const who =
    by === 'owner'
      ? 'Tu y as'
      : by === 'interlocutor'
        ? 'Le Chief y a'
        : by?.startsWith('thread:')
          ? 'Son coordinateur y a'
          : `${by ? 'Un spécialiste' : 'Quelqu’un'} y a`;
  return (
    <News
      title={
        answer
          ? `${who} déjà répondu ${dated('à', answer.at, at)}`
          : `L’agent ${status === 'withdrawn' ? 'a retiré sa question' : 'n’attend plus ta réponse'}`
      }
    >
      {answer && (
        <>
          La réponse est{' '}
          <strong className="font-medium text-foreground">
            {partsOf(q, answerOf(q)).join(', ')}
          </strong>
          .{' '}
        </>
      )}
      {said}
      Rien n’est parti d’ici, et tu n’as plus rien à faire.
    </News>
  );
}

interface Props {
  /** What the question reads until it is read here. */
  words: string;
  /** It takes the place of another one: the hand and the Enter key that were on that one do nothing here. */
  comes?: boolean;
  /** What became of the answer before it, in two words. */
  told?: string;
  onConflict?: (id: string) => void;
  onDismiss?: () => void;
  /** The question that shows, or the first one when they show together, and the name of its agent. Null when none can be read. */
  onAsk?: (question?: Prompt | null, name?: string) => void;
  /**
   * The daemon has the answer. The draft it was made from is unknown when it left before this window opened.
   * `sent` is false when the receipt was found again.
   */
  onAnswered?: (receipt: Receipt, draft: Draft | undefined, sent: boolean) => void;
  refresh?: () => void;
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

/** One question is one living card, even while a send is in flight across a switch between sheet and day. */
type SendOutcome =
  | { kind: 'committed'; receipt: Receipt; draft?: Draft }
  | { kind: 'conflict'; response: Detail; draft: Draft }
  | { kind: 'error'; error: unknown };

interface InFlightSend {
  op: string;
  count: number;
  held: boolean;
  wait?: Wait;
  done?: SendOutcome;
  notify?: (event: 'wait' | 'done') => void;
  fallback: {
    onAnswered?: Props['onAnswered'];
    refresh?: Props['refresh'];
  };
}

const inFlightSends = new Map<string, InFlightSend>();
/** Refusal notice received while no visible card kept this question on screen; shown once on next mount. */
const deferredRefusals = new Map<string, string>();

function conflictRefusal(count: number, response: Detail, sentDraft: Draft) {
  const changed =
    response.waiting != null &&
    ((response.deadline ?? null) !== (sentDraft.detail.deadline ?? null) ||
      JSON.stringify(response.waiting) !== JSON.stringify(sentDraft.detail.waiting ?? []));
  return `${count > 1 ? 'Tes réponses ne sont pas parties' : 'Ta réponse n’est pas partie'}${changed ? '\u00a0: l’échéance ou ceux qui attendent ont changé' : ''}. Relis, puis envoie.`;
}

function errorRefusal(error: unknown) {
  const keptError = unsent(error);
  if (keptError) return keptError;
  if (error === 'rejected') return 'Envoi refusé. Vérifie la taille des réponses et l’état de Fleet.';
  return undefined;
}

export function Decision({
  memory,
  scope,
  id,
  open: show,
  initialDetail,
  words,
  comes,
  told,
  refresh,
  idle,
  onConflict,
  onDismiss,
  onAsk,
  onAnswered,
  headingId,
  keys,
  next: coming = [],
  reach,
  openAll,
}: Props) {
  const subjects = useContext(ThreadLinks);
  const cardRef = useRef<HTMLDivElement>(null);
  const thumb = useMedia(phone);
  const answerPage = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  /** The title takes the keyboard, or only when what had it has left. */
  const moveFocus = useRef<boolean | 'left'>(false);
  /** What comes in sight once an answer has changed: its row, or the text that the owner took back. */
  const picked = useRef<'row' | 'text' | false>(false);
  /** The questions that showed at a press of the button, or came back with it, since an answer changed. */
  const reread = useRef<{ answers: Answer[]; questions: Set<Element> }>(undefined);
  const [editingFromReview, setEditingFromReview] = useState(false);
  const initial = useRef(initialDetail);
  const live = useRef(false);
  const loading = useRef(false);
  const reading = useRef(0);
  const [asked] = useState(presses);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const key = slot(scope, id);
  const pending = key + ':pending';
  const cache = key + ':draft';
  const activeSend = inFlightSends.get(key);
  const sending = useRef(!!activeSend && !activeSend.done);
  /** The owner waits: for what shows first, for a reading that they asked for, or for a send. */
  const [busy, setBusy] = useState(() => !!activeSend && !activeSend.done);
  const [problem, setProblem] = useState('');
  const [unsaved, setUnsaved] = useState(false);
  const [draft, setDraft] = useState<Draft | undefined>(() => (activeSend ? peek(scope, id, memory) : undefined));
  const latest = useRef(draft);
  useLayoutEffect(() => {
    latest.current = draft;
  }, [draft]);
  const [conflict, setConflict] = useState<Detail>();
  const [receipt, setReceipt] = useState<Receipt>();
  const [operation, setOperation] = useState(() => {
    if (activeSend) return activeSend.op;
    try {
      return localStorage.getItem(pending);
    } catch {
      return null;
    }
  });
  /** The answer that had left before this window opened, as this device kept it. */
  const [kept] = useState(() => (operation ? peek(scope, id, memory) : undefined));
  const [inFlight, setInFlight] = useState(() => !!activeSend && !activeSend.done);
  const [wait, tell] = useState<Wait | undefined>(() => activeSend?.wait);
  const [refused, setRefused] = useState('');
  /** The text box that the owner opened, which can still be empty. */
  const [writes, setWrites] = useState<string>();
  const view = draft?.detail;
  const context = conflict ?? view;
  const linked = context?.questions ?? [];
  /** What this decision asks for, and what waits after it: two agents never read the same. */
  const agents = [...linked.map(agentOf), ...coming.map(({ agent }) => agent)];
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
  const item = scope.board.needsYou.questions.items.find((q) => q.id === id);
  const asker = from ?? item;
  const agent = asker && agentOf(asker);
  const name = named(agent);
  useLayoutEffect(() => onAsk?.(unreadable ? null : from, name), [from, unreadable, name]);

  function open(nextId: string) {
    if (conflict) return press(nextId);
    show(nextId);
  }

  function keepFocusInCard(allowBody = false) {
    const active = document.activeElement;
    if (cardRef.current?.contains(active) || (allowBody && (!active || active === document.body))) {
      moveFocus.current = true;
    }
  }

  const previousStep = useRef(step);
  useLayoutEffect(() => {
    const before = previousStep.current;
    previousStep.current = step;
    const page = answerPage.current;
    if (count < 2 || step === undefined || before === undefined || before === step || !page) return;
    if (step < before) arrive(page, false);
    else riseFrom(page, 24);
  }, [step, count]);

  function save(d: Draft) {
    if (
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
    keep(d);
  }
  function keep(d: Draft) {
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
  function confirm(r: Receipt, sent = false, knownDraft?: Draft) {
    // Recovery by operation has no loaded view. Read the lineage before clearing its draft.
    const answered = knownDraft ?? draft ?? peek(scope, id, memory);
    setEditingFromReview(false);
    setRefused('');
    forget(r.operation);
    memory.delete(id);
    localStore.removeItem(cache);
    setReceipt(r);
    if (sent) vibrate('confirm');
    onAnswered?.(r, answered?.detail.id === id ? answered : undefined, sent);
  }
  /** The reading on its way is of no use any more: whoever pressed for it waits no longer. */
  function dropReading() {
    reading.current++;
    loading.current = false;
    asked.end();
  }
  const press = (follow?: string) => Promise.race([load(follow), asked.wait()]);
  /** This question is still before the owner, and the keyboard is on nothing else. */
  function attends() {
    const [card, at] = [cardRef.current, document.activeElement];
    return !!card?.getClientRects().length && isRead(card) && (at === document.body || card.contains(at));
  }
  /**
   * One that nobody asked for is quiet: what shows stays as it is until the reply, and another decision comes only before
   * who is still on this one. One that the owner asks for takes its place, unless it leads back here: this one is then
   * read again. Says whether what it read shows.
   */
  async function load(follow?: string, quiet = false) {
    if (idle || (quiet && loading.current) || sending.current || scope.disabled) return false;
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
        if (quiet && !attends()) return false;
        if (target.successor === id) return load();
        setProblem('');
        show(follow, target);
        return true;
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
        setProblem('Fleet n’a rien reçu. Recharge la question, puis envoie ta réponse à nouveau.');
      } else if (result.state === 'conflict') {
        const draft = latest.current;
        /** It leaves with the reading that no longer has it. What the owner prepared for it, or opened besides, stays with what became of it. */
        if (quiet && item && over(result) && view && !prepared(draft) && !prepared(draft?.previous)) return;
        if (conflict?.revision !== result.revision) keepFocusInCard(false);
        setEditingFromReview(false);
        setConflict(result);
        onConflict?.(id);
      } else if (result.state === 'open') {
        setConflict(undefined);
        if (result.revision !== view?.revision) {
          // Preserve the decoded comparison and its open zoom across a change in timing alone.
          if (view && JSON.stringify(view.questions) === JSON.stringify(result.questions))
            result.questions = view.questions;
          const resumed = resume(scope, result, memory);
          if (!moveFocus.current && cardRef.current?.contains(document.activeElement)) moveFocus.current = 'left';
          setDraft(resumed);
          // Browsing decisions is read-only until the owner actually edits one, or finds here what they wrote for the one before.
          if (prepared(resumed) && !draftOf(scope, id, memory)) keep(resumed);
          else setUnsaved(memory.has(id));
        }
      }
      return true;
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
    if (!idle) return;
    // Cancel in-flight reads on tab switch, never an active send().
    dropReading();
    if (!sending.current) setBusy(false);
  }, [idle]);
  const poll = usePoll(!idle);
  useLayoutEffect(() => {
    if (!receipt || receipt.recipients.some((r) => r.state === 'pending')) void load(undefined, true);
  }, [scope.board, poll, scope.disabled, idle]);
  const arriving = useArrival(cardRef, conflict?.revision ?? (view && (count === 1 ? view.questions[0].seen : '')), !!comes);
  useLayoutEffect(() => {
    if (moveFocus.current === true || (moveFocus.current && document.activeElement === document.body)) {
      heading.current?.focus();
      if (reviewing && matchMedia('(max-height: 35rem)').matches) heading.current?.scrollIntoView({ block: 'start' });
    }
    moveFocus.current = false;
  }, [view, step, draft?.checkedRevision, conflict?.revision, receipt?.operation, refused, problem]);
  useLayoutEffect(() => {
    if (picked.current === 'text') cardRef.current?.querySelector('textarea')?.focus();
    else if (picked.current && cardRef.current) revealPick(cardRef.current);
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
    bringBack(request, next);
    questions.add(next);
    look();
    return true;
  }
  const settleSend = useRef<(entry: InFlightSend) => void>(undefined);
  settleSend.current = (entry: InFlightSend) => {
    const outcome = entry.done;
    if (!outcome) return;
    if (inFlightSends.get(key) === entry) inFlightSends.delete(key);
    sending.current = false;
    setInFlight(false);
    if (outcome.kind === 'committed') {
      if (!loading.current) setBusy(false);
      confirm(outcome.receipt, true, outcome.draft);
      refresh?.();
      return;
    }
    if (outcome.kind === 'conflict') {
      const { response, draft: sentDraft } = outcome;
      forget(entry.op);
      setRefused(conflictRefusal(entry.count, response, sentDraft));
      keepFocusInCard(true);
      setEditingFromReview(false);
      /** The one question is still asked, in other words. It shows at once, with what the owner had chosen, and waits for a choice. */
      const now = entry.count === 1 && (response.successor ?? response.questions.find(answerable)?.id);
      void (async () => {
        if (!now || !(await (now === id ? load() : load(now, true)))) {
          if (!live.current) return;
          setConflict(response);
          onConflict?.(id);
        }
        if (live.current && !loading.current) setBusy(false);
        refresh?.();
      })();
      return;
    }
    const at = document.activeElement;
    moveFocus.current = entry.held && (at === document.body || !!cardRef.current?.contains(at));
    const message = errorRefusal(outcome.error);
    if (message) {
      forget(entry.op);
      setRefused(message);
    } else setProblem(doubt);
    if (!loading.current) setBusy(false);
  };

  useLayoutEffect(() => {
    const missed = deferredRefusals.get(key);
    if (missed) setRefused(missed);
  }, [key]);

  useEffect(() => {
    if (!refused || deferredRefusals.get(key) !== refused) return;
    const frame = requestAnimationFrame(() => {
      if (live.current && cardRef.current?.getClientRects().length && deferredRefusals.get(key) === refused) {
        deferredRefusals.delete(key);
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [key, refused]);

  useLayoutEffect(() => {
    const entry = inFlightSends.get(key);
    if (!entry) return;
    entry.fallback = { onAnswered, refresh };
    const listener = (event: 'wait' | 'done') => {
      if (!live.current) return;
      if (event === 'wait') tell(entry.wait);
      else settleSend.current?.(entry);
    };
    entry.notify = listener;
    if (entry.wait !== undefined) tell(entry.wait);
    if (entry.done) settleSend.current?.(entry);
    return () => {
      if (entry.notify === listener) entry.notify = undefined;
    };
  }, [key, operation, onAnswered, refresh]);

  async function send() {
    const alone =
      draft && count === 1 && !reviewing && !(draft.previous && draft.checkedRevision !== draft.detail.revision);
    if (
      !draft ||
      (!reviewing && !alone) ||
      busy ||
      sending.current ||
      inFlightSends.has(key) ||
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
    if (cardRef.current && recalls(cardRef.current, draft.answers)) return;
    const op = operationId();
    try {
      localStore.setItem(pending, op);
    } catch {
      setProblem('Envoi impossible. Libère de l’espace local pour enregistrer le suivi de cet envoi.');
      return;
    }
    setProblem('');
    setRefused('');
    deferredRefusals.delete(key);
    const held = !!cardRef.current?.contains(document.activeElement);
    const sentDraft = draft;
    dropReading();
    const entry: InFlightSend = {
      op,
      count,
      held,
      fallback: { onAnswered, refresh },
    };
    inFlightSends.set(key, entry);
    setOperation(op);
    sending.current = true;
    setInFlight(true);
    setBusy(true);
    try {
      const answer = exchange(scope, 'answer', {
        epoch,
        id,
        revision: sentDraft.detail.revision,
        operation: op,
        answers: sentDraft.answers.map((a) => ({ ...a, text: a.text?.trim() ? a.text : null })),
      });
      const response = await until(answer, {
        says: `Fleet n’a pas encore répondu. Tu peux aller ailleurs, ${count > 1 ? 'elles sont' : 'elle est'} en route.`,
        told: (w) => {
          entry.wait = w;
          entry.notify?.('wait');
        },
        receipt: async () => {
          const found = await exchange(scope, 'decision', { epoch, operation: op });
          return found.state === 'committed' ? found : undefined;
        },
      });
      if (response.state === 'committed') {
        if (localStorage.getItem(pending) === op) localStore.removeItem(pending);
        deferredRefusals.delete(key);
        memory.delete(id);
        localStore.removeItem(cache);
        entry.done = { kind: 'committed', receipt: response, draft: sentDraft };
        if (entry.notify) entry.notify('done');
        else {
          if (inFlightSends.get(key) === entry) inFlightSends.delete(key);
          entry.fallback.onAnswered?.(response, sentDraft.detail.id === id ? sentDraft : undefined, true);
          entry.fallback.refresh?.();
        }
      } else {
        if (localStorage.getItem(pending) === op) localStore.removeItem(pending);
        deferredRefusals.set(key, conflictRefusal(entry.count, response, sentDraft));
        entry.done = { kind: 'conflict', response, draft: sentDraft };
        if (entry.notify) entry.notify('done');
        else {
          if (inFlightSends.get(key) === entry) inFlightSends.delete(key);
          entry.fallback.refresh?.();
        }
      }
    } catch (error) {
      const message = errorRefusal(error);
      if (message) {
        if (localStorage.getItem(pending) === op) localStore.removeItem(pending);
        deferredRefusals.set(key, message);
      }
      entry.done = { kind: 'error', error };
      if (entry.notify) entry.notify('done');
      else if (inFlightSends.get(key) === entry) inFlightSends.delete(key);
    }
  }

  function advance() {
    if (!draft || !view) return;
    if (count === 1) void send();
    else save({ ...draft, step: draft.step + 1 });
  }

  if (receipt) return null;
  const hasChanges = !!(draft?.previous && draft.checkedRevision !== view?.revision);
  /** The one question of this decision, as long as it waits for its answer. */
  const lone = !conflict && count === 1 ? view!.questions[0] : undefined;
  const was = earlier(lone, draft?.previous);
  /** It has other words since the owner chose, so nothing is chosen any more: to choose again is to check it. */
  const renewed = !!was && hasChanges && !prepared(draft);
  /** What left, and has had no reply. */
  const left = operation && !inFlight && !scope.lost && !conflict ? (draft ?? (problem ? kept : undefined)) : undefined;
  const unsure = left?.detail.questions.length === 1;
  /** It waits for no answer any more. */
  const ended = conflict && over(conflict) ? conflict.questions[0] : undefined;
  const goOn = ended && onDismiss && (coming[0] && reach ? reach(coming[0]) : onDismiss);
  const asking = unsure ? left : !conflict && (!hasChanges || renewed) && (!operation || inFlight) ? draft : undefined;
  const current = asking && !reviewing ? asking.detail.questions[asking.step] : undefined;
  const given = current && asking!.answers[asking!.step];
  const answered = !!current && ready(asking!, asking!.step);
  const allReady = !!asking && unready(asking) < 0;
  const sendable = !busy && !scope.disabled && !scope.board.paused && !problem;
  const text = (count === 1 ? from?.text : current?.text) ?? words;
  /** The text box of this question, and of no other one. */
  const box = current && `${current.id}${current.seen}:${asking!.step}`;
  const room = current && limitOf(asking!, asking!.step);
  const others = waiting.filter((one) => one !== name);
  const line = { next: coming, reach, openAll, wait };
  const stay = reviewing ? 'tes réponses restent ici.' : 'ta réponse reste ici.';
  const reasons = [
    scope.lost && view && !operation && `${scope.lost}\u00a0: ${stay}`,
    scope.board.paused && `Fleet est en pause\u00a0: ${stay}`,
    unsaved && 'Brouillon en mémoire uniquement. Garde cette fenêtre ouverte.',
    !(unsure && problem === doubt) && problem,
    !renewed && refused,
  ].flatMap((stop) =>
    stop && !ended ? (
      <StatusLabel key={stop} as="p" tone="warning" role="status" className="m-0 pl-[calc(1.1em+0.5rem)] -indent-[calc(1.1em+0.5rem)] text-sm/5">
        {stop}
      </StatusLabel>
    ) : (
      []
    ),
  );
  const stops = room?.says
    ? [
        <p key="limit" data-part="limit" className={cn('m-0 text-sm/5', room.past ? 'text-destructive' : 'text-muted-foreground')}>
          {room.says}
        </p>,
        ...reasons,
      ]
    : reasons;
  const size = count || (item?.members?.length ?? 1);
  /** One that was opened from the whole list can be one of those that the reading leaves out. */
  const leftOut = Math.max(0, scope.board.needsYou.questions.more - (initialDetail && !item ? 1 : 0));
  const lead = {
    name,
    whole: agent && wholeName(agent, scope.board),
    ...(from && subjects?.(from.thread)),
    heading,
    headingId,
    over: !!ended,
    enters: !!goOn,
    stands: (told || !ended) && (
      <>
        {told && (
          <span className={cn('inline-flex items-baseline gap-1.5 text-foreground', size > 1 && 'order-1')}>
            <Check aria-hidden className="size-3.5 self-center" />
            {told}{' '}
          </span>
        )}
        {!ended && <span>{standing(coming, leftOut, step ?? 0, size, reviewing)}</span>}
      </>
    ),
    aside: initialDetail && onDismiss && (
      <Button variant="ghost" onClick={onDismiss}>
        Fermer
      </Button>
    ),
  };
  function reply(a: Answer) {
    if (!asking || !given) return;
    setRefused('');
    picked.current = a.keys !== given.keys && 'row';
    const answers = asking.answers.slice();
    answers[asking.step] = a;
    const edits = asking.edits?.slice() ?? asking.answers.map(() => 0);
    edits[asking.step] = Math.max(Date.now(), edits[asking.step] + 1);
    save({ ...asking, answers, edits });
  }
  const retryButton = (problem || operation) && !inFlight && !scope.disabled && (
    <Button variant="outline" disabled={busy} during={operation ? 'Lecture du reçu…' : 'Lecture…'} onClick={() => press()}>
      {operation ? 'Vérifier l’envoi' : 'Recharger'}
    </Button>
  );

  return (
    <div
      ref={cardRef}
      data-part="ask-decision"
      aria-busy={busy}
      className="flex min-h-[inherit] flex-col"
      {...arriving}
      onKeyDown={(e) => {
        if (goOn && e.key === 'Enter' && e.target === heading.current && !e.repeat && !composing(e.nativeEvent)) {
          e.preventDefault();
          e.stopPropagation();
          return goOn();
        }
        // A preview dialog bubbles through this card too. Only the heading and
        // actual answer controls may handle choice keys.
        if (!current || !(e.target instanceof HTMLElement)) return;
        const title = e.target === heading.current && (e.key.length !== 1 || singleKeys());
        if (title || e.target.matches('input[data-option-input], button[data-option-other]')) keys?.current?.(e);
      }}
    >
      <div ref={answerPage} data-part="answer-page" className="grow">
        <div data-part="asking">
          <div data-part="question-prompt">
          {asking && reviewing ? (
            <Lead {...lead} says=" attend ta décision." asked="Relis tes réponses" />
          ) : (
            (!conflict || ended) && (
              <Asked
                {...lead}
                text={text}
                project={asker?.project}
                since={scope.lost || ended ? undefined : item?.createdAt}
                until={view?.deadline}
                at={poll.at}
                pictured={!!current && pictured(current)}
                told={
                  ended ? (
                    <Ended q={ended} at={poll.at} said={draft ? preparedFor(ended, draft) : ''} />
                  ) : left && unsure ? (
                    <News warns title="Ta réponse est peut-être arrivée">
                      Tu as répondu {new Intl.ListFormat('fr').format(partsOf(left.detail.questions[0], left.answers[0]))}, mais Fleet n’a
                      pas confirmé l’avoir reçu. Rien ne sera renvoyé tout seul.
                    </News>
                  ) : (
                    asking &&
                    was && (
                      <Renewed
                        q={lone!}
                        was={was}
                        chosen={prepared(asking)}
                        take={(text) => {
                          reply({ ...asking.answers[0], text });
                          picked.current = 'text';
                        }}
                      />
                    )
                  )
                }
              >
                {current && (view?.cost || others.length > 0) && (
                  <div data-part="decision-context" className="grid gap-2">
                    {view?.cost && <p className={limit}>{view.cost}</p>}
                    {others.length > 0 && (
                      <p className={limit}>
                        {new Intl.ListFormat('fr').format(others)}{' '}
                        {others.length === 1 ? 'attend aussi ta réponse.' : 'attendent aussi ta réponse.'}
                      </p>
                    )}
                  </div>
                )}
              </Asked>
            )
          )}
          {!current && stops.length > 0 && <div className="mt-3 grid gap-2 first:mt-0">{stops}</div>}
          </div>
          <div data-part="question-answers">
          {ended ? (
            ended.answer && (
              <Question q={ended} answer={answerOf(ended)} change={() => {}} writing={false} write={() => {}} frozen left label={headingId} />
            )
          ) : conflict ? (
            <div className="grid gap-3">
              <Conflict
                heading={heading}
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
          ) : hasChanges && !renewed && draft && view && !operation ? (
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
            <div className="mt-4 max-w-(--answers) divide-y divide-border">
              {asking.detail.questions.map((q, i) => (
                <section key={q.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 py-3">
                  <div className="grid min-w-0 flex-[1_1_12rem] gap-1 wrap-anywhere">
                    <h3 data-part="request-text" className="m-0 text-sm/5 font-normal whitespace-pre-wrap text-muted-foreground">
                      {q.text}
                    </h3>
                    <Response q={q} answer={asking.answers[i]} />
                  </div>
                  <div className="ml-auto">
                    <Button
                      variant="ghost"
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
          ) : current && asking && given ? (
            <>
              {asking.previous && !(was && asking.previous.questions.length === 1 && toldWhole(was, current)) && (
                <Disclosure summary="Voir les changements" className="mt-3 max-w-(--answers) border-0">
                  <Changes now={asking.detail.questions} old={asking.previous} />
                </Disclosure>
              )}
              <Question
                key={box}
                q={current}
                before={earlier(current, asking.previous)?.before}
                answer={given}
                frozen={inFlight || unsure}
                left={unsure}
                label={headingId}
                room={room}
                writing={writes === box}
                write={(on) => setWrites(on ? box : undefined)}
                onSubmitShortcut={answered ? advance : undefined}
                keyHandlerRef={keys}
                change={reply}
              />
            </>
          ) : operation || problem ? (
            <div className="mt-4 flex flex-wrap items-center gap-3">
              {operation && (busy || !problem) && (
                <p role="status" className={limit}>
                  Vérification de l’envoi…
                </p>
              )}
              {retryButton}
            </div>
          ) : (
            <Reads busy={busy} />
          )}
          </div>
        </div>
      </div>
      {ended ? (
        /* The act names the first of them. */
        <Acts stays {...line} next={reach ? coming.slice(1) : coming}>
          {goOn && (
            <Go able quiet onClick={goOn}>
              {onward(reach && coming[0])}
            </Go>
          )}
        </Acts>
      ) : asking && reviewing ? (
        <Acts
          {...line}
          stays={thumb || undefined}
          hint={count > 1 && <p className={aside}>Si une des questions change d’ici là, rien ne part.</p>}
        >
          <Go
            className="half:landscape:basis-auto!"
            able={sendable}
            waiting={inFlight && 'Envoi…'}
            wait={wait}
            onClick={firstClick(() => void send())}
          >
            {count === 1 ? 'Envoyer la réponse' : `Envoyer les ${count} réponses`}
          </Go>
          {retryButton}
          <Button variant="ghost" disabled={inFlight} onClick={() => save({ ...asking, step: Math.max(0, count - 1) })}>
            Retour
          </Button>
        </Acts>
      ) : unsure ? (
        <Acts
          stays
          hint={
            <Hint card={cardRef} question={questionLabel(text, scope.board)} stops={stops}>
              <p className={aside}>Fleet relit son reçu. Tu ne risques pas de répondre deux fois.</p>
            </Hint>
          }
          {...line}
        >
          <Go able={!scope.disabled} disabled={busy || scope.disabled} during="Lecture du reçu…" onClick={() => press()}>
            Vérifier l’envoi
          </Go>
        </Acts>
      ) : current && asking && given ? (
        <Acts
          stays={answered || writes === box || !!given.text || !current.options.length}
          hint={
            <Hint card={cardRef} question={questionLabel(text, scope.board)} stops={stops}>
              {answered ? <p className={cn(aside, 'phone:hidden')}>Tu peux encore changer.</p> : current.options.length > 0 && <KeysOf q={current} />}
            </Hint>
          }
          {...line}
        >
          {count === 1 ? (
            <Go
              able={answered && !room?.past && sendable}
              disabled={!answered}
              waiting={inFlight && 'Envoi…'}
              wait={wait}
              className="overflow-hidden"
              onClick={firstClick(() => void send())}
            >
              <span className="truncate">{sends(current, given, !!room?.past, writes === box)}</span>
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
      ) : (
        /** The act keeps its place while the answers are read. */
        !view && !conflict && !operation && !problem && !scope.lost && (
          <Acts stays={false} {...line}>
            <Go able={false} disabled>
              {item?.options?.length === 0 ? 'Écris ta réponse' : 'Choisis une réponse'}
            </Go>
          </Acts>
        )
      )}
    </div>
  );
}
