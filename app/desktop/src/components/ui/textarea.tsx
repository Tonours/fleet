import { useEffect, useId, useLayoutEffect, useRef, type ComponentProps, type RefObject } from 'react';
import { cn } from '#lib/utils';
import { grow } from '../../growth';
import { host } from '../../phone';
import { actKey, field as outline } from './input';

/** Where the owner was in each text whose field has left, and what showed of it. */
const left = new Map<string, [start: number, end: number, top: number]>();

/**
 * Every text of the owner is written in this field, whatever draws it. It is as high as its text, up to the limit of
 * its style. Enter starts a line, and Ctrl or Cmd with it presses the act beside. A message, which Enter sends, takes
 * the key first. The last `excess` characters do not fit: they stay, the field counts them, and its act waits. What
 * is only read aloud keeps to the top of what holds the field: beside the text, it would lengthen a dialog that scrolls.
 * On a computer nothing changes a word. A phone helps with prose: a text that is none says so with `verbatim`.
 */
export function Field({
  ref,
  box,
  value,
  excess = 0,
  onChange,
  onKeyDown,
  'aria-describedby': described,
  ...props
}: Omit<ComponentProps<'textarea'>, 'maxLength' | 'ref' | 'value'> & {
  ref?: RefObject<HTMLTextAreaElement | null>;
  /** The style of what has its outline: the text alone fades where it goes on, not its ground. */
  box?: string;
  value: string;
  excess?: number;
}) {
  const own = useRef<HTMLTextAreaElement>(null);
  const field = ref ?? own;
  const typing = useRef(false);
  const last = useRef('');
  const id = useId();
  // What it says while it is empty takes its lines too.
  const hint = value ? '' : props.placeholder;
  useLayoutEffect(() => {
    const el = field.current!;
    // Not by React: it writes each text in the document too, and every letter would style the whole page again.
    if (el.value !== value) {
      const { value: theirs, selectionStart: start, selectionEnd: end } = el;
      const before = value.endsWith(theirs) && value.length - theirs.length;
      el.value = value;
      // What comes back before their text leaves them where they were in it.
      if (before) el.setSelectionRange(start + before, end + before);
    }
    const taller = grow(el, !!last.current && value.startsWith(last.current));
    last.current = value;
    // A line typed can push the button of a message below the fold, or the end of a text: they come back. The app also
    // empties a text, or gives it back: only what the owner types moves the page.
    const shows = el.closest('.composer-box') ?? (el.selectionEnd === el.textLength && el);
    if (taller && typing.current && shows) shows.scrollIntoView({ block: 'nearest' });
    typing.current = false;
  }, [value, hint]);
  // They come back where they were in it, or at its end: they go on with it.
  useLayoutEffect(() => {
    const el = field.current!;
    const [start, end, top] = left.get(el.value) ?? [el.textLength, el.textLength, el.scrollHeight];
    left.delete(el.value);
    el.setSelectionRange(start, end);
    el.scrollTop = top;
    return () => void left.set(el.value, [el.selectionStart, el.selectionEnd, el.scrollTop]);
  }, []);
  // The box of a message is larger than its field: pressed anywhere but on what acts, it is written in.
  useEffect(() => {
    const el = field.current!;
    const box = el.closest<HTMLElement>('.composer-box');
    const press = (e: MouseEvent) => {
      if ((e.target as Element).closest('textarea, button, a, input, [role=listbox]')) return;
      e.preventDefault();
      el.focus({ preventScroll: true });
    };
    box?.addEventListener('mousedown', press);
    return () => box?.removeEventListener('mousedown', press);
  }, []);
  const text = (
    <textarea
      {...(!host && { spellCheck: false, autoCorrect: 'off' })}
      {...props}
      ref={field}
      aria-invalid={excess > 0 || undefined}
      aria-describedby={[described, excess > 0 && id].filter(Boolean).join(' ') || undefined}
      onChange={(e) => {
        typing.current = true;
        onChange?.(e);
      }}
      onKeyDown={(e) => {
        onKeyDown?.(e);
        actKey(e);
      }}
    />
  );
  return (
    <>
      {box ? <div className={box}>{text}</div> : text}
      {excess > 0 && (
        <small id={id} aria-hidden className="block text-xs/5 text-warning">
          {excess} {excess > 1 ? 'caractères' : 'caractère'} de trop.
        </small>
      )}
      <span aria-live="polite" className="sr-only top-0">
        {excess > 0 && 'Texte trop long.'}
      </span>
    </>
  );
}

/** The same with the outline of the other controls. `rows` is the least that it shows. */
export function Textarea({ className, ...props }: ComponentProps<typeof Field>) {
  return <Field box={cn(outline, 'field-box p-0 has-disabled:opacity-50', className)} className="block w-full px-3 pt-(--over) pb-(--under)" {...props} />;
}
