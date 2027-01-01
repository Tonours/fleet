import { flushSync } from 'react-dom';
import { CornerDownLeft, MessageSquarePlus } from 'lucide-react';
import { useEffectEvent, useLayoutEffect, useRef, type RefObject } from 'react';
import { mac } from '#components/spaces';
import { Button, firstClick } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { Dialogue } from './AgentDialogue';
import { isPoint, mostCharacters, unsentOf, type PointCorrection } from './correction';
import { launches } from './dialogue';
import { leadTo } from './lead';
import { behindModal } from './modal';
import { Figure, placeOf } from './Remark';
import { livePictureFor, pointMoved } from './result';
import { WaitingLine } from './waiting-line';
import { limited } from './writing';

/** The corrections that an agent has not heard: each one is a press away, and one act sends them all with the word over it. */
export function SendBack({ dialogue, name, act, word, held, off, staleVersion, onReadLatest, leave }: {
  dialogue: Dialogue;
  name: string;
  act: RefObject<HTMLButtonElement | null>;
  /** To the word that goes with them. */
  word: () => void;
  /** They hold a merge that is ready. */
  held?: boolean;
  /** Nothing leaves for now. */
  off: boolean;
  /** A newer version arrived on the sheet: read it before sending corrections. */
  staleVersion?: boolean;
  onReadLatest?: () => void;
  /** They have left, and what had the focus here with them. */
  leave: () => void;
}) {
  const { desk, pull, head, small, foldsWord, waits, letterBack, sendBack, limit, said, later, shown } = dialogue;
  const flight = desk.flight.use();
  const failed = desk.failed.use();
  const behind = desk.behind.use();
  const pictures = desk.pictures.use();
  const count = desk.kept.useOf((state) => state.leaving?.ids.length ?? unsentOf(state).length);
  const moved = desk.kept.useOf(({ items, words }) =>
    items.find(
      (one): one is PointCorrection =>
        isPoint(one) && !one.sent && !!words[one.id]?.trim() && pointMoved(one, head, livePictureFor(one, head, pictures)),
    ),
  );
  const long = desk.kept.useOf(({ items, words }) =>
    items.find(({ id, sent }) => !sent && limited(words[id] ?? '', { characters: mostCharacters }).past),
  );
  const full = desk.kept.useOf((state) => !letterBack(state));
  const problem = desk.kept.useOf((state) => failed && dialogue.contents(state) === failed.still && failed.why);

  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(
    () => () => {
      if (root.current?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && leave());
    },
    [],
  );
  /** From a line, a box, the word or the page itself. Another field has its own act, and so does what is over the page. */
  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!shown || !launches(e) || behindModal(e) || !(e.target instanceof Element) || root.current?.closest('[inert]')) return;
    if (e.target.closest('[data-part=draft-change][data-open]')) return;
    const page = root.current!.closest('.scroller');
    if (e.target !== document.body && !page?.contains(e.target) && !e.target.closest('[data-part=agent-pull]')) return;
    e.preventDefault();
    if (!e.repeat) {
      if (stalePoint) act.current!.focus();
      else act.current!.click();
    }
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);

  const stalePoint = !!staleVersion && waits.some(isPoint);
  const many = waits.length > 1;
  const trouble = flight
    ? undefined
    : stalePoint
      ? { says: 'Lire la nouvelle version', to: onReadLatest }
      : moved
        ? { says: `Correction ${moved.n} : image changée`, to: () => leadTo(moved, pull!) }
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
        <div role="group" aria-label="Corrections à renvoyer" data-part="figures" className={cn('min-w-0 basis-full flex-wrap items-center gap-1', small && '-order-2')}>
          {waits.map((one) => (
            <button
              key={one.id}
              type="button"
              aria-label={`Voir la correction ${one.n} : ${placeOf(one)}`}
              onClick={() => leadTo(one, pull!)}
              className={cn('flex cursor-pointer items-center justify-center rounded-full', small ? 'size-11 shrink-0' : 'h-6 min-w-6')}
            >
              <Figure n={one.n} />
            </button>
          ))}
          {small ? (
            <span className="text-sm/5 text-muted-foreground">{many ? 'Touche-les pour les relire' : 'Touche-la pour la relire'}</span>
          ) : !many && <span className="ml-1 text-sm/5 text-muted-foreground">Clique une ligne pour en ajouter</span>}
        </div>
        {foldsWord && (
          <Button
            variant="outline"
            size="icon"
            className="size-11"
            aria-label="Ajouter un mot à tes corrections"
            onClick={() => {
              flushSync(() => desk.adds.set(true));
              word();
            }}
          >
            <MessageSquarePlus aria-hidden className="size-4" />
          </Button>
        )}
        <Button
          ref={act}
          variant={trouble ? 'outline' : 'default'}
          /** What is said beside it takes one line or two: the act stays where it was pressed. */
          className={small ? 'min-h-11 flex-1' : 'w-full @lg:my-1 @lg:w-auto'}
          aria-keyshortcuts="Control+Enter Meta+Enter"
          disabled={trouble ? !trouble.to : off || !count}
          waiting={flight && flight.says}
          wait={flight?.wait}
          onClick={firstClick(() => void (trouble ? trouble.to?.() : sendBack()))}
        >
          {trouble ? trouble.says : `Renvoyer ${Math.max(count, 1)} correction${count > 1 ? 's' : ''}${said ? ' et un mot' : ''}`}
          {!small && !trouble && (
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
