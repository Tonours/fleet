import { useEffect, useRef, useState } from 'react';
import { spoken, type Draft, type Receipt } from './decisions';
import type { Scope } from './desktop';
import { exchange } from './dialogue';
import { usePoll } from './pollClock';

/** A question that the owner answered since the window opened. */
export interface Given {
  /** The question, or its decision when an answer is found again without its words. */
  id: string;
  /** What was answered at once: several questions can be linked. */
  decision: string;
  /** When the daemon had the answer. */
  at: string;
  thread: string | null;
  asker: string | null;
  question: string | null;
  answer: string | null;
  /** What became of the answer, told once, after its last question. */
  receipt: Receipt | null;
}

const waits = ({ receipt }: Given) => !!receipt?.recipients.some(({ state }) => state === 'pending');

/**
 * What the owner answered since the window opened, and what became of it: an agent asleep gets its answer
 * later. A slow reading ends before the next one starts.
 */
export function useAnswers(scope: Scope) {
  const [given, setGiven] = useState<Given[]>([]);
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
  }
  return { given, add };
}
