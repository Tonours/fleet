import { invoke } from '@tauri-apps/api/core';
import { useLayoutEffect, useState } from 'react';
import { Button } from '#components/ui/button';
import App from './App';
import { listenToBack } from './back';
import { forgetInHand } from './kept';
import { listenToLeaving } from './leaving';
import { Pairing, PhonePage } from './Pairing';
import { keepFieldInView, pairWith, statusOf, type Status } from './phone';
import { listenToKeyboard } from './softKeyboard';

/** Asks once what Fleet runs on. A computer gets the app, and so does a phone once it is paired with one. */
export function Entry() {
  const [status, setStatus] = useState<Status>();
  const [asking, ask] = useState(true);
  const [failed, fail] = useState(false);
  /** The computer whose keys this phone could not erase. */
  const [left, leave] = useState<string>();

  function enter(next: Status) {
    if (next) {
      listenToBack();
      listenToLeaving();
      listenToKeyboard();
      window.addEventListener('input', keepFieldInView);
    }
    pairWith(next?.paired ? next.name : undefined);
    /** This early reading failed, or belongs to the computer that was forgotten. */
    if (next && !next.paired) delete window.firstRead;
    /** So do the works in hand. Again once the next one is there: this phone can have refused its storage until then. */
    if (next && (status || !next.paired)) forgetInHand();
    setStatus(next);
  }
  async function start() {
    ask(true);
    try {
      enter(statusOf(await invoke('phone_status')));
      fail(false);
    } catch {
      fail(true);
    }
    ask(false);
  }
  useLayoutEffect(() => void start(), []);

  if (failed)
    return (
      <PhonePage
        title="Fleet n’a pas démarré"
        acts={
          <Button variant="default" waiting={asking && 'Nouvel essai…'} onClick={() => void start()}>
            Réessayer
          </Button>
        }
      >
        <p className="text-foreground">L’application n’a pas pu lire ses réglages sur cet appareil. Si un nouvel essai n’y change rien, ferme-la puis rouvre-la.</p>
      </PhonePage>
    );
  if (status === undefined) return null;
  if (status?.paired === false) return <Pairing left={left} paired={(name) => enter({ paired: true, name })} ask={() => void start()} />;
  return (
    <App
      forgotten={(left) => {
        leave(left);
        enter({ paired: false });
      }}
    />
  );
}
