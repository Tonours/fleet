import { useEffect, useRef, useState } from 'react';
import { moment } from './answers';
import { spoken, type Draft, type Receipt } from './decisions';
import type { Scope } from './desktop';
import { exchange, type Answered } from './dialogue';
import { usePoll } from './pollClock';

/** A question that the owner answered since the window opened. */
export interface Given {
  /** The question, or its decision when an answer is found again without its words. */
  id: string;
  /** What was answered at once: several questions can be linked. */
  decision: string;
  /** When the daemon had the answer, by its own clock: its copy has the same time, so the same page. */
  at: string;
  thread: string | null;
  asker: string | null;
  question: string | null;
  answer: string | null;
  /** What became of the answer, told once, after its last question. */
  receipt: Receipt | null;
}

/** A window that shows reads the conversation every five seconds. Hidden, it reads nothing. */
const recent = 10_000;

const waits = ({ receipt }: Given) => !!receipt?.recipients.some(({ state }) => state === 'pending');

/** When the answers given at once were given. None come before all others. */
const when = ([one]: readonly { at: string }[]) => (one ? moment(one) : 0);

/**
 * What the owner answered since the window opened, and what became of it: an agent asleep gets its answer
 * later. A slow reading ends before the next one starts. `answered` is what they answered last, at once, here or
 * in a terminal: undefined while the conversation that tells it is being read.
 */
export function useAnswers(scope: Scope) {
  const [given, setGiven] = useState<Given[]>([]);
  /** The last ones that the daemon tells, given at once. */
  const [past, setPast] = useState<readonly Answered[]>([]);
  /** False from the start of a visit, or from an answer found again, until something says who got the last one. */
  const [known, know] = useState(false);
  const readAt = useRef(0);
  const pending = given.filter(waits);
  const reading = useRef(false);
  const poll = usePoll(pending.length > 0);
  useEffect(() => {
    const { decisions, feed } = scope.board.desktop;
    if (!pending.length || scope.disabled || !decisions || reading.current) return;
    const { epoch } = feed.cursor;
    reading.current = true;
    void Promise.allSettled(
      pending.map(async ({ receipt }) => {
        const { operation } = receipt!;
        const now = await exchange(scope, 'decision', { epoch, operation });
        if (now.state !== 'committed' && now.state !== 'absent') return;
        /** A daemon that lost the receipt cannot say who gets the answer: it was recorded, and nothing more is known. */
        const next = now.state === 'committed' ? now : { ...receipt!, recipients: [] };
        setGiven((all) => all.map((one) => (one.receipt?.operation === operation ? { ...one, receipt: next } : one)));
      }),
    ).then(() => {
      reading.current = false;
    });
  }, [poll, scope.disabled]);

  /** Without a draft, an answer sent before this window opened: only what became of it is known. */
  function add(receipt: Receipt, draft?: Draft) {
    const { id: decision, committed: at } = receipt;
    const told = { decision, at, receipt: null };
    const questions = draft?.detail.questions.map((q, i) => ({
      ...told,
      id: q.id,
      thread: q.thread,
      asker: q.asker,
      question: q.text,
      answer: spoken(q, draft.answers[i]),
    })) ?? [{ ...told, id: decision, thread: null, asker: null, question: null, answer: null }];
    setGiven((all) => [...all, ...questions.map((one, i) => (i === questions.length - 1 ? { ...one, receipt } : one))]);
    know(!!draft);
  }
  /** Each page read tells its answers. Only a newer one counts: an older page, or a failure, takes nothing back. */
  function learn(answers: readonly Answered[] = []) {
    const last = answers.filter(({ at }) => at === answers.at(-1)?.at);
    setPast((was) => (when(last) > when(was) ? last : was));
    know(true);
    readAt.current = Date.now();
  }
  /** The owner is back. What they answered in a terminal while the window was hidden comes with the next reading. */
  function back() {
    know(Date.now() - readAt.current < recent);
  }
  /** An answer found again without its words does not say who got it: the copy of the daemon does. */
  const mine = given.filter(({ decision, question }) => decision === given.at(-1)?.decision && question !== null);
  const answered = when(past) > when(mine) ? past : mine;
  const reads = scope.board.desktop.dialogue && !scope.disabled;
  return { given, add, learn, back, answered: reads && !known ? undefined : answered };
}
