// Household-time-zone date math in the browser. Storage is UTC ISO; display uses the
// household's IANA time zone.

export interface ZonedParts {
  date: string; // YYYY-MM-DD
  hour: number;
  minute: number;
  weekday: number; // 0 = Monday … 6 = Sunday
}

const fmtCache = new Map<string, Intl.DateTimeFormat>();
function partsFormatter(tz: string) {
  let f = fmtCache.get(tz);
  if (!f) {
    f = new Intl.DateTimeFormat('en-US', {
      timeZone: tz,
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: 'h23',
      weekday: 'short',
    });
    fmtCache.set(tz, f);
  }
  return f;
}

const WEEKDAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

export function zoned(iso: string | Date, tz: string): ZonedParts {
  const d = typeof iso === 'string' ? new Date(iso) : iso;
  const p: Record<string, string> = {};
  for (const x of partsFormatter(tz).formatToParts(d)) p[x.type] = x.value;
  return {
    date: `${p.year}-${p.month}-${p.day}`,
    hour: Number(p.hour) % 24,
    minute: Number(p.minute),
    weekday: WEEKDAYS.indexOf(p.weekday),
  };
}

/** Minutes since local midnight. */
export function minutesOfDay(iso: string, tz: string): number {
  const z = zoned(iso, tz);
  return z.hour * 60 + z.minute;
}

function offsetMinutes(utcMs: number, tz: string): number {
  const z = zoned(new Date(utcMs), tz);
  const [y, m, d] = z.date.split('-').map(Number);
  const asUtc = Date.UTC(y, m - 1, d, z.hour, z.minute);
  return Math.round((asUtc - Math.floor(utcMs / 60000) * 60000) / 60000);
}

/** Local wall-clock (date + minutes after midnight) in `tz` to a UTC ISO string. */
export function zonedToUtc(date: string, minutes: number, tz: string): string {
  const [y, m, d] = date.split('-').map(Number);
  const guess = Date.UTC(y, m - 1, d, 0, minutes);
  let utc = guess - offsetMinutes(guess, tz) * 60000;
  utc = guess - offsetMinutes(utc, tz) * 60000;
  return new Date(utc).toISOString().replace(/\.\d{3}Z$/, 'Z');
}

export function parseHm(hm: string): number {
  const [h, m] = hm.split(':').map(Number);
  return h * 60 + (m || 0);
}

export function addDays(date: string, n: number): string {
  const [y, m, d] = date.split('-').map(Number);
  const t = new Date(Date.UTC(y, m - 1, d + n));
  return t.toISOString().slice(0, 10);
}

export function weekdayOf(date: string): number {
  const [y, m, d] = date.split('-').map(Number);
  return (new Date(Date.UTC(y, m - 1, d)).getUTCDay() + 6) % 7;
}

/** Monday of the week containing `date`. */
export function mondayOf(date: string): string {
  return addDays(date, -weekdayOf(date));
}

export function todayIn(tz: string, now: Date = new Date()): string {
  return zoned(now, tz).date;
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const LONG_MONTHS = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];
const LONG_DAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];

export function shortDate(date: string): string {
  const [, m, d] = date.split('-').map(Number);
  return `${MONTHS[m - 1]} ${d}`;
}

export function longDate(date: string): string {
  const [, m, d] = date.split('-').map(Number);
  return `${LONG_DAYS[weekdayOf(date)]}, ${LONG_MONTHS[m - 1]} ${d}`;
}

export function monthName(date: string): string {
  const [y, m] = date.split('-').map(Number);
  return `${LONG_MONTHS[m - 1]} ${y}`;
}

export function dayName(date: string): string {
  return WEEKDAYS[weekdayOf(date)];
}

/** "Week of Nov 9 – 13, 2026" (or across months: "Nov 30 – Dec 4, 2026"). */
export function weekTitle(monday: string, days = 5): string {
  const end = addDays(monday, days - 1);
  const [y, m1] = monday.split('-').map(Number);
  const [y2, m2, d2] = end.split('-').map(Number);
  const right = m1 === m2 ? `${d2}` : `${MONTHS[m2 - 1]} ${d2}`;
  return `Week of ${shortDate(monday)} – ${right}, ${y2 === y ? y : y2}`;
}

/** 8:00 → "8:00", 15:00 → "3:00" (12-hour clock without am/pm, as in the mockups). */
export function clock(minutes: number): string {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  const h12 = ((h + 11) % 12) + 1;
  return `${h12}:${String(m).padStart(2, '0')}`;
}

/** "9:00–10:00" for an ISO start and duration in `tz`. */
export function timeRange(startIso: string, durationMin: number, tz: string): string {
  const s = minutesOfDay(startIso, tz);
  return `${clock(s)}–${clock(s + durationMin)}`;
}

export function hoursText(minutes: number): string {
  const h = minutes / 60;
  return `${Number.isInteger(h) ? h : h.toFixed(1)} h`;
}
