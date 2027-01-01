import { CopyButton } from './copy-button';

/** Marks horizontal overflow on both edges of a scrollable `<pre>` for edge fades. */
export function edges(box: HTMLPreElement | null) {
  if (!box) return;
  const read = () => {
    box.toggleAttribute('data-before', box.scrollLeft > 1);
    box.toggleAttribute('data-after', box.scrollWidth - box.clientWidth - box.scrollLeft > 1);
  };
  read();
  const resize = new ResizeObserver(read);
  resize.observe(box);
  if (box.firstElementChild) resize.observe(box.firstElementChild);
  box.addEventListener('scroll', read, { passive: true });
  return () => {
    resize.disconnect();
    box.removeEventListener('scroll', read);
  };
}

/** A command, whole: it slides, and what copies it stays in sight. */
export function Command({ text, of }: { text: string; of: string }) {
  return (
    <div className="order-command">
      <pre ref={edges} tabIndex={0} role="region" aria-label={`Commande : ${of}`}><span className="block w-max">{text || 'Lecture du fichier…'}</span></pre>
      {text && <CopyButton value={text} label="Copier" inPlace />}
    </div>
  );
}
