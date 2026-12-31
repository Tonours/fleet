import { invoke } from '@tauri-apps/api/core';
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { verbatim } from '#components/ui/input';
import { Textarea } from '#components/ui/textarea';
import { useBack } from './back';

/** What both screens show, to compare. */
interface Check {
  host: string;
  check: string;
}

const command = <code className="text-foreground">fleet phone pair</code>;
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

/** All that a phone shows until it is paired: a code to read, then a number to compare. `ask` reads its status again. */
export function Pairing({ paired, ask }: { paired: (name: string) => void; ask: () => void }) {
  const [step, go] = useState<'start' | 'paste' | 'join' | Check>('start');
  const [said, say] = useState<{ tone?: 'warning'; text: ReactNode }>();
  const [text, write] = useState('');
  const [scans, scan] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  /** The code being tried. What comes of an older one says nothing any more. */
  const tried = useRef(0);
  const check = typeof step === 'object' ? step : undefined;
  const joins = step === 'join' || !!check;

  const seen = useRef(step);
  useLayoutEffect(() => {
    if (seen.current !== step) title.current?.focus();
    seen.current = step;
  }, [step]);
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

  const heading = (words: string) => (
    <h1 ref={title} tabIndex={-1} className="mt-0 outline-none">
      {words}
    </h1>
  );
  const note = (
    <div role="status" className="mt-4 empty:hidden">
      {said && (
        <StatusLabel as="p" tone={said.tone} className="m-0">
          {said.text}
        </StatusLabel>
      )}
    </div>
  );

  return (
    <main className="column scroller min-h-0 flex-1 py-6">
      <div className="max-w-(--measure)">
        {check ? (
          <>
            {heading('Compare les deux nombres')}
            <p>
              Sur <strong className="text-foreground">{check.host}</strong>, le terminal doit montrer le même nombre. Compare-les avant d’y répondre. S’ils
              sont différents, réponds non.
            </p>
            <p data-part="check" className="my-6 rounded-md bg-secondary py-6 text-center font-mono text-[2.5rem]/12 font-semibold tracking-wider text-foreground">
              <span aria-hidden>{check.check.replace(/(?=...$)/, ' ')}</span>
              <span className="sr-only">{[...check.check].join(' ')}</span>
            </p>
            <p role="status">En attente de ta réponse dans le terminal…</p>
          </>
        ) : step === 'join' ? (
          <>
            {heading('Appairer ce téléphone')}
            <p role="status">Connexion à l’ordinateur…</p>
          </>
        ) : step === 'paste' ? (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void join(text.trim());
            }}
          >
            {heading('Coller le texte du code')}
            <label className="grid gap-1">
              <span>Le texte que {command} affiche sous le code</span>
              <Textarea {...verbatim} rows={5} placeholder="fleet-phone:1:…" value={text} onChange={(e) => write(e.currentTarget.value)} />
            </label>
            {note}
            <div className="mt-4 flex flex-wrap gap-2">
              <Button type="submit" variant="default" disabled={!text.trim()}>
                Continuer
              </Button>
              <Button variant="outline" onClick={leave}>
                Retour
              </Button>
            </div>
          </form>
        ) : (
          <>
            {heading('Appairer ce téléphone')}
            <p>Sur l’ordinateur où tourne Fleet, lance cette commande dans un terminal, puis scanne le code qu’elle affiche.</p>
            <p className="my-4 rounded-md bg-secondary px-3 py-2 text-foreground">{command}</p>
            <p>Le code sert une seule fois, et pendant deux minutes.</p>
            {note}
            <div className="mt-4 flex flex-wrap gap-2">
              <Button variant="default" waiting={scans && 'Scan…'} onClick={() => void read()}>
                Scanner le code
              </Button>
              <Button variant="outline" onClick={() => (say(undefined), go('paste'))}>
                Coller le texte du code
              </Button>
            </div>
          </>
        )}
        {joins && (
          <Button variant="outline" className="mt-4" onClick={cancel}>
            Annuler
          </Button>
        )}
      </div>
    </main>
  );
}
