import { useState, type ReactNode } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';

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
  const [failed, setFailed] = useState(false);
  return (
    <>
      <Button
        variant="ghost"
        aria-label={'Agrandir · ' + name}
        onClick={() => {
          setFailed(false);
          show(true);
        }}
        className={cn('h-auto p-0', className)}
      >
        {children}
      </Button>
      {open && (
        <Dialog
          label={name}
          header={<strong className="block truncate">{name}</strong>}
          close={() => show(false)}
          dismissible
          className="w-fit max-w-[90vw] max-h-[90vh] min-w-[min(90vw,20rem)]"
        >
          {failed ? (
            <p role="status" data-part="broken-image" className="m-0 py-8 text-center text-sm text-muted-foreground">
              Image illisible.
            </p>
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
      )}
    </>
  );
}
