import { isPoint, type Corrections, type PictureWidth, type PointCorrection } from './correction.ts';
import type { Proof } from './proofs.ts';

/** Vertical slice of a picture that holds what changed, in shares (0..1) of its full height. */
export interface Band {
  top: number;
  bottom: number;
  height: number;
}

/** Natural pixel size of a decoded image. */
export interface Size {
  width: number;
  height: number;
}

/** Pixel buffer shape shared by browser ImageData and unit tests. */
export interface Raster {
  width: number;
  height: number;
  data: Uint8ClampedArray | Uint8Array;
}

const phoneName = /\b(t[ée]l[ée]phone|mobile|phone)\b/i;
const deskName = /\b(ordinateur|desktop|desk|bureau|wide)\b/i;

/** Clamps a picture coordinate to [0, 1] and rounds to four decimal places for stable storage. */
export const clampShare = (value: number) =>
  Math.round(Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0)) * 10000) / 10000;

/**
 * Infers whether a UI proof shows a phone or a computer.
 * A clear scenario/title name wins over pixel width (2x/3x phone captures are 780 or 1170 px wide).
 * When the name is neutral, decides only when the decoded dimensions are unambiguous (<= 500 px phone,
 * landscape >= 768 px or wide >= 1360 px desktop). Returns undefined when neither is sure.
 */
export function widthOf(proof: Pick<Proof, 'check'>, size?: Size): PictureWidth | undefined {
  const text = `${proof.check.scenario} ${proof.check.title}`;
  const hasPhone = phoneName.test(text);
  const hasDesk = deskName.test(text);
  if (hasPhone && !hasDesk) return 'phone';
  if (hasDesk && !hasPhone) return 'desk';
  if (size && size.width > 0 && size.height > 0) {
    if (size.width <= 500) return 'phone';
    if (size.width >= 768 && (size.width >= size.height || size.width >= 1360)) return 'desk';
  }
  return undefined;
}

/**
 * Finds the vertical band where `before` and `after` differ, padded for context.
 * Returns null when the images have different sizes, are identical, are already short,
 * or when what changed spans almost the whole page.
 */
export function changedBand(before: Raster, after: Raster): Band | null {
  const { width, height } = after;
  if (!width || !height || before.width !== width || before.height !== height || height <= 160) return null;
  const a = before.data;
  const b = after.data;
  const stride = width * 4;
  if (a.length < stride * height || b.length < stride * height) return null;
  let first = -1;
  let last = -1;
  for (let y = 0; y < height; y++) {
    const start = y * stride;
    const end = start + stride;
    let differs = false;
    for (let i = start; i < end; i++) {
      if (Math.abs(a[i] - b[i]) > 2) {
        differs = true;
        break;
      }
    }
    if (differs) {
      if (first < 0) first = y;
      last = y;
    }
  }
  if (first < 0) return null;
  const pad = Math.max(24, Math.round(height * 0.04));
  const topPx = Math.max(0, first - pad);
  const bottomPx = Math.min(height, last + 1 + pad);
  const bandHeight = (bottomPx - topPx) / height;
  if (bandHeight >= 0.8) return null;
  return { top: topPx / height, bottom: bottomPx / height, height: bandHeight };
}

/** Decodes an image URL or data URL before anything reads its natural size or draws it. */
export async function decodeImage(src: string): Promise<HTMLImageElement> {
  const image = new Image();
  image.src = src;
  await image.decode();
  if (!image.naturalWidth || !image.naturalHeight) throw new Error('empty image');
  return image;
}

/** Computes the changed vertical band of two decoded browser images via an offscreen canvas. */
export function bandFromImages(before: HTMLImageElement, after: HTMLImageElement): Band | null {
  const width = after.naturalWidth;
  const height = after.naturalHeight;
  if (!width || !height || before.naturalWidth !== width || before.naturalHeight !== height || height <= 160) return null;
  const scale = Math.min(1, 512 / Math.max(width, height));
  const sw = Math.max(1, Math.round(width * scale));
  const sh = Math.max(1, Math.round(height * scale));
  const read = (img: HTMLImageElement) => {
    const canvas = document.createElement('canvas');
    canvas.width = sw;
    canvas.height = sh;
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;
    ctx.drawImage(img, 0, 0, sw, sh);
    return ctx.getImageData(0, 0, sw, sh);
  };
  const a = read(before);
  const b = read(after);
  if (!a || !b) return null;
  return changedBand(a, b);
}

/** One selectable UI capture on the Result sheet. */
export interface PictureSlot {
  proof: Proof;
  /** Inferred form when clear, or undefined when neither name nor dimensions decide. */
  width?: PictureWidth;
  /** Choice label shown in the switcher: Ordinateur, Téléphone, or the capture's own name. */
  label: string;
}

/**
 * Exposes every UI proof with captures as a selectable slot so none is hidden, and separates non-image proofs.
 * Unique desk/phone captures are labelled Ordinateur/Téléphone; neutral or duplicate widths keep their own name.
 */
export function selectProofs(current: readonly Proof[], sizes?: ReadonlyMap<number, Size>) {
  const raw: { proof: Proof; width?: PictureWidth }[] = [];
  const others: Proof[] = [];
  for (const proof of current) {
    if (proof.check.kind === 'ui' && proof.images) {
      raw.push({ proof, width: widthOf(proof, sizes?.get(proof.id)) });
    } else {
      others.push(proof);
    }
  }
  const deskCount = raw.filter((one) => one.width === 'desk').length;
  const phoneCount = raw.filter((one) => one.width === 'phone').length;
  const baseLabels = raw.map(({ proof, width }) => {
    if (width === 'desk' && deskCount === 1) return 'Ordinateur';
    if (width === 'phone' && phoneCount === 1) return 'Téléphone';
    return proof.check.title.trim() || proof.check.scenario;
  });
  const labelCounts = new Map<string, number>();
  for (const label of baseLabels) labelCounts.set(label, (labelCounts.get(label) ?? 0) + 1);
  const slots: PictureSlot[] = raw.map(({ proof, width }, i) => {
    const base = baseLabels[i];
    const label = (labelCounts.get(base) ?? 0) > 1 ? `${base} (${proof.check.scenario})` : base;
    return { proof, width, label };
  });
  return { slots, others };
}

/** A live after-picture currently displayed for one commit. */
export interface LivePicture {
  head: string;
  scenario: string;
  title?: string;
  width?: PictureWidth;
  digest?: string;
}

/** The verified live after-pictures published for one commit. */
export interface LivePictures {
  head: string;
  items: readonly LivePicture[];
}

/**
 * Looks up the live after-picture matching a point correction on `head`.
 * Returns `undefined` when proofs for `head` are not verified yet, or `null` when verified and absent.
 */
export function livePictureFor(
  one: PointCorrection,
  head: string,
  pictures?: LivePictures,
): LivePicture | null | undefined {
  if (!pictures || (head && pictures.head !== head)) return undefined;
  return pictures.items.find((p) => p.scenario === one.point.scenario) ?? null;
}

/**
 * Whether a point correction was placed on another commit, scenario, title, width, or picture digest
 * than the live picture now seen for it.
 * A neutral capture has no width until it is decoded: that alone moves nothing.
 */
export function pointMoved(one: PointCorrection, head: string, live?: LivePicture | null) {
  if (head && one.head !== head) return true;
  if (live === null) return true;
  if (!live) return false;
  if (live.head && one.head !== live.head) return true;
  if (one.point.scenario !== live.scenario) return true;
  if ((one.point.title ?? '') !== (live.title ?? '')) return true;
  if (live.width && one.point.width !== live.width) return true;
  if (live.digest && one.point.digest !== live.digest) return true;
  if (!live.digest && one.point.digest) return true;
  return false;
}

/**
 * Re-anchors one point correction onto a live picture, replacing commit, scenario, title, width, and digest together.
 * Refuses when the point is already sent or currently leaving.
 */
export function reanchorPoint(state: Corrections, id: string, to: LivePicture): Corrections {
  if (state.leaving?.ids.includes(id)) return state;
  let changed = false;
  const items = state.items.map((item) => {
    if (item.id !== id || !isPoint(item) || item.sent) return item;
    changed = true;
    return {
      ...item,
      head: to.head,
      point: {
        at: item.point.at,
        scenario: to.scenario,
        ...(to.title ? { title: to.title } : {}),
        ...(to.width ? { width: to.width } : {}),
        ...(to.digest ? { digest: to.digest } : {}),
      },
    };
  });
  return changed ? { ...state, items } : state;
}
