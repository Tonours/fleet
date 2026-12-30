import type { Page } from '@playwright/test';

/** The phone that the interface is checked on. */
export const small = { viewport: { width: 360, height: 780 }, isMobile: true, hasTouch: true };

type Commands = Record<string, (query: { code?: string }) => unknown>;
type Reply = { value: unknown } | { failure: string };

/** The commands of a phone, in front of the fake daemon. One that throws a string fails with it. Before `open`. */
export async function pocket(page: Page, commands: Commands = {}) {
  const answers: Commands = { phone_status: () => ({ paired: true, name: 'atelier' }), ...commands };
  const calls: string[] = [];
  await page.exposeFunction('pocket', async (name: string, query: { code?: string }): Promise<Reply> => {
    calls.push(name);
    try {
      return { value: (await answers[name](query)) ?? null };
    } catch (failure) {
      if (typeof failure === 'string') return { failure };
      throw failure;
    }
  });
  await page.addInitScript(() => {
    type Invoke = (name: string, query: { code?: string }) => Promise<unknown>;
    const native = window as unknown as { pocket: (...call: Parameters<Invoke>) => Promise<Reply> };
    let internals: { invoke: Invoke };
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      get: () => internals,
      set(value: typeof internals) {
        internals = {
          async invoke(name, query) {
            if (!name.startsWith('phone_')) return value.invoke(name, query);
            const reply = await native.pocket(name, query);
            if ('failure' in reply) throw reply.failure;
            return reply.value;
          },
        };
      },
    });
  });
  return { calls, answers };
}

/** The back button of the phone, once the page has told the history where it is: its own timer is due before this one. */
export async function goBack(page: Page) {
  await page.evaluate(async () => {
    await new Promise((told) => setTimeout(told, 250));
    const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
    history.back();
    await moved;
  });
}
