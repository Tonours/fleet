import { useId } from 'react';
import { StatusMark } from '#components/status-label';
import { Button } from '#components/ui/button';
import { became, isPoint, numberOf, pointLabel, type Correction } from './correction';
import type { Desk } from './corrections';
import { leadTo, leadToLine } from './lead';
import type { Pull } from './proofs';
import type { ChangedFile } from './pull';
import { livePictureFor } from './result';

interface Props {
  desk: Desk;
  pull: Pull;
  head: string;
  files: readonly ChangedFile[];
  /** Every file is there. */
  all: boolean;
}

const says = { same: 'inchangée', changed: 'changée', gone: 'disparue', unknown: 'pas affichée ici' };

function Row({ one, desk, pull, head, files, all }: Props & { one: Correction }) {
  const words = desk.useWords(one.id).trim();
  const pictures = desk.pictures.use();
  if (isPoint(one)) {
    const live = livePictureFor(one, head, pictures);
    const changed = !!live && !!one.point.digest && !!live.digest && live.digest !== one.point.digest;
    const place = live === null ? 'image, pas affichée ici' : changed ? 'image, changée' : live ? 'image, inchangée' : 'image';
    return (
      <li>
        <StatusMark tone={changed ? 'success' : 'muted'} />
        <span data-part="name" title={words} className="line-clamp-2 font-normal!">
          {words}
        </span>
        {live ? (
          <Button
            variant="link"
            data-part="says"
            className="relative p-0 text-[0.78125rem]/5 font-normal"
            aria-label={`${place}, ${pointLabel(one.point)}`}
            onClick={() => leadTo(one, pull)}
          >
            {place}
          </Button>
        ) : (
          <span data-part="says" className="text-[0.78125rem]/5">
            {place}
          </span>
        )}
      </li>
    );
  }
  const is = became(one, files.find(({ path }) => path === one.file), all);
  const place = `ligne ${'number' in is ? is.number : numberOf(one.line)}${one.line.now === undefined ? ' retirée' : ''}, ${says[is.state]}`;
  return (
    <li>
      <StatusMark tone={is.state === 'changed' || is.state === 'gone' ? 'success' : 'muted'} />
      <span data-part="name" title={words} className="line-clamp-2 font-normal!">
        {words}
      </span>
      {'index' in is ? (
        <Button variant="link" data-part="says" className="relative p-0 text-[0.78125rem]/5 font-normal" aria-label={`${place}, ${one.file}`} onClick={() => leadToLine(one.file, is.index, pull)}>
          {place}
        </Button>
      ) : (
        <span data-part="says" className="text-[0.78125rem]/5">
          {place}
        </span>
      )}
    </li>
  );
}

/**
 * What the commits that came since made of the corrections that a message took. Fleet reads it in their lines or pictures,
 * and claims no more: what has changed can still be wrong. One that is there is a press away.
 */
export function Handled({ items, ...props }: Props & { items: readonly Correction[] }) {
  const title = useId();
  if (!items.length) return null;
  const hasLines = items.some((one) => !isPoint(one));
  const hasPoints = items.some(isPoint);
  const heading =
    hasLines && hasPoints
      ? 'Tes corrections'
      : hasPoints
        ? items.length > 1
          ? 'Tes corrections, d’après leurs images'
          : 'Ta correction, d’après son image'
        : items.length > 1
          ? 'Tes corrections, d’après leurs lignes'
          : 'Ta correction, d’après sa ligne';
  return (
    <div data-part="handled">
      <p id={title} className="fact">
        {heading}
      </p>
      <ul aria-labelledby={title} className="order-facts">
        {items.map((one) => (
          <Row key={one.id} one={one} {...props} />
        ))}
      </ul>
    </div>
  );
}
