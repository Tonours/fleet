import { CopyButton } from './copy-button';

/** A command, whole: it slides, and what copies it stays in sight. */
export function Command({ text, of }: { text: string; of: string }) {
  return (
    <div className="order-command">
      <pre tabIndex={0} role="region" aria-label={`Commande : ${of}`}>{text || 'Lecture du fichier…'}</pre>
      {text && <CopyButton value={text} label="Copier" inPlace />}
    </div>
  );
}
