import { Maximize2 } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import type { Prompt } from './decisions';

// A question with two renders shows each readable image and names an unreadable one without hiding the other.
function pair(q: Prompt) {
  const renders = q.renders;
  if (
    q.mode !== 'single' ||
    q.options.length !== 2 ||
    renders?.length !== 2 ||
    renders[0].key === renders[1].key ||
    !renders.some((r) => typeof r.png === 'string') ||
    !renders.every((r) => q.options.some((o) => o.key === r.key))
  )
    return;
  return renders;
}

/** Both answers carry images. Whether each one can be read is known once it is decoded. */
export const pictured = (q: Prompt) => !!pair(q);

export type OptionImage =
  | { broken: false; src: string; width: string; height: string; largest: { width: number; height: number } }
  | { broken: true; largest: { width: number; height: number } };

async function images(q: Prompt): Promise<OptionImage[] | undefined> {
  const renders = pair(q);
  if (!renders) return;
  const decoded = await Promise.all(
    q.options.map(async (option) => {
      try {
        const render = renders.find((r) => r.key === option.key);
        if (!render?.png || render.png.length > 400 * 1024) return null;
        const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(render.png));
        const digest = Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, '0')).join('');
        if (digest !== render.digest) return null;
        const image = new Image();
        image.src = 'data:image/png;base64,' + render.png;
        await image.decode();
        return image;
      } catch {
        return null;
      }
    }),
  );
  const valid = decoded.filter((image): image is HTMLImageElement => image !== null);
  // Use one scale for both captures so hiding a row never enlarges the other rows.
  const width = valid.length ? Math.max(...valid.map((image) => image.naturalWidth)) : 640;
  const height = valid.length ? Math.max(...valid.map((image) => image.naturalHeight)) : 360;
  const largest = { width, height };
  return decoded.map((image) =>
    image
      ? {
          broken: false,
          src: image.src,
          width: (100 * image.naturalWidth) / width + '%',
          height: (100 * image.naturalHeight) / height + '%',
          largest,
        }
      : { broken: true, largest },
  );
}

export function useOptionImages(q: Prompt | null) {
  const [loaded, set] = useState<{
    prompt: Prompt;
    images: Awaited<ReturnType<typeof images>>;
  }>();
  useEffect(() => {
    if (!q) return;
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
  return q && pair(q) ? null : undefined;
}

export const previewHeight = 'h-[clamp(11.375rem,23dvh,16.5625rem)]';

function Zoom({ src, label, className, children }: {
  src: string;
  label: string;
  className: string;
  children: ReactNode;
}) {
  const [open, show] = useState(false);
  return (
    <>
      <Button variant="ghost" aria-label={'Agrandir · ' + label} onClick={() => show(true)} className={className}>
        {children}
      </Button>
      {open && (
        <Dialog
          label={label}
          header={<strong>{label}</strong>}
          close={() => show(false)}
          dismissible
          className="w-[min(94vw,76rem)]"
        >
          <img alt={label} src={src} className="mx-auto max-h-[min(75dvh,41rem)] w-full object-contain" />
        </Dialog>
      )}
    </>
  );
}

const unreadable = 'Image illisible. Sa réponse reste possible.';

export function OptionPreview(props: OptionImage & { label: string }) {
  if (props.broken) {
    return (
      <div
        role="status"
        data-part="broken-image"
        className={
          previewHeight +
          ' flex w-full items-center justify-center rounded-t-lg border border-(--control-edge) border-b-0 bg-surface-subtle p-4 text-center text-sm text-muted-foreground'
        }
      >
        <span>{unreadable}</span>
      </div>
    );
  }
  const { src, width, height, label } = props;
  return (
    <Zoom
      src={src}
      label={label}
      className={previewHeight + ' relative w-full rounded-t-lg rounded-b-none border-(--control-edge) border-b-0 bg-clip-padding p-2'}
    >
      <img alt="" style={{ width, height }} className="self-start object-contain object-top" src={src} />
      <Maximize2 className="absolute top-2.5 right-2.5 size-4" />
    </Zoom>
  );
}

/**
 * Both images of a question beside its choices, whole, each under its name, the recommended one first.
 * They share one scale: the largest one keeps its own size, or takes the width or half the height it has.
 */
export function OptionImages({ question: q }: { question: Prompt }) {
  const images = useOptionImages(q);
  if (!images) return null;
  const { width, height } = images[0].largest;
  const room = `min(100%, ${width / 16}rem, max(10rem, 50cqh - 12.5rem) * ${width / height})`;
  return (
    <section aria-label="Images de la question" className="-mx-(--inset) grid gap-4 border-t px-(--inset) py-4">
      {q.options
        .map(({ key, label }, i) => ({ key, name: label.split('\n')[0], image: images[i] }))
        .sort((a, b) => Number(b.key === q.recommended) - Number(a.key === q.recommended))
        .map(({ key, name, image }) => (
          <div key={key} className="grid min-w-0 gap-2">
            <h3 className="m-0 text-sm font-medium">{name}</h3>
            {image.broken ? (
              <div
                role="status"
                data-part="broken-image"
                className="flex min-h-36 w-full items-center justify-center rounded-lg border border-border bg-surface-subtle p-4 text-center text-sm text-muted-foreground"
              >
                <span>{unreadable}</span>
              </div>
            ) : (
              <Zoom
                src={image.src}
                label={name}
                className="block w-full cursor-zoom-in rounded-lg border-(--control-edge) bg-surface-subtle bg-clip-padding p-2"
              >
                <span className="mx-auto block" style={{ width: room }}>
                  <img alt="" src={image.src} className="mx-auto block h-auto" style={{ width: image.width }} />
                </span>
              </Zoom>
            )}
          </div>
        ))}
    </section>
  );
}
