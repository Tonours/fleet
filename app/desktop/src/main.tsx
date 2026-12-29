import { createRoot } from 'react-dom/client';
import App from './App';
import './style.css';

/** What has arrived does not arrive again when its space is shown once more. */
document.addEventListener('animationend', ({ animationName, target }) => {
  if (animationName === 'appear') (target as Element).classList.remove('appear');
});

createRoot(document.getElementById('app')!).render(<App />);
