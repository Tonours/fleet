import { useState, type ReactNode } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';

/**
 * Full-size image modal shared by thumbnails and the Result section.
 * When `minWidth` is given, the image never renders narrower than it stood on the sheet.
 */
export function ImageModal({
  src,
  name,
  minWidth,
  naturalWidth,
  close,
}: {
  src: string;
  name: string;
  /** Minimum rendered width in CSS px so enlarging never shrinks relative to the sheet. */
  minWidth?: number;
  naturalWidth?: number;
  close: () => void;
}) {
  const [failed, setFailed] = useState(false);
  const avail = typeof window !== 'undefined' ? Math.max(0, window.innerWidth * 0.94 - 40) : 0;
  const width =
    minWidth && minWidth > 0
      ? Math.max(Math.ceil(minWidth), naturalWidth ? Math.min(naturalWidth, avail || naturalWidth) : Math.ceil(minWidth))
      : undefined;
  return (
    <Dialog
      label={name}
      header={<strong className="block truncate">{name}</strong>}
      close={close}
      dismissible
      className={
        width
          ? 'w-fit max-w-[94vw] max-h-[calc(94vh-var(--above)-var(--below))] min-w-[min(94vw,20rem)]'
          : 'w-fit max-w-[90vw] max-h-[90vh] min-w-[min(90vw,20rem)]'
      }
    >
      {failed ? (
        <p role="status" data-part="broken-image" className="m-0 py-8 text-center text-sm text-muted-foreground">
          Image illisible.
        </p>
      ) : width ? (
        <div className="overflow-x-auto">
          <img
            data-part="image-preview"
            alt={name}
            src={src}
            onError={() => setFailed(true)}
            style={{ width: `${width}px`, minWidth: `${Math.ceil(minWidth!)}px` }}
            className="mx-auto block h-auto max-w-none"
          />
        </div>
      ) : (
        <img
          data-part="image-preview"
          alt={name}
          src={src}
          onError={() => setFailed(true)}
          className="mx-auto block max-h-[calc(90vh-6rem)] max-w-full object-contain"
        />
      )}
    </Dialog>
  );
}

/**
 * A thumbnail that opens its image full size in a modal. The image keeps its
 * proportions within the window, and a click on the backdrop closes it too.
 */
export function ImagePreview({
  src,
  name,
  className,
  children,
}: {
  /** An image already loaded and checked by the caller. */
  src: string;
  /** The file name: the title of the modal. */
  name: string;
  className?: string;
  /** The thumbnail. */
  children: ReactNode;
}) {
  const [open, show] = useState(false);
  return (
    <>
      <Button
        variant="ghost"
        aria-label={'Agrandir · ' + name}
        onClick={() => show(true)}
        className={cn('h-auto p-0', className)}
      >
        {children}
      </Button>
      {open && <ImageModal src={src} name={name} close={() => show(false)} />}
    </>
  );
}
