import assert from 'node:assert/strict';
import { test } from 'node:test';
import { limitOf, linesOf, ready, spoken, unready } from '../src/decisions.ts';

const asked = (id, thread, labels = []) => ({
  id,
  thread,
  mode: labels.length ? 'single' : 'text',
  options: labels.map((label, i) => ({ key: `k${i}`, label })),
});
const answers = (...all) => ({ detail: { questions: all.map(([question]) => question) }, answers: all.map(([{ id }, text, ...keys]) => ({ id, text, keys })) });
/** Whether the daemon takes them: `add_line`, in `crates/fleet/src/daemon/decisions.rs`. */
function takes({ detail: { questions }, answers }) {
  const payloads = {};
  return answers.every(({ id, text, keys }, i) => {
    const { thread, options } = questions[i];
    const chosen = options.filter(({ key }) => keys.includes(key)).map(({ key, label }) => `[${key}] ${label}`);
    const told = [...chosen, ...(text?.trim() ? [text] : [])].join('\n');
    payloads[thread] ??= 'Fleet: owner answers. Read each question with fleet context --question <id>.\n';
    payloads[thread] += `${id}: ${told}\n`;
    return Array.from(told).length <= 4096 && payloads[thread].length <= 7800;
  });
}

test('an answer says by how many characters it is too long, with all that its agent gets at once', () => {
  const [q1, q2, other, choice] = [asked('q1', 't1'), asked('q2', 't1'), asked('q3', 't2'), asked('q4', 't1', ['Griser', 'Masquer'])];
  const long = 'é'.repeat(4000);
  const cases = {
    alone: answers([q1, 'é'.repeat(4100)]),
    'with its choice': answers([choice, 'é'.repeat(4096), 'k1']),
    emoji: answers([q1, '😀'.repeat(4000)]),
    'after another': answers([q1, long], [q2, long]),
    'before a choice': answers([q1, long], [q2, 'é'.repeat(3700)], [choice, null, 'k0']),
    'after another, with its choice': answers([q1, long], [choice, 'é'.repeat(3800), 'k1']),
    'after emoji': answers([q1, '😀'.repeat(3000)], [q2, 'a😀'.repeat(1000)]),
  };
  for (const [name, draft] of Object.entries(cases)) {
    assert.ok(unready(draft) >= 0, name);
    for (const [i, { text }] of draft.answers.entries()) {
      if (!text) continue;
      const { past } = limitOf(draft, i);
      assert.ok(text.endsWith(past) && !/^[\uDC00-\uDFFF]/.test(past), `${name}, ${i}, whole characters`);
      const most = Array.from(text).length - Array.from(past).length;
      const cut = (length) => ({ ...draft, answers: draft.answers.with(i, { ...draft.answers[i], text: Array.from(text).slice(0, length).join('') }) });
      assert.deepEqual([takes(cut(most)), unready(cut(most)), takes(cut(most + 1))], [true, -1, false], `${name}, ${i}`);
    }
  }
  const steps = (draft) => draft.answers.map((_, i) => ready(draft, i));
  assert.deepEqual(steps(cases['after another']), [true, false], 'the first one leads to the second');
  for (const draft of [answers([q1, long], [other, long]), answers([q1, long], [q2, ' '.repeat(5000)])]) {
    assert.equal(takes(draft), true);
    assert.deepEqual([limitOf(draft, 0).past, limitOf(draft, 1).past], ['', '']);
  }
  assert.deepEqual([steps(answers([choice, null, 'k0'])), steps(answers([choice, ' ']))], [[true], [false]]);
});

test('an answer near a limit names the one that it meets first', () => {
  const [q1, q2] = [asked('q1', 't1'), asked('q2', 't1')];
  const says = (first, second) => {
    const draft = answers([q1, 'é'.repeat(first)], [q2, 'é'.repeat(second)]);
    return draft.answers.map((_, i) => limitOf(draft, i).says?.replace(/\s/gu, ' '));
  };
  assert.deepEqual(says(3000, 3000), [undefined, undefined]);
  assert.deepEqual([says(3622, 3622), says(3622, 3623)], [Array(2).fill(undefined), Array(2).fill('Bientôt trop long avec tes autres réponses')], 'in its last 6 %');
  assert.deepEqual(says(100, 4000), [undefined, 'Encore 96 caractères']);
  assert.deepEqual(says(3500, 4000), ['Bientôt trop long avec tes autres réponses', 'Encore 96 caractères']);
  assert.deepEqual(says(3600, 4000), Array(2).fill('Bientôt trop long avec tes autres réponses'), 'an emoji takes two of what is counted there');
  assert.deepEqual(says(3600, 4150), ['37 caractères de trop avec tes autres réponses', '54 caractères de trop, 4 096 au plus']);
  const both = limitOf(answers([q1, 'a'.repeat(3617)], [q2, 'b'.repeat(4096) + '😀']), 1);
  assert.deepEqual([both.past, both.says.replace(/\s/gu, ' ')], ['😀', '1 caractère de trop, 4 096 au plus'], 'past the two at once');
});

test('an answer that cannot leave with the others, even without its words, says all that is too long', () => {
  const ask = (id, labels) => asked(id, 't1', labels);
  const draft = answers([ask('q1', ['Oui']), null, 'k0'], [ask('q2'), 'é'.repeat(4000)], [ask('q3'), 'é'.repeat(3800)]);
  const all = draft.answers.map((_, i) => limitOf(draft, i));
  assert.deepEqual(all.map(({ past }) => past.length), [8, 100, 100]);
  assert.deepEqual(all.map(({ says }) => says), Array(3).fill('100 caractères de trop avec tes autres réponses'));
  const signs = answers([ask('q1'), '😀'.repeat(100)], [ask('q2'), '😀'.repeat(3900)]);
  assert.deepEqual(signs.answers.map((_, i) => limitOf(signs, i).says), Array(2).fill('144 caractères de trop avec tes autres réponses'), 'an emoji is one of them there too');
});

test('choices that do not fit keep their answers from leaving, as a text does', () => {
  const says = (draft, i) => limitOf(draft, i).says?.replace(/\s/gu, ' ');
  const lines = Array.from({ length: 10 }, (_, i) => `${i}`.repeat(200));
  const several = (id) => ({ ...asked(id, 't1', lines), mode: 'multiple', min: 0, max: 10 });
  const all = several('q1').options.map(({ key }) => key);
  const draft = (last) => answers([several('q1'), null, ...all], [several('q2'), null, ...all], [several('q3'), null, ...all], [several('q4'), null, ...last]);
  assert.deepEqual([takes(draft(all)), unready(draft(all)), ready(draft(all), 2), ready(draft(all), 3)], [false, 0, true, false]);
  assert.equal(says(draft(all), 3), '533 caractères de trop avec tes autres réponses');
  assert.deepEqual([takes(draft(all.slice(3))), unready(draft(all.slice(3))), says(draft(all.slice(3)), 3)], [true, -1, 'Bientôt trop long avec tes autres réponses']);
  const labels = answers([asked('q1', 't1', ['é'.repeat(4100)]), null, 'k0']);
  assert.deepEqual([takes(labels), unready(labels), says(labels, 0)], [false, 0, '9 caractères de trop, 4 096 au plus']);
});

test('a choice is told from its first line that says something, as it was written', () => {
  assert.deepEqual(linesOf('\n \n  make check\n  twice\n'), ['  make check', '  twice']);
  assert.deepEqual(linesOf('make check'), ['make check']);
  assert.equal(spoken(asked('q1', 't1', ['\n\nGriser\nIl reste visible.']), { id: 'q1', keys: ['k0'], text: ' vite ' }), 'Griser\nvite');
});
