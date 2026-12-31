import { createRoot } from 'react-dom/client';
import { Entry } from './Entry';
import { answerTheHand } from './press';
import { holdField } from './steady';
import './style.css';

/** What has arrived does not arrive again when its space is shown once more. */
document.addEventListener('animationend', ({ animationName, target }) => {
  if (animationName === 'appear') (target as Element).classList.remove('appear');
});

answerTheHand();
holdField();
createRoot(document.getElementById('app')!).render(<Entry />);
