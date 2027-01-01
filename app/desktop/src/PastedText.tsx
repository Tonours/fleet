import { FileText, X } from 'lucide-react';
import {
  useEffect, useLayoutEffect, useRef, useState,
  type ClipboardEvent, type FormEvent, type KeyboardEvent, type ReactNode, type RefObject,
} from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import { composing, operationId } from './dialogue';
import { showLine } from './growth';
import { inOpenFence, normalizePaste, pasteLabel, shouldFold, type Paste } from './pasted';
import { onToField } from './phone';
import { UndoLine } from './undo';

type RemovedEntry = { paste: Paste; index: number };
type LastAct =
  | { kind: 'paste'; paste: Paste; replaced: boolean; value: string }
  | { kind: 'remove'; entries: RemovedEntry[]; value: string }
  | { kind: 'unfold'; paste: Paste; index: number; value: string };

const escapeHtml = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const SCROLL_FAST_MAX = 4000;

function clipboardFiles(e: ClipboardEvent<HTMLTextAreaElement>) {
  const files = Array.from(e.clipboardData?.files ?? []);
  if (!files.length && e.clipboardData?.items) {
    for (const item of Array.from(e.clipboardData.items)) {
      const file = item.kind === 'file' ? item.getAsFile() : null;
      if (file) files.push(file);
    }
  }
  return files;
}

/**
 * Attaches long pasted texts (>= 25 lines or >= 1,500 chars) as chips over a field, except inside an
 * open code fence or via Ctrl/Cmd+Shift+V. Reverses only the immediately preceding chip action (or
 * consecutive chip removals) on Ctrl/Cmd+Z while the field still holds the value it left, forgetting it
 * at the first input after, and offers `UndoLine` after removing a chip.
 */
export function usePasted({
  field, words, pastes, change, readOnly = false, onFiles, filesFirst = false, scope,
}: {
  field: RefObject<HTMLTextAreaElement | null>;
  words: string;
  pastes: readonly Paste[];
  change: (next: { words: string; pastes: readonly Paste[] }) => void;
  readOnly?: boolean;
  onFiles?: (files: File[]) => void;
  filesFirst?: boolean;
  scope?: string;
}) {
  const [viewing, setViewing] = useState<string>();
  const [removed, setRemoved] = useState<{ entries: RemovedEntry[]; token: number }>();
  const [notice, setNotice] = useState({ id: 0, text: '' });
  const lastAct = useRef<LastAct | null>(null);
  const plainPaste = useRef(false);
  const internal = useRef(false);
  const latest = useRef({ words, pastes });
  useLayoutEffect(() => void (latest.current = { words, pastes }));

  const announce = (text: string) => setNotice(({ id }) => ({ id: id + 1, text }));
  const muted = (fn: () => void) => {
    internal.current = true;
    try { fn(); } finally { internal.current = false; }
  };
  const reset = () => {
    lastAct.current = null;
    plainPaste.current = false;
    setViewing(undefined);
    setRemoved(undefined);
  };
  useEffect(reset, [scope]);

  const opened = viewing ? pastes.find((p) => p.id === viewing) : undefined;
  useLayoutEffect(() => { if (viewing && !opened) setViewing(undefined); }, [viewing, opened]);

  function putBack(entry: RemovedEntry) {
    const current = latest.current.pastes;
    if (current.some((item) => item.id === entry.paste.id)) return;
    const next = [...current];
    next.splice(Math.min(entry.index, next.length), 0, entry.paste);
    change({ words: latest.current.words, pastes: next });
    announce('Texte collé rétabli.');
    onToField(field.current);
  }

  function restoreFromLine() {
    if (!removed?.entries.length) return;
    const entry = removed.entries.at(-1)!;
    const rest = removed.entries.slice(0, -1);
    setRemoved(rest.length ? { entries: rest, token: removed.token + 1 } : undefined);
    if (lastAct.current?.kind === 'remove') {
      const remaining = lastAct.current.entries.filter((item) => item.paste.id !== entry.paste.id);
      lastAct.current = remaining.length ? { ...lastAct.current, entries: remaining } : null;
    }
    putBack(entry);
  }

  function onPaste(e: ClipboardEvent<HTMLTextAreaElement>) {
    const rawOnly = plainPaste.current;
    plainPaste.current = false;
    if (readOnly) return;
    const files = clipboardFiles(e);
    const raw = e.clipboardData?.getData('text/plain') ?? '';
    if (files.length > 0 && (filesFirst || !raw)) {
      if (onFiles) { e.preventDefault(); onFiles(files); }
      return;
    }
    const el = e.currentTarget;
    const [start, end] = [el.selectionStart, el.selectionEnd];
    if (!raw || rawOnly || inOpenFence(el.value, start) || !shouldFold(raw)) return;
    e.preventDefault();
    const replaced = end > start;
    if (replaced) {
      muted(() => { document.execCommand('delete'); });
    } else {
      // Break native typing coalescing so words typed before the paste stay on their own undo step.
      el.setRangeText('', start, start, 'end');
    }
    const text = normalizePaste(raw);
    const added: Paste = { id: operationId(), text };
    lastAct.current = { kind: 'paste', paste: added, replaced, value: el.value };
    setRemoved(undefined);
    change({ words: el.value, pastes: [...latest.current.pastes, added] });
    announce(`Texte long collé, ${pasteLabel(text)}.`);
  }

  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (readOnly || composing(e.nativeEvent)) return false;
    const key = e.key.toLowerCase();
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey;
    if (mod && e.shiftKey && key === 'v') { plainPaste.current = true; return false; }
    if (!['control', 'meta', 'shift', 'alt'].includes(key)) plainPaste.current = false;
    if (!mod || e.shiftKey || key !== 'z') return false;
    const act = lastAct.current;
    const el = field.current;
    if (!act || !el) return false;
    // If another window or external update changed the field since this act, forget it and let the browser handle Ctrl/Cmd+Z.
    if (el.value !== act.value) {
      lastAct.current = null;
      return false;
    }
    e.preventDefault();
    if (act.kind === 'remove') {
      const entry = act.entries.at(-1)!;
      const rest = act.entries.slice(0, -1);
      lastAct.current = rest.length ? { kind: 'remove', entries: rest, value: act.value } : null;
      setRemoved((prev) => {
        const next = (prev?.entries ?? []).filter((item) => item.paste.id !== entry.paste.id);
        return next.length ? { entries: next, token: (prev?.token ?? 0) + 1 } : undefined;
      });
      putBack(entry);
      return true;
    }
    lastAct.current = null;
    if (act.kind === 'paste') {
      if (act.replaced) muted(() => { document.execCommand('undo'); });
      change({ words: el.value, pastes: latest.current.pastes.filter((item) => item.id !== act.paste.id) });
      announce('Collage annulé.');
      return true;
    }
    muted(() => { document.execCommand('undo'); });
    const next = [...latest.current.pastes];
    if (!next.some((item) => item.id === act.paste.id)) next.splice(Math.min(act.index, next.length), 0, act.paste);
    change({ words: el.value, pastes: next });
    announce('Texte collé replié.');
    return true;
  }

  function remove(id: string) {
    if (readOnly) return;
    const index = latest.current.pastes.findIndex((p) => p.id === id);
    if (index < 0) return;
    const paste = latest.current.pastes[index];
    if (viewing === id) setViewing(undefined);
    const value = field.current?.value ?? latest.current.words;
    const entry = { paste, index };
    lastAct.current =
      lastAct.current?.kind === 'remove' && lastAct.current.value === value
        ? { kind: 'remove', entries: [...lastAct.current.entries, entry], value }
        : { kind: 'remove', entries: [entry], value };
    setRemoved((prev) => ({ entries: [...(prev?.entries ?? []), entry], token: (prev?.token ?? 0) + 1 }));
    change({ words: latest.current.words, pastes: latest.current.pastes.filter((item) => item.id !== id) });
    onToField(field.current);
  }

  function unfold(id: string) {
    if (readOnly) return;
    const index = latest.current.pastes.findIndex((p) => p.id === id);
    if (index < 0) return;
    const paste = latest.current.pastes[index];
    const remaining = latest.current.pastes.filter((item) => item.id !== id);
    setViewing(undefined);
    const el = field.current;
    if (!el) return;
    const wordsBefore = el.value;
    const at = el.selectionEnd;
    const expected = wordsBefore.slice(0, at) + paste.text + wordsBefore.slice(at);
    el.focus({ preventScroll: true });
    el.setSelectionRange(at, at);
    let ok = false;
    muted(() => {
      // At the end of a field, WebKit drops one of the blank lines that end a text.
      for (const end of ['\n', '\n\n']) {
        document.execCommand('insertHTML', false, `<pre>\n${escapeHtml(paste.text)}${end}</pre>`);
        ok = el.value === expected;
        if (ok) break;
        if (el.value !== wordsBefore) document.execCommand('undo');
        el.setSelectionRange(at, at);
      }
    });
    if (!ok) return;
    setRemoved(undefined);
    lastAct.current = { kind: 'unfold', paste, index, value: el.value };
    change({ words: el.value, pastes: remaining });
    if (el.value.length <= SCROLL_FAST_MAX) showLine(el);
    else setTimeout(() => {
      if (el.isConnected && el.value.length)
        el.scrollTop = Math.max(0, (el.selectionEnd / el.value.length) * el.scrollHeight - el.clientHeight / 2);
    }, 0);
    announce('Texte collé remis dans le message.');
  }

  const textRef = useRef<HTMLPreElement>(null);
  return {
    onPaste,
    onEdit: (nextWords: string) => { if (!internal.current) change({ words: nextWords, pastes: latest.current.pastes }); },
    onInput: (_e: FormEvent<HTMLTextAreaElement>) => { if (!internal.current) { plainPaste.current = false; lastAct.current = null; } },
    onKeyDown,
    onBlur: () => { plainPaste.current = false; },
    reset,
    open: setViewing,
    remove,
    unfold,
    ui: (
      <>
        {removed && !readOnly && (
          <div className="mb-2">
            <UndoLine key={removed.token} undo={restoreFromLine} forget={() => setRemoved(undefined)}>
              Texte collé retiré
            </UndoLine>
          </div>
        )}
        <span data-part="pasted-live" aria-live="polite" className="sr-only">
          {notice.text ? `${notice.text}${notice.id % 2 ? '\u00a0' : ''}` : ''}
        </span>
        {opened && (
          <Dialog
            label="Texte collé"
            dismissible
            close={() => setViewing(undefined)}
            focus={textRef}
            className="w-[min(94vw,44rem)]"
            header={
              <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5">
                <h2 className="m-0 text-base font-semibold">Texte collé</h2>
                <span className="text-xs text-muted-foreground">{pasteLabel(opened.text)}</span>
              </div>
            }
            footer={
              !readOnly && (
                <>
                  <Button variant="ghost" onClick={() => remove(opened.id)}>Retirer</Button>
                  <Button variant="default" onClick={() => unfold(opened.id)}>Remettre dans le message</Button>
                </>
              )
            }
          >
            <pre
              ref={textRef}
              tabIndex={0}
              className="m-0 max-h-[55vh] overflow-auto rounded-md bg-secondary p-3.5 font-mono text-xs/5 whitespace-pre-wrap break-words text-foreground outline-ring focus-visible:outline-2 focus-visible:-outline-offset-2 phone:text-base/6"
            >
              {opened.text}
            </pre>
          </Dialog>
        )}
      </>
    ),
  };
}

/** A horizontal row of folded paste chips with a right fade on phone when it overflows. */
export function PastedRow({
  pastes, over, readOnly = false, onOpen, onRemove, before, inert, className,
}: {
  pastes: readonly Paste[]; over?: ReadonlySet<string>; readOnly?: boolean;
  onOpen: (id: string) => void; onRemove: (id: string) => void; before?: ReactNode; inert?: boolean; className?: string;
}) {
  const row = useRef<HTMLDivElement>(null);
  const [more, setMore] = useState(false);
  const hasBefore = Array.isArray(before) ? before.length > 0 : !!before;
  useEffect(() => {
    const el = row.current;
    if (!el) return;
    const check = () => setMore(el.scrollWidth - el.clientWidth - el.scrollLeft > 4);
    check();
    const observer = new ResizeObserver(check);
    observer.observe(el);
    el.addEventListener('scroll', check, { passive: true });
    return () => { observer.disconnect(); el.removeEventListener('scroll', check); };
  }, [pastes.length, hasBefore]);
  if (!pastes.length && !hasBefore) return null;
  return (
    <div
      ref={row}
      inert={inert}
      role="group"
      aria-label="Joint à ce message"
      data-part="pasted-chips"
      data-more={more || undefined}
      className={cn('pasted-chips flex flex-wrap items-center gap-1.5 phone:flex-nowrap phone:overflow-x-auto', className)}
    >
      {before}
      {pastes.map((paste, index) => {
        const length = pasteLabel(paste.text);
        const nth = pastes.length > 1 ? ` ${index + 1}` : '';
        const bad = over?.has(paste.id);
        return (
          <div
            key={paste.id}
            data-part="pasted-chip"
            data-over={bad || undefined}
            className={cn(
              'inline-flex h-11 max-w-56 shrink-0 items-center rounded-md bg-secondary text-foreground ring-1 ring-inset phone:h-12',
              bad ? 'ring-destructive' : 'ring-border/80',
            )}
          >
            <button
              type="button"
              aria-label={`Lire le texte collé${nth} (${length})`}
              title="Lire le texte collé"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => onOpen(paste.id)}
              className="flex h-full min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-l-md px-2.5 text-left outline-ring focus-visible:outline-2 focus-visible:-outline-offset-2"
            >
              <FileText aria-hidden className={cn('size-4 shrink-0', bad ? 'text-destructive' : 'text-muted-foreground')} />
              <span className="grid min-w-0 text-xs/4">
                <span className="truncate font-medium">Texte collé</span>
                <span className={cn('truncate', bad ? 'text-destructive' : 'text-muted-foreground')}>{length}</span>
              </span>
            </button>
            {!readOnly && (
              <button
                type="button"
                aria-label={`Retirer le texte collé${nth} (${length})`}
                title="Retirer"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => onRemove(paste.id)}
                className="mr-1.5 inline-flex size-6 shrink-0 cursor-pointer items-center justify-center rounded-xs text-muted-foreground outline-ring hover:bg-accent hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 phone:mr-0 phone:size-11"
              >
                <X aria-hidden className="size-3.5" />
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}
