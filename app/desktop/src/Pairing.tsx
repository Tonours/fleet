import { invoke } from '@tauri-apps/api/core';
import { useLayoutEffect, useRef, useState, type ReactNode, type Ref, type SyntheticEvent } from 'react';
import { Go } from '#components/request';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Button } from '#components/ui/button';
import { verbatim } from '#components/ui/input';
import { Textarea } from '#components/ui/textarea';
import { useBack } from './back';

/** What both screens show, to compare. */
interface Check {
  host: string;
  check: string;
}

const line = (what: string) => <code className="inline-block max-w-full text-foreground">{`fleet phone ${what}`}</code>;
const command = line('pair');
const anew = <>Lance à nouveau {command} pour en avoir un autre.</>;

/** What went wrong, and what to do about it. The computer refuses a pairing, a used code and one too old alike. */
const failures: Record<string, ReactNode> = {
  refused: <>Appairage refusé, ou code déjà utilisé ou trop ancien. {anew}</>,
  timeout: <>Ce code a expiré. {anew}</>,
  rejected: <>Ce code n’est pas valable. Vérifie qu’il vient de {command}.</>,
  offline: 'Ordinateur injoignable. Vérifie qu’il est allumé et que Tailscale est actif sur ce téléphone.',
  unavailable: 'Il faut une empreinte digitale enregistrée sur ce téléphone. Ajoutes-en une dans les réglages d’Android, puis recommence.',
  locked: 'Téléphone verrouillé. Déverrouille-le, puis recommence.',
};

/**
 * A page that a phone shows before its app: a few words, then what to press, under the thumb, or at the right of a phone
 * on its side. Another title is another element: it takes the focus, so it is said. Another `key` is another page: it
 * lets a press fall in its first moment, as that one was meant for the page before.
 */
export function PhonePage({ title, heading, acts, send, children }: {
  title: string;
  heading?: Ref<HTMLHeadingElement>;
  acts: ReactNode;
  /** Sends what is written there. */
  send?: () => void;
  children: ReactNode;
}) {
  const Sheet = send ? 'form' : 'div';
  return (
    <main data-part="phone-page">
      <Sheet
        onSubmit={(e: SyntheticEvent) => {
          e.preventDefault();
          send?.();
        }}
      >
        <div className="scroller">
          <h1 key={title} ref={heading} tabIndex={-1} className="outline-none">
            {title}
          </h1>
          {children}
        </div>
        <div>{acts}</div>
      </Sheet>
    </main>
  );
}

/** What came of the last try, or what is still to be done, with its sign. */
const Told = ({ at, tone, children }: { at?: Ref<HTMLParagraphElement>; tone?: 'warning'; children: ReactNode }) => (
  <p ref={at} className="flex gap-2.5 rounded-lg bg-secondary px-3 py-2.25 text-foreground">
    {tone && <StatusMark tone={tone} className="h-lh" />}
    <span className="min-w-0">{children}</span>
  </p>
);

/**
 * All that a phone shows until it is paired: a code to read, then a number to compare. `ask` reads its status again.
 * `left` is a computer that it forgot without erasing the keys that open it: they are there until the next one.
 */
export function Pairing({ left, paired, ask }: { left?: string; paired: (name: string) => void; ask: () => void }) {
  const [step, go] = useState<'start' | 'paste' | 'join' | Check>('start');
  const [said, say] = useState<{ tone?: 'warning'; text: ReactNode }>();
  const [text, write] = useState('');
  const [scans, scan] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  /** What a page is there to say: what went wrong, or the number. */
  const news = useRef<HTMLParagraphElement>(null);
  /** The code being tried. What comes of an older one says nothing any more. */
  const tried = useRef(0);
  const check = typeof step === 'object' ? step : undefined;
  const joins = step === 'join' || !!check;

  const seen = useRef(step);
  useLayoutEffect(() => {
    if (seen.current !== step) title.current?.focus({ preventScroll: true });
    seen.current = step;
  }, [step]);
  /** Under a large text it would stand below what shows. */
  useLayoutEffect(() => {
    news.current?.scrollIntoView({ block: 'nearest' });
  }, [step, said]);
  useBack(step !== 'start', () => (joins ? cancel() : leave()));

  function leave() {
    say(undefined);
    go('start');
  }
  function cancel() {
    tried.current++;
    void invoke('phone_pair_cancel').catch(() => {});
    say({ text: 'Appairage annulé. Il faudra un nouveau code.' });
    write('');
    go('start');
  }
  async function join(code: string) {
    const mine = ++tried.current;
    const from = step;
    say(undefined);
    go('join');
    try {
      const both = await invoke<Check>('phone_pair_start', { code });
      if (mine !== tried.current) return;
      go(both);
      /** The computer has the phone by then, even when the owner left in the meantime. */
      paired((await invoke<{ name: string }>('phone_pair_wait')).name);
    } catch (error) {
      if (mine !== tried.current) return;
      /** The phone is paired already, or the answer of the computer was unreadable: the status tells which. */
      if (error === 'invalid') ask();
      /** Another one takes its place. */
      if (error === 'refused' || error === 'timeout') write('');
      say({ tone: 'warning', text: failures[String(error)] ?? <>L’appairage a échoué. Pour recommencer, lance à nouveau {command}.</> });
      go(from);
    }
  }
  async function read() {
    scan(true);
    say(undefined);
    try {
      const code = await invoke<string | null>('phone_scan');
      if (code === null) say({ text: 'Scan annulé.' });
      else void join(code);
    } catch {
      say({ tone: 'warning', text: 'L’appareil photo ne s’est pas ouvert. Autorise-le pour Fleet dans les réglages d’Android, ou colle le texte du code.' });
    }
    scan(false);
  }

  const note = (
    <div role="status" className="empty:hidden">
      {said && (
        <Told at={news} tone={said.tone}>
          {said.text}
        </Told>
      )}
    </div>
  );
  const leaves = (
    <Button variant="outline" onClick={cancel}>
      Annuler
    </Button>
  );

  if (check)
    return (
      <PhonePage heading={title} title="Compare les deux nombres" acts={leaves}>
        <p className="text-foreground">
          Sur <strong>{check.host}</strong>, le terminal doit montrer le même nombre. Compare-les avant d’y répondre. S’ils sont différents, réponds non.
        </p>
        <p ref={news} data-part="check" className="rounded-lg bg-secondary py-5.5 text-center font-mono text-[2.5rem]/12 font-medium tracking-[0.06em] text-foreground beside:py-3">
          <span aria-hidden>{check.check.replace(/(?=...$)/, ' ')}</span>
          <span className="sr-only">{[...check.check].join(' ')}</span>
        </p>
        <StatusLabel as="p" role="status" tone="running">
          En attente de ta réponse dans le terminal…
        </StatusLabel>
      </PhonePage>
    );
  if (step === 'join')
    return (
      <PhonePage heading={title} title="Appairer ce téléphone" acts={leaves}>
        <StatusLabel as="p" role="status" tone="running">
          Connexion à l’ordinateur…
        </StatusLabel>
      </PhonePage>
    );
  if (step === 'paste')
    return (
      <PhonePage
        key="paste"
        heading={title}
        title="Coller le texte du code"
        send={() => void (text.trim() && join(text.trim()))}
        acts={
          <>
            <Go type="submit" able={!!text.trim()}>
              Continuer
            </Go>
            <Button variant="outline" onClick={leave}>
              Retour
            </Button>
          </>
        }
      >
        <label className="grid gap-2 text-foreground">
          <span>Le texte que {command} affiche sous le code</span>
          <Textarea {...verbatim} rows={4} className="font-mono" placeholder="fleet-phone:1:…" value={text} onChange={(e) => (say(undefined), write(e.currentTarget.value))} />
        </label>
        {note}
      </PhonePage>
    );
  return (
    <PhonePage
      key="start"
      heading={title}
      title="Appairer ce téléphone"
      acts={
        <>
          <Button variant="default" waiting={scans && 'Scan…'} onClick={() => void read()}>
            Scanner le code
          </Button>
          <Button variant="outline" onClick={() => (say(undefined), go('paste'))}>
            Coller le texte du code
          </Button>
        </>
      }
    >
      <p className="text-foreground">Sur l’ordinateur où tourne Fleet, lance cette commande dans un terminal, puis scanne le code qu’elle affiche.</p>
      <p className="rounded-lg bg-secondary px-3.5 py-2.25">{command}</p>
      <p>Le code sert une seule fois, et pendant deux minutes.</p>
      {left && (
        <div role="alert">
          <Told at={said ? undefined : news} tone="warning">
            {left} est oublié, mais ce téléphone n’a pas pu effacer ses clés. Pour qu’elles n’ouvrent plus rien, lance sur {left} {line('list')}, puis {line('revoke')} avec
            l’identifiant de ce téléphone.
          </Told>
        </div>
      )}
      {note}
    </PhonePage>
  );
}
