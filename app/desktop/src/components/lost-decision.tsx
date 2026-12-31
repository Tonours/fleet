import type { ComponentProps } from 'react';
import { Button } from '#components/ui/button';
import type { Question } from '../board';
import { display, type Draft } from '../decisions';
import { Acts, Asked } from './request';
import { StatusLabel } from './status-label';

/** The decision being read can no longer be answered. It keeps its place, with what the owner wrote, until they leave it. */
export function LostDecision({
  question,
  name,
  whole,
  headingId,
  at,
  readOnly,
  saved,
  leave,
  ...line
}: Pick<ComponentProps<typeof Asked>, 'name' | 'whole'> &
  Pick<ComponentProps<typeof Acts>, 'next' | 'reach' | 'openAll'> & {
    question: Question;
    headingId: string;
    at: string;
    /** The reading still has it. */
    readOnly: boolean;
    saved?: Draft;
    leave: () => void;
  }) {
  const [next] = line.next ?? [];
  return (
    <div data-part="ask-decision">
      <Asked name={name} whole={whole} text={question.text} until={question.deadline} headingId={headingId} at={at} />
      <StatusLabel as="p" role="status" tone="warning" className="mt-3 mb-0 text-sm/5">
        {readOnly
          ? 'Décision en lecture seule. Envoi suspendu.'
          : 'Cette question n’attend plus ta réponse : son agent l’a retirée, ou elle a été réglée ou regroupée ailleurs.'}
      </StatusLabel>
      {saved && (
        <section className="mt-4 grid gap-2">
          <h3 className="m-0 text-sm font-semibold text-foreground">Brouillon conservé</h3>
          <p className="m-0 text-sm/5">
            Tu pourras retrouver ces réponses si la même décision redevient modifiable.
          </p>
          {saved.detail.questions.map((q, i) => {
            const answer = display(q, saved.answers[i]);
            return (
              <div key={q.id}>
                <p className="m-0 text-sm/5">{q.text}</p>
                <p className="m-0 text-sm/5 whitespace-pre-wrap">
                  {answer ? <strong className="text-foreground">{answer}</strong> : 'Sans réponse'}
                </p>
              </div>
            );
          })}
        </section>
      )}
      <Acts {...line}>
        <Button variant="outline" onClick={leave}>
          {!next ? 'Fermer' : next.question ? 'Décision suivante' : 'Vérification suivante'}
        </Button>
      </Acts>
    </div>
  );
}
