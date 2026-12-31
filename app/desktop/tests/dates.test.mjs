import assert from 'node:assert/strict';
import { test } from 'node:test';

process.env.TZ = 'Europe/Paris';
const { dated, dateLabel, dayAndHour, dayLabel, lasted, momentLabel } = await import('../src/board.ts');
// A Monday.
const now = '2026-08-03T10:00:00Z';
/** The label for a reader who has the day of the snapshot. */
const label = (value, reference) => dateLabel(value, reference, new Date(reference));

test('T16 · a date reads as a person says it, in local time', () => {
  for (const [value, expected] of [
    ['2026-08-03T09:05:59Z', '11:05'],
    [Date.parse('2026-08-03T09:05:59Z'), '11:05'],
    // Midnight in Paris falls at 22:00 UTC.
    ['2026-08-02T22:00:00Z', '00:00'],
    ['2026-08-02T21:59:59Z', 'hier, 23:59'],
    ['2026-08-01T22:00:00Z', 'hier, 00:00'],
    ['2026-08-01T21:59:59Z', 'samedi, 23:59'],
    ['2026-07-28T09:05:00Z', 'mardi, 11:05'],
    // Seven days before, the name of the day would be today's.
    ['2026-07-27T21:59:59Z', '27 juil.'],
    ['2026-07-01T09:05:00Z', '1er juil.'],
    ['2025-08-03T09:05:00Z', '3 août 2025'],
    // What is to come keeps its hour, and never takes the name of a past day.
    ['2026-08-03T22:30:00Z', '4 août, 00:30'],
    ['2026-12-01T09:05:00Z', '1er déc., 10:05'],
    ['2027-01-04T09:05:00Z', '4 janv. 2027, 10:05'],
    ['garbage', 'Date inconnue'],
    [Number.NaN, 'Date inconnue'],
  ])
    assert.equal(label(value, now), expected, String(value));
  // Without a snapshot, the whole date: only Diagnostic shows it.
  assert.equal(dateLabel('2026-08-03T09:05:07Z'), '03/08/2026 11:05:07');
});

test('a clock change neither shortens nor lengthens a day', () => {
  // On 29 March the day has 23 hours, on 25 October it has 25.
  assert.equal(label('2026-03-28T23:30:00Z', '2026-03-29T22:30:00Z'), 'hier, 00:30');
  assert.equal(label('2026-03-28T22:30:00Z', '2026-03-29T22:30:00Z'), 'samedi, 23:30');
  assert.equal(label('2026-10-24T22:30:00Z', '2026-10-25T22:30:00Z'), '00:30');
  assert.equal(label('2026-10-24T21:30:00Z', '2026-10-25T22:30:00Z'), 'hier, 23:30');
});

test('the snapshot of another day writes its dates whole: its « hier » is not the one of the reader', () => {
  // The link is down since Monday noon, and it is now Tuesday, one minute after midnight.
  const tuesday = new Date('2026-08-03T22:01:00Z');
  for (const [value, expected] of [
    ['2026-08-03T09:05:59Z', '3 août, 11:05'],
    ['2026-08-02T17:12:00Z', '2 août, 19:12'],
    ['2026-07-28T09:05:00Z', '28 juil., 11:05'],
    ['2026-07-01T09:05:00Z', '1er juil., 11:05'],
    ['2026-08-05T12:05:00Z', '5 août, 14:05'],
  ])
    assert.equal(dateLabel(value, now, tuesday), expected, value);
  assert.equal(dateLabel('2026-08-02T17:12:00Z', now, new Date('2026-08-03T21:59:00Z')), 'hier, 19:12');
  // The year is missing only from a date of the year of the reader.
  assert.equal(dateLabel('2026-12-31T20:00:00Z', '2026-12-31T21:00:00Z', new Date('2027-01-01T08:00:00Z')), '31 déc. 2026, 21:00');
});

test('a date takes the word that introduces it', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(now) });
  for (const [value, ...expected] of [
    ['2026-08-03T06:20:00Z', 'à 08:20', 'de 08:20', 'avant 08:20', 'depuis 08:20', 'jusqu’à 08:20'],
    ['2026-08-02T17:12:00Z', 'hier, 19:12', 'd’hier, 19:12', 'avant hier, 19:12', 'depuis hier, 19:12', 'jusqu’à hier, 19:12'],
    ['2026-07-28T12:05:00Z', 'mardi, 14:05', 'de mardi, 14:05', 'avant mardi, 14:05', 'depuis mardi, 14:05', 'jusqu’à mardi, 14:05'],
    ['2026-07-12T12:05:00Z', 'le 12 juil.', 'du 12 juil.', 'avant le 12 juil.', 'depuis le 12 juil.', 'jusqu’au 12 juil.'],
    ['2026-08-05T12:05:00Z', 'le 5 août, 14:05', 'du 5 août, 14:05', 'avant le 5 août, 14:05', 'depuis le 5 août, 14:05', 'jusqu’au 5 août, 14:05'],
  ])
    assert.deepEqual(['à', 'de', 'avant', 'depuis', 'jusqu’à'].map((word) => dated(word, value, now)), expected);
  // The next day, the hour of the same snapshot takes its date.
  t.mock.timers.setTime(Date.parse('2026-08-04T06:00:00Z'));
  assert.equal(dated('à', '2026-08-03T06:20:00Z', now), 'le 3 août, 08:20');
});

test('the end of a reading gives its day only when it is another one', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(now) });
  const read = (from, to) => lasted(Date.parse(from), Date.parse(to), now);
  for (const [from, to, expected] of [
    ['2026-08-03T09:05:10Z', '2026-08-03T09:05:50Z', 'de 11:05'],
    ['2026-08-03T09:05:10Z', '2026-08-03T09:06:10Z', 'de 11:05 à 11:06'],
    ['2026-08-02T09:05:10Z', '2026-08-02T09:06:10Z', 'd’hier, 11:05 à 11:06'],
    ['2026-08-02T21:59:30Z', '2026-08-02T22:00:30Z', 'd’hier, 23:59 jusqu’à 00:00'],
    ['2026-08-01T21:59:30Z', '2026-08-01T22:00:30Z', 'de samedi, 23:59 jusqu’à hier, 00:00'],
    // One minute of two days is not one time.
    ['2026-08-01T09:05:10Z', '2026-08-02T09:05:10Z', 'de samedi, 11:05 jusqu’à hier, 11:05'],
    // From the seventh day a date stands alone, but not in front of an hour.
    ['2026-07-12T09:05:10Z', '2026-07-12T09:06:10Z', 'du 12 juil., 11:05 à 11:06'],
    ['2026-07-12T21:59:30Z', '2026-07-12T22:00:30Z', 'du 12 juil., 23:59 jusqu’au 13 juil., 00:00'],
  ])
    assert.equal(read(from, to), expected);
  // The next day, the same snapshot writes the date of each end that needs one.
  t.mock.timers.setTime(Date.parse('2026-08-04T06:00:00Z'));
  assert.equal(read('2026-08-03T09:05:10Z', '2026-08-03T09:06:10Z'), 'du 3 août, 11:05 à 11:06');
  assert.equal(read('2026-08-02T21:59:30Z', '2026-08-02T22:00:30Z'), 'du 2 août, 23:59 jusqu’au 3 août, 00:00');
});

test('T16 · a day heading is relative, then dated', () => {
  for (const [value, expected] of [
    ['2026-08-03T21:59:00Z', 'Aujourd’hui'],
    ['2026-08-02T21:59:00Z', 'Hier'],
    ['2026-08-01T10:00:00Z', 'samedi 1er août'],
    ['2025-08-02T10:00:00Z', 'samedi 2 août 2025'],
    ['garbage', 'Date inconnue'],
  ])
    assert.equal(dayLabel(value, now), expected, value);
  // The clock change shortens the day before.
  assert.equal(dayLabel('2026-03-28T23:30:00Z', '2026-03-29T22:30:00Z'), 'Hier');
});

test('a chosen moment is read back with its timezone, clock changes included', () => {
  for (const [value, expected] of [
    ['2026-08-26T14:10', '26 août 2026, 14:10 · Europe/Paris (UTC+02:00)'],
    ['2026-12-26T14:10', '26 déc. 2026, 14:10 · Europe/Paris (UTC+01:00)'],
    // This hour does not exist: the clock jumps from 02:00 to 03:00.
    ['2026-03-29T02:30', '29 mars 2026, 03:30 · Europe/Paris (UTC+02:00)'],
    ['', ''],
  ])
    assert.equal(momentLabel(value), expected, value);
});

test('the head of the day has its name, its date and its hour, in local time', () => {
  for (const [value, expected] of [
    ['2026-08-03T10:00:00Z', 'Lundi 3 août, 12:00'],
    ['2026-07-31T22:05:00Z', 'Samedi 1er août, 00:05'],
    ['garbage', 'Date inconnue'],
  ])
    assert.equal(dayAndHour(value), expected, value);
});

test('weekday and date agree after a timezone change', () => {
  const value = '2026-03-10T23:30:00Z';
  const zone = process.env.TZ;
  try {
    process.env.TZ = 'Europe/Paris';
    assert.equal(dayLabel(value, now), 'mercredi 11 mars');
    assert.equal(label(value, '2026-03-13T12:00:00Z'), 'mercredi, 00:30');
    assert.equal(dayAndHour('2026-07-31T23:00:00Z'), 'Samedi 1er août, 01:00');
    process.env.TZ = 'America/New_York';
    assert.equal(dayAndHour('2026-07-31T23:00:00Z'), 'Vendredi 31 juillet, 19:00');
    assert.equal(dayLabel(value, now), 'mardi 10 mars');
    assert.equal(label(value, '2026-03-13T12:00:00Z'), 'mardi, 19:30');
  } finally {
    process.env.TZ = zone;
  }
});
