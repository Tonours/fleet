import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { setTimeout as wait } from 'node:timers/promises';

export const APP = 'com.tonours.fleet.desktop';
const PIN = '1234';

const run = (args, encoding) => execFileSync('adb', args, { encoding, timeout: 90_000, maxBuffer: 1 << 27, stdio: ['ignore', 'pipe', 'pipe'] });
export const adb = (...args) => run(args, 'utf8').trim();
export const shell = (command) => adb('shell', command);

export async function until(what, test, ms = 15_000) {
  const end = Date.now() + ms;
  for (let last; ; await wait(200)) {
    try {
      last = await test();
      if (last) return last;
    } catch (error) {
      last = error;
    }
    if (Date.now() > end) throw new Error(`waited ${ms / 1000} s for ${what}: ${last}`);
  }
}

/** What to read once a step failed: the log, the screen, black where Android hides it, and what was last found on it. */
export function keep(out) {
  fs.writeFileSync(`${out}/logcat.txt`, run(['logcat', '-d']));
  fs.writeFileSync(`${out}/screen.png`, run(['exec-out', 'screencap', '-p']));
  fs.writeFileSync(`${out}/screen.xml`, run(['exec-out', 'cat', '/sdcard/ui.xml']));
}

/** What a screen reader finds on the screens of Android. It misses a page at times: `Page.find` reads the one of Fleet. */
async function screen() {
  const dump = 'rm -f /sdcard/ui.xml; uiautomator dump /sdcard/ui.xml > /dev/null 2>&1; cat /sdcard/ui.xml';
  const nodes = await until('a dump of the screen', () => shell(dump).match(/<node [^>]*>/g), 25_000);
  const read = (node, name) => new RegExp(` ${name}="([^"]*)"`).exec(node)[1];
  return nodes.map((node) => {
    const [left, top, right, bottom] = read(node, 'bounds').match(/-?\d+/g).map(Number);
    return {
      name: read(node, 'text') || read(node, 'content-desc'),
      id: read(node, 'resource-id'),
      view: read(node, 'class'),
      password: read(node, 'password') === 'true',
      at: [(left + right) >> 1, (top + bottom) >> 1],
    };
  });
}

export const see = (what, test) => until(what, async () => (await screen()).find(test), 40_000);

/** As long as a finger stays: some buttons miss a shorter one. */
const press = ([x, y]) => shell(`input swipe ${x} ${y} ${x} ${y} 90`);

/** Android can ignore a press as the permission dialog opens. Find the button afresh until it goes away. */
export async function dismiss(what, test) {
  let pressed = false;
  await until(
    `${what} to open and close`,
    async () => {
      const button = (await screen()).find(test);
      if (!button) return pressed;
      press(button.at);
      pressed = true;
      return false;
    },
    40_000,
  );
}

export async function finger(which) {
  adb('emu', 'finger', 'touch', String(which));
  await wait(400);
  adb('emu', 'finger', 'remove');
}

/** What Android has in front, if it is there yet. */
export const front = () => /ResumedActivity.* u0 (\S+)/.exec(shell('dumpsys activity activities'))?.[1];

const windowShown = (match) =>
  shell('dumpsys window windows')
    .split(/\n  Window #\d+ /)
    .some((window) => match(window.split('\n', 1)[0]) && window.includes('isReadyForDisplay()=true'));

/** Whether Fleet's own window is currently drawn on screen (not mid-transition or hidden behind another task). */
export const shown = () => windowShown((head) => head.includes(`${APP}/`) && head.includes('MainActivity'));

/** Whether the focused Fleet window has registered the WebView's predictive Back callback. */
export function backReady() {
  const focus = /mCurrentFocus=(Window\{[^\n}]+\})/.exec(shell('dumpsys window'))?.[1];
  if (!focus?.includes(`${APP}/`) || !focus.includes('MainActivity')) return false;
  const callback = shell('logcat -d -s CoreBackPreview:D').split('\n')
    .findLast((line) => line.includes(`${focus}: Setting back callback `));
  return callback?.includes('mIsAnimationCallback=true') ?? false;
}

/** Whether Android's soft keyboard window is still drawn on screen. */
export const ime = () => windowShown((head) => head.endsWith(' u0 InputMethod}:'));

/** Through the settings, as Android gives no other way, up to their last screen: it would come over Fleet. */
export async function enroll(which) {
  if (which === 1) shell(`locksettings set-pin ${PIN}`);
  let opened;
  const open = () => {
    opened = Date.now();
    shell('am start --activity-clear-task -a android.settings.FINGERPRINT_ENROLL');
  };
  open();
  await until(
    'an enrolled finger',
    async () => {
      // A phone that has just started can lock itself as soon as it has a PIN.
      if (locked()) {
        await unlock();
        open();
      }
      const nodes = await screen();
      const button = nodes.find(({ name }) => /^(more|i agree|agree|next|start|continue|got it|ok)$/i.test(name));
      if (nodes.some(({ password }) => password)) shell(`input text ${PIN} && input keyevent ENTER`);
      else if (button) press(button.at);
      else if (nodes.some(({ name }) => name) && front()?.startsWith('com.android.settings/')) await finger(which);
      // A slow phone takes ten seconds to show them, and those of Android 16 can then stay empty, or close themselves.
      else if (Date.now() - opened > 15_000) open();
      return front()?.includes('FingerprintEnrollFinish');
    },
    150_000,
  );
  shell('input keyevent HOME');
  await until('the home screen', () => !front()?.includes('com.android.settings/'));
}

const locked = () => /deviceLocked=(1|true)/.test(shell('dumpsys trust'));

export function lock() {
  shell('input keyevent SLEEP');
  return until('a locked phone', locked);
}

export async function unlock() {
  shell('input keyevent WAKEUP');
  await until('the field of the PIN', async () => {
    if ((await screen()).some(({ password }) => password)) return true;
    // The first request can arrive before SystemUI has drawn its lock screen.
    if (locked()) shell('wm dismiss-keyguard');
    return false;
  }, 40_000);
  shell(`input text ${PIN} && input keyevent ENTER`);
  await until('an unlocked phone', () => !locked());
}

/** The page of Fleet, through the DevTools of its build. */
export class Page {
  waiting = new Map();
  last = 0;

  /** Brings Fleet to the front, and to its page. */
  static async open() {
    shell(`am start -W -n ${APP}/.MainActivity`);
    const pid = await until('the app', () => shell(`pidof ${APP}`));
    adb('forward', 'tcp:9222', `localabstract:webview_devtools_remote_${pid}`);
    const url = await until('its page', async () => {
      const targets = await (await fetch('http://127.0.0.1:9222/json')).json();
      return targets.find(({ url }) => url.includes('tauri.localhost'))?.webSocketDebuggerUrl;
    }, 60_000);
    const page = new Page(url, pid);
    await until('its bridge', () => page.evaluate('document.readyState === "complete" && "__TAURI_INTERNALS__" in window'));
    return page;
  }

  constructor(url, pid) {
    this.pid = pid;
    this.socket = new WebSocket(url);
    this.ready = new Promise((resolve) => (this.socket.onopen = resolve));
    this.gone = new Promise((_, reject) => (this.socket.onclose = () => reject(new Error('the page is gone'))));
    this.gone.catch(() => {});
    this.socket.onmessage = ({ data }) => {
      const { id, result, error } = JSON.parse(data);
      this.waiting.get(id)?.(error ?? result);
      this.waiting.delete(id);
    };
  }

  async send(method, params) {
    await Promise.race([this.gone, this.ready]);
    const id = (this.last += 1);
    this.socket.send(JSON.stringify({ id, method, params }));
    return Promise.race([this.gone, new Promise((resolve) => this.waiting.set(id, resolve))]);
  }

  async evaluate(expression) {
    const asked = { expression, awaitPromise: true, returnByValue: true, userGesture: true };
    const { result, exceptionDetails } = await this.send('Runtime.evaluate', asked);
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }

  /** What a screen reader finds in the page under this role and this name. */
  find(role, name) {
    return until(`the ${role} ${name}`, async () => {
      const { nodes } = await this.send('Accessibility.getFullAXTree');
      return nodes.find((node) => !node.ignored && node.role.value === role && name.test(node.name?.value));
    }, 40_000);
  }

  /** What a function of the page gives for it. */
  async ask(role, name, about) {
    const { object } = await this.send('DOM.resolveNode', { backendNodeId: (await this.find(role, name)).backendDOMNodeId });
    const asked = { objectId: object.objectId, functionDeclaration: String(about), returnByValue: true };
    return (await this.send('Runtime.callFunctionOn', asked)).result.value;
  }

  /** A click, as a screen reader makes it. */
  click(role, name) {
    return this.ask(role, name, function () {
      this.click();
    });
  }

  /** A finger on the middle of it: a click opens no keyboard. The page can start under the bar of Android. */
  async touch(role, name) {
    const { at } = await see('the page', ({ view }) => view === 'android.webkit.WebView');
    const from = await this.ask(role, name, function () {
      this.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      const { left, top, width, height } = this.getBoundingClientRect();
      return [left + (width - innerWidth) / 2, top + (height - innerHeight) / 2].map((away) => Math.round(away * devicePixelRatio));
    });
    press(at.map((middle, side) => middle + from[side]));
  }

  /** A command of the app, called as its page does. What it refuses comes back as a word. */
  invoke(command, args = {}) {
    return this.evaluate(`__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)}).catch((failed) => failed)`);
  }
}
