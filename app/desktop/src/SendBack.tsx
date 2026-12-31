import { CornerDownLeft } from 'lucide-react';
import { useEffectEvent, useLayoutEffect, useRef, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { mac } from '#components/spaces';
import { Button, firstClick } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { Dialogue } from './AgentDialogue';
import { mostCharacters, unsentOf, type Correction } from './correction';
import { launches } from './dialogue';
import { lineOf, showRemark } from './inView';
import { behindModal } from './modal';
import { host } from './phone';
import type { Pull } from './proofs';
import { rowsOf } from './pull';
import { Figure, placeOf, writeIn } from './Remark';
import { identity } from './requests';
import { WaitingLine } from './waiting-line';
import { limited } from './writing';

const seen = (parts: NodeListOf<HTMLElement>) => [...parts].find((part) => part.getClientRects().length);

/**
 * Leads to a correction, wherever it is: its folder and its file unfold, it shows whole with its line, and the caret is
 * where it was left. On a phone it is only read again: the keyboard comes once a finger touches its words.
 */
function leadTo({ id, file }: Correction, pull: Pull) {
  const card = () => seen(document.querySelectorAll(`[data-remark="${id}"]`));
  const change = seen(document.querySelectorAll(`[data-part=agent-pull][data-pull="${CSS.escape(identity(pull))}"]`));
  for (const row of rowsOf(file).reverse()) {
    if (card()) break;
    const folded = change?.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"] > details:not([open]) > summary`);
    if (folded) flushSync(() => folded.click());
  }
  const found = card();
  if (!found) return;
  if (!host) return writeIn(found);
  showRemark(found);
  lineOf(found)?.focus({ preventScroll: true });
}

/** The corrections that an agent has not heard: each one is a press away, and one act sends them all with the word over it. */
export function SendBack({ dialogue, name, act, word, held, off, leave }: {
  dialogue: Dialogue;
  name: string;
  act: RefObject<HTMLButtonElement | null>;
  /** To the word that goes with them. */
  word: () => void;
  /** They hold a merge that is ready. */
  held?: boolean;
  /** Nothing leaves for now. */
  off: boolean;
  /** They have left, and what had the focus here with them. */
  leave: () => void;
}) {
  const { desk, pull, waits, letterBack, sendBack, limit, said, later, shown } = dialogue;
  const flight = desk.flight.use();
  const failed = desk.failed.use();
  const behind = desk.behind.use();
  const count = desk.kept.useOf((state) => state.leaving?.ids.length ?? unsentOf(state).length);
  const long = desk.kept.useOf(({ items, words }) =>
    items.find(({ id, sent }) => !sent && limited(words[id] ?? '', { characters: mostCharacters }).past),
  );
  const full = desk.kept.useOf((state) => !letterBack(state));
  const problem = desk.kept.useOf((state) => failed && letterBack(state)?.body === failed.still && failed.why);

  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(
    () => () => {
      if (root.current?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && leave());
    },
    [],
  );
  /** From a line, a box, the word or the page itself. Another field has its own act, and so does what is over the page. */
  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!shown || !launches(e) || behindModal(e) || !(e.target instanceof Element)) return;
    const page = root.current!.closest('.scroller');
    if (e.target !== document.body && !page?.contains(e.target) && !e.target.closest('[data-part=agent-pull]')) return;
    e.preventDefault();
    if (!e.repeat) act.current!.click();
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);

  const many = waits.length > 1;
  const trouble = flight
    ? undefined
    : long
      ? { says: `Correction ${long.n} trop longue`, to: () => leadTo(long, pull!) }
      : full
        ? limit.past
          ? { says: 'Mot trop long', to: word }
          : { says: 'Trop long pour un message' }
        : undefined;
  return (
    <div ref={root} data-part="send-back" className="@container">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 pt-2">
        <div role="group" aria-label="Corrections à renvoyer" data-part="figures" className="flex min-w-0 basis-full flex-wrap items-center gap-1">
          {waits.map((one) => (
            <button
              key={one.id}
              type="button"
              aria-label={`Voir la correction ${one.n} : ${placeOf(one)}`}
              onClick={() => leadTo(one, pull!)}
              className="flex h-6 min-w-6 cursor-pointer items-center justify-center rounded-full"
            >
              <Figure n={one.n} />
            </button>
          ))}
          {!many && <span className="ml-1 text-sm/5 text-muted-foreground">Clique une ligne pour en ajouter</span>}
        </div>
        <Button
          ref={act}
          variant={trouble ? 'outline' : 'default'}
          /** What is said beside it takes one line or two: the act stays where it was pressed. */
          className="w-full @lg:my-1 @lg:w-auto"
          aria-keyshortcuts="Control+Enter Meta+Enter"
          disabled={trouble ? !trouble.to : off || !count}
          waiting={flight && flight.says}
          wait={flight?.wait}
          onClick={firstClick(() => void (trouble ? trouble.to?.() : sendBack()))}
        >
          {trouble ? trouble.says : `Renvoyer ${Math.max(count, 1)} correction${count > 1 ? 's' : ''}${said ? ' et un mot' : ''}`}
          {!trouble && (
            <kbd aria-hidden className="inline-flex items-center gap-1 font-sans font-normal opacity-70 phone:hidden">
              {mac() ? '⌘' : 'Ctrl'}
              <CornerDownLeft className="size-3" />
            </kbd>
          )}
        </Button>
        <WaitingLine wait={flight?.wait} problem={problem || undefined} className="my-0 min-h-10 @lg:min-h-0 phone:min-h-0">
          <p className={cn('m-0 min-h-10 min-w-0 flex-[1_1_15rem] text-sm/5 text-pretty text-muted-foreground @lg:min-h-0', !behind && 'phone:hidden')}>
            {behind
              ? 'Un nouveau commit est là. Il s’affiche quand tu quittes ta correction.'
              : held
                ? `Pour fusionner sans attendre, retire-${many ? 'les' : 'la'}.`
                : `${name} ${many ? 'les' : 'la'} lit ${later ? 'à la fin de son tour' : 'tout de suite'}, puis les contrôles repartent à son prochain commit.`}
          </p>
        </WaitingLine>
      </div>
    </div>
  );
}
