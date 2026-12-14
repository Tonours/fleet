import { expect, test } from '@playwright/test';
import { compare, peek, resume, type Detail, type Draft, type Prompt } from '../src/decisions';
import type { Scope } from '../src/desktop';

// Plain functions: no page is opened here.

const question = (fields: Partial<Prompt> = {}): Prompt => ({
  id: 'q0',
  text: 'On grise le bouton ?',
  seen: 'v1',
  opened: 0,
  status: 'open',
  asker: 'API',
  thread: 't1',
  mode: 'single',
  options: [
    { key: 'a', label: 'Oui' },
    { key: 'b', label: 'Oui' },
  ],
  recommended: 'a',
  ...fields,
});

test('T21 · the advice moving between two options of the same label', { tag: '@component' }, () => {
  const label = (now: Prompt) => compare([question()], [now])[0].label;
  expect(label(question())).toBe('Inchangée');
  expect(label(question({ recommended: 'b' }))).toBe('Modifiée');
  expect(label(question({ recommended: undefined, recommendedText: 'Oui' }))).toBe('Modifiée');
});

const key = 'fleet:dialogue:local:demo:decision:group:draft';
const scope = { target: 'local', board: { desktop: { feed: { cursor: { epoch: 'demo' } } } } } as Scope;
const detail: Detail = { id: 'group', state: 'open', revision: 'r1', questions: [question()] };
const draft: Draft = { detail, step: 0, answers: [{ id: 'q0', keys: ['a'], text: 'Même présentation' }] };

/** The same storage the window offers, limited to what reading a draft needs. */
function store(value: unknown) {
  const text = JSON.stringify(value);
  const writes: string[] = [];
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: {
      getItem: (name: string) => (name === key ? text : null),
      setItem: (name: string) => writes.push(name),
      removeItem: (name: string) => writes.push(name),
    },
  });
  return writes;
}

const odd = { fr: 'Oui' };
const malformed: Record<string, (d: Draft) => void> = {
  'a question text': (d) => Object.assign(d.detail.questions[0], { text: odd }),
  'a missing question text': (d) => Object.assign(d.detail.questions[0], { text: undefined }),
  'a question id': (d) => Object.assign(d.detail.questions[0], { id: odd }),
  'an option label': (d) => Object.assign(d.detail.questions[0].options[0], { label: odd }),
  'an answer text': (d) => Object.assign(d.answers[0], { text: odd }),
  'an answer key': (d) => Object.assign(d.answers[0], { keys: [odd] }),
  'a string answer keys': (d) => Object.assign(d.answers[0], { keys: 'a' }),
  'a mismatched answer id': (d) => Object.assign(d.answers[0], { id: 'q9' }),
  'a negative step': (d) => Object.assign(d, { step: -1 }),
  'a step past review': (d) => Object.assign(d, { step: 2 }),
  'a fractional step': (d) => Object.assign(d, { step: 0.5 }),
  'a non-array options': (d) => Object.assign(d.detail.questions[0], { options: 'bad' }),
  'a missing answer': (d) => void d.answers.pop(),
  'an earlier question': (d) =>
    (d.previous = { questions: [question({ text: odd as never })], answers: d.answers }),
};

test('T28 · a draft is shown only when all of it can be', { tag: '@component' }, () => {
  store(draft);
  expect(peek(scope, 'group', new Map())).toEqual(draft);
  store({ ...draft, answers: [{ id: 'q0', keys: [], text: null }] });
  expect(peek(scope, 'group', new Map())).toBeDefined();
  store({ ...draft, step: 1 });
  expect(peek(scope, 'group', new Map())).toBeDefined();
  store(null);
  expect(peek(scope, 'group', new Map())).toBeUndefined();
});
for (const [name, spoil] of Object.entries(malformed))
  test(`T28 · ${name} of another type hides the draft and keeps it`, { tag: '@component' }, () => {
    const spoiled = structuredClone(draft);
    spoil(spoiled);
    const writes = store(spoiled);
    expect(peek(scope, 'group', new Map())).toBeUndefined();
    // Once connected the reading fails as for any unreadable draft. It never replaces it.
    expect(() => resume(scope, detail, new Map())).toThrow();
    expect(writes).toEqual([]);
  });

test('Changed image invalidates the choice even with identical labels', { tag: '@component' }, () => {
  const renders = [
    { key: 'a', digest: 'first' },
    { key: 'b', digest: 'second' },
  ];
  const previous = question({ renders });
  store({ ...draft, detail: { ...detail, questions: [previous] } });
  const next = question({ renders: [renders[0], { key: 'b', digest: 'changed' }] });
  const restored = resume(scope, { ...detail, revision: 'r2', questions: [next] }, new Map());
  expect(restored.answers[0].keys).toEqual([]);
  expect(restored.previous?.answers[0].keys).toEqual(['a']);
  expect(compare([previous], [next])[0].label).toBe('Modifiée');
});

test(
  'A text-only reopening keeps the draft but cannot pass it on to another visual',
  { tag: '@component' },
  () => {
    const pair = [
      { key: 'a', digest: 'first' },
      { key: 'b', digest: 'second' },
    ];
    const a = question({ renders: pair });
    const b = question();
    store({ ...draft, detail: { ...detail, questions: [a] } });
    const text = resume(scope, { ...detail, revision: 'text', questions: [b] }, new Map());
    expect(text.answers[0].keys).toEqual(['a']);
    expect(compare([a], [b])[0].label).toBe('Inchangée');
    store(text);
    const c = question({ renders: [pair[0], { key: 'b', digest: 'another' }] });
    expect(resume(scope, { ...detail, revision: 'new', questions: [c] }, new Map()).answers[0].keys).toEqual(
      [],
    );
    expect(compare([a], [question({ renders: [pair[1], pair[0]] })])[0].label).toBe('Inchangée');
  },
);
