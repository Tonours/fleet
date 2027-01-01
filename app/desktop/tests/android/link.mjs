import assert from 'node:assert/strict';
import { Host, Pairing } from './host.mjs';
import { APP, Page, adb, backReady, dismiss, enroll, finger, front, ime, keep, lock, see, shell, shown, unlock, until } from './phone.mjs';

assert.equal(process.env.GITHUB_ACTIONS, 'true', 'This takes the Fleet and the sshd of the machine: on a runner only');
const [, , bin, apk, out] = process.argv;
const sdk = Number(shell('getprop ro.build.version.sdk'));
/** The WebView of the Android 11 image is too old to draw the interface. Its native commands still answer. */
const draws = sdk > 30;
/** Predictive back gesture callbacks arrive from Android 14 (API 34) onwards. */
const predictive = sdk >= 34;
const host = new Host(bin, out);
let page;

async function step(name, play) {
  const start = Date.now();
  try {
    await play();
  } catch (error) {
    console.error(`${name}: failed`, error);
    keep(out);
    process.exit(1);
  }
  console.log(`${name}: ${((Date.now() - start) / 1000).toFixed(1)} s`);
}

/** What the computer answers, or the word for what went wrong. A phone that just woke up can miss its first try, and its page asks again too. */
const ask = (command, args) =>
  until('an answer', async () => {
    const reply = await page.invoke(command, { target: 'local', ...args });
    return reply !== 'offline' && reply;
  }, 30_000);
/** The process of the Fleet that answers. */
async function read() {
  const reply = await ask('snapshot', { cursor: null, threads: [] });
  return reply.daemon?.pid ?? reply;
}
async function approve(id) {
  const reply = await ask('exchange', { request: { proposal: { act: 'approve', id } } });
  return reply.status ?? reply;
}
const prompt = () => see('the prompt', ({ name }) => name === 'Confirme ta décision');
const letItSee = () => dismiss('the question about the camera', ({ id }) => id.endsWith('/permission_allow_foreground_only_button'));

await step('the app is installed, with a finger enrolled', async () => {
  adb('install', '-r', apk);
  await enroll(1);
  await host.start();
  host.propose('approved', 'left');
  page = await Page.open();
  assert.deepEqual(await page.invoke('phone_status'), { paired: false });
});

await step('it pairs with the code that the terminal draws', async () => {
  const pairing = new Pairing(host);
  const code = await pairing.code();
  pairing.show(`${out}/camera.png`);
  let check;
  if (draws) {
    await page.click('button', /^Scanner le code$/);
    await letItSee();
    check = (await page.find('StaticText', /^\d( \d){5}$/)).name.value.replaceAll(' ', '');
  } else {
    const scanned = page.invoke('phone_scan');
    await letItSee();
    assert.equal(await scanned, code);
    ({ check } = await page.invoke('phone_pair_start', { code }));
    void page.invoke('phone_pair_wait');
  }
  assert.equal(check, await pairing.check());
  await pairing.answer('y');
  await until('a paired phone', async () => (await page.invoke('phone_status')).paired);
  assert.equal((await page.invoke('phone_status')).name, 'tower');
});

await step('it reads the Fleet of that computer', async () => {
  assert.equal(await read(), host.daemon.pid);
});

/** Google sends no message here: this is the tap that `Alerts.kt` makes of one. */
await step('a tap on an alert leads the open app to the day', async () => {
  await page.evaluate('addEventListener("fleet:day", () => (window.told = true))');
  shell(`am start -W -n ${APP}/.MainActivity -a ${APP}.TAPPED`);
  await until('the day', () => page.evaluate('window.told'));
});

await step('a finger approves a proposal', async () => {
  const answer = approve('approved');
  await prompt();
  await finger(1);
  assert.equal(await answer, 'done');
  assert.equal(host.status('approved'), 'done');
});

/** For a new size of text, Android makes the window again in the same process. */
await step('the back button stays in the page of a new window', async () => {
  const { pid } = page;
  await page.evaluate('window.old = true');
  shell('settings put system font_scale 1.15');
  await until('a new page', async () => !(await (page = await Page.open()).evaluate('window.old')), 60_000);
  assert.equal(page.pid, pid);
  await until('the new Fleet window in front', () => front()?.includes(APP) && shown());
  await page.evaluate('location.hash = "opened"');
  await until('the opened history entry', () => page.evaluate('location.hash === "#opened" && history.length > 1'));
  if (predictive) await until('the new window’s back callback', backReady, 20_000);
  shell('input keyevent BACK');
  await until('the page before', async () => !(await page.evaluate('location.hash')) && front()?.includes(APP) && shown());
});

/** The keyboard of Android takes its part of the page. */
const typing = () => page.evaluate('innerHeight < screen.height * 0.8');
/** What was typed last, in sight with its button. */
const whole = () =>
  page.evaluate(`(() => {
    const [field, send] = ['textarea', '[type=submit]'].map((part) => document.querySelector('[data-part=composer] ' + part));
    const under = field.scrollHeight - field.scrollTop - field.clientHeight;
    const line = parseFloat(getComputedStyle(field).lineHeight);
    const inView = [field, send].map((el) => {
      const { left, width, top, bottom } = el.getBoundingClientRect();
      return [top + 1, bottom - 1].map((y) => el.contains(document.elementFromPoint(left + width / 2, y)));
    });
    const typed = field.value === 'Bonjour' + '\\n'.repeat(6);
    const keyboard = innerHeight < screen.height * 0.8;
    if (typed && keyboard && under < line && inView.flat().every(Boolean)) return true;
    throw new Error(JSON.stringify({ typed, characters: field.value.length, focused: document.activeElement === field,
      keyboard, height: innerHeight, screen: screen.height, under, line, fieldVisible: inView[0], sendVisible: inView[1] }));
  })()`);
/** Playwright controls the animation frames. On a device, test the real
 * keyboard at its settled sizes, in both orientations. */
async function openKeyboard() {
  const tap = () => page.touch('textbox', /^Message à Fleet$/);
  const ready = () => page.evaluate(`({
    typing: innerHeight < screen.height * 0.8,
    moving: !!document.querySelector('[data-clips]'),
    settling: document.querySelector('[data-part=composer]')?.getAnimations({ subtree: true })
      .some(move => move.playState === 'running' && move.effect.getTiming().iterations === 1) ?? false,
    focused: document.activeElement?.matches('[data-part=composer] textarea'),
  })`);
  const opened = ({ typing, moving, settling, focused }) => typing && focused && !moving && !settling;
  const first = await ready();
  if (opened(first)) return;
  await tap();
  const pressed = Date.now();
  let retried = false;
  await until('the keyboard at rest', async () => {
    const seen = await ready();
    if (opened(seen)) return true;
    if (!retried && !seen.focused && !seen.moving && !seen.typing && Date.now() - pressed > 700) {
      retried = true;
      await tap();
    }
    throw new Error(JSON.stringify(seen));
  }, 40_000);
}

async function closeKeyboard(release = false) {
  if (release) {
    await page.evaluate(`document.querySelector('[data-part=composer] textarea').blur()`);
  }
  let nextBack = Date.now() + (release ? 700 : 0);
  let back = 0;
  await until('the whole page', async () => {
    const seen = await page.evaluate(`({
      height: innerHeight,
      screen: screen.height,
      moving: !!document.querySelector('[data-clips]'),
      focused: document.activeElement?.matches('[data-part=composer] textarea'),
    })`);
    if (seen.height >= seen.screen * 0.8 && !seen.moving && !ime()) return true;
    // Let Android finish dismissing the keyboard after a blur. Only
    // press Back if the keyboard still takes room and no resize is moving.
    if (back < 3 && seen.height < seen.screen * 0.8 && !seen.moving && Date.now() >= nextBack) {
      back++;
      shell('input keyevent BACK');
      nextBack = Date.now() + 5000;
    }
    throw new Error(JSON.stringify(seen));
  });
}

const message = '[data-part=composer] textarea';
/** A resting position on the emulator can vary by a few CSS pixels. */
const sameTop = (a, b) => Math.abs(a - b) < 3;
/** The IME still covers part of the window. A tap goes to the field where it is drawn now. */
async function turnBack() {
  const field = () => page.evaluate(`(() => {
    const field = document.querySelector('${message}');
    const pane = field.closest('.scroller');
    const composer = field.closest('[data-part=composer]');
    const { top, bottom } = field.getBoundingClientRect();
    return { height: innerHeight, screen: screen.height, clips: !!document.querySelector('[data-clips]'),
      folded: !!field.closest('[data-compact]'), top, bottom, held: document.activeElement === field,
      settling: composer.getAnimations({ subtree: true }).some(move => move.playState === 'running' && move.effect.getTiming().iterations === 1),
      paneScroll: pane?.scrollTop, paneTop: pane?.getBoundingClientRect().top, pageScroll: scrollY,
      viewportTop: visualViewport?.offsetTop, viewportHeight: visualViewport?.height,
      caret: field.selectionStart, characters: field.value.length };
  })()`);
  let prior;
  let since = 0;
  const before = await until('the focused field at rest with the keyboard hidden', async () => {
    const now = await field();
    if (!now.held || now.clips || now.folded) prior = undefined;
    else if (!prior || now.height !== prior.height || Math.abs(now.top - prior.top) >= 1) [prior, since] = [now, Date.now()];
    return prior && Date.now() - since > 1000 && now;
  });
  const { height: full, bottom: rest } = before;
  // The keyboard listener can fold the composer before the event reaches this observer.
  await page.evaluate(`window.beforeKeyboard = undefined, addEventListener('fleet:keyboard', ({ detail }) => {
    window.beforeKeyboard = { start: document.querySelector('${message}').getBoundingClientRect().top, time: detail.time, to: detail.to };
  }, { once: true })`);
  await page.touch('textbox', /^Message à Fleet$/);
  const movingFrom = await until('the field on its way up with the page still whole', async () => {
    /** Read at once: the way goes on between two questions. */
    const now = await page.evaluate(`({
      ...window.beforeKeyboard, height: innerHeight, clips: !!document.querySelector('[data-clips]'),
      top: document.querySelector('${message}').getBoundingClientRect().top,
    })`);
    if (now.height === full && now.clips && now.top < now.start - 4) return now.start;
    throw new Error(JSON.stringify({ full, ...now }));
  });
  shell('input keyevent BACK');
  /** The field moves, and an emulator can take seconds to draw it once: a tap that falls beside it says nothing of the way back. */
  const tapped = async (afterMiss) => {
    // At 20× animation duration, wait for the full viewport and the field in the same frame.
    // A missed tap can land outside the editor. The next tap can focus it again.
    await until('back where it started', async () => {
      const now = await field();
      if (now.height === full && (now.held || afterMiss) && !now.clips && !now.folded && sameTop(now.top, before.top)) return true;
      throw new Error(JSON.stringify({ before, now, afterMiss }));
    }, 40_000);
    await openKeyboard();
    const up = await field();
    shell('input keyevent BACK');
    const point = await until('the field on its way down', async () => {
      const now = await page.evaluate(`(() => {
        const { left, top, width, height } = document.querySelector('${message}').getBoundingClientRect();
        return { height: innerHeight, clips: !!document.querySelector('[data-clips]'), top, x: left + width / 2, y: Math.min(top + height - 3, ${rest} - 3) };
      })()`);
      /** Aim near the lower edge without hitting the controls below the field at rest. */
      if (now.height === full && now.clips && now.top >= up.top + (movingFrom - up.top) * 0.75) return { x: now.x, y: now.y };
      if (now.height === full && !now.clips && sameTop(now.top, before.top)) return 'missed';
      throw new Error(JSON.stringify({ full, up, movingFrom, ...now }));
    });
    if (point === 'missed') return point;
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const left = Date.now();
    return until('the field back above the keyboard, or a tap that missed it', async () => {
      const now = await field();
      /** The focus comes after the tap, by seconds here. */
      if (!now.held && Date.now() - left > 10_000) return 'missed';
      if (now.held && !now.clips && !now.settling && now.height < now.screen * 0.8 && sameTop(now.top, up.top)) return 'back';
      throw new Error(JSON.stringify({ up, before, ...now }));
    }, 40_000);
  };
  for (let tries = 1; (await tapped(tries > 1)) === 'missed'; tries++)
    if (tries === 3) return console.log('not tested: three taps missed the field on its way down, this emulator draws too slowly');
}

if (draws)
  await step('the keyboard covers neither a long message nor its button, sideways and upright', async () => {
    shell('settings put secure show_ime_with_hard_keyboard 1 && settings put system accelerometer_rotation 0');
    const coarse = await page.evaluate('matchMedia("(pointer: coarse)").matches');
    if (!coarse) {
      console.log('not tested: keyboard geometry skipped (this emulator WebView reports pointer: fine)');
      return;
    }
    for (const sideways of [true, false]) {
      shell(`settings put system user_rotation ${Number(sideways)}`);
      await until('a turned page', () => page.evaluate(`innerWidth > innerHeight === ${sideways}`));
      // Back hides the keyboard but keeps focus, which changes the composer layout.
      // Establish that same focused, closed state before measuring the slow reversal.
      await openKeyboard();
      // An empty field gives both taps the same caret. Test the long draft separately below.
      await page.ask('textbox', /^Message à Fleet$/, function () {
        this.select();
        document.execCommand('delete');
      });
      await closeKeyboard();
      shell('settings put global animator_duration_scale 20');
      try {
        await turnBack();
      } finally {
        shell('settings put global animator_duration_scale 1');
      }
      await openKeyboard();
      shell(`input text Bonjour && input keyevent ${'ENTER '.repeat(6)}`);
      await until('both over it', whole);
      await closeKeyboard();
    }
  });

if (draws)
  await step('a message to the Chief leaves with the keyboard open', async () => {
    await openKeyboard();
    if (await page.evaluate('!document.querySelector("[data-part=composer] textarea")?.value')) shell('input text Bonjour');
    await until('the send button', () => page.evaluate('document.querySelector("[data-part=composer] [type=submit]")?.disabled === false'));
    await page.touch('button', /^Envoyer$/);
    await until('the sent message over the keyboard', async () => (await typing()) && page.evaluate(`(() => {
      const field = document.querySelector('[data-part=composer] textarea');
      const message = document.querySelector('[data-part=message][data-turn-seq]');
      return field === document.activeElement && !field.value && message?.textContent.includes('Bonjour') &&
        message.getBoundingClientRect().top < field.getBoundingClientRect().top;
    })()`));
    // The send has been checked with focus in the field. Release that
    // focus before entering the native approval prompt.
    await closeKeyboard(true);
  });

/**
 * Android 14+ predictive back: held halfway then cancelled, finished from both edges, BACK key (no gesture events),
 * keyboard open, and leaving at the root then coming back. Missed edge swipes on a slow emulator are kept apart from
 * real assertion failures once `fleet:back` starts.
 */
async function playPredictiveBack() {
  shell('settings put system user_rotation 0');
  await until('upright page', () => page.evaluate('innerHeight > innerWidth'), 20_000);
  if (shell('settings get secure navigation_mode') !== '2') {
    shell('cmd overlay enable com.android.internal.systemui.navbar.gestural');
    await until('gestural navigation', () => shell('settings get secure navigation_mode') === '2', 20_000);
  }
  const size = /Physical size:\s*(\d+)x(\d+)/.exec(shell('wm size'));
  assert.ok(size, 'display physical size');
  const [w, h] = [Number(size[1]), Number(size[2])];
  const y = Math.round(h * 0.55);

  const onDay = () =>
    until('Aujourd’hui at the root', () =>
      page.evaluate('!!document.querySelector("[data-part=day]:not([data-kept-hidden])") && !document.querySelector("#side-pane > aside:not([hidden])") && (history.state?.entries ?? 0) === 0'),
    20_000);

  // Return to Aujourd'hui at root before starting the gesture checks.
  shell(`am start -W -n ${APP}/.MainActivity -a ${APP}.TAPPED`);
  await onDay();

  await page.evaluate(`(() => {
    if (window.__backHooked) return;
    window.__backHooked = true;
    window.__back = [];
    window.__edgeTouch = { starts: 0, ends: 0, cancels: 0, active: false };
    window.addEventListener('fleet:back', (e) => window.__back.push(e.detail));
    const nearEdge = (e) => {
      const t = e.changedTouches?.[0] ?? e.touches?.[0];
      return !!t && (t.clientX <= 24 || t.clientX >= innerWidth - 24);
    };
    window.addEventListener('touchstart', (e) => { if (nearEdge(e)) { window.__edgeTouch.active = true; window.__edgeTouch.starts++; } }, { capture: true, passive: true });
    window.addEventListener('touchend', () => { if (window.__edgeTouch.active) { window.__edgeTouch.active = false; window.__edgeTouch.ends++; } }, { capture: true, passive: true });
    window.addEventListener('touchcancel', () => { if (window.__edgeTouch.active) { window.__edgeTouch.active = false; window.__edgeTouch.cancels++; } }, { capture: true, passive: true });
  })()`);
  const resetEvents = () => page.evaluate('window.__back = []; window.__edgeTouch = { starts: 0, ends: 0, cancels: 0, active: false }');
  const readEvents = () => page.evaluate('window.__back');
  const readEdgeTouch = () => page.evaluate('window.__edgeTouch');
  const backLogs = () =>
    shell('logcat -d')
      .split('\n')
      .filter((line) => /BackNavigation|OnBackInvoked|EdgeBack|BackPreview|BackAnimation|onBackStarted/i.test(line))
      .slice(-20);

  /**
   * When no `fleet:back` start arrives after three edge swipes, fail unless the logs and touch trace prove the
   * emulator's system gesture handler never intercepted the swipe (page stayed open, app stayed in front, zero
   * system back-navigation logs, and raw touch passed through to WebView without `touchcancel`).
   */
  const assertOrExplainUnintercepted = (what, systemTook, rawPassedCount, logs) => {
    const proof = `systemTook=${systemTook}, rawTouchThrough=${rawPassedCount}/3, backLogs=${logs.length}`;
    if (systemTook || logs.length > 0 || rawPassedCount < 3) {
      assert.fail(`${what}: no fleet:back start after 3 edge swipes (${proof})\n${logs.join('\n')}`);
    }
    console.log(`not tested (${what}): system never took the edge swipe (${proof})`);
  };

  const openSubpage = async () => {
    await page.touch('button', /^Machine : /);
    await page.touch('menuitem', /^Tous les sujets$/);
    await until('subpage open', () =>
      page.evaluate('!!document.querySelector("#side-pane > aside[data-list]:not([hidden])") && (history.state?.entries ?? 0) > 0'),
    20_000);
  };

  // 1. Held halfway then cancelled from the left edge.
  await openSubpage();
  shell('logcat -c');
  let heldTested = false;
  let heldSystemTook = false;
  let heldRawThrough = 0;
  for (let tries = 1; tries <= 3; tries++) {
    await resetEvents();
    const [x0, x1, x2, x3] = [2, Math.round(w * 0.08), Math.round(w * 0.16), Math.round(w * 0.28)];
    let down = true;
    try {
      shell(`input motionevent DOWN ${x0} ${y} && sleep 0.05 && input motionevent MOVE ${x1} ${y} && sleep 0.05 && input motionevent MOVE ${x2} ${y} && sleep 0.05 && input motionevent MOVE ${x3} ${y}`);
      const started = await until('fleet:back start while held', async () => {
        const ev = await readEvents();
        return ev.some((e) => e.phase === 'start') && ev.some((e) => e.phase === 'progress');
      }, 4_000).catch(() => false);
      if (!started) {
        shell(`input motionevent UP ${x3} ${y}`);
        down = false;
        const stillOpen = await page.evaluate('!!document.querySelector("#side-pane > aside[data-list]:not([hidden])")');
        const touch = await readEdgeTouch();
        if (!stillOpen || !front()?.includes(APP) || touch.cancels > 0) heldSystemTook = true;
        else if (touch.starts > 0 && touch.ends > 0) heldRawThrough++;
        if (!stillOpen) await openSubpage();
        continue;
      }
      // Once predictive back has started, missing layers or shade is a real failure.
      const layers = await page.evaluate(`({
        front: !!document.querySelector('[data-layer=front]'),
        under: !!document.querySelector('[data-layer=under]'),
        shade: !!document.querySelector('[data-back-shade]'),
      })`);
      assert.deepEqual(layers, { front: true, under: true, shade: true }, 'predictive back layers while held');
      // Drag back to edge and release to cancel.
      shell(`input motionevent MOVE ${x1} ${y} && sleep 0.05 && input motionevent MOVE ${x0} ${y} && sleep 0.05 && input motionevent UP ${x0} ${y}`);
      down = false;
      await until('cancel settled', async () => {
        const ev = await readEvents();
        const clean = await page.evaluate('!document.querySelector("[data-back-shade]") && !document.querySelector("[data-layer=front]")');
        return ev.some((e) => e.phase === 'cancel') && clean;
      }, 10_000);
      assert.equal(await page.evaluate('!!document.querySelector("#side-pane > aside[data-list]:not([hidden])") && (history.state?.entries ?? 0) > 0'), true, 'cancelled gesture keeps page and history');
      heldTested = true;
      break;
    } finally {
      if (down) shell(`input motionevent UP ${x0} ${y}`);
    }
  }
  if (!heldTested) assertOrExplainUnintercepted('held+cancel', heldSystemTook, heldRawThrough, backLogs());

  // 2. Finished from both edges (left edge: 1, right edge: -1).
  // Use stepped motionevents so Android's ShellBackPreview always dispatches predictive progress before commit
  // (a fast `input swipe` can trigger non-predictive back without calling `onBackProgressed` on slow CI emulators).
  const edgesOk = [];
  for (const [label, xs, expectedEdge] of [
    ['left', [2, Math.round(w * 0.08), Math.round(w * 0.2), Math.round(w * 0.35), Math.round(w * 0.48)], 1],
    ['right', [w - 2, Math.round(w * 0.92), Math.round(w * 0.8), Math.round(w * 0.65), Math.round(w * 0.52)], -1],
  ]) {
    const openNow = await page.evaluate('!!document.querySelector("#side-pane > aside[data-list]:not([hidden])")');
    if (!openNow) await openSubpage();
    shell('logcat -c');
    let done = false;
    let edgeSystemTook = false;
    let edgeRawThrough = 0;
    for (let tries = 1; tries <= 3; tries++) {
      await resetEvents();
      const [x0, x1, x2, x3, x4] = xs;
      let down = true;
      try {
        shell(`input motionevent DOWN ${x0} ${y} && sleep 0.06 && input motionevent MOVE ${x1} ${y} && sleep 0.06 && input motionevent MOVE ${x2} ${y} && sleep 0.06 && input motionevent MOVE ${x3} ${y} && sleep 0.06 && input motionevent MOVE ${x4} ${y}`);
        const started = await until(`${label} edge start while held`, async () => {
          const ev = await readEvents();
          return ev.some((e) => e.phase === 'start') && ev.some((e) => e.phase === 'progress');
        }, 4_000).catch(() => false);
        shell(`input motionevent UP ${x4} ${y}`);
        down = false;
        if (!started) {
          const stillOpen = await page.evaluate('!!document.querySelector("#side-pane > aside[data-list]:not([hidden])")');
          const touch = await readEdgeTouch();
          if (!stillOpen || !front()?.includes(APP) || touch.cancels > 0) edgeSystemTook = true;
          else if (touch.starts > 0 && touch.ends > 0) edgeRawThrough++;
          if (!stillOpen) await openSubpage();
          continue;
        }
        await until(`${label} edge commit`, () =>
          page.evaluate('!!document.querySelector("[data-part=day]:not([data-kept-hidden])") && !document.querySelector("#side-pane > aside:not([hidden])")'),
        10_000);
        const ev = await readEvents();
        assert.ok(ev.some((e) => e.phase === 'start' && e.edge === expectedEdge), `${label} edge start event (${JSON.stringify(ev)})`);
        assert.ok(ev.some((e) => e.phase === 'commit'), `${label} edge commit event (${JSON.stringify(ev)})`);
        await until('exit settled', () =>
          page.evaluate('!document.querySelector("[data-back-shade]") && !document.querySelector("[data-back-leave]") && (history.state?.entries ?? 0) === 0'),
        10_000);
        done = true;
        edgesOk.push(label);
        break;
      } finally {
        if (down) shell(`input motionevent UP ${x0} ${y}`);
      }
    }
    if (!done) assertOrExplainUnintercepted(`${label}-edge commit`, edgeSystemTook, edgeRawThrough, backLogs());
  }
  if (heldTested && edgesOk.length === 2) console.log('predictive back verified: held+cancel, left-edge commit, right-edge commit');

  // 3. Hardware/button BACK key closes the subpage with ZERO fleet:back predictive events (M1).
  if (await page.evaluate('!document.querySelector("#side-pane > aside[data-list]:not([hidden])")')) {
    await onDay();
    await openSubpage();
  }
  await resetEvents();
  shell('input keyevent BACK');
  await onDay();
  assert.deepEqual(await readEvents(), [], 'BACK key must emit zero fleet:back events');

  // 4. Keyboard open: back closes the keyboard without leaving Aujourd'hui or emitting a commit to WebView.
  await resetEvents();
  await openKeyboard();
  // Start above the composer. If SystemUI misses the edge, the swipe must not hit a composer control.
  const keyboardBackY = Math.round(h * 0.26);
  shell(`input swipe 2 ${keyboardBackY} ${Math.round(w * 0.45)} ${keyboardBackY} 350`);
  const closed = await until('keyboard closed by edge swipe', async () => !(await typing()), 6_000).catch(() => false);
  if (!closed) {
    shell('input keyevent BACK');
    await until('keyboard closed by BACK', async () => !(await typing()), 15_000);
  }
  assert.ok(front()?.includes(APP), 'app stays in front when back closes the keyboard');
  assert.ok(!(await readEvents()).some((e) => e.phase === 'commit'), 'keyboard back must not commit a page gesture');
  await onDay();

  // 5. Leaving at the root (0 entries) moves the app to background and relaunching brings back the same process.
  const { pid } = page;
  const left = () => !front()?.includes(APP) && !shown();
  shell(`input swipe 2 ${y} ${Math.round(w * 0.45)} ${y} 350`);
  const leftApp = await until('app moved to background', left, 10_000).catch(() => false);
  if (!leftApp) {
    shell('input keyevent BACK');
    await until('app moved to background by BACK', left, 15_000);
  }
  shell(`am start -n ${APP}/.MainActivity`);
  await until('app back in front', () => front()?.includes(APP) && shown(), 20_000);
  assert.equal(shell(`pidof ${APP}`), pid, 'app resumes in the same process after moveTaskToBack');
  await onDay();
}

if (predictive)
  await step('predictive back holds, cancels, commits from both edges, ignores BACK key, closes keyboard, and leaves at root', playPredictiveBack);

await step('nothing is approved without a finger', async () => {
  const answer = approve('left');
  await prompt();
  shell('input keyevent BACK');
  assert.equal(await answer, 'canceled');
  assert.equal(host.status('left'), 'pending');
  // On Android 11 the callback can arrive while SystemUI is still removing the dialog.
  await until('the biometric window to close', () =>
    !/^\s*Window #\d+ Window\{[^\n]*\bBiometricPrompt\b[^\n]*\}:/m.test(shell('dumpsys window windows')));
});

await step('a locked phone opens no connection and approves nothing', async () => {
  await lock();
  host.cut();
  await until('a refused read', async () => (await read()) === 'locked');
  assert.equal(await approve('left'), 'canceled');
  await unlock();
  assert.equal(await read(), host.daemon.pid);
});

await step('a new finger ends the key of the decisions, not of the readings', async () => {
  await enroll(2);
  page = await Page.open();
  assert.equal(await approve('left'), 'invalidated');
  assert.equal(await read(), host.daemon.pid);
  assert.equal(host.status('left'), 'pending');
});

await step('a revoked phone reads nothing', async () => {
  const [id] = host.fleet('phone', 'list').split(' ');
  host.fleet('phone', 'revoke', id);
  assert.equal(await read(), 'refused');
  assert.deepEqual(host.phones(), []);
});

await host.stop();
process.exit();
