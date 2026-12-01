import { AREAS } from '../../api/areas';
import type { Balance, StoredFlag, Summary } from './types';

/** A flag as the server sends it (test fixture). */
export function flag(over: Partial<StoredFlag> = {}): StoredFlag {
  return {
    id: 'f1',
    studentId: 'eli',
    status: 'active',
    raisedAt: '2026-11-12T15:00:00Z',
    snoozedUntil: null,
    rule: 'section_slowdown',
    metric: 'B1',
    subject: 'tb1',
    title: 'Section 4.2 took about 2.3 times as long as usual',
    detail: 'About 96 active minutes. Eli’s typical section in Prealgebra takes 41 minutes.',
    ruleText: 'section time > 2 × median, or the latest 3 above the 75th percentile; 5+ sections',
    severity: 2,
    numbers: { minutes: 96, median: 41 },
    thresholds: { factor: 2 },
    from: '2026-11-10',
    to: '2026-11-11',
    ...over,
  };
}

/** An empty summary (fixtures for the charts come with each card's tests). */
export function emptySummary(studentId = 'eli', range: Summary['scope']['range'] = 'term'): Summary {
  return {
    scope: { studentId, range, from: '2026-08-17', to: '2026-11-12', term: 'Fall term' },
    flags: { shown: [], waiting: [] },
    a1: { books: [], median: null },
    a2: { unit: 'chapters', weeks: [], recent: 0 },
    a3: [],
    textbooks: [],
    courses: [],
    d1: [],
    d2: [],
    e1: [],
    tutorUsed: false,
  };
}

/** A school year with nothing recorded (`progress.balance`). */
export function emptyBalance(schoolYear: string): Balance {
  return {
    schoolYear,
    rows: [],
    emptyAreas: [...AREAS],
    noArea: { subjects: [], courses: [] },
    unlinkedMinutes: 0,
  };
}

/** The school year `d` is in (August–July), labelled as the server does: "2026–27". */
export function schoolYearOf(d: Date): string {
  const y = d.getMonth() >= 7 ? d.getFullYear() : d.getFullYear() - 1;
  return `${y}–${String((y + 1) % 100).padStart(2, '0')}`;
}
