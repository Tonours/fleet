import type { PictureWidth, PointCorrection } from './correction.ts';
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

/** Clamps a picture coordinate to [0, 1] and rounds to four decimal places for stable storage. */
export const clampShare = (value: number) =>
  Math.round(Math.min(1, Math.max(0, Number.isFinite(value) ? value : 0)) * 10000) / 10000;

/** Infers whether a UI proof shows a phone or a computer, from its decoded size or its name. */
export function widthOf(proof: Pick<Proof, 'check'>, size?: Size): PictureWidth {
  if (size && size.width > 0 && size.height > 0) {
    if (size.width < size.height || size.width <= 500) return 'phone';
    return 'desk';
  }
  return phoneName.test(`${proof.check.scenario} ${proof.check.title}`) ? 'phone' : 'desk';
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

/** Pairs desktop and phone UI proofs with captures, and keeps non-picture proofs apart. */
export function selectProofs(current: readonly Proof[], sizes?: ReadonlyMap<number, Size>) {
  let desk: Proof | undefined;
  let phone: Proof | undefined;
  const others: Proof[] = [];
  for (const proof of current) {
    if (proof.check.kind === 'ui' && proof.images) {
      const form = widthOf(proof, sizes?.get(proof.id));
      if (form === 'desk' && !desk) {
        desk = proof;
        continue;
      }
      if (form === 'phone' && !phone) {
        phone = proof;
        continue;
      }
    }
    others.push(proof);
  }
  return { desk, phone, others };
}

/** Whether a point correction was placed on another commit or another image than the one now seen. */
export function pointMoved(one: PointCorrection, head: string, digest?: string) {
  if (head && one.head !== head) return true;
  if (digest && one.point.digest && one.point.digest !== digest) return true;
  return false;
}
