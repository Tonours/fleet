import assert from 'node:assert/strict';
import { test } from 'node:test';

process.env.TZ = 'Europe/Paris';
const { dateLabel, dayLabel, momentLabel } = await import('../src/board.ts');
const now = '2026-08-03T10:00:00Z';

test('T16 · dates follow the day of the snapshot, in local time', () => {
  for (const [value, expected] of [
    ['2026-08-03T09:05:59Z', '11:05'],
    [Date.parse('2026-08-03T09:05:59Z'), '11:05'],
    // Midnight in Paris falls at 22:00 UTC.
    ['2026-08-02T22:00:00Z', '00:00'],
    ['2026-08-02T21:59:59Z', '02/08/2026 23:59'],
    ['2026-08-03T22:30:00Z', '04/08/2026 00:30'],
    ['2025-08-03T09:05:00Z', '03/08/2025 11:05'],
    ['2026-12-01T09:05:00Z', '01/12/2026 10:05'],
    ['garbage', 'Date inconnue'],
    [Number.NaN, 'Date inconnue'],
  ])
    assert.equal(dateLabel(value, now), expected, String(value));
  assert.equal(dateLabel('2026-08-03T09:05:07Z'), '03/08/2026 11:05:07');
});

test('T16 · a day heading is relative, then dated', () => {
  for (const [value, expected] of [
    ['2026-08-03T21:59:00Z', 'Aujourd’hui'],
    ['2026-08-02T21:59:00Z', 'Hier'],
    ['2026-08-01T10:00:00Z', 'samedi 01/08/2026'],
    ['garbage', 'Date inconnue'],
  ])
    assert.equal(dayLabel(value, now), expected, value);
  // The clock change shortens the day before.
  assert.equal(dayLabel('2026-03-28T23:30:00Z', '2026-03-29T22:30:00Z'), 'Hier');
});

test('a chosen moment is read back with its timezone, clock changes included', () => {
  for (const [value, expected] of [
    ['2026-08-26T14:10', '26/08/2026 14:10 · Europe/Paris (UTC+02:00)'],
    ['2026-12-26T14:10', '26/12/2026 14:10 · Europe/Paris (UTC+01:00)'],
    // This hour does not exist: the clock jumps from 02:00 to 03:00.
    ['2026-03-29T02:30', '29/03/2026 03:30 · Europe/Paris (UTC+02:00)'],
    ['', ''],
  ])
    assert.equal(momentLabel(value), expected, value);
});

test('weekday and date agree after a timezone change', () => {
  const value = '2026-03-10T23:30:00Z';
  const zone = process.env.TZ;
  try {
    process.env.TZ = 'Europe/Paris';
    assert.equal(dayLabel(value, now), 'mercredi 11/03/2026');
    process.env.TZ = 'America/New_York';
    assert.equal(dayLabel(value, now), 'mardi 10/03/2026');
  } finally {
    process.env.TZ = zone;
  }
});
