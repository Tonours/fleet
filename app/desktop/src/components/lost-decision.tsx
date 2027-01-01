import { useContext, useRef, type ComponentProps } from 'react';
import { Button } from '#components/ui/button';
import { useArrival } from '../arrival';
import type { Question } from '../board';
import { spoken, type Draft } from '../decisions';
import { ThreadLinks } from '../Markdown';
import { Acts, Asked, News, onward } from './request';

/** The decision being read can no longer be answered. It keeps its place, with what the owner wrote, until they leave it. */
export function LostDecision({
  question,
  name,
  whole,
  thread,
  headingId,
  at,
  readOnly,
  leftOut,
  openQueue,
  saved,
  leave,
  ...line
}: Pick<ComponentProps<typeof Asked>, 'name' | 'whole'> &
  Pick<ComponentProps<typeof Acts>, 'next' | 'reach' | 'openAll'> & {
    question: Question;
    /** Where its agent works. */
    thread?: string;
    headingId: string;
    at: string;
    /** The reading still has it. */
    readOnly: boolean;
    /** The reading does not hold every question: this one may still wait. */
    leftOut: boolean;
    openQueue?: () => void;
    saved?: Draft;
    leave: () => void;
  }) {
  const card = useRef<HTMLDivElement>(null);
  const arriving = useArrival(card, true, true);
  const subjects = useContext(ThreadLinks);
  const [next, ...after] = line.next ?? [];
  const told = readOnly ? (
    <News title="Tu ne peux plus y répondre d’ici">Rien n’est parti. Demande au Chief ce qu’elle devient.</News>
  ) : leftOut ? (
    <News title="Cette question n’est plus parmi les premières de la liste">
      Elle attend peut-être encore ta réponse. Rien n’est parti d’ici.
    </News>
  ) : (
    <News title="Cette question n’attend plus ta réponse">
      Son agent l’a retirée, ou elle a été réglée ou regroupée ailleurs. Rien n’est parti d’ici, et tu n’as plus rien à faire pour elle.
    </News>
  );
  return (
    <div ref={card} data-part="ask-decision" {...arriving}>
      <Asked
        name={name}
        whole={whole}
        {...(thread && subjects?.(thread))}
        text={question.text}
        project={question.project}
        until={question.deadline}
        headingId={headingId}
        at={at}
        told={told}
        over={!readOnly && !leftOut}
      />
      {saved && (
        <section className="mt-4 grid gap-2">
          <h3 className="m-0 text-sm/5 font-normal text-muted-foreground">Brouillon conservé. Tu le retrouveras si la question revient.</h3>
          {saved.detail.questions.map((q, i) => {
            const answer = spoken(q, saved.answers[i]);
            return (
              <div key={q.id} className="max-w-(--answers) rounded-lg border border-border px-4 py-3">
                {(saved.detail.questions.length > 1 || q.text !== question.text) && <p className="m-0 text-sm/5 whitespace-pre-wrap">{q.text}</p>}
                <p className="m-0 text-sm/5 whitespace-pre-wrap">
                  {answer ? <strong className="text-foreground">{answer}</strong> : 'Sans réponse'}
                </p>
              </div>
            );
          })}
        </section>
      )}
      <Acts stays {...line} next={after}>
        {leftOut && !readOnly && openQueue && (
          <Button variant="outline" onClick={openQueue}>
            Toutes les demandes
          </Button>
        )}
        <Button variant="outline" onClick={leave}>
          {onward(next)}
        </Button>
      </Acts>
    </div>
  );
}
