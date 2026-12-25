import { X } from 'lucide-react';
import { useLayoutEffect, type RefObject } from 'react';
import { Button } from '#components/ui/button';
import { inShort } from '../correction';
import { References } from '../WebLink';
import type { Proposal, Writing } from '../writing';

/**
 * Over a text that the app proposed, a row from one edge of its field to the other: what it is about. Put away, it
 * gives the field back to what waited under it.
 */
export function About({
  id,
  proposals,
  inert,
  disabled,
  putAway,
}: Pick<Writing, 'proposals'> & {
  id: string;
  inert?: boolean;
  disabled: boolean;
  putAway: () => void;
}) {
  const about = proposals.at(-1);
  if (!about) return null;
  return (
    <p
      id={id}
      inert={inert}
      data-part="about"
      className="-mx-1.75 -mt-1.75 mb-1 flex w-[calc(100%+0.875rem)] items-center justify-between gap-2 border-b border-border pr-1.75 pl-2.75 [[data-part=drop-overlay]+&]:mt-0"
    >
      <span className="min-w-0 py-1">
        <span className="block truncate">À propos de {about.label}</span>{' '}
        {about.note && <span className="block">{about.note}</span>}
      </span>
      <Button
        variant="ghost"
        size="icon"
        className="phone:size-11"
        aria-label={proposals.length > 1 ? 'Retirer' : 'Retirer, et reprendre ton brouillon'}
        title="Retirer"
        disabled={disabled}
        onClick={putAway}
      >
        <X aria-hidden className="size-4" />
      </Button>
    </p>
  );
}

/** Another text takes the field: the owner goes on at its end. */
export function useItsEnd(field: RefObject<HTMLTextAreaElement | null>, about: Proposal | undefined) {
  useLayoutEffect(() => {
    const el = field.current;
    if (!el?.matches(':focus')) return;
    el.setSelectionRange(el.value.length, el.value.length);
    el.scrollTop = el.scrollHeight;
  }, [field, about?.canonical]);
}

/** The first words of a reference are for who gets the message: what the owner reads comes after them. */
const subjectOf = (reference: string) =>
  reference.replace(/^(?:question|check):\S+ /, '').replace(/^(?:pr|review):/, 'la PR ');

/** The same over a message that has left. */
export const Sent = ({ reference }: { reference: string }) => (
  <p data-part="about" className="m-0 mb-1 text-muted-foreground">
    À propos de <References text={inShort(subjectOf(reference))} />
  </p>
);
