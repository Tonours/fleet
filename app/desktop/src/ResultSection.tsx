import { ArrowUpRight, ChevronsUpDown, Ellipsis, Maximize2 } from 'lucide-react';
import { useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { StatusLabel, type BadgeTone } from '#components/status-label';
import { ToolLine, ToolMenu } from '#components/tool-menu';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import type { PictureWidth, PointCorrection } from './correction';
import { correctionsOf } from './corrections';
import type { Scope } from './desktop';
import { composing, exchange } from './dialogue';
import type { Expectation } from './factory';
import type { Heard } from './flow';
import { watchPointLead } from './lead';
import { phone, useMedia } from './media';
import { behindModal } from './modal';
import { Expectations, Part, resultHeard, type Look } from './OrderFlow';
import { picture, type Proof, type Pull, type ResultView } from './proofs';
import { taken } from './PullFiles';
import { Figure, Remark, setLevels, writeIn } from './Remark';
import { bandFromImages, clampShare, decodeImage, pointMoved, selectProofs, type Band, type Size } from './result';
import { ResultDialog } from './ResultDialog';
import { singleKeys } from './singleKeys';
import { tally } from './tally';
import { useWebLink } from './WebLink';

type Side = 'before' | 'after';
type SideMedia =
  | { state: 'loading' }
  | { state: 'ok'; src: string; width: number; height: number; image: HTMLImageElement; digest: string }
  | { state: 'broken' };
interface ProofMedia {
  before: SideMedia;
  after: SideMedia;
  band: Band | null;
}
type ReadState =
  | { status: 'idle' }
  | { status: 'loading'; view?: ResultView }
  | { status: 'ok'; view: ResultView }
  | { status: 'unlinked' }
  | { status: 'error'; view?: ResultView; reason: string };

/** What the Result section reports to the sheet's steps bar. */
export interface ResultStatus {
  shown: boolean;
  step?: [Look, string];
}

const proofLabel: Record<Proof['check']['result'], string> = {
  passed: 'Réussi',
  failed: 'Échec',
  blocked: 'Bloqué',
  untested: 'À vérifier',
};
const proofTone: Record<Proof['check']['result'], BadgeTone> = {
  passed: 'success',
  failed: 'destructive',
  blocked: 'warning',
  untested: 'muted',
};
const codeBlock =
  'mt-1 max-h-48 overflow-x-auto rounded-md border border-border bg-surface-subtle p-2.5 font-mono text-xs/5 whitespace-pre-wrap';

/** Keeps the horizontal fade on a desktop capture that slides under a finger. */
function watchPan(el: HTMLDivElement | null) {
  if (!el) return;
  const read = () => {
    el.toggleAttribute('data-before', el.scrollLeft > 4);
    el.toggleAttribute('data-after', el.scrollWidth - el.clientWidth - el.scrollLeft > 4);
  };
  const sizes = new ResizeObserver(read);
  sizes.observe(el);
  if (el.firstElementChild) sizes.observe(el.firstElementChild);
  el.addEventListener('scroll', read, { passive: true });
  read();
  return () => {
    sizes.disconnect();
    el.removeEventListener('scroll', read);
  };
}

/** Summarises the step tone and accessible label from recorded proofs when no expectations exist. */
function proofStep(view: ResultView): [Look, string] {
  if (!view.current.length) return ['muted', 'aucune vérification'];
  if (view.current.some((p) => p.check.result === 'failed')) return ['destructive', 'en échec'];
  if (view.current.some((p) => p.check.result === 'blocked')) return ['warning', 'bloqué'];
  if (view.current.some((p) => p.check.result === 'untested')) return ['muted', 'à vérifier'];
  return ['success', 'vérifié'];
}

/** One non-image proof shown plainly when no picture stands for the result. */
function PlainObservation({ proof }: { proof: Proof }) {
  const c = proof.check;
  return (
    <li className="rounded-lg border border-border bg-background p-3">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="font-medium text-foreground">{c.title}</span>
        <StatusLabel badge tone={proofTone[c.result]}>
          {proofLabel[c.result]}
        </StatusLabel>
      </div>
      {c.kind === 'api' && (c.input || c.output) && (
        <div className="mt-2 grid gap-2 sm:grid-cols-2">
          {c.input && (
            <div className="min-w-0">
              <span className="text-xs text-muted-foreground">Entrée</span>
              <pre className={codeBlock}>{c.input}</pre>
            </div>
          )}
          {c.output && (
            <div className="min-w-0">
              <span className="text-xs text-muted-foreground">Sortie observée</span>
              <pre className={codeBlock}>{c.output}</pre>
            </div>
          )}
        </div>
      )}
      {c.kind === 'ui' && (c.before || c.after) && (
        <div className="mt-2 grid gap-1 text-sm text-muted-foreground">
          {c.before && <p className="m-0">Avant : {c.before}</p>}
          {c.after && <p className="m-0 text-foreground">Après : {c.after}</p>}
        </div>
      )}
      {c.kind === 'manual' && c.after && <p className="mt-1.5 mb-0 text-sm text-foreground">{c.after}</p>}
      {c.reason && <p className="mt-1.5 mb-0 text-sm text-muted-foreground">{c.reason}</p>}
      {(c.reason || c.result === 'untested') && c.steps && (
        <p className="mt-1 mb-0 text-xs text-muted-foreground">À reproduire : {c.steps}</p>
      )}
    </li>
  );
}

function DemoLink({ url }: { url: string }) {
  const { activate, failure } = useWebLink(url);
  return (
    <>
      <Button
        variant="ghost"
        role="link"
        className="px-2 py-1 text-[0.78125rem]/4.5 font-normal phone:min-h-11"
        onClick={activate}
      >
        Essayer la démo
        <ArrowUpRight aria-hidden className="size-4" />
      </Button>
      {failure}
    </>
  );
}

interface Props {
  scope: Scope;
  pull?: Pull | null;
  /** The exact commit currently displayed on the sheet. */
  head?: string;
  expectations?: Expectation[];
  heard: Heard;
  active: boolean;
  /** Whether corrections placed on pictures can leave for the agent. */
  corrects: boolean;
  /** A newer version waits to be read on the sheet: do not fetch ahead of it. */
  past?: boolean;
  /** The side margin for level remarks, when the sheet stands beside its agent. */
  margin: HTMLElement | null;
  onStatus?: (status: ResultStatus) => void;
}

/**
 * The « Résultat » section of an order's sheet: before and after on computer and phone, framed on
 * what changed, with point corrections shared with line corrections, and plain fallbacks when a
 * picture is missing or unreadable.
 */
export function ResultSection({
  scope,
  pull,
  head,
  expectations,
  heard,
  active,
  corrects,
  past,
  margin,
  onStatus,
}: Props) {
  const narrow = useMedia(phone);
  const controlsId = useId();
  const desk = correctionsOf(scope, pull);
  const prRef = useMemo(() => (pull ? { repo: pull.repo, number: pull.number } : undefined), [pull?.repo, pull?.number]);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const pullKey = pull ? `${pull.repo.toLowerCase()}#${pull.number}` : '';

  const [read, setRead] = useState<ReadState>({ status: 'idle' });
  const [reloadSeq, setReloadSeq] = useState(0);
  const [media, setMedia] = useState<Record<number, ProofMedia>>({});
  const [mediaSeq, setMediaSeq] = useState(0);
  const [demo, setDemo] = useState<string | null>(null);
  const [when, setWhen] = useState<Side>('after');
  const [chosenWidth, setChosenWidth] = useState<PictureWidth | null>(null);
  const [whole, setWhole] = useState(false);
  const [enlarged, setEnlarged] = useState(false);
  const [dialog, setDialog] = useState(false);

  const shotRef = useRef<HTMLDivElement>(null);
  const panRef = useRef<HTMLDivElement>(null);
  const sectionRef = useRef<HTMLDivElement>(null);

  /** Reset proof state when the PR changes. */
  const prevPull = useRef(pullKey);
  if (prevPull.current !== pullKey) {
    prevPull.current = pullKey;
    setRead({ status: 'idle' });
    setMedia({});
    setDemo(null);
    setWhen('after');
    setChosenWidth(null);
    setWhole(false);
    setEnlarged(false);
  }

  /** Fetch proofs for this PR when the daemon supports `proofs`. */
  useEffect(() => {
    if (!scope.board.desktop.proofs || !pull || past || scope.disabled) return;
    let alive = true;
    setRead((current) => ({ status: 'loading', view: 'view' in current ? current.view : undefined }));
    void exchange(scope, 'proof', {
      repo: pull.repo,
      number: pull.number,
      epoch,
      action: 'detail',
    })
      .then((res) => {
        if (!alive) return;
        if (res.state === 'unlinked' || res.state === 'ambiguous') {
          setRead({ status: 'unlinked' });
          return;
        }
        if (res.state !== 'ok' || res.current.some((p) => p.head !== res.head)) {
          setRead((current) => ({
            status: 'error',
            view: 'view' in current ? current.view : undefined,
            reason: 'Impossible de lire les vérifications de cette version.',
          }));
          return;
        }
        setRead({ status: 'ok', view: res });
      })
      .catch(() => {
        if (!alive) return;
        setRead((current) => ({
          status: 'error',
          view: 'view' in current ? current.view : undefined,
          reason: 'Impossible de lire les vérifications de cette version.',
        }));
      });
    return () => {
      alive = false;
    };
  }, [scope.board.desktop.proofs, pullKey, head, epoch, past, scope.disabled, reloadSeq]);

  /** Fetch optional preview deployment URL via `desktop-personal` (`demo: true`). */
  useEffect(() => {
    if (!scope.board.desktop.personalDetail || !pull || !head || past || scope.disabled) return;
    let alive = true;
    void exchange(scope, 'personal', {
      repo: pull.repo,
      number: pull.number,
      head,
      epoch,
      demo: true,
    })
      .then((res) => {
        if (!alive) return;
        if (res.state === 'ok' && res.head === head && res.demo) setDemo(res.demo);
        else setDemo(null);
      })
      .catch(() => {
        if (alive) setDemo(null);
      });
    return () => {
      alive = false;
    };
  }, [scope.board.desktop.personalDetail, pullKey, head, epoch, past, scope.disabled]);

  const view = 'view' in read ? read.view : undefined;
  const currentHead = head || view?.head || '';

  /** Load and decode each UI proof's before/after images independently so one failure never hides the rest. */
  useEffect(() => {
    if (!view || !pull || scope.disabled) return;
    const uiProofs = view.current.filter((p) => p.check.kind === 'ui' && p.images);
    if (!uiProofs.length) {
      setMedia({});
      return;
    }
    let alive = true;
    const activeCheck = () => alive;
    const initial: Record<number, ProofMedia> = {};
    for (const p of uiProofs) initial[p.id] = { before: { state: 'loading' }, after: { state: 'loading' }, band: null };
    setMedia(initial);

    for (const proof of uiProofs) {
      const loadSide = async (side: Side): Promise<SideMedia> => {
        try {
          const src = await picture(scope, prRef!, proof, side, activeCheck);
          const image = await decodeImage(src);
          const digest = proof.images![side === 'before' ? 0 : 1].digest;
          return { state: 'ok', src, width: image.naturalWidth, height: image.naturalHeight, image, digest };
        } catch {
          return { state: 'broken' };
        }
      };
      void Promise.all([loadSide('before'), loadSide('after')]).then(([before, after]) => {
        if (!alive) return;
        const band =
          before.state === 'ok' && after.state === 'ok' ? bandFromImages(before.image, after.image) : null;
        setMedia((old) => ({ ...old, [proof.id]: { before, after, band } }));
      });
    }
    return () => {
      alive = false;
    };
  }, [view?.head, view?.seen, pullKey, scope.disabled, mediaSeq]);

  /** Natural sizes of decoded pictures, used to classify computer vs phone widths. */
  const sizes = useMemo(() => {
    const map = new Map<number, Size>();
    for (const [id, entry] of Object.entries(media)) {
      const pic = entry.after.state === 'ok' ? entry.after : entry.before.state === 'ok' ? entry.before : undefined;
      if (pic) map.set(Number(id), { width: pic.width, height: pic.height });
    }
    return map;
  }, [media]);

  const { desk: deskProof, phone: phoneProof, others } = useMemo(
    () => selectProofs(view?.current ?? [], sizes),
    [view?.current, sizes],
  );
  const hasPictures = !!deskProof || !!phoneProof;
  const bothWidths = !!deskProof && !!phoneProof;
  const activeWidth: PictureWidth =
    chosenWidth === 'phone' && phoneProof
      ? 'phone'
      : chosenWidth === 'desk' && deskProof
        ? 'desk'
        : narrow
          ? phoneProof
            ? 'phone'
            : 'desk'
          : deskProof
            ? 'desk'
            : 'phone';
  const activeProof = activeWidth === 'phone' ? phoneProof ?? deskProof : deskProof ?? phoneProof;
  const activeMedia = activeProof ? media[activeProof.id] : undefined;
  const activeSide: SideMedia | undefined = activeMedia ? activeMedia[when] : undefined;
  const band = activeWidth === 'desk' ? activeMedia?.band ?? null : null;
  const framed = !!band && !whole && activeSide?.state === 'ok';

  /** Keep the desk informed of active after-picture digests so stale points are detected reliably. */
  const deskDigest = deskProof?.images?.[1].digest;
  const phoneDigest = phoneProof?.images?.[1].digest;
  useLayoutEffect(() => {
    const current = desk.digests.get();
    if (current.desk === deskDigest && current.phone === phoneDigest) return;
    desk.digests.set({ ...(deskDigest ? { desk: deskDigest } : {}), ...(phoneDigest ? { phone: phoneDigest } : {}) });
  }, [desk, deskDigest, phoneDigest]);

  const points = desk.usePoints(currentHead);
  const openId = desk.open.useOf((one) => one?.id);
  const digests = useMemo<Partial<Record<PictureWidth, string>>>(
    () => ({ ...(deskDigest ? { desk: deskDigest } : {}), ...(phoneDigest ? { phone: phoneDigest } : {}) }),
    [deskDigest, phoneDigest],
  );

  /** Report section visibility and step state to Sheet. */
  const shown =
    !!expectations?.length ||
    !!view ||
    read.status === 'error' ||
    !!demo ||
    points.length > 0;
  const stepInfo = useMemo<ResultStatus>(
    () => ({
      shown,
      step: !expectations?.length && view ? proofStep(view) : undefined,
    }),
    [shown, expectations?.length, view],
  );
  const report = useEffectEvent((status: ResultStatus) => onStatus?.(status));
  useLayoutEffect(() => {
    report(stepInfo);
  }, [stepInfo.shown, stepInfo.step?.[0], stepInfo.step?.[1]]);

  /** Respond to `leadTo` on a point correction: open its width, switch to Après, unframe if needed. */
  useEffect(() => {
    if (!pull) return;
    return watchPointLead(pull, (one) => {
      setWhen('after');
      setChosenWidth(one.point.width);
      const targetProof = one.point.width === 'phone' ? phoneProof : deskProof;
      const targetBand = targetProof ? media[targetProof.id]?.band : null;
      if (targetBand && (one.point.at[1] < targetBand.top || one.point.at[1] > targetBand.bottom)) {
        setWhole(true);
      }
    });
  }, [pullKey, deskProof?.id, phoneProof?.id, media]);

  /** `B` shortcut toggles Avant / Après when single-key shortcuts are active. */
  const onKey = useEffectEvent((e: globalThis.KeyboardEvent) => {
    if (!active || !hasPictures || e.key.toLowerCase() !== 'b' || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    if (!singleKeys() || composing(e) || behindModal(e) || !(e.target instanceof Element) || taken(e.target)) return;
    e.preventDefault();
    if (!e.repeat) setWhen((current) => (current === 'after' ? 'before' : 'after'));
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  /** Keep horizontal pan fade updated when showing a computer picture on a narrow/touch viewport. */
  useLayoutEffect(() => watchPan(panRef.current), [activeWidth, activeSide?.state, narrow]);

  /** Re-align margin remarks whenever picture framing, side, width or pins change. */
  useLayoutEffect(() => {
    if (margin) setLevels(margin);
  }, [margin, when, activeWidth, whole, activeSide?.state, points]);

  if (!shown) return null;

  const canPlace = corrects && !past && when === 'after' && activeSide?.state === 'ok' && !!activeProof;
  const proofHead = activeProof?.head || currentHead;
  const visiblePins =
    when === 'after' && activeProof ? points.filter((one) => one.point.width === activeWidth) : [];

  function placePoint(x: number, y: number, anchor?: HTMLElement | null) {
    if (!canPlace || !activeProof || activeSide?.state !== 'ok') return;
    const one = desk.onPoint(
      {
        width: activeWidth,
        scenario: activeProof.check.scenario,
        title: activeProof.check.title,
        at: [clampShare(x), clampShare(y)],
        digest: activeSide.digest,
      },
      proofHead,
    );
    const was = desk.open.get();
    const page = sectionRef.current?.closest<HTMLElement>('.scroller');
    const beforeTop = anchor?.getBoundingClientRect().top;
    flushSync(() => {
      if (was && was.id !== one.id) desk.leave(was);
      desk.open.set(one);
    });
    if (page && anchor && beforeTop !== undefined) page.scrollTop += anchor.getBoundingClientRect().top - beforeTop;
    const card = page?.querySelector<HTMLElement>(`[data-remark="${CSS.escape(one.id)}"]`);
    if (card) writeIn(card);
  }

  function handleCanvasClick(e: MouseEvent<HTMLDivElement>) {
    if ((e.target as Element).closest('[data-pin]')) return;
    if (!canPlace) return;
    const rect = e.currentTarget.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    placePoint((e.clientX - rect.left) / rect.width, (e.clientY - rect.top) / rect.height, e.currentTarget);
  }

  function handleShotKey(e: KeyboardEvent<HTMLDivElement>) {
    if (e.target !== e.currentTarget || composing(e.nativeEvent)) return;
    if (e.key !== 'Enter' && e.key.toLowerCase() !== 'c') return;
    if (!canPlace) return;
    e.preventDefault();
    const centerY = framed && band ? (band.top + band.bottom) / 2 : 0.5;
    placePoint(0.5, centerY, e.currentTarget);
  }

  function focusPinRemark(one: PointCorrection) {
    const page = sectionRef.current?.closest<HTMLElement>('.scroller');
    const card = page?.querySelector<HTMLElement>(`[data-remark="${CSS.escape(one.id)}"]`);
    if (card) writeIn(card);
  }

  /** Split point remarks between those level in the side margin and those inline under the result. */
  const levelPoints =
    margin && when === 'after' && activeSide?.state === 'ok'
      ? visiblePins
      : [];
  const inlinePoints = margin
    ? points.filter((one) => !levelPoints.includes(one) && (!hasPictures || one.id === openId || one.point.width === activeWidth))
    : points.filter((one) => !hasPictures || one.id === openId || one.point.width === activeWidth);

  function remarkProps(one: PointCorrection) {
    const moved = !one.sent && pointMoved(one, currentHead, digests[one.point.width]);
    const sameActive = activeSide?.state === 'ok' && one.point.width === activeWidth && !!currentHead;
    return {
      moved: moved ? `Posée sur ${one.head.slice(0, 7)}, l’image a changé` : undefined,
      onConfirm:
        moved && sameActive && activeSide.state === 'ok'
          ? () => desk.reanchor(one, currentHead, activeSide.digest)
          : undefined,
    };
  }

  const hasTools = !!(scope.board.desktop.proofs && prRef && (view || read.status === 'error'));
  const altText = activeProof
    ? `${when === 'before' ? 'Avant' : 'Après'} · ${activeProof.check.title}`
    : when === 'before'
      ? 'Avant le changement'
      : 'Après le changement';

  const headerSlot = (hasPictures || demo || hasTools) ? (
    <>
      {(demo || hasTools) && (
        <div className="result-tail">
          {demo && <DemoLink url={demo} />}
          {hasTools && (
            <ToolMenu
              side="bottom"
              align="end"
              trigger={
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label="Autres actions du résultat"
                  className="size-8 phone:size-11"
                >
                  <Ellipsis aria-hidden className="size-4" />
                </Button>
              }
            >
              {activeSide?.state === 'ok' && (
                <ToolLine tool={{ label: 'Agrandir l’image', open: () => setEnlarged(true) }} />
              )}
              <ToolLine tool={{ label: 'Vérifications et partage…', open: () => setDialog(true) }} />
            </ToolMenu>
          )}
        </div>
      )}
      {hasPictures && (
        <div id={controlsId} className="result-controls">
          <div className="result-seg" role="group" aria-label="Comparer, touche B">
            {([
              ['before', 'Avant'],
              ['after', 'Après'],
            ] as const).map(([side, text]) => (
              <button
                key={side}
                type="button"
                aria-pressed={when === side}
                onClick={() => setWhen(side)}
              >
                {text}
              </button>
            ))}
          </div>
          {bothWidths && (
            <div className="result-seg" role="group" aria-label="Largeur">
              {([
                ['desk', 'Ordinateur'],
                ['phone', 'Téléphone'],
              ] as const).map(([form, text]) => (
                <button
                  key={form}
                  type="button"
                  aria-pressed={activeWidth === form}
                  onClick={() => setChosenWidth(form)}
                >
                  {text}
                </button>
              ))}
            </div>
          )}
          {activeSide?.state === 'ok' && (
            <Button
              variant="ghost"
              size="icon"
              aria-label="Agrandir l’image"
              title="Agrandir l’image"
              className="size-8 phone:size-11"
              onClick={() => setEnlarged(true)}
            >
              <Maximize2 aria-hidden className="size-4" />
            </Button>
          )}
        </div>
      )}
    </>
  ) : undefined;

  const onlyExpectations = !!expectations?.length && !hasPictures && !view && read.status !== 'error';
  const ratio =
    framed && activeSide?.state === 'ok' && band
      ? `${activeSide.width} / ${Math.max(1, activeSide.height * band.height)}`
      : undefined;
  const shiftTop =
    framed && activeSide?.state === 'ok' && band
      ? `${-((band.top * activeSide.height) / activeSide.width) * 100}%`
      : undefined;
  const othersSummary = others.length ? `Autres vérifications · ${tally({ current: others, repeat: [] })}` : '';

  return (
    <div ref={sectionRef} className="contents">
      <Part
        step="result"
        name="Résultat"
        says={onlyExpectations ? resultHeard(heard) : undefined}
        header={headerSlot}
      >

        {read.status === 'error' && (
          <p role="status" className="m-0 flex flex-wrap items-center gap-x-2 text-sm text-muted-foreground">
            <span>{read.reason}</span>
            {!scope.disabled && (
              <Button
                variant="link"
                className="h-auto border-0 p-0 text-sm text-foreground"
                onClick={() => setReloadSeq((n) => n + 1)}
              >
                Réessayer
              </Button>
            )}
          </p>
        )}

        {hasPictures && activeProof && (
          <div
            className={cn('result-well', framed && 'result-framed')}
            data-fold={band && activeWidth === 'desk' && activeSide?.state === 'ok' ? '' : undefined}
          >
            <div
              ref={panRef}
              className="result-pan"
              data-width={activeWidth}
              tabIndex={activeWidth === 'desk' && narrow ? 0 : undefined}
              role={activeWidth === 'desk' && narrow ? 'region' : undefined}
              aria-label={
                activeWidth === 'desk' && narrow
                  ? 'L’image, à la taille d’un ordinateur. Elle glisse de côté.'
                  : undefined
              }
            >
              {activeSide?.state === 'ok' ? (
                <figure className="m-0">
                  <div
                    ref={shotRef}
                    className="result-shot"
                    data-width={activeWidth}
                    data-corrects={canPlace || undefined}
                    style={ratio ? { aspectRatio: ratio } : undefined}
                    tabIndex={canPlace ? 0 : undefined}
                    role={canPlace ? 'group' : undefined}
                    aria-label={
                      canPlace
                        ? `${altText}. Touche C ou Entrée pour poser une correction.`
                        : undefined
                    }
                    title={
                      canPlace
                        ? `${narrow ? 'Touche' : 'Clique'} un endroit de l’image pour le corriger`
                        : undefined
                    }
                    onKeyDown={handleShotKey}
                  >
                    <div
                      className="result-canvas"
                      style={shiftTop ? { marginTop: shiftTop } : undefined}
                      onClick={handleCanvasClick}
                    >
                      <img
                        src={activeSide.src}
                        alt={altText}
                        width={activeSide.width}
                        height={activeSide.height}
                        draggable={false}
                        className="block h-auto w-full select-none"
                      />
                      {visiblePins.map((one) => {
                        const moved = !one.sent && pointMoved(one, currentHead, digests[one.point.width]);
                        return (
                          <button
                            key={one.id}
                            type="button"
                            data-part="pin"
                            data-pin={one.id}
                            data-target={'remark:' + one.id}
                            data-moved={moved || undefined}
                            data-sent={one.sent ? '' : undefined}
                            aria-label={`Correction ${one.n}, image ${one.point.width === 'phone' ? 'téléphone' : 'ordinateur'} (${Math.round(one.point.at[0] * 100)} %, ${Math.round(one.point.at[1] * 100)} %)${moved ? ', posée sur une autre version' : ''}`}
                            style={{ left: `${one.point.at[0] * 100}%`, top: `${one.point.at[1] * 100}%` }}
                            onClick={(e) => {
                              e.stopPropagation();
                              focusPinRemark(one);
                            }}
                          >
                            <Figure n={one.n} />
                          </button>
                        );
                      })}
                    </div>
                  </div>
                </figure>
              ) : activeSide?.state === 'broken' ? (
                <div role="status" data-part="broken-image" className="result-broken" data-width={activeWidth}>
                  <span>Image illisible. Le reste de la page reste disponible.</span>
                  {!scope.disabled && (
                    <Button
                      variant="link"
                      className="h-auto border-0 p-0 text-sm text-foreground"
                      onClick={() => setMediaSeq((n) => n + 1)}
                    >
                      Réessayer
                    </Button>
                  )}
                </div>
              ) : (
                <div role="status" className="result-broken" data-width={activeWidth}>
                  <span>Lecture de l’image…</span>
                </div>
              )}
            </div>
            {band && activeWidth === 'desk' && activeSide?.state === 'ok' && (
              <button
                type="button"
                className="result-fold"
                onClick={() => setWhole((current) => !current)}
              >
                <ChevronsUpDown aria-hidden className="size-3.5 shrink-0" />
                <span>
                  {whole ? 'Recadrer sur ce qui a changé' : 'Cadré sur ce qui a changé. Voir toute la page'}
                </span>
              </button>
            )}
          </div>
        )}

        {!hasPictures && view && (
          <div data-part="no-picture" className="grid gap-2">
            {others.length > 0 ? (
              <>
                <p className="m-0 text-sm text-muted-foreground">
                  Pas d’image pour cette version : voici les vérifications enregistrées.
                </p>
                <ul aria-label="Vérifications enregistrées" className="m-0 grid list-none gap-2 p-0">
                  {others.map((proof) => (
                    <PlainObservation key={proof.id} proof={proof} />
                  ))}
                </ul>
              </>
            ) : (
              <p className="m-0 text-sm text-muted-foreground">
                Aucune image ni vérification enregistrée sur cette version.
                {view.repeat.length > 0 && (
                  <>
                    {' '}
                    {view.repeat.length} scénario{view.repeat.length > 1 ? 's' : ''} à rejouer.{' '}
                    <Button
                      variant="link"
                      className="h-auto border-0 p-0 text-sm text-foreground"
                      onClick={() => setDialog(true)}
                    >
                      Ouvrir les vérifications
                    </Button>
                  </>
                )}
              </p>
            )}
          </div>
        )}

        {inlinePoints.length > 0 && (
          <div className="result-remarks">
            {inlinePoints.map((one) => (
              <Remark key={one.id} desk={desk} one={one} {...remarkProps(one)} />
            ))}
          </div>
        )}

        {expectations && expectations.length > 0 && (
          <Expectations all={expectations} heard={heard} />
        )}

        {hasPictures && others.length > 0 && (
          <Disclosure summary={othersSummary} className="border-0 text-sm">
            <ul aria-label="Autres vérifications" className="m-0 grid list-none gap-2 p-0 pt-2">
              {others.map((proof) => (
                <PlainObservation key={proof.id} proof={proof} />
              ))}
            </ul>
          </Disclosure>
        )}
      </Part>

      {margin &&
        levelPoints.length > 0 &&
        createPortal(
          levelPoints.map((one) => (
            <span key={one.id}>
              <Remark desk={desk} one={one} level={'remark:' + one.id} {...remarkProps(one)} />
            </span>
          )),
          margin,
        )}

      {enlarged && activeSide?.state === 'ok' && (
        <Dialog
          label={altText}
          header={<strong className="block truncate">{altText}</strong>}
          close={() => setEnlarged(false)}
          dismissible
          className="w-fit max-w-[92vw] max-h-[92vh] min-w-[min(90vw,20rem)]"
        >
          <img
            data-part="image-preview"
            alt={altText}
            src={activeSide.src}
            className="mx-auto block max-h-[calc(92vh-6rem)] max-w-full object-contain"
          />
        </Dialog>
      )}

      {dialog && prRef && (
        <ResultDialog scope={scope} pr={prRef} review={false} close={() => setDialog(false)} />
      )}
    </div>
  );
}
