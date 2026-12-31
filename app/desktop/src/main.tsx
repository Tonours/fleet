import { createRoot } from 'react-dom/client';
import { Entry } from './Entry';
import { answerTheHand } from './press';
import './style.css';

/** What has arrived does not arrive again when its space is shown once more. */
document.addEventListener('animationend', ({ animationName, target }) => {
  if (animationName === 'appear') (target as Element).classList.remove('appear');
});

answerTheHand();
createRoot(document.getElementById('app')!).render(<Entry />);
