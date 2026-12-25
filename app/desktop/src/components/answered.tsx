import { questionAlone, restOf } from '../question';
import type { Given } from '../useAnswers';
import { handed } from '../waiting';
import { Signed } from './chief';
import { Door, prose } from './request';

/** What the owner wrote, at the right. Nobody else has a bubble. */
export const bubble =
  'ml-auto w-fit max-w-[min(80%,33.75rem)] rounded-md bg-secondary px-3 py-2 text-base wrap-anywhere text-foreground';

/** A question that got its answer, told as an exchange: what was asked, the owner's words, what became of them. */
export function Answered({
  given: { asker, at, question, answer, receipt },
  open,
  now,
}: {
  given: Given;
  /** Opens the subject that asked, when it can be opened from here. */
  open?: (() => void) | null;
  now: string;
}) {
  const alone = question && questionAlone(question);
  return (
    <>
      {question && (
        <>
          <Signed now={now} />
          <p className={prose + ' text-pretty'}>
            <Door open={open}>{asker ?? 'Un agent'}</Door>
            {alone ? ` te demande\u00a0: ${alone.question}` : ' attend ta décision.'}
          </p>
          {(!alone || restOf(alone)) && (
            <details className="mt-1 text-sm text-muted-foreground">
              <summary className="w-fit cursor-pointer rounded-sm text-muted-foreground">Lire la demande</summary>
              <p className={prose + ' mt-2'}>{question.trim()}</p>
            </details>
          )}
          <p className={bubble + ' mt-4 mb-0 whitespace-pre-wrap'}>{answer}</p>
        </>
      )}
      {receipt && (
        <div className={question ? 'mt-4' : undefined}>
          <Signed at={at} now={now} />
          {handed(receipt.recipients, !question).map((line) => (
            <p key={line} className={prose}>
              {line}
            </p>
          ))}
        </div>
      )}
    </>
  );
}
