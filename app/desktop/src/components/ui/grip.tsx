import { useDrag } from '../../drag';

/** The bar at the top of what rises from the bottom edge of a phone. What it stands in follows the finger, and `close` ends it. */
export function Grip({ close }: { close: () => void }) {
  return (
    <span
      ref={useDrag(close)}
      aria-hidden
      data-part="grip"
      className="hidden shrink-0 py-1.75 before:mx-auto before:block before:h-1 before:w-9 before:rounded-full before:bg-(--rest) upright:block"
    />
  );
}
