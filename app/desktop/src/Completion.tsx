import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type RefObject } from 'react';
import { cn } from '#lib/utils';
import { useBack } from './back';
import { called, completed, naming, offered, type Offer, type Skills } from './naming';
import type { Scope } from './desktop';
import { composing, exchange } from './dialogue';
import { lineOf } from './growth';

const step = (how: string, from: string, to: string) => [how, from, to].join('\0');

/** The commands and the skills that a field offers while a name is written after a slash. */
export function useCompletion({ scope, field, text, write, harness, commands = [], disabled, active = true }: {
  scope: Scope;
  field: RefObject<HTMLTextAreaElement | null>;
  text: string;
  write: (text: string) => void;
  /** The one that reads the message. */
  harness?: string;
  /** They act on the window, so each is a whole message by itself. */
  commands?: Offer[];
  disabled?: boolean;
  /** Whether the field's view is on screen. Hidden, it asks for nothing. */
  active?: boolean;
}) {
  const id = useId();
  const [caret, setCaret] = useState<number>();
  const [skills, setSkills] = useState<Skills>();
  const [picked, pick] = useState(0);
  const [left, leave] = useState<number>();
  const [moved, move] = useState(false);
  /** Where the owner goes on once undo leads from the text of after a completion to the one of before, or redo back. */
  const carets = useRef(new Map<string, number>());
  const name = !active || disabled || caret === undefined ? undefined : naming(text, caret);
  const known = scope.board.desktop.skills;
  const ready = active && !!known;
  const wanted = active && !!name && !!known;
  const warmed = useRef(false);
  const latest = useRef(scope);
  useLayoutEffect(() => {
    latest.current = scope;
  });
  /** Read as the field opens: the first name would wait for them, and leave as it is typed. */
  useEffect(() => {
    if (!known) warmed.current = false;
    if (!ready || warmed.current) return;
    let alive = true;
    exchange(latest.current, 'skills', {}).then(
      (reply) => {
        if (!alive) return;
        warmed.current = true;
        setSkills((newer) => newer ?? reply.skills);
      },
      () => {},
    );
    return () => {
      alive = false;
    };
  }, [known, ready]);
  useEffect(() => {
    if (!wanted) return;
    let alive = true;
    exchange(latest.current, 'skills', {}).then(
      (reply) => alive && setSkills(reply.skills),
      () => {},
    );
    return () => {
      alive = false;
    };
  }, [wanted]);
  useEffect(() => {
    pick(0);
    move(false);
  }, [name?.query, name?.from]);
  useEffect(() => {
    if (!name) leave(undefined);
  }, [!name]);

  const alone = !!name && !(text.slice(0, name.from) + text.slice(caret)).trim();
  const query = name?.query ?? '';
  const acts = alone ? offered(commands, query) : [];
  const names = offered((known && skills?.[harness ?? 'claude'] || []).map((s) => ({ name: s.name, says: s.description })), query);
  const offers = [...acts, ...names];
  const open = !!name && left !== name.from && offers.length > 0;
  const at = Math.min(picked, offers.length - 1);
  /** The name is whole: Enter sends it, as it would without the list. */
  const whole = !moved && !offers[at]?.run && offers[at]?.name.toLowerCase() === query;
  useBack(open, () => name && leave(name.from), true);

  /** The name is typed over what they wrote of it, so that they can undo it. A keyboard that composes it stops there. */
  function take(offer: Offer) {
    const el = field.current;
    if (!el || !name || caret === undefined) return;
    el.focus({ preventScroll: true });
    if (offer.run) {
      write('');
      offer.run();
      return;
    }
    const next = completed(text, name.from, caret, called(harness, offer.name));
    carets.current.set(step('historyUndo', next.text, text), caret).set(step('historyRedo', text, next.text), next.caret);
    el.setSelectionRange(name.from, caret);
    document.execCommand('insertText', false, next.text.slice(name.from, next.text.length - text.length + caret));
    el.setSelectionRange(next.caret, next.caret);
    // Only what a key types brings its line back into sight.
    if (next.caret === el.textLength) el.scrollTop = el.scrollHeight;
  }
  /** Whether the list took the key. */
  function key(e: KeyboardEvent) {
    if (!open || composing(e.nativeEvent) || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      move(true);
      pick((at + (e.key === 'ArrowDown' ? 1 : -1) + offers.length) % offers.length);
    } else if (e.key === 'Escape') leave(name.from);
    else if (e.key === 'Tab' || e.key === 'Enter') {
      if (e.key === 'Enter' && whole) return false;
      take(offers[at]);
    } else return false;
    e.preventDefault();
    e.stopPropagation();
    return true;
  }
  /** Only in a name: everywhere else, what moves the caret would draw the page once more. */
  const see = ({ selectionStart: at, selectionEnd, value }: HTMLTextAreaElement) =>
    setCaret(at === selectionEnd && naming(value, at) ? at : undefined);
  return {
    key,
    /** Whether Enter goes to the list. */
    takes: open && !whole,
    /** For the text field. */
    field: {
      // The caret moves with the words: read after them, a name would end and start again at each letter.
      onInput: ({ currentTarget: el, nativeEvent }: FormEvent<HTMLTextAreaElement>) => {
        const at = carets.current.get(step((nativeEvent as InputEvent).inputType, text, el.value));
        if (at !== undefined) el.setSelectionRange(at, at);
        see(el);
      },
      onSelect: (e: { currentTarget: HTMLTextAreaElement }) => see(e.currentTarget),
      onBlur: () => setCaret(undefined),
      'aria-autocomplete': 'list' as const,
      'aria-controls': open ? id : undefined,
      'aria-activedescendant': open ? id + at : undefined,
    },
    list: open && <List id={id} field={field} acts={acts} names={names} at={at} take={take} />,
  };
}

function List({ id, field, acts, names, at, take }: {
  id: string;
  field: RefObject<HTMLTextAreaElement | null>;
  acts: Offer[];
  names: Offer[];
  at: number;
  take: (offer: Offer) => void;
}) {
  const groups = [
    { title: 'Commandes', offers: acts, from: 0 },
    { title: 'Skills', offers: names, from: acts.length },
  ].filter(({ offers }) => offers.length);
  const list = useRef<HTMLDivElement>(null);
  /** Over a large box it would be out of the window: it stands over the line that is written, or under it with more room. */
  const puts = () => {
    const el = list.current!;
    const box = el.parentElement!;
    el.removeAttribute('style');
    if (!box.hasAttribute('data-larger')) {
      const above = Math.floor(box.getBoundingClientRect().top - 12);
      if (above > 0) el.style.maxHeight = `min(20rem, ${above}px)`;
      return;
    }
    const from = field.current!.getBoundingClientRect().top - box.getBoundingClientRect().top;
    const { top, bottom } = lineOf(field.current!);
    const [over, under] = [from + top, box.clientHeight - from - bottom];
    const up = over > el.offsetHeight + 16 || over > under;
    Object.assign(el.style, up ? { bottom: `${box.clientHeight - over}px` } : { top: `${from + bottom}px`, bottom: 'auto', marginTop: '0.5rem' });
    el.style.maxHeight = `min(var(--available-height), ${Math.max(over, under) - 16}px)`;
  };
  useLayoutEffect(puts);
  useLayoutEffect(() => {
    const box = list.current;
    const item = box?.querySelector<HTMLElement>('[aria-selected=true]');
    if (!box || !item) return;
    const boxRect = box.getBoundingClientRect();
    const itemRect = item.getBoundingClientRect();
    if (itemRect.top < boxRect.top) box.scrollTop -= boxRect.top - itemRect.top;
    else if (itemRect.bottom > boxRect.bottom) box.scrollTop += itemRect.bottom - boxRect.bottom;
  }, [at, names]);
  useEffect(() => {
    const text = field.current!;
    const sizes = new ResizeObserver(puts);
    sizes.observe(text);
    sizes.observe(text.parentElement!);
    text.addEventListener('scroll', puts, { passive: true });
    return () => {
      sizes.disconnect();
      text.removeEventListener('scroll', puts);
    };
  }, []);
  return (
    <div
      ref={list}
      id={id}
      role="listbox"
      aria-label="Commandes et skills"
      data-part="completion"
      data-side="top"
      // The field keeps the focus and its caret.
      onMouseDown={(e) => e.preventDefault()}
      className="picker-list absolute inset-x-0 bottom-full z-30 mb-2 [--available-height:min(20rem,40vh)] [--available-width:100%]"
    >
      {groups.map(({ title, offers, from }) => (
        <div key={title} role="group" aria-label={title} className="not-first:mt-1 not-first:border-t not-first:pt-1">
          <p aria-hidden className="m-0 px-2 py-1 text-xs font-semibold text-muted-foreground">
            {title}
          </p>
          {offers.map((offer, n) => (
            <div
              key={offer.name}
              id={id + (from + n)}
              role="option"
              aria-selected={from + n === at}
              onClick={() => take(offer)}
              className={cn(
                'flex min-h-8 cursor-pointer items-baseline gap-3 rounded-sm px-2 py-1.5 text-sm/5 hover:bg-accent phone:min-h-11',
                from + n === at && 'bg-accent',
              )}
            >
              <span className="shrink-0 font-medium">/{offer.name}</span>
              <span className="min-w-0 truncate text-muted-foreground">{offer.says}</span>
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
