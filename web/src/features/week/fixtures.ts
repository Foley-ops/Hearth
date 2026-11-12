// Fixture occurrences for the week of Nov 9–13, 2026 (America/Chicago), like the mockup.
import type { Category } from '../settings/CategoriesSettings';
import type { Conflict, Occurrence } from './types';

export function occ(p: Partial<Occurrence> & Pick<Occurrence, 'blockId' | 'start' | 'title'>): Occurrence {
  const dur = p.durationMin ?? 60;
  const end = new Date(Date.parse(p.start) + dur * 60000).toISOString().replace(/\.\d{3}Z$/, 'Z');
  return {
    occurrenceStart: p.start,
    end,
    durationMin: dur,
    categoryId: 'c-eli',
    studentIds: [],
    together: false,
    status: 'planned',
    source: 'local',
    pinned: false,
    recurring: false,
    lessonId: null,
    assignmentId: null,
    notes: null,
    ...p,
  };
}

export const categories: Category[] = [
  {
    id: 'c-eli',
    key: 'student-eli',
    label: 'Eli',
    kind: 'academic',
    studentId: 'eli',
    colorBg: '#E3EAFB',
    colorFg: '#1B3A94',
    complianceSubjectsJson: '[]',
  },
  {
    id: 'c-june',
    key: 'student-june',
    label: 'June',
    kind: 'academic',
    studentId: 'june',
    colorBg: '#FCEBD2',
    colorFg: '#7A4106',
    complianceSubjectsJson: '[]',
  },
  {
    id: 'c-together',
    key: 'together',
    label: 'Together',
    kind: 'together',
    studentId: null,
    colorBg: '#E9ECF1',
    colorFg: '#263042',
    complianceSubjectsJson: '[]',
  },
  {
    id: 'c-life',
    key: 'life',
    label: 'Life skills & outdoor',
    kind: 'life',
    studentId: null,
    colorBg: '#DDF0E4',
    colorFg: '#1C5432',
    complianceSubjectsJson: '[]',
  },
];

export const weekOccurrences: Occurrence[] = [
  occ({
    blockId: 'read',
    start: '2026-11-12T14:00:00Z',
    durationMin: 30,
    title: 'Read-aloud & history',
    categoryId: 'c-together',
    together: true,
    status: 'done',
  }),
  occ({
    blockId: 'math',
    start: '2026-11-12T14:30:00Z',
    title: 'Math (independent)',
    studentIds: ['eli'],
    status: 'now',
  }),
  occ({
    blockId: 'phonics',
    start: '2026-11-12T14:30:00Z',
    title: 'Phonics & reading',
    categoryId: 'c-june',
    studentIds: ['june'],
  }),
  occ({ blockId: 'park', start: '2026-11-12T20:00:00Z', title: 'Park time', categoryId: 'c-life', together: true }),
  occ({
    blockId: 'ext:dentist',
    start: '2026-11-12T20:30:00Z',
    title: 'Dentist',
    categoryId: null,
    studentIds: ['june'],
    source: 'external',
    pinned: true,
  }),
  occ({
    blockId: 'weekly',
    start: '2026-11-10T15:00:00Z',
    title: 'Grammar & spelling',
    studentIds: ['eli'],
    recurring: true,
    durationMin: 30,
  }),
];

export const weekConflicts: Conflict[] = [
  {
    a: { blockId: 'park', occurrenceStart: '2026-11-12T20:00:00Z', title: 'Park time' },
    b: { blockId: 'ext:dentist', occurrenceStart: '2026-11-12T20:30:00Z', title: 'Dentist' },
    studentId: 'june',
  },
];
