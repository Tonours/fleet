import { Maximize2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import type { Prompt } from './decisions';

// A partial pair, a stale key or a decode failure always leaves both text options.
async function images(q: Prompt) {
  const renders = q.renders;
  if (
    q.mode !== 'single' ||
    q.options.length !== 2 ||
    renders?.length !== 2 ||
    renders[0].key === renders[1].key
  )
    return;
  const decoded = await Promise.all(
    q.options.map(async (option) => {
      const render = renders.find((r) => r.key === option.key);
      if (!render?.png || render.png.length > 400 * 1024) throw Error();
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
    images: NonNullable<Awaited<ReturnType<typeof images>>>;
  }>();
  useEffect(() => {
    let current = true;
    images(q)
      .then((pair) => {
        if (current && pair) set({ prompt: q, images: pair });
      })
      .catch(() => {
        if (current) set(undefined);
      });
    return () => {
      current = false;
    };
  }, [q]);
  return loaded?.prompt === q ? loaded.images : undefined;
}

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
        className="relative h-[clamp(11.375rem,23dvh,16.5625rem)] [@media(max-height:820px)]:h-[11.375rem] w-full rounded-lg bg-secondary p-2 hover:bg-surface-strong"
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
