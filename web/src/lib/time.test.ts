import { expect, test } from 'vitest';
import {
  addDays,
  clock,
  minutesOfDay,
  mondayOf,
  timeRange,
  weekTitle,
  zoned,
  zonedToUtc,
} from './time';

const TZ = 'America/Chicago';

test('zoned parts and round trip across DST', () => {
  expect(zoned('2026-11-12T15:00:00Z', TZ)).toMatchObject({
    date: '2026-11-12',
    hour: 9,
    weekday: 3,
  });
  expect(zonedToUtc('2026-11-12', 9 * 60, TZ)).toBe('2026-11-12T15:00:00Z');
  expect(zonedToUtc('2026-10-30', 8 * 60, TZ)).toBe('2026-10-30T13:00:00Z');
  expect(minutesOfDay('2026-10-30T13:00:00Z', TZ)).toBe(480);
});

test('week helpers', () => {
  expect(mondayOf('2026-11-12')).toBe('2026-11-09');
  expect(addDays('2026-11-30', 1)).toBe('2026-12-01');
  expect(weekTitle('2026-11-09')).toBe('Week of Nov 9 – 13, 2026');
  expect(weekTitle('2026-11-30')).toBe('Week of Nov 30 – Dec 4, 2026');
  expect(clock(15 * 60)).toBe('3:00');
  expect(timeRange('2026-11-12T15:00:00Z', 60, TZ)).toBe('9:00–10:00');
});
