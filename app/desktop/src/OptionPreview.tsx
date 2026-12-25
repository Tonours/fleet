import { Maximize2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import type { Prompt } from './decisions';

// A partial pair, a stale key or a decode failure always leaves both text options.
function pair(q: Prompt) {
  const renders = q.renders;
  if (
    q.mode !== 'single' ||
    q.options.length !== 2 ||
    renders?.length !== 2 ||
    renders[0].key === renders[1].key ||
    !renders.every(r => r.png && r.png.length <= 400 * 1024 && q.options.some(o => o.key === r.key))
  )
    return;
  return renders;
}

async function images(q: Prompt) {
  const renders = pair(q);
  if (!renders) return;
  const decoded = await Promise.all(
    q.options.map(async (option) => {
      const render = renders.find((r) => r.key === option.key);
      if (!render?.png) throw Error();
      const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(render.png));
      const digest = Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, '0')).join('');
      if (digest !== render.digest) throw Error();
      const image = new Image();
      image.src = 'data:image/png;base64,' + render.png;
      await image.decode();
      return image;
    }),
  );
  // Use one scale for both captures so hiding a row never enlarges the other rows.
  const width = Math.max(...decoded.map((image) => image.naturalWidth));
  const height = Math.max(...decoded.map((image) => image.naturalHeight));
  return decoded.map((image) => ({
    src: image.src,
    width: (100 * image.naturalWidth) / width + '%',
    height: (100 * image.naturalHeight) / height + '%',
  }));
}

export function useOptionImages(q: Prompt) {
  const [loaded, set] = useState<{
    prompt: Prompt;
    images: Awaited<ReturnType<typeof images>>;
  }>();
  useEffect(() => {
    let current = true;
    images(q)
      .then((pair) => {
        if (current) set({ prompt: q, images: pair });
      })
      .catch(() => {
        if (current) set({ prompt: q, images: undefined });
      });
    return () => {
      current = false;
    };
  }, [q]);
  // Reserve the same two slots while decoding so the focus restored below them stays put.
  if (loaded?.prompt === q) return loaded.images;
  return pair(q) ? null : undefined;
}

/** With columns the images give way: the answers and their button stay in view under them. */
export const previewHeight =
  'h-[clamp(11.375rem,23dvh,16.5625rem)] columns:h-[clamp(5rem,calc(100dvh-46rem),16.5625rem)]';

export function OptionPreview({
  src,
  width,
  height,
  label,
}: {
  src: string;
  width: string;
  height: string;
  label: string;
}) {
  const [open, show] = useState(false);
  return (
    <>
      <Button
        variant="ghost"
        aria-label={'Agrandir · ' + label}
        onClick={() => show(true)}
        className={previewHeight + ' relative w-full rounded-b-none border-edge border-b-0 p-2 focus-visible:border-foreground'}
      >
        <img alt="" style={{ width, height }} className="self-start object-contain object-top" src={src} />
        <Maximize2 className="absolute top-2.5 right-2.5 size-4" />
      </Button>
      {open && (
        <Dialog
          label={label}
          header={<strong>{label}</strong>}
          close={() => show(false)}
          className="w-[min(94vw,76rem)]"
        >
          <img alt={label} src={src} className="mx-auto max-h-[min(75dvh,41rem)] w-full object-contain" />
        </Dialog>
      )}
    </>
  );
}
