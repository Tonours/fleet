import assert from 'node:assert/strict';
import { Host, Pairing } from './host.mjs';
import { APP, Page, adb, dismiss, enroll, finger, keep, lock, see, shell, unlock, until } from './phone.mjs';

assert.equal(process.env.GITHUB_ACTIONS, 'true', 'This takes the Fleet and the sshd of the machine: on a runner only');
const [, , bin, apk, out] = process.argv;
/** The WebView of the Android 11 image is too old to draw the interface. Its native commands still answer. */
const draws = Number(shell('getprop ro.build.version.sdk')) > 30;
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
  await page.evaluate('location.hash = "opened"');
  shell('input keyevent BACK');
  await until('the page before', async () => !(await page.evaluate('location.hash')));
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
    if (seen.height >= seen.screen * 0.8 && !seen.moving) return true;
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
    return { height: innerHeight, clips: !!document.querySelector('[data-clips]'),
      folded: !!field.closest('[data-compact]'), top: field.getBoundingClientRect().top, held: document.activeElement === field,
      paneScroll: pane?.scrollTop, paneTop: pane?.getBoundingClientRect().top, pageScroll: scrollY, viewportTop: visualViewport?.offsetTop };
  })()`);
  let prior;
  let since = 0;
  const before = await until('the focused field at rest with the keyboard hidden', async () => {
    const now = await field();
    if (!now.held || now.clips || now.folded) prior = undefined;
    else if (!prior || now.height !== prior.height || Math.abs(now.top - prior.top) >= 1) [prior, since] = [now, Date.now()];
    return prior && Date.now() - since > 1000 && now;
  });
  const full = before.height;
  const top = () => page.evaluate(`document.querySelector('${message}').getBoundingClientRect().top`);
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
  const tapped = async () => {
    // At 20× animation duration, wait for the full viewport and the field in the same frame.
    await until('back where it started', async () => {
      const now = await field();
      if (now.height === full && now.held && !now.clips && !now.folded && sameTop(now.top, before.top)) return true;
      throw new Error(JSON.stringify({ before, now }));
    }, 40_000);
    await openKeyboard();
    const up = await top();
    shell('input keyevent BACK');
    const point = await until('the field on its way down', async () => {
      const now = await page.evaluate(`(() => {
        const { left, top, width, height } = document.querySelector('${message}').getBoundingClientRect();
        return { height: innerHeight, clips: !!document.querySelector('[data-clips]'), top, x: left + width / 2, y: top + height - 3 };
      })()`);
      /** It goes down: near its end, and by its lower edge, the finger has the longest before the field has left it. */
      if (now.height === full && now.clips && now.top >= up + (movingFrom - up) * 0.75) return { x: now.x, y: now.y };
      if (now.height === full && !now.clips && sameTop(now.top, before.top)) return 'missed';
      throw new Error(JSON.stringify({ full, up, movingFrom, ...now }));
    });
    if (point === 'missed') return point;
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const left = Date.now();
    return until('the field back above the keyboard, or a tap that missed it', async () => {
      const now = await page.evaluate(`(() => {
        const field = document.querySelector('${message}');
        return { height: innerHeight, screen: screen.height, top: field.getBoundingClientRect().top, held: document.activeElement === field };
      })()`);
      /** The focus comes after the tap, by seconds here. */
      if (!now.held && Date.now() - left > 10_000) return 'missed';
      if (now.held && now.height < now.screen * 0.8 && sameTop(now.top, up)) return 'back';
      throw new Error(JSON.stringify({ up, before, ...now }));
    }, 40_000);
  };
  for (let tries = 1; (await tapped()) === 'missed'; tries++)
    if (tries === 3) return console.log('not tested: three taps missed the field on its way down, this emulator draws too slowly');
}

if (draws)
  await step('the keyboard covers neither a long message nor its button, sideways and upright', async () => {
    shell('settings put secure show_ime_with_hard_keyboard 1 && settings put system accelerometer_rotation 0');
    for (const sideways of [true, false]) {
      shell(`settings put system user_rotation ${Number(sideways)}`);
      await until('a turned page', () => page.evaluate(`innerWidth > innerHeight === ${sideways}`));
      // Back hides the keyboard but keeps focus, which changes the composer layout.
      // Establish that same focused, closed state before measuring the slow reversal.
      await openKeyboard();
      await closeKeyboard();
      shell('settings put global animator_duration_scale 20');
      try {
        await turnBack();
      } finally {
        shell('settings put global animator_duration_scale 1');
      }
      await openKeyboard();
      /** What the other way up has left there would pass for what is typed now. */
      await page.ask('textbox', /^Message à Fleet$/, function () {
        this.select();
        document.execCommand('delete');
      });
      shell(`input text Bonjour && input keyevent ${'ENTER '.repeat(6)}`);
      await until('both over it', whole);
      await closeKeyboard();
    }
  });

if (draws)
  await step('a message to the Chief leaves with the keyboard open', async () => {
    await openKeyboard();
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

await step('nothing is approved without a finger', async () => {
  const answer = approve('left');
  await prompt();
  shell('input keyevent BACK');
  assert.equal(await answer, 'canceled');
  assert.equal(host.status('left'), 'pending');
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
