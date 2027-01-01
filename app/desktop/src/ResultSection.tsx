import { ArrowUpRight, ChevronsUpDown, Ellipsis, Maximize2 } from 'lucide-react';
import { useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { ImageModal } from '#components/image-preview';
import { StatusLabel } from '#components/status-label';
import { ToolLine, ToolMenu } from '#components/tool-menu';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { PictureWidth, PointCorrection } from './correction';
import { correctionsOf } from './corrections';
import type { Scope } from './desktop';
import { composing, exchange, launches } from './dialogue';
import type { Expectation } from './factory';
import type { Heard } from './flow';
import { watchPointLead } from './lead';
import { phone, useMedia } from './media';
import { behindModal } from './modal';
import { Expectations, Part, resultHeard, type Look } from './OrderFlow';
import { usePoll } from './pollClock';
import { picture, type Proof, type Pull, type ResultView } from './proofs';
import { AdriftPoints, taken } from './PullFiles';
import { Figure, Remark, setLevels, writeIn } from './Remark';
import {
  bandFromImages,
  clampShare,
  decodeImage,
  livePictureFor,
  pointMoved,
  selectProofs,
  type Band,
  type LivePicture,
  type LivePictures,
  type PictureSlot,
  type Size,
} from './result';
import { PlainObservation, proofLabel, proofTone, ResultDialog } from './ResultDialog';
import { shortRevision } from './Revision';
import { singleKeys } from './singleKeys';
import { tally } from './tally';
import { useWebLink } from './WebLink';

type Side = 'before' | 'after';
type OkMedia = { state: 'ok'; src: string; width: number; height: number; image: HTMLImageElement; digest: string };
type SideMedia = { state: 'loading' } | OkMedia | { state: 'broken' };
interface ProofMedia {
  before?: SideMedia;
  after?: SideMedia;
  band: Band | null;
}
type ReadState =
  | { status: 'idle' }
  | { status: 'loading'; view?: ResultView }
  | { status: 'ok'; view: ResultView }
  | { status: 'unlinked' }
  | { status: 'error'; view?: ResultView; reason: string };

interface Enlarged {
  src: string;
  alt: string;
  minWidth: number;
  naturalWidth: number;
}

/** What the Result section reports to the sheet's steps bar. */
export interface ResultStatus {
  shown: boolean;
  step?: [Look, string];
}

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

/** Summarises the step tone and accessible label from recorded proofs. */
function proofStep(view: ResultView): [Look, string] {
  if (!view.current.length) return ['muted', 'aucune vérification'];
  if (view.current.some((p) => p.check.result === 'failed')) return ['destructive', 'en échec'];
  if (view.current.some((p) => p.check.result === 'blocked')) return ['warning', 'bloqué'];
  if (view.current.some((p) => p.check.result === 'untested')) return ['muted', 'à vérifier'];
  return ['success', 'vérifié'];
}

function samePictures(a?: LivePictures, b?: LivePictures) {
  if (a === b) return true;
  if (!a || !b || a.head !== b.head || a.items.length !== b.items.length) return false;
  return a.items.every(
    (one, i) =>
      one.head === b.items[i].head &&
      one.scenario === b.items[i].scenario &&
      one.title === b.items[i].title &&
      one.width === b.items[i].width &&
      one.digest === b.items[i].digest,
  );
}

function DemoLink({ url }: { url: string }) {
  const { item, activate, failure } = useWebLink(url);
  if (!item) {
    return (
      <span role="status" className="px-2 py-1 text-[0.78125rem]/4.5 text-muted-foreground">
        Adresse de démo refusée
      </span>
    );
  }
  return (
    <>
      <Button
        variant="ghost"
        role="link"
        title={item.url}
        className="max-w-full min-w-0 px-2 py-1 text-[0.78125rem]/4.5 font-normal phone:min-h-11"
        onClick={activate}
      >
        <span className="shrink-0">Essayer la démo</span>
        <span className="truncate text-muted-foreground">· {item.host}</span>
        <ArrowUpRight aria-hidden className="size-4 shrink-0" />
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
  /** Whether to fetch the optional preview deployment URL automatically (default true). */
  autoDemo?: boolean;
  onStatus?: (status: ResultStatus) => void;
}

/**
 * The « Résultat » section of an order's sheet: before and after on computer, phone, or any
 * named capture, framed on what changed, with point corrections shared with line corrections,
 * and plain fallbacks when a picture is missing, unreadable, or from another version.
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
  autoDemo = true,
  onStatus,
}: Props) {
  const narrow = useMedia(phone);
  const controlsId = useId();
  const desk = correctionsOf(scope, pull);
  const prRef = useMemo(() => (pull ? { repo: pull.repo, number: pull.number } : undefined), [pull?.repo, pull?.number]);
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const pullKey = pull ? `${pull.repo.toLowerCase()}#${pull.number}` : '';
  const poll = usePoll(active && !past && !scope.disabled && !!scope.board.desktop.proofs && !!pull);

  const [read, setRead] = useState<ReadState>({ status: 'idle' });
  const [reloadSeq, setReloadSeq] = useState(0);
  const [media, setMedia] = useState<Record<number, ProofMedia>>({});
  const [mediaSeq, setMediaSeq] = useState(0);
  const [demo, setDemo] = useState<{ head: string; url: string } | null>(null);
  const [when, setWhen] = useState<Side>('after');
  const [chosenScenario, setChosenScenario] = useState<string | null>(null);
  const [whole, setWhole] = useState(false);
  const [aim, setAim] = useState<{ x: number; y: number } | null>(null);
  const [enlarged, setEnlarged] = useState<Enlarged | null>(null);
  const [dialog, setDialog] = useState(false);

  const shotRef = useRef<HTMLDivElement>(null);
  const panRef = useRef<HTMLDivElement>(null);
  const sectionRef = useRef<HTMLDivElement>(null);
  const mediaCache = useRef<Map<string, OkMedia>>(new Map());
  const mountedRef = useRef(true);
  const eraRef = useRef(0);
  const inFlightRef = useRef<string | null>(null);
  const fetchedProofRef = useRef<string | null>(null);
  const fetchedDemoRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  /** Reset proof state when the PR changes. */
  const prevPull = useRef(pullKey);
  if (prevPull.current !== pullKey) {
    prevPull.current = pullKey;
    mediaCache.current.clear();
    setRead({ status: 'idle' });
    setMedia({});
    setDemo(null);
    setWhen('after');
    setChosenScenario(null);
    setWhole(false);
    setAim(null);
    setEnlarged(null);
  }

  /** Context identity for proof reads: only changes to this (or manual retry) supersede an in-flight read. */
  const readContext = `${pullKey}@${head ?? ''}#${epoch}:${reloadSeq}`;
  const prevContext = useRef(readContext);
  useEffect(() => {
    eraRef.current++;
    inFlightRef.current = null;
    fetchedProofRef.current = null;
  }, [readContext, scope.board.desktop.proofs, past, scope.disabled]);

  /** Fetch proofs on open, commit change, and existing snapshot polls without dropping an in-flight read or re-fetching on active toggles. */
  const proofSlot = `${readContext}@${poll.at}`;
  useEffect(() => {
    if (!active || !scope.board.desktop.proofs || !pull || past || scope.disabled) return;
    if (inFlightRef.current === readContext || fetchedProofRef.current === proofSlot) return;
    const myEra = eraRef.current;
    const myContext = readContext;
    const mySlot = proofSlot;
    inFlightRef.current = myContext;
    const contextChanged = prevContext.current !== readContext;
    prevContext.current = readContext;

    setRead((current) => {
      const hasMatching = 'view' in current && !!current.view && (!head || current.view.head === head);
      if (hasMatching && !contextChanged && current.status === 'ok') return current;
      if (hasMatching && current.status === 'error') return current;
      return { status: 'loading', view: 'view' in current ? current.view : undefined };
    });

    void exchange(scope, 'proof', {
      repo: pull.repo,
      number: pull.number,
      epoch,
      action: 'detail',
    })
      .then((res) => {
        if (!mountedRef.current || myEra !== eraRef.current) return;
        if (inFlightRef.current === myContext) inFlightRef.current = null;
        if (res.state === 'unlinked' || res.state === 'ambiguous') {
          fetchedProofRef.current = mySlot;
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
        fetchedProofRef.current = mySlot;
        setRead((current) =>
          current.status === 'ok' && current.view.head === res.head && current.view.seen === res.seen
            ? current
            : { status: 'ok', view: res },
        );
      })
      .catch(() => {
        if (!mountedRef.current || myEra !== eraRef.current) return;
        if (inFlightRef.current === myContext) inFlightRef.current = null;
        setRead((current) => ({
          status: 'error',
          view: 'view' in current ? current.view : undefined,
          reason: 'Impossible de lire les vérifications de cette version.',
        }));
      });
  }, [active, readContext, proofSlot, scope.board.desktop.proofs, past, scope.disabled, poll]);

  /** Fetch optional preview deployment URL via `desktop-personal` (`demo: true`), strictly bound to `head` and marked only once kept. */
  const demoSlot = `${pullKey}@${head ?? ''}#${epoch}`;
  useEffect(() => {
    if (!autoDemo || !active || !scope.board.desktop.personalDetail || !pull || !head || past || scope.disabled) return;
    if (fetchedDemoRef.current === demoSlot) return;
    let alive = true;
    const mySlot = demoSlot;
    void exchange(scope, 'personal', {
      repo: pull.repo,
      number: pull.number,
      head,
      epoch,
      demo: true,
    })
      .then((res) => {
        if (!alive) return;
        if (res.state === 'ok' && res.head === head) {
          fetchedDemoRef.current = mySlot;
          setDemo(res.demo ? { head, url: res.demo } : null);
        } else {
          setDemo(null);
        }
      })
      .catch(() => {
        if (alive) setDemo(null);
      });
    return () => {
      alive = false;
    };
  }, [autoDemo, active, demoSlot, scope.board.desktop.personalDetail, pullKey, head, epoch, past, scope.disabled]);

  const liveDemo = demo && head && demo.head === head ? demo.url : null;
  const rawView = 'view' in read ? read.view : undefined;
  /**
   * Keep the verified view as long as its commit matches the sheet's displayed commit, even if a
   * later background poll fails. Never show, correct, or keep images from a different commit.
   */
  const viewMatches = !!rawView && (!head || rawView.head === head);
  const view = viewMatches ? rawView : undefined;
  const mismatchHead = read.status === 'ok' && !!rawView && !!head && rawView.head !== head ? rawView.head : undefined;
  const currentHead = head || view?.head || '';

  /** Natural sizes of decoded pictures, used to classify neutral-named captures once loaded. */
  const sizes = useMemo(() => {
    const map = new Map<number, Size>();
    for (const [id, entry] of Object.entries(media)) {
      const pic = entry.after?.state === 'ok' ? entry.after : entry.before?.state === 'ok' ? entry.before : undefined;
      if (pic) map.set(Number(id), { width: pic.width, height: pic.height });
    }
    return map;
  }, [media]);

  const { slots, others } = useMemo(
    () => selectProofs(view?.current ?? [], sizes),
    [view?.current, sizes],
  );
  const hasPictures = slots.length > 0;
  const activeSlot: PictureSlot | undefined =
    (chosenScenario ? slots.find((s) => s.proof.check.scenario === chosenScenario) : undefined) ??
    (narrow
      ? slots.find((s) => s.width === 'phone') ?? slots[0]
      : slots.find((s) => s.width === 'desk') ?? slots[0]);
  const activeProof: Proof | undefined = activeSlot?.proof;
  const activeWidth: PictureWidth | undefined = activeSlot?.width;

  /** Lazily load ONLY the displayed picture (and `before` on desktop/neutral `Après` to frame what changed); keep decoded media across brief outages. */
  useEffect(() => {
    if (!view || !activeProof || !prRef || scope.disabled || !activeProof.images) return;
    const needed: Side[] = [when];
    if (when === 'after' && activeWidth !== 'phone') needed.push('before');
    let alive = true;
    const activeCheck = () => alive;

    const loadSide = async (side: Side): Promise<SideMedia> => {
      const digest = activeProof.images![side === 'before' ? 0 : 1].digest;
      const key = `${activeProof.id}:${side}:${digest}`;
      const cached = mediaCache.current.get(key);
      if (cached) return cached;
      try {
        const src = await picture(scope, prRef, activeProof, side, activeCheck);
        const image = await decodeImage(src);
        const ok: OkMedia = { state: 'ok', src, width: image.naturalWidth, height: image.naturalHeight, image, digest };
        mediaCache.current.set(key, ok);
        return ok;
      } catch {
        return { state: 'broken' };
      }
    };

    const toFetch: Side[] = [];
    const fromCache: Partial<Record<Side, OkMedia>> = {};
    for (const side of needed) {
      const digest = activeProof.images[side === 'before' ? 0 : 1].digest;
      const key = `${activeProof.id}:${side}:${digest}`;
      const cached = mediaCache.current.get(key);
      if (cached) fromCache[side] = cached;
      else toFetch.push(side);
    }

    setMedia((old) => {
      const prev = old[activeProof.id] ?? { band: null };
      let next: ProofMedia | undefined;
      for (const side of needed) {
        const digest = activeProof.images![side === 'before' ? 0 : 1].digest;
        const cached = fromCache[side];
        const currentSide = prev[side];
        if (cached) {
          if (currentSide?.state !== 'ok' || currentSide.digest !== digest) {
            next = { ...(next ?? prev), [side]: cached };
          }
        } else if (currentSide?.state !== 'ok' || currentSide.digest !== digest) {
          if (currentSide?.state !== 'loading') {
            next = { ...(next ?? prev), [side]: { state: 'loading' } };
          }
        }
      }
      if (!next) return old;
      const b = next.before;
      const a = next.after;
      if (b?.state === 'ok' && a?.state === 'ok' && !next.band) {
        next.band = bandFromImages(b.image, a.image);
      }
      return { ...old, [activeProof.id]: next };
    });

    for (const side of toFetch) {
      void loadSide(side).then((result) => {
        if (!alive) return;
        setMedia((old) => {
          const prev = old[activeProof.id] ?? { band: null };
          const updated: ProofMedia = { ...prev, [side]: result };
          const b = updated.before;
          const a = updated.after;
          updated.band = b?.state === 'ok' && a?.state === 'ok' ? bandFromImages(b.image, a.image) : null;
          return { ...old, [activeProof.id]: updated };
        });
      });
    }

    return () => {
      alive = false;
    };
  }, [view?.head, view?.seen, activeProof?.id, activeWidth, when, pullKey, scope.disabled, mediaSeq]);

  const activeMedia = activeProof ? media[activeProof.id] : undefined;
  const activeSide: SideMedia | undefined = activeMedia ? activeMedia[when] : undefined;
  const otherSide: SideMedia | undefined = activeMedia ? activeMedia[when === 'after' ? 'before' : 'after'] : undefined;
  const band = activeWidth === 'desk' ? activeMedia?.band ?? null : null;
  const framed = !!band && !whole && activeSide?.state === 'ok';

  /** Publish every verified live after-picture for this commit to `desk.pictures`. */
  const livePictures = useMemo<LivePictures | undefined>(() => {
    if (!view) return undefined;
    const items: LivePicture[] = slots
      .filter(({ proof }) => !!proof.images)
      .map(({ proof, width }) => ({
        head: view.head,
        scenario: proof.check.scenario,
        title: proof.check.title,
        ...(width ? { width } : {}),
        digest: proof.images![1].digest,
      }));
    return { head: view.head, items };
  }, [view, slots]);

  useLayoutEffect(() => {
    if (samePictures(desk.pictures.get(), livePictures)) return;
    desk.pictures.set(livePictures);
  }, [desk, livePictures]);

  useEffect(() => () => desk.pictures.set(undefined), [desk]);

  const points = desk.usePoints(currentHead);
  const openId = desk.open.useOf((one) => one?.id);

  /** Clear keyboard reticle whenever picture state or placement capability changes. */
  useEffect(() => {
    setAim(null);
  }, [activeProof?.id, activeWidth, when, framed, view?.head, corrects, past]);

  /** Report section visibility and step state to Sheet. */
  const shown =
    !!expectations?.length ||
    !!view ||
    !!mismatchHead ||
    read.status === 'error' ||
    (read.status === 'loading' && (!!rawView || points.length > 0)) ||
    !!liveDemo ||
    points.length > 0;
  const stepInfo = useMemo<ResultStatus>(
    () => ({
      shown,
      step: view ? proofStep(view) : undefined,
    }),
    [shown, view],
  );
  const report = useEffectEvent((status: ResultStatus) => onStatus?.(status));
  useLayoutEffect(() => {
    report(stepInfo);
  }, [stepInfo.shown, stepInfo.step?.[0], stepInfo.step?.[1]]);

  /** Respond to `leadTo` on a point correction: open its exact picture slot, switch to Après, unframe if needed. */
  useEffect(() => {
    if (!pull) return;
    return watchPointLead(pull, (one) => {
      setWhen('after');
      const targetSlot =
        slots.find((s) => s.proof.check.scenario === one.point.scenario) ??
        (one.point.width ? slots.find((s) => s.width === one.point.width) : undefined);
      if (targetSlot) setChosenScenario(targetSlot.proof.check.scenario);
      const targetBand = targetSlot ? media[targetSlot.proof.id]?.band : null;
      if (targetBand && (one.point.at[1] < targetBand.top || one.point.at[1] > targetBand.bottom)) {
        setWhole(true);
      }
    });
  }, [pullKey, slots, media]);

  /** `B` shortcut toggles Avant / Après when single-key shortcuts are active. */
  const onKey = useEffectEvent((e: globalThis.KeyboardEvent) => {
    if (!active || !hasPictures || e.key.toLowerCase() !== 'b' || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    if (!singleKeys() || composing(e) || behindModal(e) || !(e.target instanceof Element) || taken(e.target)) return;
    if (e.target.closest('[data-part=draft-change][data-open]')) return;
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
  }, [margin, when, activeWidth, activeProof?.id, whole, activeSide?.state, points]);

  if (!shown) return null;

  const canPlace = corrects && !past && viewMatches && when === 'after' && activeSide?.state === 'ok' && !!activeProof;
  const activeLivePic: LivePicture | undefined =
    view && activeProof && activeSide?.state === 'ok'
      ? {
          head: view.head,
          scenario: activeProof.check.scenario,
          title: activeProof.check.title,
          ...(activeWidth ? { width: activeWidth } : {}),
          digest: activeSide.digest,
        }
      : undefined;

  const liveByScenario = new Map((livePictures?.items ?? []).map((p) => [p.scenario, p]));
  const slotByScenario = new Map(slots.map((s) => [s.proof.check.scenario, s]));
  const adriftPoints = points.filter((one) => !liveByScenario.has(one.point.scenario));
  const attachedPoints = points.filter((one) => liveByScenario.has(one.point.scenario));
  const activeProofPoints =
    activeProof ? attachedPoints.filter((one) => one.point.scenario === activeProof.check.scenario) : [];

  const isOutOfBand = (one: PointCorrection) =>
    framed && !!band && (one.point.at[1] < band.top || one.point.at[1] > band.bottom);
  const inFramePins =
    when === 'after' && activeSide?.state === 'ok'
      ? activeProofPoints.filter((one) => !isOutOfBand(one))
      : [];
  const outOfFramePoints =
    when === 'after' && activeSide?.state === 'ok'
      ? activeProofPoints.filter((one) => isOutOfBand(one))
      : [];

  function placePoint(x: number, y: number, anchor?: HTMLElement | null) {
    if (!canPlace || !activeProof || activeSide?.state !== 'ok' || !view) return;
    const one = desk.onPoint(
      {
        ...(activeWidth ? { width: activeWidth } : {}),
        scenario: activeProof.check.scenario,
        title: activeProof.check.title,
        at: [clampShare(x), clampShare(y)],
        digest: activeSide.digest,
      },
      view.head,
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
    setAim(null);
    const rect = e.currentTarget.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    placePoint((e.clientX - rect.left) / rect.width, (e.clientY - rect.top) / rect.height, e.currentTarget);
  }

  function handleShotKey(e: KeyboardEvent<HTMLDivElement>) {
    if (e.target !== e.currentTarget) return;
    if (composing(e.nativeEvent) || behindModal(e.nativeEvent) || launches(e.nativeEvent)) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === 'Escape' && aim) {
      e.preventDefault();
      e.stopPropagation();
      setAim(null);
      return;
    }
    if (!canPlace) return;
    const centerY = framed && band ? (band.top + band.bottom) / 2 : 0.5;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const step = e.shiftKey ? 0.01 : 0.05;
      const minY = framed && band ? Math.max(0.02, band.top + 0.01) : 0.02;
      const maxY = framed && band ? Math.min(0.98, band.bottom - 0.01) : 0.98;
      const base = aim ?? { x: 0.5, y: centerY };
      const dx = e.key === 'ArrowRight' ? step : e.key === 'ArrowLeft' ? -step : 0;
      const dy = e.key === 'ArrowDown' ? step : e.key === 'ArrowUp' ? -step : 0;
      const nx = clampShare(Math.min(0.98, Math.max(0.02, base.x + dx)));
      const ny = clampShare(Math.min(maxY, Math.max(minY, base.y + dy)));
      setAim({ x: nx, y: ny });
      const pan = panRef.current;
      if (pan && pan.scrollWidth > pan.clientWidth) {
        pan.scrollLeft = Math.max(0, nx * pan.scrollWidth - pan.clientWidth / 2);
      }
      return;
    }
    if (e.key.toLowerCase() === 'c' && !e.shiftKey) {
      if (!singleKeys()) return;
      e.preventDefault();
      if (!aim) setAim({ x: 0.5, y: clampShare(centerY) });
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      if (!aim) {
        setAim({ x: 0.5, y: clampShare(centerY) });
        return;
      }
      const pos = aim;
      setAim(null);
      placePoint(pos.x, pos.y, e.currentTarget);
    }
  }

  function focusPinRemark(one: PointCorrection) {
    const page = sectionRef.current?.closest<HTMLElement>('.scroller');
    const card = page?.querySelector<HTMLElement>(`[data-remark="${CSS.escape(one.id)}"]`);
    if (card) writeIn(card);
  }

  function openEnlarged() {
    if (activeSide?.state !== 'ok') return;
    const rendered = shotRef.current?.querySelector('img')?.getBoundingClientRect().width ?? 0;
    setEnlarged({
      src: activeSide.src,
      alt: altText,
      minWidth: rendered,
      naturalWidth: activeSide.width,
    });
  }

  /**
   * In-frame pins on `Après` stand level in the side margin when beside.
   * Every other unsent attached point (out-of-frame, `Avant`, broken/loading, or on another capture slot)
   * stays rendered inline under the result so every unsent point always shows a box with « Retirer ».
   */
  const levelPoints = margin ? inFramePins : [];
  const inlineAttached = attachedPoints.filter(
    (one) =>
      !levelPoints.includes(one) &&
      (!one.sent || one.id === openId || activeProof?.check.scenario === one.point.scenario),
  );

  function remarkProps(one: PointCorrection) {
    const live = livePictureFor(one, currentHead, livePictures);
    const moved = !one.sent && pointMoved(one, currentHead, live);
    const onActive = activeProof?.check.scenario === one.point.scenario;
    const canKeepHere = moved && when === 'after' && viewMatches && !!activeLivePic && onActive;
    const out = outOfFramePoints.includes(one);
    const otherSlot = !onActive ? slotByScenario.get(one.point.scenario) : undefined;
    return {
      moved: moved ? `Posée sur ${one.head.slice(0, 7)}, l’image a changé` : undefined,
      onConfirm: canKeepHere && activeLivePic ? () => desk.reanchor(one, activeLivePic) : undefined,
      action: out
        ? {
            note: 'Hors du cadre',
            label: 'Voir toute la page',
            onClick: () => {
              flushSync(() => setWhole(true));
              focusPinRemark(one);
            },
          }
        : otherSlot
          ? {
              note: otherSlot.label,
              label: 'Voir l’image',
              onClick: () => {
                flushSync(() => {
                  setWhen('after');
                  setChosenScenario(otherSlot.proof.check.scenario);
                });
                focusPinRemark(one);
              },
            }
          : undefined,
    };
  }

  function adriftReason(one: PointCorrection) {
    if (mismatchHead) return `posée sur ${one.head.slice(0, 7)}, autre version lue`;
    if (read.status === 'error' && !viewMatches) return `posée sur ${one.head.slice(0, 7)}, vérifications illisibles`;
    if (read.status === 'loading' && !viewMatches) return `posée sur ${one.head.slice(0, 7)}, lecture en cours`;
    if (hasPictures && one.point.width === activeWidth) {
      return `posée sur ${one.head.slice(0, 7)}, autre scénario affiché`;
    }
    return `posée sur ${one.head.slice(0, 7)}, absente de cette version`;
  }

  function adriftConfirm(one: PointCorrection) {
    if (one.sent || when !== 'after' || !viewMatches || !activeLivePic) return undefined;
    if (one.point.width !== activeWidth) return undefined;
    return () => desk.reanchor(one, activeLivePic);
  }

  const hasTools = !!(scope.board.desktop.proofs && prRef && (rawView || read.status === 'error'));
  const altText = activeProof
    ? `${when === 'before' ? 'Avant' : 'Après'} · ${activeProof.check.title}`
    : when === 'before'
      ? 'Avant le changement'
      : 'Après le changement';

  const headerSlot = (hasPictures || liveDemo || hasTools) ? (
    <>
      {(liveDemo || hasTools) && (
        <div className="result-tail">
          {liveDemo && <DemoLink url={liveDemo} />}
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
                <ToolLine tool={{ label: 'Agrandir l’image', open: openEnlarged }} />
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
          {slots.length > 1 && (
            <div className="result-seg" role="group" aria-label="Captures">
              {slots.map((slot) => (
                <button
                  key={slot.proof.check.scenario}
                  type="button"
                  aria-pressed={activeProof?.check.scenario === slot.proof.check.scenario}
                  onClick={() => setChosenScenario(slot.proof.check.scenario)}
                >
                  {slot.label}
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
              onClick={openEnlarged}
            >
              <Maximize2 aria-hidden className="size-4" />
            </Button>
          )}
        </div>
      )}
    </>
  ) : undefined;

  const onlyExpectations = !!expectations?.length && !hasPictures && !view && !mismatchHead && read.status !== 'error';
  const ratio =
    framed && activeSide?.state === 'ok' && band
      ? `${activeSide.width} / ${Math.max(1, activeSide.height * band.height)}`
      : undefined;
  const placeholderRatio =
    otherSide?.state === 'ok' ? `${otherSide.width} / ${otherSide.height}` : undefined;
  const shiftTop =
    framed && activeSide?.state === 'ok' && band
      ? `${-((band.top * activeSide.height) / activeSide.width) * 100}%`
      : undefined;
  const othersSummary = others.length ? `Autres vérifications · ${tally({ current: others, repeat: [] })}` : '';
  const refreshFailed = read.status === 'error' && viewMatches;

  return (
    <div ref={sectionRef} className="contents">
      <Part
        step="result"
        name="Résultat"
        says={onlyExpectations ? resultHeard(heard) : undefined}
        header={headerSlot}
      >
        {read.status === 'error' && !viewMatches && (
          <p role="status" className="m-0 flex flex-wrap items-center gap-x-2 text-sm text-muted-foreground">
            <span>{read.reason}</span>
            {!scope.disabled && (
              <Button
                variant="link"
                className="border-0 p-0 text-sm text-foreground"
                onClick={() => setReloadSeq((n) => n + 1)}
              >
                Réessayer
              </Button>
            )}
          </p>
        )}

        {read.status === 'loading' && !view && (
          <p role="status" className="m-0 text-sm text-muted-foreground">
            Lecture des vérifications…
          </p>
        )}

        {mismatchHead && head && (
          <p role="status" data-part="version-mismatch" className="m-0 flex flex-wrap items-center gap-x-2 text-sm text-muted-foreground">
            <span>
              Ces vérifications portent sur la version <span className="font-mono">{shortRevision(mismatchHead, [head])}</span>, pas sur{' '}
              <span className="font-mono">{shortRevision(head, [mismatchHead])}</span>.
            </span>
            {!scope.disabled && (
              <Button
                variant="link"
                className="border-0 p-0 text-sm text-foreground"
                onClick={() => setReloadSeq((n) => n + 1)}
              >
                Réessayer
              </Button>
            )}
          </p>
        )}

        {hasPictures && activeProof && activeProof.check.result !== 'passed' && (
          <div data-part="result-verdict" className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1 text-sm">
            <StatusLabel badge tone={proofTone[activeProof.check.result]}>
              {proofLabel[activeProof.check.result]}
            </StatusLabel>
            <span className="font-medium text-foreground">{activeProof.check.title}</span>
            {(activeProof.check.reason || activeProof.check.after) && (
              <p className="m-0 basis-full text-sm text-muted-foreground">
                {activeProof.check.reason || activeProof.check.after}
              </p>
            )}
          </div>
        )}

        {hasPictures && activeProof && (
          <div
            className={cn('result-well', framed && 'result-framed')}
            data-fold={band && activeWidth === 'desk' && activeSide?.state === 'ok' ? '' : undefined}
          >
            {refreshFailed && (
              <div role="status" data-part="refresh-error">
                <span>Actualisation impossible.</span>
                {!scope.disabled && (
                  <Button
                    variant="link"
                    className="border-0 p-0 text-[0.78125rem]/4.5 text-foreground"
                    onClick={() => setReloadSeq((n) => n + 1)}
                  >
                    Réessayer
                  </Button>
                )}
              </div>
            )}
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
                        ? `${altText}. Flèches pour choisir un endroit, Entrée pour poser une correction.`
                        : undefined
                    }
                    title={
                      canPlace
                        ? `${narrow ? 'Touche' : 'Clique'} un endroit de l’image pour le corriger`
                        : undefined
                    }
                    onKeyDown={handleShotKey}
                    onBlur={(e) => {
                      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setAim(null);
                    }}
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
                      {aim && (
                        <span
                          aria-hidden="true"
                          data-part="aim"
                          style={{ left: `${aim.x * 100}%`, top: `${aim.y * 100}%` }}
                        />
                      )}
                      {inFramePins.map((one) => {
                        const moved = !one.sent && pointMoved(one, currentHead, livePictureFor(one, currentHead, livePictures));
                        const form = one.point.width === 'phone' ? ' téléphone' : one.point.width === 'desk' ? ' ordinateur' : '';
                        return (
                          <button
                            key={one.id}
                            type="button"
                            data-part="pin"
                            data-pin={one.id}
                            data-target={'remark:' + one.id}
                            data-moved={moved || undefined}
                            data-sent={one.sent ? '' : undefined}
                            aria-label={`Correction ${one.n}, image${form} (${Math.round(one.point.at[0] * 100)} %, ${Math.round(one.point.at[1] * 100)} %)${moved ? ', posée sur une autre version' : ''}`}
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
                  {aim && (
                    <span role="status" className="sr-only">
                      Repère à {Math.round(aim.x * 100)} %, {Math.round(aim.y * 100)} %. Déplace avec les flèches, puis Entrée pour poser.
                    </span>
                  )}
                </figure>
              ) : activeSide?.state === 'broken' ? (
                <div
                  role="status"
                  data-part="broken-image"
                  data-state="broken"
                  className="result-broken"
                  data-width={activeWidth}
                >
                  <span>Image illisible. Le reste de la page reste disponible.</span>
                  {!scope.disabled && (
                    <Button
                      variant="link"
                      className="border-0 p-0 text-sm text-foreground"
                      onClick={() => setMediaSeq((n) => n + 1)}
                    >
                      Réessayer
                    </Button>
                  )}
                </div>
              ) : (
                <div
                  role="status"
                  data-state="loading"
                  className="result-broken"
                  data-width={activeWidth}
                  style={placeholderRatio ? { aspectRatio: placeholderRatio } : undefined}
                >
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
          <div data-part="no-picture" className="relative grid gap-2">
            {refreshFailed && (
              <div role="status" data-part="refresh-error">
                <span>Actualisation impossible.</span>
                {!scope.disabled && (
                  <Button
                    variant="link"
                    className="border-0 p-0 text-[0.78125rem]/4.5 text-foreground"
                    onClick={() => setReloadSeq((n) => n + 1)}
                  >
                    Réessayer
                  </Button>
                )}
              </div>
            )}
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
                      className="border-0 p-0 text-sm text-foreground"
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

        {inlineAttached.length > 0 && (
          <div className="result-remarks">
            {inlineAttached.map((one) => (
              <Remark key={one.id} desk={desk} one={one} {...remarkProps(one)} />
            ))}
          </div>
        )}

        {adriftPoints.length > 0 && (
          <AdriftPoints
            items={adriftPoints}
            desk={desk}
            reason={adriftReason}
            moved={adriftReason}
            confirm={adriftConfirm}
          />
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

      {enlarged && (
        <ImageModal
          src={enlarged.src}
          name={enlarged.alt}
          minWidth={enlarged.minWidth}
          naturalWidth={enlarged.naturalWidth}
          close={() => setEnlarged(null)}
        />
      )}

      {dialog && prRef && (
        <ResultDialog scope={scope} pr={prRef} review={false} close={() => setDialog(false)} />
      )}
    </div>
  );
}
