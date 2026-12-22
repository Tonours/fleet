// Runs before the interface loads, so the daemon answers while its code is still being read.
if (!document.hidden && window.__TAURI_INTERNALS__) {
  const reading = window.__TAURI_INTERNALS__.invoke('snapshot', { target: 'local' });
  // `useSnapshot` reports the failure. Until then it is not an unhandled one.
  reading.catch(() => {});
  window.firstRead = reading;
}
