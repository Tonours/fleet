import { Fragment, memo, type ReactNode } from 'react';
import { Sent } from '#components/about';
import { dated, dateLabel } from './board';
import { extractOriginalDraftFromBody } from './dialogueState';
import { factText, factTone, type OrderFact } from './factory';
import { Markdown } from './Markdown';
import { Sigil } from './OrderFlow';
import type { Entry } from './session';
import { Clamped } from './Subject';
import type { Line } from './thread';
import { Leaving } from './waiting-line';

/** Its name for who holds the view, and the day it is read. A line is drawn again when what it says changes, or the day. */
interface Row {
  row: string;
  day: string;
}

const hourOf = (at: number, day: string) => dateLabel(at, day, undefined, true);

/** What the owner wrote, in its card. What becomes of it stands under it until it is answered. */
const Mine = memo(function Mine({ row, day, body, time, until, status, wait }: Omit<Entry, 'key'> & Row) {
  const { reference } = extractOriginalDraftFromBody(body);
  return (
    <article data-target={row} data-part="mine">
      <p className="fact">Toi, {Number.isFinite(time) ? <time>{hourOf(time, day)}</time> : 'à l’instant'}</p>
      <div>
        {reference && <Sent reference={reference} />}
        <p className="m-0 text-base whitespace-pre-wrap text-foreground">{reference ? body.slice(body.indexOf('\n\n') + 2) : body}</p>
      </div>
      {!Number.isFinite(until) && (
        <p role="status" className="fact">
          {wait ? <Leaving wait={wait} /> : status}
        </p>
      )}
    </article>
  );
});

/** What its agent says, or was told. The line over it can say who and when already. */
const Words = memo(function Words({ row, day, name, told, kind, body, source, time }: Omit<Entry, 'key'> & Row & { name: string; told: boolean }) {
  const text = kind === 'step' ? <p className="m-0 text-base whitespace-pre-wrap">{body.trim()}</p> : <Markdown body={body} />;
  return (
    <article data-target={row} data-told={told || undefined}>
      <p className={told ? 'sr-only' : 'fact'}>
        {kind === 'brief' ? 'Mission' : kind === 'step' ? 'Dans son terminal' : (source ?? name)}, <time>{hourOf(time, day)}</time>
      </p>
      {kind === 'brief' || kind === 'step' ? (
        <Clamped text={body} label={kind === 'brief' ? 'Voir la consigne complète' : 'Tout voir'} lines="max-h-[4.125rem] phone:max-h-[4.5rem]">
          {text}
        </Clamped>
      ) : (
        text
      )}
    </article>
  );
});

const Version = memo(function Version({ row, day, number, at }: Row & { number: number; at?: number }) {
  return (
    <div data-target={row} data-part="version">
      {at !== undefined && (
        <p className="fact">
          <time>{hourOf(at, day)}</time>
        </p>
      )}
      <h3>Version {number}</h3>
    </div>
  );
});

const Happened = memo(function Happened({ row, day, ...fact }: OrderFact & Row) {
  return (
    <p data-target={row} data-part="happened" className="fact">
      <Sigil tone={factTone(fact)} />
      <span>{factText(fact)}</span>{' '}
      {fact.at !== null && <time>{hourOf(fact.at, day)}</time>}
    </p>
  );
});

/** Its agent speaks there: what it says next, in the same minute, goes on under it. */
const speaks = (line?: Line) => !!line && ('version' in line || ('said' in line && (line.said.kind === 'said' || line.said.kind === 'reply')));

/** What was said and what happened in a work, one line under the other. `before` reads the words that are missing in it. */
export function Thread({ lines, name, now, before }: { lines: readonly Line[]; name: string; now: string; before: ReactNode }) {
  const day = new Date(new Date(now).setHours(0, 0, 0, 0)).toISOString();
  return (
    <div className="order-thread">
      {lines.map((line, i) => {
        const { key, at } = line;
        if ('fact' in line) return <Happened key={key} row={key} day={day} {...line.fact} />;
        if ('version' in line) return <Version key={key} row={key} day={day} number={line.version} at={at} />;
        if ('note' in line)
          return line.note === 'gap' ? (
            <Fragment key={key}>{before}</Fragment>
          ) : (
            <p key={key} className="fact">
              {line.note === 'cut' ? 'Ce qui s’est passé plus tôt n’est pas affiché.' : 'Une partie de cet échange manque.'}
              {line.note === 'lost' && at !== undefined && ` Ce que Fleet en garde commence ${dated('à', at, day, true)}.`}
            </p>
          );
        const { key: _, ...said } = line.said;
        if (said.kind === 'mine') return <Mine key={key} row={key} day={day} {...said} />;
        const over = lines[i - 1];
        const told = speaks(line) && speaks(over) && over.at !== undefined && hourOf(over.at, day) === hourOf(said.time, day);
        return <Words key={key} row={key} day={day} name={name} told={told} {...said} />;
      })}
    </div>
  );
}
