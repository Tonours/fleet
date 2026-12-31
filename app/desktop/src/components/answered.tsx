import { memo } from 'react';
import type { Told } from '../answers';
import type { Snapshot } from '../board';
import type { ThreadLink } from '../Markdown';
import { distinctNames, twinsOf, whoIs, wholeName } from '../names';
import { questionAlone, restOf, watchdog } from '../question';
import { handed } from '../waiting';
import { Signed } from './chief';
import { Door, prose } from './request';

/** What the owner wrote, at the right. Nobody else has a bubble. */
export const bubble =
  'ml-auto w-fit max-w-[min(80%,33.75rem)] rounded-lg bg-secondary px-3 py-2 text-base wrap-anywhere text-foreground';

/** A question that got its answer, told as an exchange: what was asked, the owner's words, what became of them. */
export const Answered = memo(function Answered({
  told: { thread, asker, at, question, answer, recipients },
  links,
  board,
  now,
}: {
  told: Told;
  /** Opens the subject that asked, when it can be opened from here. */
  links: ThreadLink | null;
  board: Snapshot;
  now: string;
}) {
  const who = asker && whoIs(thread, asker, board);
  const report = question && watchdog(question);
  const alone = question && !report && questionAlone(question);
  return (
    <>
      {question && (
        <>
          <Signed now={now} />
          <p className={prose + ' text-pretty'}>
            <Door {...(thread && links?.(thread))} title={who ? wholeName(who, board) : undefined}>
              {who ? distinctNames(twinsOf(who, board), board)(who) : 'Un agent'}
            </Door>
            {report
              ? `, à vérifier\u00a0: ${report.title}.`
              : alone
                ? ` te demande\u00a0: ${alone.question}`
                : ' attend ta décision.'}
          </p>
          {(!alone || restOf(alone)) && (
            <details className="mt-1 text-sm text-muted-foreground">
              <summary className="w-fit cursor-pointer rounded-sm text-muted-foreground">Lire la demande</summary>
              <p className={prose + ' mt-2 text-foreground'}>{question.trim()}</p>
            </details>
          )}
          <p className={bubble + ' mt-4 mb-0 whitespace-pre-wrap'}>{answer}</p>
        </>
      )}
      {recipients && (
        <div className={question ? 'mt-4' : undefined}>
          <Signed at={at} now={now} />
          {handed(recipients, board, !question).map((line) => (
            <p key={line} className={prose}>
              {line}
            </p>
          ))}
        </div>
      )}
    </>
  );
});
